//! The icon by the clock. The keeper shows it, because it outlives the app: which projects run, and whether the app is open.

use crate::pipe::wide;
use std::{
    cell::RefCell,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, OnceLock, PoisonError, mpsc::Sender},
    thread,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW},
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW,
            DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
            HICON, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MF_GRAYED, MF_SEPARATOR,
            MF_STRING, MSG, MessageBoxW, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
            SetForegroundWindow, SetWindowTextW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP,
            WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_POPUP,
        },
    },
};

const NEWS: u32 = WM_APP + 1;
const CLICK: u32 = WM_APP + 2;
const QUIT: u32 = WM_APP + 3;

/// What goes on in a project, the most urgent last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doing {
    /// Only a terminal is open.
    Terminal,
    Idle,
    Working,
    Asks,
}

impl Doing {
    const ALL: [(Doing, &str); 4] =
        [(Doing::Terminal, "terminal"), (Doing::Idle, "idle"), (Doing::Working, "working"), (Doing::Asks, "asks")];

    /// As one keeper tells it another.
    pub(crate) fn written(self) -> &'static str {
        Doing::ALL.iter().find(|d| d.0 == self).map_or("", |d| d.1)
    }

    pub(crate) fn read(text: &str) -> Option<Doing> {
        Doing::ALL.iter().find(|d| d.1 == text).map(|d| d.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// The app is open.
    pub open: bool,
    /// The look of the app, as its settings write it: the icon has one for each.
    pub look: String,
    /// Projects in which something runs.
    pub projects: Vec<(PathBuf, Doing)>,
    /// They run with admin rights.
    pub admin: bool,
    /// Those of the keeper with admin rights, for which this icon stands too.
    pub admins: Vec<(PathBuf, Doing)>,
    /// The other keeper runs, and its icon stands for ours too.
    pub elsewhere: bool,
}

impl Status {
    /// With the app closed and nothing running there is no icon.
    pub fn shown(&self) -> bool {
        !self.elsewhere && (self.open || self.all().next().is_some())
    }

    fn all(&self) -> impl Iterator<Item = &(PathBuf, Doing)> {
        self.projects.iter().chain(&self.admins)
    }

    /// Ending all now would stop something: a conversation at work or a terminal.
    pub fn at_work(&self) -> bool {
        self.all().any(|p| p.1 != Doing::Idle)
    }

    pub fn title(&self) -> &'static str {
        match (self.admin, self.open) {
            (false, true) => "Claude HUD is open",
            (false, false) => "Claude HUD is closed",
            (true, true) => "Projects with admin rights",
            (true, false) => "Projects with admin rights, Claude HUD is closed",
        }
    }

    pub fn lines(&self) -> Vec<String> {
        let line = |(n, (folder, doing)): (usize, &(PathBuf, Doing))| {
            let name = folder.file_name().map_or_else(|| folder.to_string_lossy(), |n| n.to_string_lossy());
            let doing = match doing {
                Doing::Terminal => "terminal open",
                Doing::Idle => "ready",
                Doing::Working => "working",
                Doing::Asks => "asks you",
            };
            let rights = if n < self.projects.len() { "" } else { " (admin)" };
            format!("{name}{rights}: {doing}")
        };
        self.all().enumerate().map(line).collect()
    }

    /// Windows shows at most 127 characters.
    pub fn tip(&self) -> String {
        let lines = self.lines();
        let mut tip = self.title().to_owned();
        for (n, line) in lines.iter().enumerate() {
            let more = format!("\n+ {} more", lines.len() - n);
            let last = n + 1 == lines.len();
            let room = 127 - if last { 0 } else { more.encode_utf16().count() };
            if format!("{tip}\n{line}").encode_utf16().count() > room {
                return tip + &more;
            }
            tip = format!("{tip}\n{line}");
        }
        tip
    }
}

/// The picture in this size, RGBA, with the app open or closed, for its look.
pub type Picture = fn(u32, bool, &str) -> Vec<u8>;

