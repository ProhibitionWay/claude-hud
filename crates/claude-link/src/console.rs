//! Programs in a pseudoconsole, for the terminals of the app. The keeper has them, so that they outlive the window.

use crate::{
    job::{allow_ctrl_c, youngest},
    pipe::wide,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
        Pipes::CreatePipe,
        Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            INFINITE, InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

/// Of what a program has written this much is kept at least, and twice as much at most.
const PAST: usize = 2 * 1024 * 1024;

/// Columns and lines.
pub type Size = (u16, u16);

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// All of it; empty: the one of the process that starts it.
    pub env: Vec<(String, String)>,
    pub size: Size,
}

impl Program {
    pub(crate) fn written(&self) -> Value {
        json!({"exe": self.exe, "args": self.args, "cwd": self.cwd, "env": self.env, "size": self.size})
    }

    pub(crate) fn read(v: &Value) -> Program {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let size = |i: usize| v["size"][i].as_u64().unwrap_or(80) as u16;
        Program {
            exe: text(&v["exe"]).into(),
            args: v["args"].as_array().into_iter().flatten().map(text).collect(),
            cwd: text(&v["cwd"]).into(),
            env: read_env(&v["env"]),
            size: (size(0), size(1)),
        }
    }
}

pub(crate) fn read_env(v: &Value) -> Vec<(String, String)> {
    let one = |v: &Value| Some((v[0].as_str()?.to_owned(), v[1].as_str()?.to_owned()));
    v.as_array().into_iter().flatten().filter_map(one).collect()
}

/// Ours, for a program that the keeper starts: the keeper may be from last week, and `PATH` has changed since.
pub(crate) fn our_env() -> Vec<(String, String)> {
    std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect()
}

/// A piece of what goes over the pipe: its kind, its length, its bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// From the program, or for it.
    Bytes(Vec<u8>),
    Size(Size),
    /// All that was before is told.
    Ready,
    /// The program has ended, or has to.
    End,
    /// What the app wants to know when it is back.
    About(Value),
}

impl Piece {
    pub(crate) fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let (kind, bytes) = match self {
            Piece::Bytes(b) => (0, b.clone()),
            Piece::Size((c, l)) => (1, [c.to_le_bytes(), l.to_le_bytes()].concat()),
            Piece::Ready => (2, Vec::new()),
            Piece::End => (3, Vec::new()),
            Piece::About(v) => (4, v.to_string().into_bytes()),
        };
        let mut all = vec![kind];
        all.extend((bytes.len() as u32).to_le_bytes());
        all.extend(bytes);
        to.write_all(&all)
    }

    pub(crate) fn read(from: &mut impl Read) -> io::Result<Piece> {
        let mut head = [0; 5];
        from.read_exact(&mut head)?;
        let mut bytes = vec![0; u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize];
        from.read_exact(&mut bytes)?;
        match (head[0], bytes.as_slice()) {
            (0, _) => Ok(Piece::Bytes(bytes)),
            (1, [a, b, c, d]) => Ok(Piece::Size((u16::from_le_bytes([*a, *b]), u16::from_le_bytes([*c, *d])))),
            (2, _) => Ok(Piece::Ready),
            (3, _) => Ok(Piece::End),
            (4, _) => Ok(Piece::About(serde_json::from_slice(&bytes)?)),
            _ => Err(io::Error::other("an unknown piece")),
        }
    }
}

/// What a program has written, to be shown again in another window.
pub(crate) struct Past {
    bytes: Vec<u8>,
    /// From this place in `bytes` on the window had this size. The first is at 0.
    sizes: Vec<(usize, Size)>,
    /// Modes of the terminal, set in what was thrown away.
    modes: BTreeMap<String, bool>,
}

impl Past {
    pub fn new(size: Size) -> Past {
        Past { bytes: Vec::new(), sizes: vec![(0, size)], modes: BTreeMap::new() }
    }

    pub fn resize(&mut self, size: Size) {
        self.sizes.push((self.bytes.len(), size));
    }

    pub fn add(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
        if self.bytes.len() > 2 * PAST {
            // At the end of a line, so not within a sequence.
            let from = self.bytes.len() - PAST;
            let end = self.bytes[from..].iter().position(|b| *b == b'\n').map_or(from, |i| from + i + 1);
            self.modes.extend(modes(&self.bytes[..end]));
            self.bytes.drain(..end);
            let now = self.sizes.iter().rposition(|s| s.0 <= end).unwrap_or_default();
            self.sizes.drain(..now);
            self.sizes.iter_mut().for_each(|s| s.0 = s.0.saturating_sub(end));
        }
    }

