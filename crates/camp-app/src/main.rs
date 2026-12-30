#![cfg_attr(windows, windows_subsystem = "windows")]

mod autostart;
mod focus;
mod icon;
mod overlay;
mod platform;
mod sound;
mod update;

use crate::overlay::Effect;
use anyhow::{Context, Result};
use camp_core::alerts::Kind;
use camp_core::config::{Config, Resets, Theme as ThemeChoice};
use camp_core::engine::{Freshness, Reason, Snapshot, Watcher};
use camp_core::providers::{self, ALL};
use camp_core::record::{ProviderRecord, Session, SessionState, Status};
use camp_core::setup::{self, Plan, Tool};
use camp_core::store::Store;
use camp_core::{opencode, process, view};
use chrono::Utc;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

const MAX_SESSIONS: usize = 6;

/// Why the poller is woken: nothing else makes it ask for limits.
enum Wake {
    /// Ask every provider now.
    Refresh,
    /// Someone is looking, or about to.
    Look,
    /// A notification went out about this agent.
    About(String),
}

/// What the background threads and the window share.
#[derive(Default)]
struct Shared {
    config: Mutex<Config>,
    visible: AtomicBool,
    /// The pointer was on the icon, so the popover may open next.
    peeked: AtomicBool,
    /// Tools found on this machine, looked up off the main thread.
    found: Mutex<Vec<&'static str>>,
    sessions: Mutex<Vec<Session>>,
}

fn main() -> Result<()> {
    // A hidden window would keep its graphics memory, so let Slint take it apart
    // on closing and build it again on opening.
    // SAFETY: nothing else is running yet that could read the environment.
    #[cfg(target_os = "macos")]
    unsafe {
        std::env::set_var("SLINT_DESTROY_WINDOW_ON_HIDE", "1");
    }

    let store = Store::open_default()?;
    let _lock = lock(&store).context("CAMP is already running")?;
    let (config, config_error) = match Config::load() {
        Ok(config) => (config, String::new()),
        Err(error) => (
            Config::default(),
            format!("Your settings could not be read, so defaults are in use. {error:#}"),
        ),
    };

    let tray_works = platform::has_tray();
    let selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(
            if cfg!(all(windows, target_env = "gnu")) {
                "femtovg"
            } else {
                "skia"
            }
            .into(),
        )
        .with_winit_window_attributes_hook(move |a| platform::attributes(a, tray_works));
    #[cfg(target_os = "macos")]
    let selector = selector.with_winit_event_loop_builder({
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        let mut builder = winit::event_loop::EventLoop::with_user_event();
        builder.with_activation_policy(ActivationPolicy::Accessory);
        // Starting in the menu bar is no reason to take the keyboard.
        builder.with_activate_ignoring_other_apps(false);
        builder
    });
    // Only X11, which Wayland desktops also speak, lets a popover choose its place.
    #[cfg(target_os = "linux")]
    let selector = if std::env::var_os("DISPLAY").is_some() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        let mut builder = winit::event_loop::EventLoop::with_user_event();
        builder.with_x11();
        selector.with_winit_event_loop_builder(builder)
    } else {
        selector
    };
    selector.select()?;
    #[cfg(windows)]
    platform::register(&store);

    let popover = Popover::new()?;
    popover.set_standalone(!tray_works);
    let tray = Tray::new()?;
    tray.set_has_menu(!cfg!(target_os = "macos"));
    tray.set_for_dark(icon::gauge(None, false, true));
    tray.set_for_light(icon::gauge(None, false, false));
    popover.set_error(config_error.as_str().into());
    show_config(&popover, &config);
    popover.set_launch_at_login(autostart::is_on());

    let shared = Arc::new(Shared {
        config: Mutex::new(config),
        ..Default::default()
    });
    let (wake_poller, poller_woken) = channel();
    let (wake_watcher, watcher_woken) = channel();
    let poller = {
        let (shared, store, wake) = (shared.clone(), store.clone(), wake_watcher.clone());
        move || poll_loop(&shared, &store, &poller_woken, &wake)
    };
    let watcher = {
        let (shared, store, popover, tray) = (
            shared.clone(),
            store.clone(),
            popover.as_weak(),
            tray.as_weak(),
        );
        let ask = wake_poller.clone();
        move || watch_loop(&shared, store, &watcher_woken, &ask, &popover, &tray)
    };
    let (ask_update, update_asked) = channel();
    let updater = {
        let (shared, store, popover) = (shared.clone(), store.clone(), popover.as_weak());
        move || update::run(&shared, &store, &update_asked, &popover)
    };
    popover.on_install_update(move || {
        let _ = ask_update.send(());
    });
    // Started by the event loop, which notifications need to be running.
    slint::Timer::single_shot(Duration::ZERO, move || {
        #[cfg(debug_assertions)]
        if std::env::var_os("CAMP_TEST_ALERTS").is_some() {
            std::thread::spawn(test_alerts);
            return;
        }
        std::thread::spawn(poller);
        std::thread::spawn(watcher);
        std::thread::spawn(updater);
    });

    connect_window(&popover, &tray, &shared, &wake_watcher, &wake_poller);
    connect_settings(&popover, &shared, &wake_watcher);
    connect_icon(&shared, &wake_watcher, &wake_poller);
    connect_setup(&popover, store, &shared, &wake_watcher, &wake_poller);

    if tray_works {
        tray.show()?;
    }
    if !tray_works || std::env::args().any(|a| a == "--open") {
        let (tray, popover) = (tray.as_weak(), popover.as_weak());
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            if let (Some(tray), Some(popover)) = (tray.upgrade(), popover.upgrade()) {
                tray.invoke_open();
                #[cfg(debug_assertions)]
                match std::env::var("CAMP_PAGE").as_deref() {
                    Ok("settings") => popover.set_page(1),
                    Ok("connect") => popover.invoke_preview_connection("claude".into()),
                    Ok("focus") => {
                        if let Some(session) = popover.get_sessions().row_data(0) {
                            popover.invoke_focus_session(session.id);
                        }
                    }
                    Ok("confetti") => play(Effect::Confetti, &popover.as_weak()),
                    Ok("exclamation") => play(
                        Effect::Exclamation("api-server needs you".into()),
                        &popover.as_weak(),
                    ),
                    Ok("key") => popover.invoke_preview_connection("opencode".into()),
                    _ => {}
                }
                #[cfg(not(debug_assertions))]
                let _ = popover;
            }
        });
    }
    slint::run_event_loop_until_quit()?;
    Ok(())
}

