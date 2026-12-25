//! Admin rights. Windows gives them to a whole program, so projects that need them have a keeper of their own with these rights
//! ([`Host::admin`]); the app itself stays without. Windows asks the owner before that keeper starts.

use crate::{
    Host,
    pipe::{self, wide},
};
use std::{
    io,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
    UI::{
        Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_HIDE,
    },
};

/// The end of the pipe's name of a keeper with admin rights.
const NAME: &str = "-admin";

/// The pipe of the keeper with admin rights beside the one with this pipe.
pub(crate) fn beside(pipe: &str) -> String {
    format!("{pipe}{NAME}")
}

/// The pipe of the keeper without them, if this one is of a keeper with admin rights.
pub(crate) fn without(pipe: &str) -> Option<&str> {
    pipe.strip_suffix(NAME)
}

/// Whether we have admin rights ourselves.
pub fn elevated() -> bool {
    let mut token: HANDLE = null_mut();
    let mut told = TOKEN_ELEVATION::default();
    let mut len = 0;
    // SAFETY: `told` has the size that is named, and the token is closed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return false;
        }
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, (&raw mut told).cast(), size, &raw mut len);
        CloseHandle(token);
        ok != 0 && told.TokenIsElevated != 0
    }
}

impl Host {
    /// The keeper with admin rights that belongs to this one. It starts only with [`Host::raise`].
    pub fn admin(&self) -> Host {
        Host { pipe: beside(&self.pipe), exe: self.exe.clone(), admin: true }
    }

    /// Whether it runs. Does not start it.
    pub fn runs(&self) -> bool {
        pipe::connect(&self.pipe).is_ok()
    }

    /// Has Windows ask the owner and starts it with admin rights. Waits for the answer. `window`: the one the question belongs to.
    /// An error is a sentence for the owner.
    pub fn raise(&self, window: isize) -> Result<(), String> {
        if self.runs() {
            return Ok(());
        }
        let (verb, exe) = (wide("runas"), wide(&self.exe.to_string_lossy()));
        let args = wide(&format!("--keep \"{}\"", self.pipe));
        // Not in a project: its folder could not be moved or deleted then.
        let folder = wide(&std::env::temp_dir().to_string_lossy());
        let mut start = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: window as HWND,
            lpVerb: verb.as_ptr(),
            lpFile: exe.as_ptr(),
            lpParameters: args.as_ptr(),
            lpDirectory: folder.as_ptr(),
            nShow: SW_HIDE,
            lpClass: null(),
            ..Default::default()
        };
        // SAFETY: the size is set as the API asks, and all strings outlive the call.
        if unsafe { ShellExecuteExW(&raw mut start) } == 0 {
            let e = io::Error::last_os_error();
            return Err(match e.raw_os_error() {
                Some(code) if code == ERROR_CANCELLED as i32 => "Admin rights were not allowed.".into(),
                _ => format!("Windows could not give admin rights: {e}"),
            });
        }
        let end = Instant::now() + Duration::from_secs(10);
        while !self.runs() {
            if Instant::now() > end {
                return Err(
                    "The part with admin rights did not answer. It has to run as the same Windows user as the app."
                        .into(),
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}