    pub fn told(&self) -> Vec<Piece> {
        let set = |(mode, on): (&String, &bool)| format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' });
        let modes: String = self.modes.iter().map(set).collect();
        let mut all = Vec::new();
        for (i, (from, size)) in self.sizes.iter().enumerate() {
            all.push(Piece::Size(*size));
            if i == 0 {
                all.push(Piece::Bytes(modes.clone().into_bytes()));
            }
            let to = self.sizes.get(i + 1).map_or(self.bytes.len(), |next| next.0);
            all.extend(self.bytes[*from..to].chunks(64 * 1024).map(|b| Piece::Bytes(b.to_vec())));
        }
        all.push(Piece::Ready);
        all
    }
}

/// `ESC [ ? 1049 ; 25 h` sets two modes, with `l` it takes them back.
fn modes(bytes: &[u8]) -> BTreeMap<String, bool> {
    let mut all = BTreeMap::new();
    for part in String::from_utf8_lossy(bytes).split("\x1b[?").skip(1) {
        let end = part.find(|c: char| !c.is_ascii_digit() && c != ';').unwrap_or(part.len());
        let on = match part[end..].chars().next() {
            Some('h') => true,
            Some('l') => false,
            _ => continue,
        };
        all.extend(part[..end].split(';').map(|m| (m.to_owned(), on)));
    }
    all
}

/// A program hears that its console closes only once it is connected to it. One that was just created missed that and ran on
/// without a console, so a close waits until the last one is this old.
const SETTLED: Duration = Duration::from_millis(500);

/// Closing it ends the program and whatever else is in the console. The second is the program, once it runs.
struct Handle(Mutex<Option<HPCON>>, OnceLock<OwnedHandle>);