/// One made-up alert of each kind, then quit. See scripts/test-alerts.sh.
#[cfg(debug_assertions)]
fn test_alerts() {
    use camp_core::alerts::Alert;
    let config = Config::load().unwrap_or_default();
    // Waits for the answer when macOS asks for permission.
    platform::ask_permission();
    eprintln!("blocked: {}", platform::BLOCKED.load(Relaxed));
    let alerts = [
        (
            Kind::Limit,
            "Codex session limit at 81%",
            "Resets in 1h 46m.",
        ),
        (
            Kind::NeedsYou,
            "api-server needs you",
            "Codex is waiting for approval.",
        ),
        (
            Kind::Reset,
            "Claude weekly limit reset",
            "You have your full quota back.",
        ),
        (Kind::Done, "✓ api-server", "Codex finished."),
    ];
    for (kind, title, body) in alerts {
        std::thread::sleep(Duration::from_secs(2));
        let effect = match kind {
            Kind::Reset => Some(Effect::Confetti),
            Kind::NeedsYou => Some(Effect::Exclamation(title.into())),
            Kind::Limit | Kind::Done => None,
        };
        if let Some(effect) = effect {
            let _ = slint::invoke_from_event_loop(move || overlay::play(effect, || {}));
        }
        let (title, body) = (title.into(), body.into());
        let provider = "codex".into();
        platform::notify(
            Alert {
                provider,
                kind,
                title,
                body,
            },
            &config,
        );
        std::thread::sleep(Duration::from_secs(5));
    }
    let _ = slint::quit_event_loop();
}

/// The CLI may hold the lock for a moment; a second app holds it for good.
fn lock(store: &Store) -> Option<camp_core::store::PollLock> {
    (0..20).find_map(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        store.try_lock()
    })
}

// ------------------------------------------------------------- background

fn poll_loop(shared: &Shared, store: &Store, woken: &Receiver<Wake>, wake_watcher: &Sender<()>) {
    let mut limits = Freshness::default();
    // Once at the start, so the menu bar is right.
    let mut wakes = vec![Wake::Look];
    loop {
        let config = shared.config.lock().unwrap().clone();
        // Impatient clicks count once.
        let due = if wakes.iter().any(|w| matches!(w, Wake::Refresh)) {
            ALL.map(|(id, _)| id).to_vec()
        } else {
            let looked = wakes.iter().any(|w| matches!(w, Wake::Look));
            limits.stale(store, &config, Utc::now(), |id| {
                let news = |w: &Wake| matches!(w, Wake::About(about) if about == id);
                if looked {
                    Some(Reason::Look)
                } else {
                    wakes.iter().any(news).then_some(Reason::News)
                }
            })
        };
        if !due.is_empty() {
            limits.poll(store, &config, &due);
            let _ = wake_watcher.send(());
        }
        let Ok(first) = woken.recv() else {
            return;
        };
        wakes = std::iter::once(first).chain(woken.try_iter()).collect();
    }
}

