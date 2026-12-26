//! Going over into a newer exe of the app: noticing it, trying it, starting it. `docs/RESTART.md`.

use crate::session::CREATE_NO_WINDOW;
use std::{
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};
use windows_sys::Win32::{
    System::{
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
        },
        Threading::{CREATE_BREAKAWAY_FROM_JOB, DETACHED_PROCESS, GetCurrentThreadId},
    },
    UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
};

type Stamp = (u64, SystemTime);

/// Watches the place our exe was started from. A build or an update puts another one there.
pub struct Watch {
    exe: PathBuf,
    /// The one that needs no more looking: ours, or one that did not start.
    known: Option<Stamp>,
    seen: Option<Stamp>,
}

impl Watch {
    pub fn new(exe: PathBuf) -> Watch {
        let known = stamp(&exe);
        Watch { exe, known, seen: known }
    }

    /// Call it every few seconds. `true`: another exe is there, it is whole, and it starts.
    pub fn look(&mut self) -> bool {
        let now = stamp(&self.exe);
        // The same twice: nobody writes it any more. None at all: it is being replaced.
        let still = now == self.seen;
        self.seen = now;
        if now.is_none() || now == self.known || !still {
            return false;
        }
        match starts(&self.exe) {
            Ok(true) => return true,
            Ok(false) => self.known = now,
            // Perhaps the virus scanner has it. The next look tries again.
            Err(_) => {}
        }
        false
    }
}

fn stamp(exe: &Path) -> Option<Stamp> {
    let m = exe.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Without the name of a pipe the keeper of every version ends at once, without a window.
pub fn starts(exe: &Path) -> io::Result<bool> {
    let mut c = Command::new(exe);
    c.arg("--keep").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = c.creation_flags(CREATE_NO_WINDOW).spawn()?;
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Starts the app on its own: it outlives us and whatever started us.
pub fn start(exe: &Path, args: &[String]) -> io::Result<()> {
    let start = |flags: u32| {
        let mut c = Command::new(exe);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.creation_flags(flags).spawn().map(drop)
    };
    start(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(DETACHED_PROCESS))
}

/// Our desktop is the one the owner sees: not locked, and not a hidden one (there Windows always says "busy").
fn on_screen() -> bool {
    let name = |desktop| {
        let mut name = [0u16; 128];
        // SAFETY: the size is that of the buffer; a handle that is none gives an error.
        let ok = unsafe {
            let size = size_of_val(&name) as u32;
            GetUserObjectInformationW(desktop, UOI_NAME, name.as_mut_ptr().cast(), size, std::ptr::null_mut())
        };
        (ok != 0).then_some(name)
    };
    // SAFETY: only asks. The first handle is ours to close, the second is not.
    unsafe {
        let shown = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if shown.is_null() {
            return false;
        }
        let same = name(shown) == name(GetThreadDesktop(GetCurrentThreadId()));
        CloseDesktop(shown);
        same
    }
}

/// A game, a film or a presentation has the whole screen.
pub fn full_screen() -> bool {
    let mut state = 0;
    // SAFETY: writes one number into `state`.
    let ok = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    ok && on_screen() && [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&state)
}

#[test]
fn sees_another_exe_once_it_is_whole_and_starts() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("app.exe");
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    // Ends at once with 0, whatever it is told.
    let good = windows.join("rundll32.exe");
    std::fs::write(&exe, "the one we run").unwrap();
    let mut w = Watch::new(exe.clone());
    assert!(!w.look() && !w.look(), "nothing new");
    std::fs::remove_file(&exe).unwrap();
    assert!(!w.look() && !w.look(), "gone is not new");
    std::fs::copy(&good, &exe).unwrap();
    assert!(!w.look(), "it may still be written");
    assert!(w.look());
    std::fs::write(&exe, "no program").unwrap();
    assert!(!w.look() && !w.look(), "it does not start");
}