impl Handle {
    fn with(&self, f: impl FnOnce(&mut Option<HPCON>)) {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Not for long: something may start one program after the other.
    fn settle(&self) {
        let end = Instant::now() + 2 * SETTLED;
        while let Some(age) = self.1.get().and_then(youngest)
            && age < SETTLED
            && Instant::now() < end
        {
            thread::sleep((SETTLED - age).min(end - Instant::now()));
        }
    }

    fn close(&self) {
        let mut handle = None;
        self.with(|h| handle = h.take());
        if let Some(h) = handle {
            self.settle();
            // SAFETY: it was taken out, so nobody uses or closes it again.
            unsafe { ClosePseudoConsole(h) };
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) struct Console {
    handle: Arc<Handle>,
    input: Sender<Vec<u8>>,
    pub pid: u32,
}

impl Console {
    /// Its output has to be read until it ends, else the program stands still.
    pub fn start(p: &Program) -> io::Result<(Console, File)> {
        allow_ctrl_c();
        let (their_input, mut input) = pipe()?;
        let (output, their_output) = pipe()?;
        let mut handle: HPCON = 0;
        // SAFETY: the handles are open, and `handle` outlives the call.
        let made = unsafe {
            CreatePseudoConsole(
                coord(p.size),
                their_input.as_raw_handle(),
                their_output.as_raw_handle(),
                0,
                &raw mut handle,
            )
        };
        if made < 0 {
            return Err(io::Error::from_raw_os_error(made));
        }
        let handle = Arc::new(Handle(Mutex::new(Some(handle)), OnceLock::new()));
        let (process, pid) = handle_in(&handle, p)?;
        let _ = handle.1.set(process.try_clone()?);
        drop((their_input, their_output));

        // The console does not end with its program.
        let console = handle.clone();
        thread::spawn(move || {
            // SAFETY: the handle is ours until the thread ends.
            unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
            console.close();
        });
        let (tx, rx) = channel::<Vec<u8>>();
        thread::spawn(move || {
            while let Ok(bytes) = rx.recv() {
                if input.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        Ok((Console { handle, input: tx, pid }, output))
    }

    pub fn send(&self, bytes: Vec<u8>) {
        let _ = self.input.send(bytes);
    }

    pub fn resize(&self, size: Size) {
        self.handle.with(|h| {
            if let Some(h) = h {
                // SAFETY: it is open as long as it is in there, and the lock keeps it so.
                unsafe { ResizePseudoConsole(*h, coord(size)) };
            }
        });
    }

    pub fn close(&self) {
        self.handle.close();
    }
}

fn coord(size: Size) -> COORD {
    COORD { X: size.0.clamp(1, 1000) as i16, Y: size.1.clamp(1, 1000) as i16 }
}

/// The reading end and the writing end.
fn pipe() -> io::Result<(File, File)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: both pointers are to variables of ours; the new handles belong to nobody else.
    unsafe {
        if CreatePipe(&raw mut read, &raw mut write, null(), 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
    }
}

/// Starts the program in the console.
fn handle_in(console: &Handle, p: &Program) -> io::Result<(OwnedHandle, u32)> {
    let mut line = wide(&command_line(p));
    let cwd = wide(&p.cwd.to_string_lossy());
    let env: Vec<u16> = p.env.iter().flat_map(|(k, v)| wide(&format!("{k}={v}"))).chain([0]).collect();
    let env_flag = if p.env.is_empty() { 0 } else { CREATE_UNICODE_ENVIRONMENT };
    let mut result = Err(io::Error::other("the console is closed"));
    console.with(|h| {
        let Some(h) = *h else { return };
        // SAFETY: the list lies in `room`, which has the size Windows asked for and outlives its use; all texts end with 0.
        result = unsafe {
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size);
            let mut room = vec![0u64; size.div_ceil(8)];
            let list = room.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(list, 1, 0, &raw mut size) == 0 {
                result = Err(io::Error::last_os_error());
                return;
            }
            let mut start: STARTUPINFOEXW = std::mem::zeroed();
            start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // With no handles given: else it would get ours instead of the console's.
            start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            start.lpAttributeList = list;
            let mut made: PROCESS_INFORMATION = std::mem::zeroed();
            let attribute = PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize;
            let ok = UpdateProcThreadAttribute(list, 0, attribute, h as _, size_of::<HPCON>(), null_mut(), null()) != 0
                && CreateProcessW(
                    null(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | env_flag,
                    if env_flag == 0 { null() } else { env.as_ptr().cast() },
                    cwd.as_ptr(),
                    (&raw const start).cast(),
                    &raw mut made,
                ) != 0;
            let failed = io::Error::last_os_error();
            DeleteProcThreadAttributeList(list);
            if ok {
                drop(OwnedHandle::from_raw_handle(made.hThread));
                Ok((OwnedHandle::from_raw_handle(made.hProcess), made.dwProcessId))
            } else {
                Err(failed)
            }
        };
    });
    result
}

/// As programs take it apart again: a backslash counts only before a quote.
fn command_line(p: &Program) -> String {
    let mut line = format!("\"{}\"", p.exe.display());
    for a in &p.args {
        line.push(' ');
        if !a.is_empty() && !a.contains([' ', '\t', '\n', '"']) {
            line.push_str(a);
            continue;
        }
        line.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => line.extend(std::iter::repeat_n('\\', slashes + 1)),
                _ => {}
            }
            if c != '\\' {
                slashes = 0;
            }
            line.push(c);
        }
        line.extend(std::iter::repeat_n('\\', slashes));
        line.push('"');
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_arrive_as_they_were() {
        let args = ["-NoLogo", "", "two words", r#"{"a": "b c"}"#, r"C:\with space\", r#"\"x"#];
        let p = Program { exe: "a b.exe".into(), args: args.map(str::to_owned).into(), ..Program::default() };
        let want = r#""a b.exe" -NoLogo "" "two words" "{\"a\": \"b c\"}" "C:\with space\\" "\\\"x""#;
        assert_eq!(command_line(&p), want);
    }

    #[test]
    fn old_output_goes_but_not_its_modes_and_sizes() {
        let mut past = Past::new((80, 24));
        past.add(b"\x1b[?1049;25h\x1b[?25l start\r\n");
        past.resize((100, 30));
        for _ in 0..2 * PAST / 10 + 10 {
            past.add(b"12345678\r\n");
        }
        past.resize((90, 20));
        past.add(b"end");
        assert!(past.bytes.len() <= 2 * PAST);
        let told = past.told();
        assert_eq!(told[..2], [Piece::Size((100, 30)), Piece::Bytes(b"\x1b[?1049h\x1b[?25l".to_vec())]);
        assert_eq!(told[told.len() - 3..], [Piece::Size((90, 20)), Piece::Bytes(b"end".to_vec()), Piece::Ready]);
        let mut wire = Vec::new();
        told.iter().for_each(|p| p.write(&mut wire).unwrap());
        let mut from = wire.as_slice();
        assert!(told.iter().all(|p| Piece::read(&mut from).unwrap() == *p));
    }

    /// Each of these is closed while `ping` is being created. Without the wait about one in six ran on.
    #[test]
    fn a_program_that_just_starts_ends_with_its_console() {
        let one = |n: u64| {
            let p = Program { exe: "cmd.exe".into(), cwd: std::env::temp_dir(), size: (80, 24), ..Program::default() };
            let (console, mut output) = Console::start(&p).unwrap();
            thread::spawn(move || {
                let mut room = [0; 4096];
                while let Ok(1..) = output.read(&mut room) {}
            });
            console.send(b"ping -t 127.0.0.1\r".to_vec());
            let end = Instant::now() + Duration::from_secs(20);
            let mut started = Vec::new();
            while started.is_empty() {
                assert!(Instant::now() < end, "ping did not start");
                started = crate::children(console.pid);
            }
            thread::sleep(Duration::from_millis(n % 8));
            console.close();
            while started.iter().any(|pid| crate::is_running(*pid)) {
                assert!(Instant::now() < end, "it runs on");
                thread::sleep(Duration::from_millis(20));
            }
        };
        thread::scope(|s| (0..16).for_each(|n| drop(s.spawn(move || one(n)))));
    }
}