fn watch_loop(
    shared: &Shared,
    store: Store,
    woken: &Receiver<()>,
    ask: &Sender<Wake>,
    popover: &slint::Weak<Popover>,
    tray: &slint::Weak<Tray>,
) {
    let mut watcher = Watcher::new(store);
    std::thread::spawn(platform::ask_permission);
    let modified = || {
        std::fs::metadata(Config::path().ok()?)
            .ok()?
            .modified()
            .ok()
    };
    let mut seen = modified();
    let mut on_screen = None;
    loop {
        // Follow changes made in the terminal or an editor.
        let latest = modified();
        if latest != seen {
            seen = latest;
            if let Ok(fresh) = Config::load() {
                shared.config.lock().unwrap().clone_from(&fresh);
                let _ = popover.upgrade_in_event_loop(move |p| show_config(&p, &fresh));
            }
        }
        let config = shared.config.lock().unwrap().clone();
        let visible = shared.visible.load(Relaxed);
        let watched = shared.peeked.swap(false, Relaxed) || visible;
        let now = Utc::now();
        // Only an open popover lists what can be connected, and finding out
        // means searching the disk.
        let connections = (watched || shared.found.lock().unwrap().is_empty()).then(|| {
            let found: Vec<_> = providers::ALL
                .into_iter()
                .map(|(id, _)| id)
                .filter(|id| process::find(&config, id).is_some())
                .collect();
            let list = connections(&found, &config);
            *shared.found.lock().unwrap() = found;
            list
        });
        let mut snapshot = watcher.snapshot(&config, now, watched);
        for alert in watcher.alerts(&mut snapshot, &config, now) {
            let effect = match alert.kind {
                Kind::Reset if wants_confetti(&config) => Some(Effect::Confetti),
                Kind::NeedsYou if config.exclamation => {
                    Some(Effect::Exclamation(alert.title.clone()))
                }
                _ => None,
            };
            if let Some(effect) = effect {
                let popover = popover.clone();
                let _ = slint::invoke_from_event_loop(move || play(effect, &popover));
            }
            let _ = ask.send(Wake::About(alert.provider.clone()));
            platform::notify(alert, &config);
        }
        shared
            .sessions
            .lock()
            .unwrap()
            .clone_from(&snapshot.sessions);
        let blocked = platform::BLOCKED.load(Relaxed);
        // Drawing the icon costs more than all the rest, so while nobody is
        // looking, only draw what differs.
        let showing = (unaged(&snapshot), config.clone(), blocked);
        if watched || on_screen.as_ref() != Some(&showing) {
            on_screen = Some(showing);
            let (popover, tray) = (popover.clone(), tray.clone());
            let shown = slint::invoke_from_event_loop(move || {
                if let (Some(popover), Some(tray)) = (popover.upgrade(), tray.upgrade()) {
                    show_snapshot(&popover, &tray, &snapshot, &config);
                    if let Some(connections) = connections {
                        popover.set_connections(model(connections));
                    }
                    popover.set_notifications_blocked(blocked);
                }
            });
            if shown.is_err() {
                return;
            }
        }
        let pause = Duration::from_secs(if visible { 3 } else { 12 });
        if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(pause) {
            return;
        }
        while woken.try_recv().is_ok() {}
    }
}

/// The snapshot without its clocks, which move while nothing else does.
fn unaged(snapshot: &Snapshot) -> Snapshot {
    let mut snapshot = snapshot.clone();
    for record in &mut snapshot.records {
        record.updated_at = Default::default();
    }
    for session in &mut snapshot.sessions {
        session.last_activity = None;
    }
    snapshot
}

/// An effect takes the focus on some systems; an open popover gets it back.
fn play(effect: Effect, popover: &slint::Weak<Popover>) {
    let popover = popover.clone();
    overlay::play(effect, move || {
        if let Some(popover) = popover.upgrade()
            && popover.window().is_visible()
        {
            popover.window().with_winit_window(platform::show);
        }
    });
}

// ---------------------------------------------------------------- display

fn model<T: Clone + 'static>(items: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from_iter(items))
}

fn show_snapshot(popover: &Popover, tray: &Tray, snapshot: &Snapshot, config: &Config) {
    let now = Utc::now();
    let needs_you = snapshot
        .sessions
        .iter()
        .any(|s| s.state == SessionState::NeedsYou);
    let summary = view::summary(&snapshot.sessions);
    let (used, number) = view::menu_bar(&config.menu_bar, &snapshot.records, now);
    let picture = |white| match number {
        true => icon::gauge(used, needs_you, white),
        false => icon::robot(white),
    };
    tray.set_for_dark(picture(true));
    tray.set_for_light(picture(false));
    let number = used
        .filter(|_| number && config.menu_bar_percent)
        .map(percent)
        .unwrap_or_default();
    tray.set_percent(number.as_str().into());
    tray.set_summary(summary.as_str().into());

    popover.set_summary(summary.into());
    popover.set_attention(needs_you);
    // New cards would drop the one being dragged.
    if popover.get_drag_from() < 0 {
        popover.set_providers(model(snapshot.records.iter().map(|r| {
            let working = snapshot
                .sessions
                .iter()
                .any(|s| s.harness == r.id && s.state == SessionState::Working);
            card(r, working, config, now)
        })));
    }
    let active = snapshot.sessions.iter().filter(|s| s.is_active()).count();
    popover.set_hidden_sessions(active.saturating_sub(MAX_SESSIONS) as i32);
    let sessions: Vec<_> = snapshot
        .sessions
        .iter()
        .filter(|s| s.is_active())
        .take(MAX_SESSIONS)
        .map(|s| SessionRow {
            id: s.id.as_str().into(),
            project: s
                .project
                .clone()
                .unwrap_or_else(|| "Unknown project".into())
                .into(),
            task: s
                .waiting_for
                .clone()
                .or_else(|| s.title.clone())
                .unwrap_or_default()
                .into(),
            agent: providers::name(&s.harness).into(),
            status: view::state(s).into(),
            state: match s.state {
                SessionState::NeedsYou => 0,
                SessionState::Working => 1,
                SessionState::Done => 3,
                _ => 2,
            },
            when: view::ago(s.last_activity, now).into(),
        })
        .collect();
    // Replacing a row between press and release would lose the click.
    if !popover.get_sessions().iter().eq(sessions.iter().cloned()) {
        popover.set_sessions(model(sessions));
    }
}