/// An icon of these RGBA pixels. Whoever asks for it destroys it.
pub(crate) fn icon_of(size: u32, mut pixels: Vec<u8>) -> HICON {
    assert_eq!(pixels.len(), (size * size * 4) as usize);
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
    // SAFETY: Windows copies the pixels, and they are as many as the size says.
    unsafe { CreateIcon(null_mut(), size as i32, size as i32, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Click {
    /// Open the app, with this project if one was chosen.
    Open(Option<PathBuf>),
    /// Close the app and end all that runs, also what would go on without it.
    Quit,
}

/// Dropping it leaves the icon to the end of the process.
pub struct Tray {
    window: usize,
    status: Arc<Mutex<Status>>,
}

struct Inside {
    status: Arc<Mutex<Status>>,
    clicks: Sender<Click>,
    picture: Picture,
    /// What is shown now.
    now: Option<(String, bool, String)>,
    icon: HICON,
}

thread_local! {
    static INSIDE: RefCell<Option<Inside>> = const { RefCell::new(None) };
}

impl Tray {
    /// `None`: there is no window for it, so no icon either.
    pub fn new(picture: Picture, clicks: Sender<Click>) -> Option<Tray> {
        let status = Arc::new(Mutex::new(Status::default()));
        let (told, tell) = std::sync::mpsc::channel();
        let ours = status.clone();
        thread::spawn(move || {
            let inside = Inside { status: ours, clicks, picture, now: None, icon: null_mut() };
            INSIDE.with(|i| *i.borrow_mut() = Some(inside));
            // SAFETY: the strings and the class outlive the calls; the window belongs to this thread, which runs its messages.
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let class = wide("claude-hud-tray");
                let module = GetModuleHandleW(null());
                let c = WNDCLASSW {
                    lpfnWndProc: Some(message),
                    hInstance: module,
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                };
                RegisterClassW(&raw const c);
                // Never visible. Not a message-only one: that would not hear that the taskbar has started again.
                let window = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    module,
                    null(),
                );
                let _ = told.send(window as usize);
                if window.is_null() {
                    return;
                }
                let mut m = MSG::default();
                while GetMessageW(&raw mut m, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&raw const m);
                }
            }
        });
        let window = tell.recv().ok().filter(|w| *w != 0)?;
        Some(Tray { window, status })
    }

    pub fn show(&self, now: Status) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = now;
        // SAFETY: a window that is gone is only an error.
        unsafe { PostMessageW(self.window as HWND, NEWS, 0, 0) };
    }
}

fn taskbar_started() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: the string outlives the call.
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) })
}

unsafe extern "system" fn message(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        NEWS => refresh(window),
        CLICK if l as u32 == WM_LBUTTONUP => click(Click::Open(None)),
        CLICK if l as u32 == WM_RBUTTONUP => menu(window),
        QUIT => quit(window),
        m if m == taskbar_started() => {
            INSIDE.with(|i| i.borrow_mut().iter_mut().for_each(|i| i.now = None));
            refresh(window);
        }
        // SAFETY: passed on as it came.
        _ => return unsafe { DefWindowProcW(window, m, w, l) },
    }
    0
}

fn status() -> Status {
    let inside = INSIDE.with(|i| i.borrow().as_ref().map(|i| i.status.clone()));
    inside.map(|s| s.lock().unwrap_or_else(PoisonError::into_inner).clone()).unwrap_or_default()
}

fn click(click: Click) {
    // SAFETY: the owner clicked us, so we may let the app come to the front.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    INSIDE.with(|i| i.borrow().iter().for_each(|i| drop(i.clicks.send(click.clone()))));
}

fn refresh(window: HWND) {
    let status = status();
    let want = status.shown().then(|| (status.tip(), status.open, status.look.clone()));
    INSIDE.with(|i| {
        let mut i = i.borrow_mut();
        let Some(i) = i.as_mut().filter(|i| i.now != want) else { return };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CLICK,
            ..Default::default()
        };
        // SAFETY: `data` and the pixels outlive the calls. The taskbar has a copy of the icon, so the old one can go.
        unsafe {
            let Some((tip, open, look)) = &want else {
                Shell_NotifyIconW(NIM_DELETE, &raw const data);
                SetWindowTextW(window, wide("").as_ptr());
                i.now = None;
                return;
            };
            let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 256) as u32;
            let icon = icon_of(size, (i.picture)(size, *open, look));
            data.hIcon = icon;
            let text = wide(tip);
            data.szTip[..text.len().min(128)].copy_from_slice(&text[..text.len().min(128)]);
            let how = if i.now.is_some() { NIM_MODIFY } else { NIM_ADD };
            // Without a taskbar it is tried again with the next news.
            if Shell_NotifyIconW(how, &raw const data) != 0 {
                i.now = want;
            }
            // For checks from outside (`tools/close.ps1`).
            SetWindowTextW(window, text.as_ptr());
            DestroyIcon(std::mem::replace(&mut i.icon, icon));
        }
    });
}

