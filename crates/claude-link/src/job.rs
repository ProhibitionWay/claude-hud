//! Ends processes without leaving any behind.
//!
//! [`Job`] is a Windows job object: when it is dropped (or our process dies in any way), everything in it is killed too.
//! That is not enough: the Microsoft Store build of PowerShell 7, which Claude uses for commands, was seen running
//! outside the job (2026-12-23). So a normal end also kills the [`Family`]. Only if our own process is killed
//! hard can such a command survive.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{io, mem::size_of, os::windows::io::AsRawHandle, ptr::null};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    GetProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
};

/// From 1601, where Windows counts from, to 1970, in seconds.
const EPOCH: u64 = 11_644_473_600;

pub struct Job(HANDLE);

// SAFETY: a job handle may be used and closed from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    /// Puts `child` (a process) and all it starts from now on into a new job.
    pub fn around(child: &impl AsRawHandle) -> io::Result<Job> {
        // SAFETY: plain Win32 calls; `info` outlives the call and its size is passed; the handle is owned by `Job`.
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(handle, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) == 0
                || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it once.
        unsafe { CloseHandle(self.0) };
    }
}

/// A process handle that closes itself.
struct Process(HANDLE);

// SAFETY: a process handle may be used and closed from any thread.
unsafe impl Send for Process {}
unsafe impl Sync for Process {}

impl Process {
    fn open(pid: u32) -> Option<Process> {
        Process::with(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, pid)
    }

    /// Only to ask about it.
    fn look(pid: u32) -> Option<Process> {
        Process::with(PROCESS_QUERY_LIMITED_INFORMATION, pid)
    }

    fn with(rights: u32, pid: u32) -> Option<Process> {
        // SAFETY: no pointers involved; the handle is owned by `Process`.
        let h = unsafe { OpenProcess(rights, 0, pid) };
        (!h.is_null()).then_some(Process(h))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it once.
        unsafe { CloseHandle(self.0) };
    }
}

fn created(process: HANDLE) -> Option<u64> {
    let mut t = [FILETIME::default(); 4];
    let [c, e, k, u] = &mut t;
    // SAFETY: four valid places to write to; a bad handle only makes the call fail.
    let ok = unsafe { GetProcessTimes(process, c, e, k, u) } != 0;
    ok.then(|| (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime))
}

/// (pid, parent pid) of every process.
fn all_processes() -> Vec<(u32, u32)> {
    entries().iter().map(|e| (e.th32ProcessID, e.th32ParentProcessID)).collect()
}

fn entries() -> Vec<PROCESSENTRY32W> {
    let mut found = Vec::new();
    // SAFETY: `entry` has its size set as the API asks; the snapshot handle is closed at the end.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push(entry);
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

/// A program that runs now.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Of its file: `cargo.exe`.
    pub name: String,
    /// The whole command, empty if Windows does not tell it.
    pub line: String,
    /// When it was started, in seconds since 1970.
    pub born: u64,
}

/// The programs with a name that is wanted.
pub fn programs(wanted: impl Fn(&str) -> bool) -> Vec<Program> {
    let all = entries().into_iter().filter_map(|e| {
        let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
        let name = String::from_utf16_lossy(&e.szExeFile[..len]);
        if !wanted(&name) {
            return None;
        }
        let process = Process::look(e.th32ProcessID);
        let born = process.as_ref().and_then(|p| created(p.0)).unwrap_or_default();
        let line = process.and_then(|p| command_line(p.0)).unwrap_or_default();
        Some(Program { name, line, born: (born / 10_000_000).saturating_sub(EPOCH) })
    });
    all.collect()
}

fn command_line(process: HANDLE) -> Option<String> {
    // The text stands behind a `UNICODE_STRING` in the same buffer. In steps of 8 bytes, as that needs it.
    let mut buffer = vec![0_u64; 1024];
    for _ in 0..3 {
        let size = (buffer.len() * 8) as u32;
        let mut needed = 0;
        // SAFETY: the buffer is as long as we say. Too short, it only says how much it needs.
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr().cast(),
                size,
                &mut needed,
            )
        };
        if status >= 0 {
            // SAFETY: Windows has filled it in, and the text it points to is in our buffer, which is still there.
            let text = unsafe {
                let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
                if text.Buffer.is_null() {
                    return None;
                }
                std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2)
            };
            return Some(String::from_utf16_lossy(text));
        }
        if needed <= size {
            return None;
        }
        buffer = vec![0; needed as usize / 8 + 64];
    }
    None
}

