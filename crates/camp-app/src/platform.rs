//! The little that Slint leaves to each system: where to put the popover, and
//! how to send a notification.

use camp_core::alerts::{Alert, Kind};
use camp_core::config::Config;
use slint::winit_030::winit::window::Window;
use std::rc::Rc;

pub const WIDTH: f64 = 396.0;

/// A pointer on its way to another icon is gone again sooner than this.
#[cfg(any(target_os = "macos", windows))]
const REST: std::time::Duration = std::time::Duration::from_millis(150);

#[cfg(windows)]
#[path = "hover_windows.rs"]
mod hover;

/// Stock GNOME, for one, has no place for tray icons.
#[cfg(target_os = "linux")]
pub fn has_tray() -> bool {
    let ask = || -> zbus::Result<bool> {
        let bus = zbus::blocking::Connection::session()?;
        let name = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?;
        Ok(zbus::blocking::fdo::DBusProxy::new(&bus)?.name_has_owner(name)?)
    };
    // At login the panel may still be starting.
    (0..10).any(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        ask().unwrap_or(false)
    })
}

#[cfg(not(target_os = "linux"))]
pub fn has_tray() -> bool {
    true
}

/// A popover with a tray icon does not belong in the taskbar as well, and
/// an effect must not take the keyboard away.
pub fn attributes(
    attributes: slint::winit_030::winit::window::WindowAttributes,
    tray: bool,
) -> slint::winit_030::winit::window::WindowAttributes {
    let overlay = crate::overlay::is_opening();
    let attributes = attributes.with_active(!overlay);
    let tray = tray || overlay;
    #[cfg(target_os = "linux")]
    if tray {
        use slint::winit_030::winit::platform::x11::{WindowAttributesExtX11, WindowType};
        // Window managers may list or focus an effect unless it bypasses them.
        return attributes
            .with_override_redirect(overlay)
            .with_x11_window_type(vec![if overlay {
                WindowType::Notification
            } else {
                WindowType::Utility
            }]);
    }
    #[cfg(windows)]
    if tray {
        use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
        return attributes.with_skip_taskbar(true);
    }
    // The system's shadow would outline the robot and its words.
    #[cfg(target_os = "macos")]
    if overlay {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        return attributes.with_has_shadow(false);
    }
    let _ = tray;
    attributes
}