fn card(
    record: &ProviderRecord,
    working: bool,
    config: &Config,
    now: chrono::DateTime<Utc>,
) -> ProviderCard {
    let limits = record.limits.iter().map(|limit| {
        let caps = config.caps_for(&record.id, &limit.key);
        let level = match (caps.first(), caps.last()) {
            (_, Some(last)) if limit.used >= last.max(0.9) => 2,
            (Some(first), _) if limit.used >= *first => 1,
            _ => 0,
        };
        LimitRow {
            title: limit.title.as_str().into(),
            scope: limit.scope.clone().unwrap_or_default().into(),
            used: limit.used as f32,
            percent: percent(limit.used).into(),
            resets: limit
                .resets_at
                .map(|at| view::resets(at, now, config.resets))
                .unwrap_or_default()
                .into(),
            level,
        }
    });
    ProviderCard {
        id: record.id.as_str().into(),
        name: record.name.as_str().into(),
        note: view::note(record, now).into(),
        stale: record
            .reset_credits
            .as_ref()
            .is_none_or(|c| c.available == 0),
        help: record.help.as_str().into(),
        connect: record.status == Status::NeedsSetup,
        working,
        limits: model(limits),
    }
}

fn percent(used: f64) -> String {
    format!("{}%", (used * 100.0).round())
}

fn show_config(popover: &Popover, config: &Config) {
    popover.global::<Theme>().set_mode(match config.theme {
        ThemeChoice::System => 0,
        ThemeChoice::Light => 1,
        ThemeChoice::Dark => 2,
    });
    popover.set_first_cap(config.caps.iter().min().copied().unwrap_or(80).into());
    popover.set_last_cap(config.caps.iter().max().copied().unwrap_or(95).into());
    popover.set_notify_caps(config.notify_caps);
    popover.set_notify_resets(config.notify_resets);
    popover.set_notify_gifts(config.notify_gifts);
    popover.set_notify_needs_you(config.notify_needs_you);
    popover.set_notify_done(config.notify_done);
    let name = |id| sound::find(id).map_or("None", |s| s.name).into();
    popover.set_limit_sound(name(&config.limit_sound));
    popover.set_reset_sound(name(&config.reset_sound));
    popover.set_done_sound(name(&config.done_sound));
    popover.set_resets_at(config.resets == Resets::At);
    popover.set_has_gauge(config.menu_bar != "icon");
    popover.set_show_percent(config.menu_bar_percent);
    popover.set_menu_bar(menu_bar_name(&config.menu_bar).into());
    popover.set_needs_you_sound(name(&config.needs_you_sound));
    popover.set_confetti(wants_confetti(config));
    popover.set_exclamation(config.exclamation);
    popover.set_auto_update(config.auto_update);
}

fn menu_bar_name(choice: &str) -> String {
    match choice {
        "icon" => "Icon only".into(),
        "closest" => "Closest limit".into(),
        "average" => "Average weekly".into(),
        // Copilot counts by the month.
        "copilot" => "Copilot monthly".into(),
        id => format!("{} weekly", providers::name(id)),
    }
}

