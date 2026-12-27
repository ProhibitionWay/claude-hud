//! Where windows are on the screens, asked from and told to Windows in real pixels. Screens can differ in size and scaling;
//! in pixels there is nothing to convert.

use crate::tray::icon_of;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    },
    System::Threading::GetCurrentThreadId,
    UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus},
    UI::WindowsAndMessaging::{
        EnumThreadWindows, GA_ROOT, GWL_EXSTYLE, GetAncestor, GetCursorPos, GetForegroundWindow, GetSystemMetrics,
        GetWindowLongW, GetWindowRect, GetWindowTextW, ICON_BIG, ICON_SMALL, IsIconic, IsZoomed, LWA_ALPHA, SM_CXICON,
        SM_CXSMICON, SW_SHOWMINNOACTIVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW,
        SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos, ShowWindow, WM_SETICON, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WindowFromPoint,
    },
};

/// A window of Windows.
pub type Handle = isize;

/// A part of the screens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl From<RECT> for Area {
    fn from(r: RECT) -> Area {
        Area { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top }
    }
}

impl Area {
    /// The nearest place inside `all`.
    pub fn inside(self, all: Area) -> Area {
        let near = |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
        Area { x: near(self.x, self.width, all.x, all.width), y: near(self.y, self.height, all.y, all.height), ..self }
    }

    /// Of this size, with the mouse where the tabs are.
    pub fn held(self, x: i32, y: i32) -> Area {
        Area { x: x - self.width / 8, y: y - self.height / 30, ..self }
    }
}

/// The window of this thread with this title, also a hidden one.
pub fn titled(title: &str) -> Option<Handle> {
    unsafe extern "system" fn look(window: HWND, find: LPARAM) -> i32 {
        // SAFETY: `find` is the pair below, which outlives the call.
        let (title, found) = unsafe { &mut *(find as *mut (Vec<u16>, Option<Handle>)) };
        let mut text = [0u16; 256];
        // SAFETY: the length is that of the buffer.
        let length = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) }.max(0) as usize;
        if text[..length] == title[..] {
            *found = Some(window as Handle);
        }
        found.is_none().into()
    }
    let mut find: (Vec<u16>, Option<Handle>) = (title.encode_utf16().collect(), None);
    // SAFETY: the callback gets the pair it expects.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), &raw mut find as LPARAM) };
    find.1
}

fn outer(window: Handle) -> Option<Area> {
    let mut r = RECT::default();
    // SAFETY: a window that is gone gives an error.
    (unsafe { GetWindowRect(window as HWND, &mut r) } != 0).then(|| r.into())
}

/// The window as it is seen, without the invisible edge that Windows adds for resizing.
pub fn seen(window: Handle) -> Option<Area> {
    let mut r = RECT::default();
    let size = size_of::<RECT>() as u32;
    let kind = DWMWA_EXTENDED_FRAME_BOUNDS as u32;
    // SAFETY: the size is that of the RECT.
    let ok = unsafe { DwmGetWindowAttribute(window as HWND, kind, (&raw mut r).cast(), size) } == 0;
    if ok && r.right > r.left { Some(r.into()) } else { outer(window) }
}

/// Puts the window there, as it is seen. On a screen of another scaling Windows changes the size once more afterwards,
/// so call it for some frames. A minimized or maximized window stays as it is.
pub fn place(window: Handle, to: Area) {
    let (Some(seen), Some(outer)) = (seen(window), outer(window)) else { return };
    let hwnd = window as HWND;
    // SAFETY: only asks and tells; a window that is gone gives an error.
    unsafe {
        if seen == to || IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            return;
        }
        let (x, y) = (to.x + outer.x - seen.x, to.y + outer.y - seen.y);
        let (width, height) = (to.width + outer.width - seen.width, to.height + outer.height - seen.height);
        SetWindowPos(hwnd, std::ptr::null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// The screen with this point, without the taskbar.
fn screen(x: i32, y: i32) -> Option<Area> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: the size is set, as Windows asks.
    let ok = unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut info) } != 0;
    ok.then(|| info.rcWork.into())
}

/// The screen with the mouse, without the taskbar.
pub fn screen_in_use() -> Option<Area> {
    let mut at = POINT::default();
    // SAFETY: only asks. While the screen is locked Windows does not tell it: then it is the main screen, which begins at 0, 0.
    unsafe { GetCursorPos(&raw mut at) };
    screen(at.x, at.y)
}

/// Puts the window in the middle at the top of this screen, in its size. From then on a click on it leaves the focus where it is.
pub fn on_top(window: Handle, screen: Area) {
    let Some(size) = seen(window) else { return };
    let hwnd = window as HWND;
    // SAFETY: only changes a window of ours.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if style & WS_EX_NOACTIVATE as i32 == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE as i32);
        }
    }
    let (x, y) = (screen.x + (screen.width - size.width) / 2, screen.y + screen.height / 20);
    place(window, Area { x, y, ..size });
}

/// A quarter of the screen with this point, held at the point, and all of it on that screen. The taskbar is left free.
pub fn quarter(x: i32, y: i32) -> Option<Area> {
    let all = screen(x, y)?;
    Some(Area { width: all.width / 2, height: all.height / 2, ..all }.held(x, y).inside(all))
}