/// The number of the last entry of the menu; the projects count up from 2.
const LAST: usize = 0xF000;

/// The projects, the way to the app and the end of all. It runs messages meanwhile, so nothing may be borrowed here.
fn menu(window: HWND) {
    let status = status();
    let text = |s: &str| wide(&s.replace('&', "&&"));
    // SAFETY: the texts are copied by the menu, which is destroyed at the end.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, text(status.title()).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        for (n, line) in status.lines().iter().enumerate() {
            AppendMenuW(menu, MF_STRING, n + 2, text(line).as_ptr());
        }
        if status.all().next().is_none() {
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, text("No project is running").as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 1, text(if status.open { "Show window" } else { "Open Claude HUD" }).as_ptr());
        let end = if status.open { "Close Claude HUD and end Claude" } else { "Close Claude in the background" };
        AppendMenuW(menu, MF_STRING, LAST, text(end).as_ptr());
        let mut at = POINT::default();
        GetCursorPos(&raw mut at);
        // Else it stays open when the owner clicks elsewhere.
        SetForegroundWindow(window);
        let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, how, at.x, at.y, 0, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as usize
    };
    match chosen {
        0 => {}
        1 => click(Click::Open(None)),
        // SAFETY: a window that is gone is only an error.
        LAST => drop(unsafe { PostMessageW(window, QUIT, 0, 0) }),
        n => click(Click::Open(status.all().nth(n - 2).map(|p| p.0.clone()))),
    }
}

/// Asks first if that would stop something. It runs messages meanwhile, like the menu.
fn quit(window: HWND) {
    let status = status();
    if status.at_work() {
        let text = format!(
            "This stops what is going on now:\n\n{}\n\nConversations stay in the lists of their projects.",
            status.lines().join("\n")
        );
        let how = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND;
        // SAFETY: both strings outlive the call.
        let said = unsafe { MessageBoxW(window, wide(&text).as_ptr(), wide("Close Claude?").as_ptr(), how) };
        if said != IDYES {
            return;
        }
    }
    click(Click::Quit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_tells_what_runs_and_whether_the_app_is_open() {
        let mut s = Status::default();
        assert!(!s.shown(), "closed and nothing runs");
        s.open = true;
        assert!(s.shown() && s.tip() == "Claude HUD is open");
        s = Status {
            open: false,
            projects: vec![(r"C:\a\one".into(), Doing::Working), (r"C:\two".into(), Doing::Idle)],
            ..Status::default()
        };
        assert!(s.shown() && s.at_work());
        assert_eq!(s.tip(), "Claude HUD is closed\none: working\ntwo: ready");
        s.admin = true;
        assert_eq!(s.tip(), "Projects with admin rights, Claude HUD is closed\none: working\ntwo: ready");
        s.elsewhere = true;
        assert!(!s.shown(), "the other icon has them");
        s = Status { admin: false, elsewhere: false, admins: vec![(r"C:\two".into(), Doing::Asks)], ..s };
        assert_eq!(s.tip(), "Claude HUD is closed\none: working\ntwo: ready\ntwo (admin): asks you");
        s.projects.clear();
        assert!(s.shown() && s.tip() == "Claude HUD is closed\ntwo (admin): asks you");
        s.admins.clear();
        s.projects = (0..20).map(|n| (format!(r"C:\a-longer-name-{n}").into(), Doing::Asks)).collect();
        let tip = s.tip();
        assert!(tip.encode_utf16().count() <= 127 && tip.ends_with(" more"), "{tip}");
        let shown = tip.matches("asks you").count();
        assert!(tip.ends_with(&format!("+ {} more", 20 - shown)), "{tip}");
    }
}