/// The screen with the tray icon, and the icon's place on it, in logical units
/// measured from the screen's top left corner.
pub struct Spot {
    pub origin: (f64, f64),
    pub size: (f64, f64),
    pub x: f64,
    pub y: f64,
    /// The bar with the icon runs along the bottom.
    pub below: bool,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationOptions, NSButton, NSEvent, NSEventMask,
        NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSRunningApplication, NSScreen,
        NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWindowCollectionBehavior,
        NSWorkspace,
    };
    use objc2_foundation::{NSObject, NSPoint, NSRect, NSString};
    use slint::winit_030::winit::dpi::LogicalPosition;
    use slint::winit_030::winit::window::WindowLevel;
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;

    thread_local! {
        /// The app that had the keyboard before the popover took it.
        static BEFORE: RefCell<Option<Retained<NSRunningApplication>>> =
            const { RefCell::new(None) };
    }

    fn on(screen: &NSScreen, x: f64, y: f64) -> bool {
        let f = screen.frame();
        (f.origin.x..f.origin.x + f.size.width).contains(&x)
            && y >= f.origin.y
            && y <= f.origin.y + f.size.height
    }

    /// Where to hang the popover from: the icon, else the click. Menu bar
    /// managers park hidden icons off screen, so an icon frame can be useless.
    fn anchor(
        mtm: MainThreadMarker,
        screens: &[Retained<NSScreen>],
    ) -> Option<(f64, Retained<NSScreen>)> {
        let app = NSApplication::sharedApplication(mtm);
        let icon = app
            .windows()
            .iter()
            .find(|w| w.class().name().to_bytes() == b"NSStatusBarWindow")
            .map(|w| w.frame())
            .map(|f| (f.origin.x + f.size.width / 2.0, f.origin.y));
        let mouse = NSEvent::mouseLocation();
        // Only a pointer in the menu bar can have clicked the icon.
        let clicked = |s: &NSScreen| {
            let area = s.visibleFrame();
            mouse.y >= area.origin.y + area.size.height
        };
        let at = |x: f64, y: f64| screens.iter().find(|s| on(s, x, y)).cloned();
        icon.and_then(|(x, y)| Some((x, at(x, y)?)))
            .or_else(|| Some((mouse.x, at(mouse.x, mouse.y).filter(|s| clicked(s))?)))
    }

    pub fn place(window: &Window) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let screens = NSScreen::screens(mtm).to_vec();
        // AppKit measures up from the bottom of the first screen.
        let Some(primary) = screens.first() else {
            return;
        };
        let (middle, screen) = anchor(mtm, &screens).unwrap_or_else(|| {
            (
                f64::MAX,
                NSScreen::mainScreen(mtm).unwrap_or_else(|| primary.clone()),
            )
        });
        let area = screen.visibleFrame();
        let right = area.origin.x + area.size.width - WIDTH - 8.0;
        let x = (middle - WIDTH / 2.0).min(right).max(area.origin.x + 8.0);
        let y = primary.frame().size.height - (area.origin.y + area.size.height) + 5.0;
        window.set_outer_position(LogicalPosition::new(x, y));
    }

    pub fn spot(_: &Window) -> Option<Spot> {
        let mtm = MainThreadMarker::new()?;
        let screens = NSScreen::screens(mtm).to_vec();
        let primary = screens.first()?;
        let (x, screen) =
            anchor(mtm, &screens).or_else(|| Some((f64::MAX, NSScreen::mainScreen(mtm)?)))?;
        let (frame, area) = (screen.frame(), screen.visibleFrame());
        let top = frame.origin.y + frame.size.height;
        Some(Spot {
            origin: (frame.origin.x, primary.frame().size.height - top),
            size: (frame.size.width, frame.size.height),
            x: (x - frame.origin.x).min(frame.size.width),
            y: top - area.origin.y - area.size.height,
            below: false,
        })
    }

    struct HoverIvars {
        look: Rc<dyn Fn()>,
        resting: slint::Timer,
    }

    objc2::define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and Hover has no Drop.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = HoverIvars]
        struct Hover;

        impl Hover {
            #[unsafe(method(mouseEntered:))]
            fn mouse_entered(&self, _: &NSEvent) {
                let HoverIvars { look, resting } = self.ivars();
                let look = look.clone();
                resting.start(slint::TimerMode::SingleShot, REST, move || look());
            }

            // A tracking area that reports one reports both, and a message
            // left unanswered throws, after which CAMP no longer draws.
            #[unsafe(method(mouseExited:))]
            fn mouse_exited(&self, _: &NSEvent) {
                self.ivars().resting.stop();
            }
        }
    );

    /// The window AppKit keeps the menu bar icon in.
    fn icon_view(mtm: MainThreadMarker) -> Option<Retained<NSView>> {
        NSApplication::sharedApplication(mtm)
            .windows()
            .iter()
            .find(|w| w.class().name().to_bytes() == b"NSStatusBarWindow")
            .and_then(|w| w.contentView())
    }

    /// The part of it that takes the clicks.
    fn button_in(view: Retained<NSView>) -> Option<Retained<NSButton>> {
        match view.downcast::<NSButton>() {
            Ok(button) => Some(button),
            Err(view) => view.subviews().iter().find_map(button_in),
        }
    }

    /// Calls `look` each time the pointer rests on the menu bar icon, at no
    /// cost in between, and lets a right click reach the icon's action too.
    /// `false` while there is no icon yet.
    pub fn watch_icon(look: Rc<dyn Fn()>) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(view) = icon_view(mtm) else {
            return false;
        };
        let hover = Hover::alloc(mtm).set_ivars(HoverIvars {
            look,
            resting: slint::Timer::default(),
        });
        // SAFETY: NSObject's init, on an object just allocated.
        let hover: Retained<Hover> = unsafe { objc2::msg_send![super(hover), init] };
        // SAFETY: the owner answers mouseEntered: and mouseExited:, which are
        // what these options send.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::default(),
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&hover),
                None,
            )
        };
        view.addTrackingArea(&area);
        // The area does not hold on to its owner, and the icon lasts as long as CAMP.
        std::mem::forget(hover);
        if let Some(button) = button_in(view) {
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        }
        true
    }

    /// Whether the click on the icon now being handled asks for its menu.
    pub fn menu_click() -> bool {
        MainThreadMarker::new()
            .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
            .is_some_and(|event| match event.r#type() {
                NSEventType::RightMouseUp => true,
                NSEventType::LeftMouseUp => event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Control),
                _ => false,
            })
    }

    struct PickedIvars(Cell<isize>);

    objc2::define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and Picked has no Drop.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = PickedIvars]
        struct Picked;

        impl Picked {
            #[unsafe(method(pick:))]
            fn pick(&self, item: &NSMenuItem) {
                self.ivars().0.set(item.tag());
            }
        }
    );

    /// Shows the icon's menu, waits until it closes, and does what was picked.
    pub fn menu(open: impl FnOnce(), quit: impl FnOnce()) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let picked = Picked::alloc(mtm).set_ivars(PickedIvars(Cell::new(0)));
        // SAFETY: NSObject's init, on an object just allocated.
        let picked: Retained<Picked> = unsafe { objc2::msg_send![super(picked), init] };
        let menu = NSMenu::new(mtm);
        for (tag, title) in [(1, "Open CAMP"), (2, "Quit CAMP")] {
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(title));
            item.setTag(tag);
            // SAFETY: the target answers pick:, and outlives the menu.
            unsafe {
                item.setTarget(Some(&picked));
                item.setAction(Some(sel!(pick:)));
            }
            menu.addItem(&item);
        }
        // Just under the bar, in line with the icon's left edge. A menu bar
        // manager may show the icon elsewhere, and then the pointer will do.
        let screens = NSScreen::screens(mtm).to_vec();
        let at = anchor(mtm, &screens).map_or_else(NSEvent::mouseLocation, |(middle, screen)| {
            let area = screen.visibleFrame();
            NSPoint::new(middle - 17.0, area.origin.y + area.size.height - 4.0)
        });
        // The click may have just closed the popover, which is about to hand
        // the keyboard back and would take the menu with it.
        let before = BEFORE.take();
        menu.popUpMenuPositioningItem_atLocation_inView(None, at, None);
        BEFORE.set(before);
        match picked.ivars().0.get() {
            1 => open(),
            2 => quit(),
            _ => give_back(),
        }
    }

    /// Every winit window takes the keyboard when it appears. An effect is
    /// still opening then, and lets clicks through from there on.
    pub fn never_focus_effects() {
        use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
        extern "C-unwind" fn can_become_key(window: &AnyObject, _: Sel) -> Bool {
            // SAFETY: only ever a method of WinitWindow, which is an NSWindow.
            let through: bool = unsafe { objc2::msg_send![window, ignoresMouseEvents] };
            Bool::new(!through && !crate::overlay::is_opening())
        }
        let Some(class) = AnyClass::get(c"WinitWindow") else {
            eprintln!("effects may take the keyboard: no WinitWindow class");
            return;
        };
        // SAFETY: the same signature as the method it replaces, -(BOOL)method.
        unsafe {
            let method: extern "C-unwind" fn(&AnyObject, Sel) -> Bool = can_become_key;
            let method: Imp = std::mem::transmute(method);
            objc2::ffi::class_replaceMethod(
                std::ptr::from_ref(class).cast_mut(),
                objc2::sel!(canBecomeKeyWindow),
                method,
                c"B@:".as_ptr(),
            );
        }
    }

    pub fn show(window: &Window) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        for window in app.windows().iter() {
            if window.class().name().to_bytes() != b"NSStatusBarWindow" {
                // Open over whichever space or full-screen app is in front.
                window.setCollectionBehavior(
                    NSWindowCollectionBehavior::MoveToActiveSpace
                        | NSWindowCollectionBehavior::FullScreenAuxiliary,
                );
                window.setHasShadow(true);
                window.invalidateShadow();
            }
        }
        // Not CAMP itself, which is in front when the popover is shown again.
        if let Some(front) = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .filter(|front| *front != NSRunningApplication::currentApplication())
        {
            BEFORE.set(Some(front));
        }
        // Slint forgets this when it builds the window again, and macOS may
        // refuse the activation below. On the ordinary level the popover would
        // then open behind the app in front, never be drawn, and stay see-through.
        window.set_window_level(WindowLevel::AlwaysOnTop);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.focus_window();
    }

    thread_local! {
        static OUTSIDE: Cell<Option<Retained<AnyObject>>> = const { Cell::new(None) };
    }

    /// A popover that macOS did not give the keyboard cannot lose it, so watch
    /// for the click in another app as well.
    pub fn watch_outside(then: impl Fn() + 'static) {
        unwatch_outside();
        // It can be told of a click on the popover itself as well.
        let block = RcBlock::new(move |_: NonNull<NSEvent>| {
            if !camp_at(NSEvent::mouseLocation()) {
                then();
            }
        });
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
        OUTSIDE.set(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            mask, &block,
        ));
    }

    /// Whether a click at this spot would land on one of CAMP's windows.
    fn camp_at(spot: NSPoint) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let number = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(spot, 0, mtm);
        NSApplication::sharedApplication(mtm)
            .windowWithWindowNumber(number)
            .is_some()
    }

    pub fn unwatch_outside() {
        if let Some(monitor) = OUTSIDE.take() {
            // SAFETY: what adding the monitor returned, and removed only once.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }

    /// CAMP stays the active app after its window is gone, which leaves the one
    /// in front looking unfocused. A click elsewhere has already moved on.
    pub fn give_back() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let before = BEFORE.take();
        if let Some(before) = before
            && NSApplication::sharedApplication(mtm).isActive()
        {
            before.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2::ClassType;

        #[test]
        fn the_hover_watcher_answers_all_its_tracking_area_sends() {
            for message in [sel!(mouseEntered:), sel!(mouseExited:)] {
                assert!(Hover::class().instance_method(message).is_some());
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use slint::winit_030::winit::dpi::LogicalPosition;

    const BAR: f64 = 48.0;

    /// No tray position is available here, so use the corner trays live in.
    pub fn spot(window: &Window) -> Option<Spot> {
        let monitor = window
            .primary_monitor()
            .or_else(|| window.current_monitor())
            .or_else(|| window.available_monitors().next())?;
        let scale = monitor.scale_factor();
        let size = monitor.size().to_logical::<f64>(scale);
        let origin = monitor.position().to_logical::<f64>(scale);
        let below = bar_is_below();
        Some(Spot {
            origin: (origin.x, origin.y),
            size: (size.width, size.height),
            x: size.width - WIDTH / 2.0 - 12.0,
            y: if below { size.height - BAR } else { 28.0 },
            below,
        })
    }

    #[cfg(windows)]
    fn bar_is_below() -> bool {
        true
    }

    /// The desktop says which part of the screen its panels leave free.
    #[cfg(target_os = "linux")]
    fn bar_is_below() -> bool {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
        let ask = || -> anyhow::Result<bool> {
            let (conn, screen) = x11rb::connect(None)?;
            let screen = &conn.setup().roots[screen];
            let atom = conn.intern_atom(false, b"_NET_WORKAREA")?.reply()?.atom;
            let area: Vec<u32> = conn
                .get_property(false, screen.root, atom, AtomEnum::CARDINAL, 0, 4)?
                .reply()?
                .value32()
                .map(Iterator::collect)
                .unwrap_or_default();
            let height = u32::from(screen.height_in_pixels);
            Ok(area.len() == 4 && area[1] == 0 && area[3] < height)
        };
        ask().unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    fn skip_taskbar(window: &Window) -> anyhow::Result<()> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
        // Decorated means the ordinary window used when there is no tray.
        if window.is_decorated() || std::env::var_os("DISPLAY").is_none() {
            return Ok(());
        }
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atom = |name: &str| -> anyhow::Result<u32> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let id = u32::try_from(u64::from(window.id()))?;
        let data = [
            1,
            atom("_NET_WM_STATE_SKIP_TASKBAR")?,
            atom("_NET_WM_STATE_SKIP_PAGER")?,
            1,
            0,
        ];
        let event = ClientMessageEvent::new(32, id, atom("_NET_WM_STATE")?, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, mask, event)?;
        conn.get_input_focus()?.reply()?;
        Ok(())
    }

    pub fn place(window: &Window) {
        let Some(spot) = spot(window) else {
            return;
        };
        let scale = window.scale_factor();
        let height = window.outer_size().to_logical::<f64>(scale).height;
        let y = if spot.below {
            spot.y - height - 8.0
        } else {
            spot.y + 12.0
        };
        window.set_outer_position(LogicalPosition::new(
            spot.origin.0 + spot.x - WIDTH / 2.0,
            spot.origin.1 + y,
        ));
    }

    pub fn show(window: &Window) {
        #[cfg(target_os = "linux")]
        if let Err(error) = skip_taskbar(window) {
            eprintln!("taskbar: {error}");
        }
        window.focus_window();
    }

    /// These systems hand the keyboard back by themselves.
    pub fn give_back() {}

    /// Calls `look` each time the pointer rests on the tray icon. `false`
    /// while there is no icon yet.
    #[cfg(windows)]
    pub fn watch_icon(look: Rc<dyn Fn()>) -> bool {
        super::hover::watch(look, REST)
    }

    /// Linux trays say nothing about the pointer; opening has to do.
    #[cfg(target_os = "linux")]
    pub fn watch_icon(_: Rc<dyn Fn()>) -> bool {
        true
    }

    /// Their trays show a menu on a right click by themselves.
    pub fn menu_click() -> bool {
        false
    }

    pub fn menu(_: impl FnOnce(), _: impl FnOnce()) {}

    /// On these, losing the focus says it all.
    pub fn watch_outside(_: impl Fn() + 'static) {}

    pub fn unwatch_outside() {}
}

pub use imp::{
    give_back, menu, menu_click, place, show, spot, unwatch_outside, watch_icon, watch_outside,
};

#[cfg(target_os = "macos")]
pub use imp::never_focus_effects;

/// Windows shows alerts only for apps it knows, under the name given here.
#[cfg(windows)]
pub fn register(store: &camp_core::store::Store) {
    let icon = store.path("icon.png");
    let _ = std::fs::write(&icon, include_bytes!("../../../assets/icon.png"));
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    if let Ok((key, _)) = key {
        let _ = key.set_value("DisplayName", &"CAMP");
        let _ = key.set_value("IconUri", &icon.display().to_string());
    }
}

#[cfg(windows)]
const APP_ID: &str = "dev.camp.CAMP";

/// Set once the system refuses to show CAMP's notifications.
pub static BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks the user once and waits for the answer; later calls only look it up.
pub fn ask_permission() {
    #[cfg(target_os = "macos")]
    if objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some()
    {
        BLOCKED.store(
            !matches!(notify_rust::request_auth_blocking(), Ok(true)),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// The robot shown in a notification: excited about a reset or finished work, sad about a
/// limit, alarmed when an agent waits.
fn robot(kind: Kind) -> Option<std::path::PathBuf> {
    let name = match kind {
        Kind::Reset | Kind::Done => "excited.png",
        Kind::Limit => "sad.png",
        Kind::NeedsYou => "alert.png",
    };
    // macOS moves an attached file away, unless it is inside the app.
    #[cfg(target_os = "macos")]
    return Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .parent()?
            .join("Resources")
            .join(name),
    )
    .filter(|path| path.exists());
    #[cfg(not(target_os = "macos"))]
    {
        let png: &[u8] = match kind {
            Kind::Reset | Kind::Done => include_bytes!("../../../assets/robots/excited.png"),
            Kind::Limit => include_bytes!("../../../assets/robots/sad.png"),
            Kind::NeedsYou => include_bytes!("../../../assets/robots/alert.png"),
        };
        let path = camp_core::config::state_dir().ok()?.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(png) {
            std::fs::write(&path, png).ok()?;
        }
        Some(path)
    }
}

/// Sent from its own thread, since delivery can wait on the system. Every
/// sound is one of ours.
pub fn notify(alert: Alert, config: &Config) {
    let sound = match alert.kind {
        Kind::Limit => &config.limit_sound,
        Kind::Reset => &config.reset_sound,
        Kind::NeedsYou => &config.needs_you_sound,
        Kind::Done => &config.done_sound,
    };
    let sound = crate::sound::find(sound);
    let Alert {
        kind, title, body, ..
    } = alert;
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        if objc2_foundation::NSBundle::mainBundle()
            .bundleIdentifier()
            .is_none()
        {
            eprintln!("notification (needs CAMP.app): {title}. {body}");
            return;
        }
        ask_permission();
        let mut notification = notify_rust::Notification::new();
        notification.appname("CAMP").summary(&title).body(&body);
        if let Some(path) = robot(kind) {
            notification.image_path(&path.to_string_lossy());
        }
        // As part of the notification, the sound obeys Focus and mute.
        #[cfg(target_os = "macos")]
        if let Some(sound) = sound {
            notification.sound_name(&format!("{}.wav", sound.id));
        }
        #[cfg(windows)]
        notification.app_id(APP_ID);
        #[cfg(target_os = "linux")]
        notification
            .icon("camp")
            .hint(notify_rust::Hint::SuppressSound(true));
        // macOS delivers only while the main thread is idle, so a busy moment
        // is worth waiting out.
        let mut result = notification.show().map(drop);
        for _ in 0..25 {
            match &result {
                Err(error) if error.to_string().contains("not running") => {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    result = notification.show().map(drop);
                }
                _ => break,
            }
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(sound) = sound.filter(|_| result.is_ok()) {
            sound.play();
        }
        if let Err(error) = result {
            eprintln!("notification failed: {error}. {title}. {body}");
        }
    });
}
