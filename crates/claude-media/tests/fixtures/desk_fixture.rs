//! For the tests of the hidden desktop: its helper, or a small window with one control of each kind.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{COLOR_WINDOW, HBRUSH},
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--desk-helper") => claude_media::desk_helper(),
        Some("--fail") => std::process::exit(3),
        Some("--with-child") => {
            // A second window in a process of its own, to see that it ends too.
            let mut second = std::process::Command::new(std::env::current_exe().unwrap()).spawn().unwrap();
            show();
            let _ = second.wait();
        }
        _ => show(),
    }
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: i32, id: isize, [x, y, w, h]: [i32; 4]) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32);
    // SAFETY: plain window calls, the strings outlive them.
    unsafe {
        let menu = HMENU(id as *mut _);
        CreateWindowExW(
            WS_EX_LEFT,
            class,
            &HSTRING::from(text),
            style,
            x,
            y,
            w,
            h,
            Some(parent),
            Some(menu),
            None,
            None,
        )
        .unwrap()
    }
}

fn say(window: HWND, text: &str) {
    // SAFETY: as above.
    unsafe { SetWindowTextW(GetDlgItem(Some(window), 5).unwrap(), &HSTRING::from(text)).unwrap() };
}

fn show() {
    // SAFETY: as above; one thread.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            lpszClassName: w!("desk-fixture"),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let window = CreateWindowExW(
            WS_EX_LEFT,
            class.lpszClassName,
            w!("Fixture"),
            style,
            50,
            50,
            500,
            400,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let tab = WS_TABSTOP.0 as i32;
        child(window, w!("EDIT"), "", tab | WS_BORDER.0 as i32, 1, [10, 10, 200, 25]);
        child(window, w!("BUTTON"), "Greet", tab, 2, [220, 10, 100, 25]);
        child(window, w!("BUTTON"), "Loud", tab | BS_AUTOCHECKBOX, 3, [330, 10, 100, 25]);
        let choice = child(window, w!("COMBOBOX"), "", tab | CBS_DROPDOWNLIST, 4, [10, 50, 200, 200]);
        child(window, w!("STATIC"), "nothing yet", 0, 5, [220, 50, 250, 25]);
        let list = child(window, w!("LISTBOX"), "", tab | WS_VSCROLL.0 as i32, 6, [10, 90, 200, 120]);
        for name in ["Red", "Green", "Blue"] {
            SendMessageW(choice, CB_ADDSTRING, None, Some(LPARAM(HSTRING::from(name).as_ptr() as isize)));
        }
        for i in 0..100 {
            let row = HSTRING::from(format!("Row {i}"));
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(row.as_ptr() as isize)));
        }
        child(window, w!("BUTTON"), "Dialog", tab, 7, [220, 90, 100, 25]);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_KEYDOWN && m.wParam.0 == usize::from(b'G') && GetKeyState(VK_CONTROL.0.into()) < 0 {
                say(window, "ctrl+g pressed");
                continue;
            }
            if !IsDialogMessageW(window, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        match (message, w.0) {
            (WM_COMMAND, 2) => {
                let mut name = [0; 100];
                let n = GetWindowTextW(GetDlgItem(Some(window), 1).unwrap(), &mut name) as usize;
                let loud = SendMessageW(GetDlgItem(Some(window), 3).unwrap(), BM_GETCHECK, None, None).0 == 1;
                let name = String::from_utf16_lossy(&name[..n]);
                say(window, &format!("Hello {}", if loud { name.to_uppercase() } else { name }));
            }
            (WM_COMMAND, 7) => {
                MessageBoxW(Some(window), w!("Are you sure?"), w!("Question"), MB_YESNO);
            }
            (WM_LBUTTONDOWN, _) => say(window, "clicked the window"),
            (WM_DESTROY, _) => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}