pub fn is_running(pid: u32) -> bool {
    all_processes().iter().any(|p| p.0 == pid)
}

/// Children inherit "ignore Ctrl+C" from us, and we may have it from whatever started us (seen when run from Claude's
/// shell). Programs in a terminal must react to it.
pub fn allow_ctrl_c() {
    // SAFETY: no handler is passed, so this only clears the flag of our own process.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0) };
}

/// The sound Windows has for messages, as the user has set it.
pub fn beep() {
    use windows_sys::Win32::{System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_ICONASTERISK};
    // SAFETY: takes no memory of ours; it only queues the sound.
    unsafe { MessageBeep(MB_ICONASTERISK) };
}

/// Hides the windows of this thread at once, for an end that takes a moment.
pub fn hide_windows() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{EnumThreadWindows, SW_HIDE, ShowWindow},
    };
    unsafe extern "system" fn hide(window: HWND, _: LPARAM) -> i32 {
        // SAFETY: Windows gives a window of our own thread.
        unsafe { ShowWindow(window, SW_HIDE) };
        1
    }
    // SAFETY: the callback matches the type and lives as long as the program.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(hide), 0) };
}

/// What `pid` started and still runs. A process older than `pid` only names it because the id was used again.
pub fn children(pid: u32) -> Vec<u32> {
    let born = |pid| Process::look(pid).and_then(|p| created(p.0));
    let parent = born(pid);
    let older = |child| matches!((born(child), parent), (Some(c), Some(p)) if c < p);
    all_processes().into_iter().filter(|p| p.1 == pid && !older(p.0)).map(|p| p.0).collect()
}

/// How long ago `root` or something below it started a process, the last one that still runs.
pub(crate) fn youngest(root: &impl AsRawHandle) -> Option<Duration> {
    let mut family = Family::default();
    family.update(root);
    let born = family.0.iter().map(|m| m.1).max()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()? + Duration::from_secs(EPOCH);
    // Counted in steps of 100 ns.
    Some(now.saturating_sub(Duration::from_nanos(born % 10_000_000 * 100) + Duration::from_secs(born / 10_000_000)))
}

/// Everything a process started, directly or not. Collect it while that process is alive: Claude runs PowerShell through a
/// `cmd` that dies together with Claude, and without `cmd` nothing links PowerShell to Claude any more.
///
/// Members stay listed after they end. Our open handles keep Windows from giving their ids to other processes.
#[derive(Default)]
pub struct Family(Vec<(u32, u64, Process)>);

impl Family {
    /// Adds what is running now. Windows never clears a parent id, so an old process can name a parent whose id was
    /// used again since: only a process that is younger than its parent counts as its child.
    pub fn update(&mut self, root: &impl AsRawHandle) {
        let Some(root_created) = created(root.as_raw_handle()) else {
            return;
        };
        // SAFETY: only asks; the handle was good a moment ago.
        let root_id = unsafe { GetProcessId(root.as_raw_handle()) };
        let all = all_processes();
        let mut parents = vec![(root_id, root_created)];
        parents.extend(self.0.iter().map(|(pid, born, _)| (*pid, *born)));
        let mut i = 0;
        while let Some(&(parent, parent_born)) = parents.get(i) {
            i += 1;
            for &(pid, _) in all.iter().filter(|(_, p)| *p == parent) {
                if pid != 0
                    && !parents.iter().any(|(known, _)| *known == pid)
                    && let Some(p) = Process::open(pid)
                    && let Some(born) = created(p.0)
                    && born >= parent_born
                {
                    parents.push((pid, born));
                    self.0.push((pid, born, p));
                }
            }
        }
    }

    /// Kills all members. `root` must have ended, so that it can't start more.
    pub fn kill(&mut self, root: &impl AsRawHandle) {
        // Again until nothing new turns up: a member can start something between the look and the kill.
        for _ in 0..5 {
            let before = self.0.len();
            for (_, _, p) in &self.0 {
                // SAFETY: a handle we opened with the right to terminate; on an ended process this only fails.
                unsafe { TerminateProcess(p.0, 1) };
            }
            self.update(root);
            if self.0.len() == before {
                return;
            }
        }
    }
}
