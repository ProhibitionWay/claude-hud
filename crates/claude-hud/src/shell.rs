//! `!command`: runs a command for the owner; Claude gets the result with the next message, written as the terminal does it.

use claude_link::Family;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Characters of each stream that Claude gets: a whole build log would fill its context.
const MOST: usize = 20_000;
/// Bytes kept while it runs.
const KEPT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub out: String,
    pub err: String,
    pub failed: bool,
}

/// PowerShell 7 if it is installed, else the one that comes with Windows.
pub fn powershell() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // The Store build is an app alias: it can be started, but `is_file` says no.
    let pwsh = std::env::split_paths(&path).map(|d| d.join("pwsh.exe")).find(|p| p.symlink_metadata().is_ok());
    pwsh.unwrap_or_else(|| "powershell.exe".into())
}

/// So often a shell that Windows does not start is tried again, and after this time.
pub const TRIES: u8 = 10;
pub const AGAIN: Duration = Duration::from_millis(300);

/// Windows now and then refuses to start the PowerShell of the Store for a moment: "The file cannot be accessed by the
/// system" (1920). From the keeper only the text of the error comes.
pub fn passes(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(1920) || e.to_string().contains("(os error 1920)")
}

/// Runs it to its end, or until `stop` is set: then everything it started ends too.
pub fn run(command: &str, cwd: &Path, stop: &AtomicBool) -> Output {
    let script = format!("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n{command}");
    let mut shell = Command::new(powershell());
    shell
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script])
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = shell.spawn();
    for _ in 0..TRIES {
        if !child.as_ref().is_err_and(passes) || stop.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(AGAIN);
        child = shell.spawn();
    }
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return Output { err: format!("PowerShell did not start: {e}"), failed: true, ..Output::default() },
    };
    let readers = [child.stdout.take().map(collect), child.stderr.take().map(collect)];
    let mut family = Family::default();
    let mut looked = Instant::now();
    let (mut failed, mut stopped) = (false, false);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                failed |= !status.success();
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        if stop.load(Ordering::Relaxed) {
            family.update(&child);
            let _ = child.kill();
            let _ = child.wait();
            family.kill(&child);
            (failed, stopped) = (true, true);
            break;
        }
        if looked.elapsed() > Duration::from_millis(500) {
            family.update(&child);
            looked = Instant::now();
        }
        thread::sleep(Duration::from_millis(20));
    }
    // A program it left running can hold the pipes open for ever: take what is there.
    let end = Instant::now() + Duration::from_millis(500);
    let [out, err] = readers.map(|r| {
        let Some((text, done)) = r else { return String::new() };
        while !done.load(Ordering::Acquire) && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        let text = text.lock().map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
        shorten(text.trim_end())
    });
    let err = if stopped { format!("{err}\n[Stopped by the user]").trim().to_owned() } else { err };
    Output { out, err, failed }
}

type Collected = (Arc<Mutex<Vec<u8>>>, Arc<AtomicBool>);

fn collect(mut from: impl Read + Send + 'static) -> Collected {
    let (text, done) = Collected::default();
    let (into, end) = (text.clone(), done.clone());
    thread::spawn(move || {
        let mut part = [0; 8192];
        while let Ok(n @ 1..) = from.read(&mut part) {
            if let Ok(mut t) = into.lock()
                && t.len() < KEPT
            {
                t.extend_from_slice(&part[..n]);
            }
        }
        end.store(true, Ordering::Release);
    });
    (text, done)
}

/// Keeps the start and, more of it, the end: that is where errors stand.
fn shorten(text: &str) -> String {
    let count = text.chars().count();
    if count <= MOST {
        return text.replace("\r\n", "\n");
    }
    let start: String = text.chars().take(MOST / 4).collect();
    let end: String = text.chars().skip(count - MOST * 3 / 4).collect();
    format!("{start}\n[{} characters left out]\n{end}", count - MOST).replace("\r\n", "\n")
}

pub fn written(command: &str, o: &Output) -> String {
    let (out, err) = (&o.out, &o.err);
    format!("<bash-input>{command}</bash-input><bash-stdout>{out}</bash-stdout><bash-stderr>{err}</bash-stderr>")
}

/// The command and its output, whichever of the two is there: the terminal saves them as two messages.
pub fn read(text: &str) -> Option<(Option<String>, Output)> {
    let part = |tag: &str| {
        let rest = text.split_once(&format!("<{tag}>"))?.1;
        Some(rest.rsplit_once(&format!("</{tag}>"))?.0.trim().to_owned())
    };
    let start = text.trim_start();
    if !start.starts_with("<bash-input>") && !start.starts_with("<bash-stdout>") {
        return None;
    }
    let out = part("bash-stdout").unwrap_or_default();
    Some((part("bash-input"), Output { out, err: part("bash-stderr").unwrap_or_default(), failed: false }))
}