/// The window on top at this point. One that lets clicks through does not count.
pub fn window_at(x: i32, y: i32) -> Handle {
    // SAFETY: only asks.
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as Handle }
}

/// How much of the window is seen: 0 nothing, 255 all.
pub fn fade(window: Handle, strength: u8) {
    let hwnd = window as HWND;
    // SAFETY: only changes the look of a window of ours.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if style & WS_EX_LAYERED as i32 == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as i32);
        }
        SetLayeredWindowAttributes(hwnd, 0, strength, LWA_ALPHA);
    }
}

/// Right behind the window the owner works in, which keeps the focus.
pub fn behind(window: Handle) {
    let hwnd = window as HWND;
    // SAFETY: only asks and tells; a window that is gone gives an error.
    unsafe {
        let front = GetForegroundWindow();
        if !front.is_null() && front != hwnd {
            SetWindowPos(hwnd, front, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Gives the keyboard to the window the owner works in if Windows gave it to none, as after a start behind other windows.
/// Keys arrive all the same then, but as if Alt was held, and Windows makes its error sound for each. Never takes the
/// focus from another program. Only from the thread of the window. Returns whether it was needed.
pub fn hold_keys(window: Handle) -> bool {
    let hwnd = window as HWND;
    // SAFETY: only asks and tells.
    unsafe { GetForegroundWindow() == hwnd && take_keys(hwnd) }
}

/// SAFETY: as all that only asks Windows and tells it; a window that is gone gives an error.
unsafe fn take_keys(hwnd: HWND) -> bool {
    unsafe {
        let needed = GetActiveWindow() == hwnd && GetFocus().is_null() && IsIconic(hwnd) == 0;
        if needed {
            SetFocus(hwnd);
        }
        needed
    }
}

/// Down to the taskbar without giving the focus to anything.
pub fn put_down(window: Handle) {
    // SAFETY: only changes a window of ours.
    unsafe { ShowWindow(window as HWND, SW_SHOWMINNOACTIVE) };
}

/// A picture as Windows wants it: large for the taskbar, small for the title. They last until the app ends.
pub struct Icons {
    large: isize,
    small: isize,
}

impl Icons {
    /// `picture` draws it in a size, RGBA.
    pub fn new(picture: impl Fn(u32) -> Vec<u8>) -> Icons {
        let made = |metric| {
            // SAFETY: only asks.
            let size = unsafe { GetSystemMetrics(metric) }.clamp(16, 256) as u32;
            icon_of(size, picture(size)) as isize
        };
        Icons { large: made(SM_CXICON), small: made(SM_CXSMICON) }
    }

    /// From the thread of the window.
    pub fn put_on(&self, window: Handle) {
        for (kind, icon) in [(ICON_BIG, self.large), (ICON_SMALL, self.small)] {
            // SAFETY: the icons are never destroyed; a window that is gone gives an error.
            unsafe { SendMessageW(window as HWND, WM_SETICON, kind as usize, icon) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a desktop of its own, so that it takes no focus from the owner.
    #[test]
    fn the_window_in_use_gets_the_keyboard_if_nothing_has_it() {
        use windows_sys::{
            Win32::{
                System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop},
                UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW, WS_VISIBLE},
            },
            w,
        };
        let all = std::thread::spawn(|| {
            let name: Vec<u16> = format!("claude-hud-keys-{}\0", std::process::id()).encode_utf16().collect();
            use std::ptr::null;
            // SAFETY: windows and a desktop of this thread, which are closed again.
            unsafe {
                let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, 0x1000_0000, null());
                assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0);
                let make = || {
                    let (style, none) = (WS_OVERLAPPEDWINDOW | WS_VISIBLE, std::ptr::null_mut());
                    CreateWindowExW(0, w!("STATIC"), w!("keys"), style, 0, 0, 200, 200, none, none, none, null())
                };
                let (other, window) = (make(), make());
                SetFocus(window);
                assert!(GetFocus() == window && !take_keys(window), "it has it already");
                SetFocus(std::ptr::null_mut());
                assert!(GetActiveWindow() == window && GetFocus().is_null(), "in use, and without the keyboard");
                assert!(!take_keys(other) && GetFocus().is_null(), "not for one that is not in use");
                assert!(take_keys(window) && GetFocus() == window);
                DestroyWindow(window);
                DestroyWindow(other);
                CloseDesktop(desktop);
            }
        });
        all.join().unwrap();
    }

    #[test]
    fn a_quarter_stays_on_its_screen() {
        // Left of and above the main screen, as a second one can be.
        let all = Area { x: -2560, y: -300, width: 2560, height: 1380 };
        let quarter = Area { width: 1280, height: 690, ..all };
        for (x, y) in [(-2560, -300), (-1, 1079), (-1300, 200)] {
            let a = quarter.held(x, y).inside(all);
            assert!(a.x >= all.x && a.y >= all.y && a.x + a.width <= 0 && a.y + a.height <= 1080, "{a:?}");
            assert!((a.x..a.x + a.width).contains(&x) && (a.y..a.y + a.height).contains(&y), "under the mouse: {a:?}");
        }
        assert_eq!(quarter.held(-1300, 200), Area { x: -1460, y: 177, ..quarter });
    }
}
