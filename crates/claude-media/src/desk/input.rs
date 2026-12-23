//! Keys and mouse by posted messages: real input goes only to the desktop in use.

use std::{thread::sleep, time::Duration};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::Threading::{AttachThreadInput, GetCurrentThreadId},
        UI::{
            HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::{
                CB_FINDSTRINGEXACT, CB_SETCURSEL, CBN_SELCHANGE, CBN_SELENDOK, CWP_SKIPDISABLED, CWP_SKIPINVISIBLE,
                CWP_SKIPTRANSPARENT, ChildWindowFromPointEx, GUITHREADINFO, GetClassNameW, GetDlgCtrlID,
                GetGUIThreadInfo, GetParent, GetWindowRect, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG,
                SendMessageTimeoutW, WM_CHAR, WM_COMMAND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SYSKEYDOWN, WM_SYSKEYUP,
            },
        },
    },
    core::HSTRING,
};

fn thread(window: HWND) -> u32 {
    // SAFETY: only asks; a dead window gives 0.
    unsafe { GetWindowThreadProcessId(window, None) }
}

/// Runs `f` while we share the keyboard state of the window's thread.
fn attached<T>(window: HWND, f: impl FnOnce() -> T) -> T {
    let (me, it) = (unsafe { GetCurrentThreadId() }, thread(window));
    // SAFETY: two thread ids; undone below.
    let on = me != it && unsafe { AttachThreadInput(me, it, true) }.as_bool();
    let done = f();
    if on {
        // SAFETY: as above.
        let _ = unsafe { AttachThreadInput(me, it, false) };
    }
    done
}

/// The window in `window`'s thread that gets the keys.
pub fn focused(window: HWND) -> HWND {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: the size is set as the API asks.
    let known = unsafe { GetGUIThreadInfo(thread(window), &mut info) }.is_ok();
    if known && !info.hwndFocus.is_invalid() { info.hwndFocus } else { window }
}

pub fn focus(window: HWND) {
    // SAFETY: a dead window only makes it fail.
    attached(window, || unsafe {
        let _ = SetFocus(Some(window));
    });
}

fn post(window: HWND, message: u32, w: usize, l: isize) -> Result<(), String> {
    // SAFETY: these messages carry numbers, no pointers.
    unsafe { PostMessageW(Some(window), message, WPARAM(w), LPARAM(l)) }.map_err(|_| "the window is gone".into())
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Held {
    ctrl: bool,
    shift: bool,
    alt: bool,
}

/// Presses keys with `held` down. The program looks at the state of ctrl and shift when it gets to the message, so the
/// state stays for a moment.
fn press(window: HWND, keys: &[u16], held: Held) -> Result<(), String> {
    attached(window, || {
        let mut before = [0u8; 256];
        // SAFETY: arrays of the size the calls want.
        let _ = unsafe { GetKeyboardState(&mut before) };
        let mut state = before;
        for (key, down) in [(VK_CONTROL, held.ctrl), (VK_SHIFT, held.shift), (VK_MENU, held.alt)] {
            state[key.0 as usize] = if down { 0x80 } else { 0 };
        }
        state[VK_LCONTROL.0 as usize] = state[VK_CONTROL.0 as usize];
        state[VK_LSHIFT.0 as usize] = state[VK_SHIFT.0 as usize];
        state[VK_LMENU.0 as usize] = state[VK_MENU.0 as usize];
        // Caps lock would turn the letters round.
        state[VK_CAPITAL.0 as usize] = 0;
        // SAFETY: as above.
        let _ = unsafe { SetKeyboardState(&state) };
        let (down, up) = if held.alt && !held.ctrl { (WM_SYSKEYDOWN, WM_SYSKEYUP) } else { (WM_KEYDOWN, WM_KEYUP) };
        let mut done = Ok(());
        for &key in keys {
            // SAFETY: only looks up a table.
            let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) } as isize;
            let far = ((VK_PRIOR.0..=VK_DOWN.0).contains(&key) || key == VK_INSERT.0 || key == VK_DELETE.0) as isize;
            let info = 1 | scan << 16 | far << 24 | (held.alt as isize) << 29;
            done = done
                .and_then(|()| post(window, down, key.into(), info))
                .and_then(|()| post(window, up, key.into(), info | 0xC000_0000));
        }
        sleep(Duration::from_millis(40 + 2 * keys.len() as u64));
        // SAFETY: as above.
        let _ = unsafe { SetKeyboardState(&before) };
        done
    })
}