/// The next choice, among those that have something to show.
fn next_menu_bar(config: &Config, found: &[&'static str], by: i32) -> &'static str {
    let mut all = vec!["icon", "closest", "average"];
    all.extend(
        config
            .providers()
            .into_iter()
            .filter(|id| found.contains(id)),
    );
    let at = all.iter().position(|c| *c == config.menu_bar).unwrap_or(1);
    all[(at as i32 + by).rem_euclid(all.len() as i32) as usize]
}

fn wants_confetti(config: &Config) -> bool {
    // Nobody has seen it on a real Windows PC yet, and it covers the screen.
    config
        .confetti
        .unwrap_or_else(|| !cfg!(windows) && !overlay::calm())
}

/// Everything on this machine that can be connected, in display order.
fn connections(found: &[&str], config: &Config) -> Vec<Connection> {
    [
        ("claude", "Claude limits"),
        ("codex", "Codex live sessions"),
        ("copilot", "Copilot live sessions"),
        ("opencode", "OpenCode Go limits"),
        ("agy", "Antigravity live sessions"),
    ]
    .into_iter()
    .filter(|(id, _)| found.contains(id))
    .map(|(id, name)| Connection {
        id: id.into(),
        name: name.into(),
        connected: Tool::from_id(id).map_or(config.opencode_go, setup::is_installed),
    })
    .collect()
}

fn show_connections(popover: &Popover, shared: &Shared) {
    let list = connections(
        &shared.found.lock().unwrap(),
        &shared.config.lock().unwrap(),
    );
    popover.set_connections(model(list));
}

// ------------------------------------------------------------ interaction

/// Have everything in place by the time the icon is clicked.
fn connect_icon(shared: &Arc<Shared>, wake_watcher: &Sender<()>, wake_poller: &Sender<Wake>) {
    let (shared, wake, ask) = (shared.clone(), wake_watcher.clone(), wake_poller.clone());
    let look = Rc::new(move || {
        shared.peeked.store(true, Relaxed);
        let _ = wake.send(());
        let _ = ask.send(Wake::Look);
    });
    watch_when_there(look, 10);
}

/// The icon appears once the event loop has turned.
fn watch_when_there(look: Rc<dyn Fn()>, tries: u32) {
    slint::Timer::single_shot(Duration::from_millis(500), move || {
        if !platform::watch_icon(look.clone()) && tries > 1 {
            watch_when_there(look, tries - 1);
        }
    });
}

/// Debug builds can stay open for screenshots.
fn kept_open() -> bool {
    cfg!(debug_assertions) && std::env::var_os("CAMP_KEEP_OPEN").is_some()
}

fn connect_window(
    popover: &Popover,
    tray: &Tray,
    shared: &Arc<Shared>,
    wake_watcher: &Sender<()>,
    wake_poller: &Sender<Wake>,
) {
    // Clicking the icon of an open popover first takes its focus away, which
    // closes it; the click itself must then not open it again.
    let closed_at = Rc::new(Cell::new(None::<Instant>));
    // Each opening builds a new window, which says it has no focus before it
    // gets any. Only losing focus it had closes it.
    let had_focus = Rc::new(Cell::new(false));

    let close = Rc::new({
        let (popover, shared, closed_at) = (popover.as_weak(), shared.clone(), closed_at.clone());
        move || {
            if let Some(popover) = popover.upgrade()
                && shared.visible.swap(false, Relaxed)
            {
                platform::unwatch_outside();
                let _ = popover.hide();
                popover.set_page(0);
                popover.set_error("".into());
                closed_at.set(Some(Instant::now()));
                // A click in another app is still on its way when focus leaves,
                // and the popover may be open again by then.
                let shared = shared.clone();
                slint::Timer::single_shot(Duration::from_millis(100), move || {
                    if !shared.visible.load(Relaxed) {
                        platform::give_back();
                    }
                });
            }
        }
    });

    let open = Rc::new({
        let (popover, shared, wake, had_focus) = (
            popover.as_weak(),
            shared.clone(),
            wake_watcher.clone(),
            had_focus.clone(),
        );
        let ask = wake_poller.clone();
        move || {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            shared.visible.store(true, Relaxed);
            had_focus.set(false);
            // The answer may have changed in the system's settings.
            std::thread::spawn(platform::ask_permission);
            let _ = wake.send(());
            let _ = ask.send(Wake::Look);
            show_connections(&popover, &shared);
            popover.set_launch_at_login(autostart::is_on());
            let _ = popover.show();
            fit(&popover);
            let (popover, shared) = (popover.as_weak(), shared.clone());
            // Each opening builds the native window anew, and some turns of the
            // event loop go by before it is there.
            let _ = slint::spawn_local(async move {
                let Some(popover) = popover.upgrade() else {
                    return;
                };
                if popover.window().winit_window().await.is_err() || !shared.visible.load(Relaxed) {
                    return;
                }
                fit(&popover);
                popover.window().with_winit_window(|window| {
                    if !popover.get_standalone() {
                        platform::place(window);
                    }
                    platform::show(window);
                });
                if !popover.get_standalone() && !kept_open() {
                    let popover = popover.as_weak();
                    platform::watch_outside(move || {
                        if let Some(popover) = popover.upgrade() {
                            popover.invoke_dismiss();
                        }
                    });
                }
            });
        }
    });

    tray.on_open({
        let (shared, close) = (shared.clone(), close.clone());
        move || {
            // A right click on a Mac. Other trays bring their own menu.
            if platform::menu_click() {
                let show = || {
                    if !shared.visible.load(Relaxed) {
                        open();
                    }
                };
                return platform::menu(show, || drop(slint::quit_event_loop()));
            }
            if shared.visible.load(Relaxed) {
                return close();
            }
            if closed_at
                .get()
                .is_some_and(|at| at.elapsed() < Duration::from_millis(300))
            {
                return;
            }
            open();
        }
    });

    popover.window().on_winit_window_event({
        let (close, weak) = (close.clone(), popover.as_weak());
        let ask = wake_poller.clone();
        move |_, event| {
            let pinned = weak.upgrade().is_none_or(|p| p.get_standalone()) || kept_open();
            // Without a tray the window stays open, and coming back to it is
            // the only look there is.
            if matches!(event, winit::event::WindowEvent::Focused(true))
                && weak.upgrade().is_some_and(|p| p.get_standalone())
            {
                let _ = ask.send(Wake::Look);
            }
            let left = match event {
                winit::event::WindowEvent::Focused(now) => had_focus.replace(*now) && !now,
                _ => false,
            };
            if left && !pinned && !overlay::is_showing() {
                close();
            }
            EventResult::Propagate
        }
    });
    popover.window().on_close_requested({
        let (close, weak) = (close.clone(), popover.as_weak());
        move || {
            if weak.upgrade().is_some_and(|p| p.get_standalone()) {
                let _ = slint::quit_event_loop();
            }
            close();
            CloseRequestResponse::KeepWindowShown
        }
    });
    popover.on_dismiss({
        let weak = popover.as_weak();
        move || {
            // Without a tray there would be no way back.
            if weak.upgrade().is_some_and(|p| !p.get_standalone()) {
                close();
            }
        }
    });
    popover.on_focus_session({
        let (weak, shared) = (popover.as_weak(), shared.clone());
        move |id| {
            let session = shared
                .sessions
                .lock()
                .unwrap()
                .iter()
                .find(|s| s.id == *id)
                .cloned();
            let Some(session) = session else {
                return;
            };
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = focus::session(&session);
                let _ = weak.upgrade_in_event_loop(move |popover| match result {
                    Ok(()) => popover.invoke_dismiss(),
                    Err(error) => popover.set_error(format!("{error:#}").into()),
                });
            });
        }
    });
    popover.on_resized({
        let popover = popover.as_weak();
        move || {
            // This arrives mid-repaint, when resizing would re-enter the renderer.
            let popover = popover.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(popover) = popover.upgrade() {
                    fit(&popover);
                }
            });
        }
    });

    let refresh = {
        let wake = wake_poller.clone();
        move || {
            let _ = wake.send(Wake::Refresh);
        }
    };
    popover.on_refresh(refresh.clone());
    tray.on_refresh(refresh);
    popover.on_quit(|| drop(slint::quit_event_loop()));
    tray.on_quit(|| drop(slint::quit_event_loop()));
}

