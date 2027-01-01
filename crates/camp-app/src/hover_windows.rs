//! Slint's tray drops what Windows says about the pointer, so listen in on its
//! window. That says when the pointer moves over the icon, not when it leaves.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, FindWindowExW, GWLP_WNDPROC, GetCursorPos, GetWindowThreadProcessId,
    SetWindowLongPtrW, WM_APP, WM_MOUSEMOVE, WNDPROC,
};

/// The class of the tray's window, its message and its icon's number, as
/// `i-slint-core` has them in `items/system_tray/windows.rs`.
const CLASS: &str = "SlintSystemTrayWindow";
const MESSAGE: u32 = WM_APP + 1;
const ICON: u32 = 1;
/// Moving about on the icon is one look, not one for every move.
const AGAIN: Duration = Duration::from_secs(2);

struct Hover {
    window: HWND,
    look: Rc<dyn Fn()>,
    resting: slint::Timer,
    rest: Duration,
    looked: Cell<Option<Instant>>,
}

thread_local! {
    static HOVER: RefCell<Option<Rc<Hover>>> = const { RefCell::new(None) };
    static BEFORE: Cell<WNDPROC> = const { Cell::new(None) };
}

/// Calls `look` when the pointer has been on the tray icon for `rest` and is
/// still there. `false` while there is no tray window yet.
pub fn watch(look: Rc<dyn Fn()>, rest: Duration) -> bool {
    let Some(window) = tray_window() else {
        return false;
    };
    let hover = Hover {
        window,
        look,
        resting: slint::Timer::default(),
        rest,
        looked: Cell::new(None),
    };
    HOVER.set(Some(Rc::new(hover)));
    let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = procedure;
    // SAFETY: a window of this thread, and a procedure that hands every message
    // on to the one it replaces.
    let before = unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, ours as usize as isize) };
    // SAFETY: what the window had as its procedure.
    BEFORE.set(unsafe { std::mem::transmute::<isize, WNDPROC>(before) });
    true
}

fn tray_window() -> Option<HWND> {
    let class: Vec<u16> = CLASS.encode_utf16().chain([0]).collect();
    let mut window = std::ptr::null_mut();
    loop {
        // SAFETY: a terminated string, and the window found last or none.
        window = unsafe {
            FindWindowExW(
                std::ptr::null_mut(),
                window,
                class.as_ptr(),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return None;
        }
        let mut process = 0;
        // SAFETY: writes one number.
        unsafe { GetWindowThreadProcessId(window, &mut process) };
        // Every app made with Slint has one of these.
        if process == std::process::id() {
            return Some(window);
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == MESSAGE && lparam as u32 & 0xFFFF == WM_MOUSEMOVE {
        moved();
    }
    // SAFETY: the procedure this one replaced, with what it was given.
    unsafe { CallWindowProcW(BEFORE.get(), window, message, wparam, lparam) }
}

fn moved() {
    let Some(hover) = HOVER.with_borrow(Clone::clone) else {
        return;
    };
    let recent = hover.looked.get().is_some_and(|at| at.elapsed() < AGAIN);
    if recent || hover.resting.running() {
        return;
    }
    let weak = Rc::downgrade(&hover);
    let rest = hover.rest;
    hover
        .resting
        .start(slint::TimerMode::SingleShot, rest, move || {
            if let Some(hover) = weak.upgrade()
                && on_icon(hover.window)
            {
                hover.looked.set(Some(Instant::now()));
                (hover.look)();
            }
        });
}

fn on_icon(window: HWND) -> bool {
    // SAFETY: all zeros is a valid value for these plain structs.
    let (mut icon, mut area, mut pointer): (NOTIFYICONIDENTIFIER, RECT, POINT) =
        unsafe { std::mem::zeroed() };
    icon.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
    icon.hWnd = window;
    icon.uID = ICON;
    // SAFETY: both calls only fill in what they are given.
    let found = unsafe {
        Shell_NotifyIconGetRect(&icon, &mut area) >= 0 && GetCursorPos(&mut pointer) != 0
    };
    found
        && (area.left..area.right).contains(&pointer.x)
        && (area.top..area.bottom).contains(&pointer.y)
}