/// Key and shift for a character, if the keyboard has it without AltGr.
fn key_of(c: char) -> Option<(u16, bool)> {
    if c == '\n' {
        return Some((VK_RETURN.0, false));
    }
    let mut unit = [0u16; 2];
    let [one] = c.encode_utf16(&mut unit) else { return None };
    // SAFETY: only looks up a table.
    let found = unsafe { VkKeyScanW(*one) };
    let (key, shift) = (found as u16 & 0xFF, found >> 8);
    (found != -1 && matches!(shift, 0 | 1)).then_some((key, shift == 1))
}

/// Types into whatever has the focus in `window`'s thread.
pub fn text(window: HWND, text: &str) -> Result<(), String> {
    let window = focused(window);
    let text: Vec<_> = text.replace("\r\n", "\n").chars().map(|c| (c, key_of(c))).collect();
    // As few changes of shift as possible: each one takes time.
    for run in text.chunk_by(|a, b| a.1.map(|k| k.1) == b.1.map(|k| k.1)) {
        match run[0].1 {
            Some((_, shift)) => {
                let keys: Vec<u16> = run.iter().filter_map(|(_, k)| k.map(|k| k.0)).collect();
                press(window, &keys, Held { shift, ..Held::default() })?;
            }
            None => {
                for unit in run.iter().flat_map(|(c, _)| c.encode_utf16(&mut [0; 2]).to_vec()) {
                    post(window, WM_CHAR, unit.into(), 1)?;
                }
                sleep(Duration::from_millis(40));
            }
        }
    }
    Ok(())
}

/// "ctrl+s", "tab tab enter".
pub fn keys(window: HWND, keys: &str) -> Result<(), String> {
    let all: Vec<_> = keys.split_whitespace().map(read_key).collect::<Result<_, _>>()?;
    if all.is_empty() {
        return Err("value is missing: which key?".into());
    }
    for (key, held) in all {
        // Again each time: tab moves the focus.
        press(focused(window), &[key], held)?;
    }
    Ok(())
}

fn read_key(text: &str) -> Result<(u16, Held), String> {
    let mut held = Held::default();
    let lower = text.to_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let last = parts.pop().unwrap_or_default();
    for p in parts {
        match p {
            "ctrl" | "control" => held.ctrl = true,
            "shift" => held.shift = true,
            "alt" => held.alt = true,
            _ => return Err(format!("unknown key: {text}")),
        }
    }
    let named = match last {
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "esc" | "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "plus" => VK_OEM_PLUS,
        _ => VIRTUAL_KEY(0),
    };
    if named.0 != 0 {
        return Ok((named.0, held));
    }
    if let Some(n) = last.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) {
        return Ok((VK_F1.0 + n - 1, held));
    }
    let mut chars = last.chars();
    match (chars.next().and_then(key_of), chars.next()) {
        (Some((key, shift)), None) => {
            held.shift |= shift;
            Ok((key, held))
        }
        _ => Err(format!("unknown key: {text}")),
    }
}

/// Chooses in a classic combo box; `None` if it is something else. By UI Automation the box forgets the choice when its
/// list closes.
pub fn choose(window: HWND, entry: &str) -> Option<Result<(), String>> {
    let mut class = [0u16; 64];
    // SAFETY: Windows copies the text of these messages between the processes; the string outlives the call.
    unsafe {
        let n = GetClassNameW(window, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]).to_lowercase();
        if !class.contains("combobox") || class.contains("comboboxex") {
            return None;
        }
        let send = |to, message, w, l| {
            let mut answer = 0;
            let ok = SendMessageTimeoutW(to, message, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 3000, Some(&mut answer));
            (ok.0 != 0).then_some(answer as isize)
        };
        let text = HSTRING::from(entry);
        let Some(index) = send(window, CB_FINDSTRINGEXACT, usize::MAX, text.as_ptr() as isize) else {
            return Some(Err("the program does not answer".into()));
        };
        if index < 0 {
            return Some(Err(format!("no entry \"{entry}\"")));
        }
        send(window, CB_SETCURSEL, index as usize, 0);
        // Set from outside, the box does not tell its window. Posted: the program may open a dialog now.
        let (parent, id) = (GetParent(window).unwrap_or_default(), GetDlgCtrlID(window) as u16 as usize);
        for note in [CBN_SELENDOK, CBN_SELCHANGE] {
            let _ = post(parent, WM_COMMAND, (note as usize) << 16 | id, window.0 as isize);
        }
    }
    Some(Ok(()))
}