/// Keep the window exactly as tall as what it shows.
fn fit(popover: &Popover) {
    popover.window().set_size(slint::LogicalSize::new(
        platform::WIDTH as f32,
        popover.get_content_height(),
    ));
}

fn connect_settings(popover: &Popover, shared: &Arc<Shared>, wake: &Sender<()>) {
    let change = {
        let (popover, shared, wake) = (popover.as_weak(), shared.clone(), wake.clone());
        move |edit: &dyn Fn(&mut Config)| {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            // The terminal or an editor may have changed the file meanwhile.
            let fresh = Config::load();
            let config = {
                let mut config = shared.config.lock().unwrap();
                if let Ok(fresh) = &fresh {
                    config.clone_from(fresh);
                }
                edit(&mut config);
                config.clone()
            };
            // Never replace a file the user is part-way through editing.
            if fresh.is_err() {
                popover.set_error(
                    "Fix or delete config.toml first; this change lasts until you quit.".into(),
                );
            } else if let Err(error) = config.save() {
                popover.set_error(format!("Your settings could not be saved. {error:#}").into());
            }
            show_config(&popover, &config);
            let _ = wake.send(());
        }
    };
    let change = Rc::new(change);
    popover.on_set_theme({
        let change = change.clone();
        move |mode| {
            change(&|c| {
                c.theme = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
                    [mode.clamp(0, 2) as usize]
            })
        }
    });
    popover.on_set_cap({
        let change = change.clone();
        move |which, value| {
            change(&|c| {
                let mut first = c.caps.iter().min().copied().unwrap_or(80);
                let mut last = c.caps.iter().max().copied().unwrap_or(95);
                let value = value.clamp(5, 100) as u8;
                if which == 0 {
                    first = value.min(last);
                } else {
                    last = value.max(first);
                }
                c.caps = vec![first, last];
            });
        }
    });
    popover.on_move_provider({
        let (change, popover) = (change.clone(), popover.as_weak());
        move |from, to| {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            let mut cards: Vec<_> = popover.get_providers().iter().collect();
            let (from, to) = (from as usize, to as usize);
            if from >= cards.len() || to >= cards.len() {
                return;
            }
            let (id, target) = (cards[from].id.clone(), cards[to].id.clone());
            change(&|c| c.move_provider(&id, &target));
            let card = cards.remove(from);
            cards.insert(to, card);
            // Not while the card that sent this is still handling the mouse.
            let popover = popover.as_weak();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(popover) = popover.upgrade() {
                    popover.set_providers(model(cards));
                }
            });
        }
    });
    popover.on_set_resets_at({
        let change = change.clone();
        move |at| change(&|c| c.resets = if at { Resets::At } else { Resets::In })
    });
    popover.on_step_menu_bar({
        let (change, shared) = (change.clone(), shared.clone());
        move |by| {
            let found = shared.found.lock().unwrap().clone();
            let next = next_menu_bar(&shared.config.lock().unwrap(), &found, by);
            change(&|c| c.menu_bar = next.into());
        }
    });
    popover.on_step_sound({
        let (change, shared) = (change.clone(), shared.clone());
        move |which, by| {
            fn choice<'a>(config: &'a mut Config, which: &str) -> &'a mut String {
                match which {
                    "limit" => &mut config.limit_sound,
                    "reset" => &mut config.reset_sound,
                    "done" => &mut config.done_sound,
                    _ => &mut config.needs_you_sound,
                }
            }
            let next = sound::step(choice(&mut shared.config.lock().unwrap(), &which), by);
            change(&|c| *choice(c, &which) = next.into());
            if let Some(sound) = sound::find(next) {
                sound.play();
            }
        }
    });
    popover.on_toggle({
        let (popover, shared) = (popover.as_weak(), shared.clone());
        move |name| {
            change(&|c| {
                if name == "confetti" {
                    c.confetti = Some(!wants_confetti(c));
                    return;
                }
                let flag = match name.as_str() {
                    "caps" => &mut c.notify_caps,
                    "resets" => &mut c.notify_resets,
                    "gifts" => &mut c.notify_gifts,
                    "done" => &mut c.notify_done,
                    "exclamation" => &mut c.exclamation,
                    "percent" => &mut c.menu_bar_percent,
                    "auto-update" => &mut c.auto_update,
                    _ => &mut c.notify_needs_you,
                };
                *flag = !*flag;
            });
            // Turning one on shows what it does.
            let config = shared.config.lock().unwrap().clone();
            match name.as_str() {
                "confetti" if wants_confetti(&config) => play(Effect::Confetti, &popover),
                "exclamation" if config.exclamation => {
                    play(
                        Effect::Exclamation("your-project needs you".into()),
                        &popover,
                    );
                }
                _ => {}
            }
        }
    });
}

