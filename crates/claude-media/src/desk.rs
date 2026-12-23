//! Programs on a desktop nobody sees. Windows gives the focus, the mouse and the keyboard only to the desktop in use, so
//! nothing here can take them from the user.
//!
//! A thread sees only the windows of its own desktop. So a helper process ([`helper`]) lives there, starts the programs
//! and answers one JSON line with one JSON line. [`Desk`] is our end of it.

mod helper;
mod input;
mod shot;

pub use helper::helper;

use claude_link::{Family, Job};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader, Write, pipe},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation},
        System::{
            StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK},
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
                TerminateProcess, WaitForSingleObject,
            },
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// Longer than any call takes, even with programs that hang.
const PATIENCE: Duration = Duration::from_secs(60);

struct Desktop(HDESK);

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it once.
        let _ = unsafe { CloseDesktop(self.0) };
    }
}

/// When it is dropped, all programs on it end.
pub struct Desk {
    to: File,
    answers: Receiver<String>,
    process: OwnedHandle,
    family: Family,
    // In this order: the job ends what is left, then the desktop goes.
    _job: Job,
    _desktop: Desktop,
}

impl Desk {
    /// `helper` is a program that runs [`helper`] when started with `--desk-helper`.
    pub fn open(helper: &Path) -> Result<Desk, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("claude-hud-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let failed = |e: &dyn std::fmt::Display| format!("the hidden desktop does not start: {e}");
        // SAFETY: the name outlives the call.
        let desktop = unsafe {
            CreateDesktopW(&HSTRING::from(&name), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)
        };
        let desktop = Desktop(desktop.map_err(|e| failed(&e))?);

        let (its_in, to) = pipe().map_err(|e| failed(&e))?;
        let (from, its_out) = pipe().map_err(|e| failed(&e))?;
        let (its_in, its_out) = (OwnedHandle::from(its_in), OwnedHandle::from(its_out));
        let mut command: Vec<u16> = format!("\"{}\" --desk-helper\0", helper.display()).encode_utf16().collect();
        let mut place: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(place.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: HANDLE(its_in.as_raw_handle()),
            hStdOutput: HANDLE(its_out.as_raw_handle()),
            ..Default::default()
        };
        let mut started = PROCESS_INFORMATION::default();
        // SAFETY: all buffers live until the calls return; the two new handles get an owner at once.
        let process = unsafe {
            for h in [start.hStdInput, start.hStdOutput] {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).map_err(|e| failed(&e))?;
            }
            let text = Some(PWSTR(command.as_mut_ptr()));
            CreateProcessW(None, text, None, None, true, CREATE_NO_WINDOW, None, None, &start, &mut started)
                .map_err(|e| failed(&e))?;
            drop(OwnedHandle::from_raw_handle(started.hThread.0));
            OwnedHandle::from_raw_handle(started.hProcess.0)
        };
        let job = match Job::around(&process) {
            Ok(job) => job,
            Err(e) => {
                end(&process);
                return Err(failed(&e));
            }
        };
        let (send, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines() {
                if line.is_err() || send.send(line.unwrap_or_default()).is_err() {
                    break;
                }
            }
        });
        let to = File::from(OwnedHandle::from(to));
        Ok(Desk { to, answers, process, family: Family::default(), _job: job, _desktop: desktop })
    }

    /// The result of a tool, as MCP wants it. An error means that the desk is of no use any more.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        let gone = "the hidden desktop stopped answering, its programs were ended";
        writeln!(self.to, "{}", json!({"tool": tool, "arguments": arguments})).map_err(|_| gone)?;
        let answer = self.answers.recv_timeout(PATIENCE).map_err(|_| gone)?;
        self.family.update(&self.process);
        serde_json::from_str(&answer).map_err(|_| gone.into())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.family.update(&self.process);
        end(&self.process);
        self.family.kill(&self.process);
    }
}

fn end(process: &OwnedHandle) {
    let h = HANDLE(process.as_raw_handle());
    // SAFETY: the handle is ours and open.
    unsafe {
        let _ = TerminateProcess(h, 1);
        WaitForSingleObject(h, 2000);
    }
}