/// Runs `f` with the point as the window itself counts. Windows shows a program that knows nothing of high resolutions
/// enlarged; its messages still want its own small pixels.
fn in_its_scale<T>(window: HWND, p: POINT, f: impl FnOnce(POINT) -> T) -> T {
    let (mut seen, mut own) = (RECT::default(), RECT::default());
    // SAFETY: only asks; the setting of this thread is put back.
    unsafe {
        let _ = GetWindowRect(window, &mut seen);
        let before = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(window));
        let _ = GetWindowRect(window, &mut own);
        let part = |v: i32, (a, b): (i32, i32), (c, d): (i32, i32)| {
            c + (f64::from(v - a) * f64::from(d - c) / f64::from((b - a).max(1))) as i32
        };
        let done = f(POINT {
            x: part(p.x, (seen.left, seen.right), (own.left, own.right)),
            y: part(p.y, (seen.top, seen.bottom), (own.top, own.bottom)),
        });
        SetThreadDpiAwarenessContext(before);
        done
    }
}

/// The deepest window at a point of the desktop, and the point in it.
fn at(top: HWND, p: POINT) -> (HWND, isize) {
    in_its_scale(top, p, |p| deepest(top, p))
}

fn deepest(top: HWND, p: POINT) -> (HWND, isize) {
    let mut window = top;
    loop {
        let mut inside = p;
        let skip = CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT;
        // SAFETY: only asks; a dead window ends the loop.
        let child = unsafe {
            let _ = ScreenToClient(window, &mut inside);
            ChildWindowFromPointEx(window, inside, skip)
        };
        if child.is_invalid() || child == window {
            return (window, pack(inside));
        }
        window = child;
    }
}

fn pack(p: POINT) -> isize {
    ((p.y as u16 as u32) << 16 | p.x as u16 as u32) as isize
}

pub fn click(top: HWND, p: POINT) -> Result<(), String> {
    let (window, place) = at(top, p);
    post(window, WM_MOUSEMOVE, 0, place)?;
    // A program that draws itself needs a frame to see what is under the mouse.
    sleep(Duration::from_millis(60));
    post(window, WM_LBUTTONDOWN, 1, place)?;
    sleep(Duration::from_millis(60));
    post(window, WM_LBUTTONUP, 0, place)
}

/// `right` and `down` in notches of the wheel.
pub fn wheel(top: HWND, p: POINT, right: i32, down: i32) -> Result<(), String> {
    let (window, place) = at(top, p);
    post(window, WM_MOUSEMOVE, 0, place)?;
    sleep(Duration::from_millis(60));
    let (message, turn) = if right != 0 { (WM_MOUSEHWHEEL, right * 120) } else { (WM_MOUSEWHEEL, -down * 120) };
    // The wheel messages name the place on the desktop, not in the window.
    post(window, message, (turn as u16 as usize) << 16, in_its_scale(top, p, pack))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read() {
        let ctrl = Held { ctrl: true, ..Held::default() };
        assert_eq!(read_key("Ctrl+S"), Ok((u16::from(b'S'), ctrl)));
        assert_eq!(read_key("ctrl+shift+F5"), Ok((VK_F5.0, Held { shift: true, ..ctrl })));
        assert_eq!(read_key("enter"), Ok((VK_RETURN.0, Held::default())));
        for bad in ["", "ctrl+", "hyper+a", "f25", "abc"] {
            assert!(read_key(bad).is_err(), "{bad}");
        }
    }
}