fn connect_setup(
    popover: &Popover,
    store: Store,
    shared: &Arc<Shared>,
    wake: &Sender<()>,
    wake_poller: &Sender<Wake>,
) {
    let pending = Rc::new(RefCell::new(None::<Plan>));
    popover.on_preview_connection({
        let (popover, pending) = (popover.as_weak(), pending.clone());
        move |id| {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            let Some(tool) = Tool::from_id(&id) else {
                popover.set_error("".into());
                popover.set_page(3);
                return;
            };
            match setup::camp_binary().and_then(|camp| setup::plan_install(tool, &camp)) {
                Ok(plan) => {
                    popover.set_error("".into());
                    popover
                        .set_plan_title(format!("Connect {}", providers::name(tool.id())).into());
                    popover.set_plan_summary(plan.summary.as_str().into());
                    popover.set_plan_path(plan.path.display().to_string().into());
                    popover.set_plan_change(plan.change.as_str().into());
                    popover.set_page(2);
                    *pending.borrow_mut() = Some(plan);
                }
                Err(error) => popover.set_error(format!("{error:#}").into()),
            }
        }
    });
    popover.on_confirm_connection({
        let (popover, store, shared, wake) = (
            popover.as_weak(),
            store.clone(),
            shared.clone(),
            wake.clone(),
        );
        move || {
            let (Some(popover), Some(plan)) = (popover.upgrade(), pending.borrow_mut().take())
            else {
                return;
            };
            match setup::apply(&plan, &store) {
                Ok(()) => popover.set_page(0),
                Err(error) => popover.set_error(format!("{error:#}").into()),
            }
            show_connections(&popover, &shared);
            let _ = wake.send(());
        }
    });
    popover.on_disconnect({
        let (popover, shared, wake) = (popover.as_weak(), shared.clone(), wake.clone());
        move |id| {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            let result = match Tool::from_id(&id) {
                Some(tool) => setup::remove(tool, &store).map(drop),
                None => opencode::forget_key().and_then(|()| use_key(&shared, false)),
            };
            if let Err(error) = result {
                popover.set_error(format!("{error:#}").into());
            }
            show_connections(&popover, &shared);
            let _ = wake.send(());
        }
    });
    popover.on_save_key({
        let (weak, shared, wake) = (popover.as_weak(), shared.clone(), wake_poller.clone());
        move |key| {
            let Some(popover) = weak.upgrade() else {
                return;
            };
            popover.set_error("".into());
            popover.set_checking_key(true);
            let (weak, shared, wake) = (weak.clone(), shared.clone(), wake.clone());
            // OpenCode checks the key first, which takes a moment.
            std::thread::spawn(move || {
                let result = opencode::save_key(&key).and_then(|()| use_key(&shared, true));
                if result.is_ok() {
                    let _ = wake.send(Wake::Refresh);
                }
                let _ = weak.upgrade_in_event_loop(move |popover| {
                    popover.set_checking_key(false);
                    match result {
                        Ok(()) => popover.set_page(0),
                        Err(error) => popover.set_error(format!("{error:#}.").into()),
                    }
                    show_connections(&popover, &shared);
                });
            });
        }
    });
    popover.on_toggle_login({
        let popover = popover.as_weak();
        move || {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            if let Err(error) = autostart::set(!autostart::is_on()) {
                popover.set_error(format!("{error:#}").into());
            }
            popover.set_launch_at_login(autostart::is_on());
        }
    });
}

