//! Short effects: confetti over the whole screen when quota comes back, an
//! alarmed robot by the tray icon when an agent waits. Clicks pass through.

use crate::{Overlay, Piece, platform};
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::dpi::LogicalPosition;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const SECONDS: f32 = 3.6;
/// Room for the robot, its bounce and the words below it. No larger, because
/// where transparency fails this is a black box.
const ROBOT: (f64, f64) = (360.0, 214.0);
/// The robot stays this far from the right edge, where notifications appear.
const CLEAR_OF_BANNER: f64 = 486.0;
const PIECES: u32 = 150;
const COLORS: [u32; 6] = [0xf5b14c, 0x67cf96, 0xff7a6e, 0x6aa9ff, 0xc58bff, 0xffe27a];

thread_local! {
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static SHOWN: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// The native window being made right now is an effect's.
pub fn is_opening() -> bool {
    OPENING.get()
}

pub fn is_showing() -> bool {
    SHOWN.with_borrow(Option::is_some)
}

pub enum Effect {
    Confetti,
    /// With what to write below the robot.
    Exclamation(String),
}

/// Main thread only, one at a time. `done` runs once it is over.
pub fn play(effect: Effect, done: impl FnOnce() + 'static) {
    if is_showing() || !see_through() {
        return;
    }
    // Slint settles what kind of window this is as soon as it is created.
    OPENING.set(true);
    let Ok(window) = Overlay::new() else {
        OPENING.set(false);
        return;
    };
    let small = matches!(effect, Effect::Exclamation(_));
    match effect {
        Effect::Confetti => {
            window.set_pieces(ModelRc::new(VecModel::from_iter(pieces())));
        }
        Effect::Exclamation(who) => {
            window.set_calling(who.into());
            window.set_calm(calm());
        }
    }
    #[cfg(target_os = "macos")]
    platform::never_focus_effects();
    if window.show().is_err() {
        OPENING.set(false);
        return;
    }
    let weak = window.as_weak();
    SHOWN.set(Some(window));
    // The native window exists only once the event loop has turned.
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        OPENING.set(false);
        let Some(window) = weak.upgrade() else {
            return;
        };
        window.window().with_winit_window(|w| {
            let _ = w.set_cursor_hittest(false);
            if let Some(spot) = platform::spot(w) {
                let middle = spot.x.min(spot.size.0 - CLEAR_OF_BANNER);
                let (size, x, y) = if small {
                    let x = (middle - ROBOT.0 / 2.0).clamp(0.0, (spot.size.0 - ROBOT.0).max(0.0));
                    let y = if spot.below { spot.y - ROBOT.1 } else { spot.y };
                    (ROBOT, x, y)
                } else {
                    (spot.size, 0.0, 0.0)
                };
                w.set_outer_position(LogicalPosition::new(spot.origin.0 + x, spot.origin.1 + y));
                window
                    .window()
                    .set_size(slint::LogicalSize::new(size.0 as f32, size.1 as f32));
                window.set_tray_x((middle - x) as f32);
                window.set_tray_y((spot.y - y) as f32);
                window.set_tray_below(spot.below);
            }
        });
        window.set_time(SECONDS);
    });
    slint::Timer::single_shot(Duration::from_secs_f32(SECONDS + 0.3), move || {
        if let Some(window) = SHOWN.take() {
            let _ = window.hide();
        }
        done();
    });
}

fn pieces() -> impl Iterator<Item = Piece> {
    // Any scatter will do, so a tiny generator saves a dependency.
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos())
        | 1;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    (0..PIECES).map(move |i| Piece {
        left: i % 2 == 0,
        vx: random() * 0.62 - 0.02,
        vy: 0.45 + random() * 0.75,
        size: 10.0 + random() * 9.0,
        spin: (3.0 + random() * 8.0) * if random() < 0.5 { -1.0 } else { 1.0 },
        tint: slint::Color::from_argb_encoded(0xff00_0000 | COLORS[(random() * 5.99) as usize]),
    })
}

/// Whether the user asked the system for less motion.
#[cfg(target_os = "macos")]
pub fn calm() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(target_os = "linux")]
pub fn calm() -> bool {
    false
}

#[cfg(windows)]
pub fn calm() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut on = 1i32;
    // SAFETY: this query writes one BOOL.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0);
    }
    on == 0
}

/// Without a compositor a see-through window would be a black screen.
#[cfg(target_os = "linux")]
fn see_through() -> bool {
    use x11rb::protocol::xproto::ConnectionExt;
    let composited = || -> anyhow::Result<bool> {
        let (conn, screen) = x11rb::connect(None)?;
        let name = format!("_NET_WM_CM_S{screen}");
        let atom = conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
        Ok(conn.get_selection_owner(atom)?.reply()?.owner != x11rb::NONE)
    };
    composited().unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn see_through() -> bool {
    true
}