fn use_key(shared: &Shared, on: bool) -> Result<()> {
    // Never replace a file the user is part-way through editing.
    let fresh = Config::load().context("Fix or delete config.toml first")?;
    let mut config = shared.config.lock().unwrap();
    *config = fresh;
    config.opencode_go = on;
    config.save()
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{PointerEventButton, WindowEvent};

    fn send(popover: &Popover, at: (f32, f32), event: fn(slint::LogicalPosition) -> WindowEvent) {
        let at = slint::LogicalPosition::new(at.0, at.1);
        popover.window().dispatch_event(event(at));
    }
    fn press(position: slint::LogicalPosition) -> WindowEvent {
        let button = PointerEventButton::Left;
        WindowEvent::PointerPressed { position, button }
    }
    fn release(position: slint::LogicalPosition) -> WindowEvent {
        let button = PointerEventButton::Left;
        WindowEvent::PointerReleased { position, button }
    }
    fn glide(position: slint::LogicalPosition) -> WindowEvent {
        WindowEvent::PointerMoved { position }
    }

    #[test]
    fn cards_can_be_dragged_and_sessions_clicked() {
        i_slint_backend_testing::init_no_event_loop();
        let popover = Popover::new().unwrap();
        let card = |id: &str| ProviderCard {
            id: id.into(),
            name: id.into(),
            limits: model([LimitRow::default(), LimitRow::default()]),
            ..Default::default()
        };
        popover.set_providers(model(["claude", "codex", "agy"].map(card)));
        popover.set_sessions(model([SessionRow {
            id: "s1".into(),
            ..Default::default()
        }]));
        let moves = Rc::new(RefCell::new(Vec::new()));
        popover.on_move_provider({
            let moves = moves.clone();
            move |from, to| moves.borrow_mut().push((from, to))
        });
        let clicked = Rc::new(RefCell::new(String::new()));
        popover.on_focus_session({
            let clicked = clicked.clone();
            move |id| *clicked.borrow_mut() = id.into()
        });
        popover.show().unwrap();
        fit(&popover);

        // Three equal cards fill the space between the header and the list.
        let height = popover.get_content_height();
        let card_height = (height - 42.0 - 10.0 - 71.0) / 3.0;
        let middle = |i: f32| (100.0, 42.0 + card_height * (i + 0.5));
        send(&popover, middle(0.0), glide);
        send(&popover, middle(0.0), press);
        send(&popover, middle(1.0), glide);
        assert_eq!(popover.get_drag_from(), 0);
        send(&popover, middle(2.0), glide);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
        send(&popover, middle(2.0), release);
        assert_eq!(*moves.borrow(), [(0, 2)]);
        assert_eq!(popover.get_drag_from(), -1);

        // A plain click moves nothing.
        send(&popover, middle(1.0), press);
        send(&popover, middle(1.0), release);
        assert_eq!(moves.borrow().len(), 1);

        let row = (100.0, height - 30.0);
        send(&popover, row, glide);
        send(&popover, row, press);
        send(&popover, row, release);
        assert_eq!(*clicked.borrow(), "s1");
    }

    #[test]
    fn one_settings_section_is_open_at_a_time() {
        i_slint_backend_testing::init_no_event_loop();
        let popover = Popover::new().unwrap();
        popover.set_page(1);
        popover.show().unwrap();
        // Headers are found from the bottom, past the switches and Quit.
        let click = |up: f32| {
            fit(&popover);
            let at = (100.0, popover.get_content_height() - up);
            send(&popover, at, glide);
            send(&popover, at, press);
            send(&popover, at, release);
        };
        assert_eq!(popover.get_section(), 1);
        click(170.0); // Alerts
        assert_eq!(popover.get_section(), 2);
        click(135.0); // Connections
        assert_eq!(popover.get_section(), 3);
        click(141.0); // Connections again, above its padding
        assert_eq!(popover.get_section(), 0);
    }
}
