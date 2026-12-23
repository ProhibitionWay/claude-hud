//! The app's side of the keeper.

use crate::{Event, Options, Session, keeper, pipe, session::CREATE_NO_WINDOW};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hasher},
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// A connection to one conversation. Dropping it leaves the conversation to the keeper.
pub(crate) struct Link {
    pub pid: u32,
    out: Sender<Option<String>>,
    ended: Receiver<Option<i32>>,
}

impl Link {
    pub fn send(&self, v: &Value) {
        let _ = self.out.send(Some(v.to_string()));
    }

    pub fn close(self, wait: Duration) -> Option<i32> {
        self.send(&json!({"close": wait.as_millis() as u64}));
        self.ended.recv_timeout(wait + Duration::from_secs(5)).ok().flatten()
    }
}

/// A conversation the keeper has.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    pub key: String,
    /// What the app said about it last, or the keeper since.
    pub about: Value,
    pub options: Options,
    pub busy: bool,
    /// Another window has it.
    pub taken: bool,
    app: u64,
    pid: u32,
}

impl Kept {
    fn read(v: &Value) -> Kept {
        Kept {
            key: v["key"].as_str().unwrap_or_default().to_owned(),
            about: v["about"].clone(),
            options: keeper::read_options(&v["options"]),
            busy: v["busy"] == true,
            taken: v["taken"] == true,
            app: v["app"].as_u64().unwrap_or_default(),
            pid: v["pid"].as_u64().unwrap_or_default() as u32,
        }
    }
}

/// Where the keeper is, and how to start it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Host {
    pub pipe: String,
    /// Started as `exe --keep <pipe>`.
    pub exe: PathBuf,
}

impl Host {
    /// The keeper of this Windows user. It runs from a copy of our exe: a running one can't be replaced by an update.
    pub fn of_this_user() -> io::Result<Host> {
        let bytes = fs::read(std::env::current_exe()?)?;
        let mut hash = DefaultHasher::new();
        hash.write(&bytes);
        let home = std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("no LOCALAPPDATA"))?;
        let dir = PathBuf::from(home).join("claude-hud").join("keeper");
        fs::create_dir_all(&dir)?;
        let exe = dir.join(format!("claude-hud-keeper-{:016x}.exe", hash.finish()));
        // Copies nobody uses any more can go; a running one refuses.
        for old in fs::read_dir(&dir)?.flatten().map(|f| f.path()).filter(|f| *f != exe) {
            let _ = fs::remove_file(old);
        }
        if fs::metadata(&exe).map_or(0, |m| m.len()) != bytes.len() as u64 {
            let new = dir.join(format!("{}.new", std::process::id()));
            fs::write(&new, &bytes)?;
            fs::rename(&new, &exe)?;
        }
        Ok(Host { pipe: format!(r"\\.\pipe\claude-hud-keeper-{}", pipe::user()?), exe })
    }

    fn connect(&self) -> io::Result<File> {
        if let Ok(to) = pipe::connect(&self.pipe) {
            return Ok(to);
        }
        let start = |flags: u32| {
            let mut c = Command::new(&self.exe);
            // Not in a project: its folder could not be moved or deleted then.
            c.arg("--keep").arg(&self.pipe).current_dir(std::env::temp_dir()).creation_flags(flags);
            c.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            c.spawn()
        };
        // Whatever started the app may end all its children with it.
        start(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(CREATE_NO_WINDOW))?;
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match pipe::connect(&self.pipe) {
                Err(_) if Instant::now() < end => thread::sleep(Duration::from_millis(20)),
                done => return done,
            }
        }
    }

    /// The conversations it holds. Does not start it.
    pub fn list(&self) -> Vec<Kept> {
        let ask = || {
            let mut to = pipe::connect(&self.pipe)?;
            writeln!(to, "{}", json!({"do": "list"}))?;
            answer(&mut BufReader::new(to))
        };
        ask().ok().and_then(|v| Some(v.as_array()?.iter().map(Kept::read).collect())).unwrap_or_default()
    }

    /// Like [`Session::start`], but the conversation outlives us.
    pub fn start(&self, key: &str, o: &Options, about: &Value) -> io::Result<(Session, Receiver<Event>)> {
        let ask = json!({"do": "start", "key": key, "options": keeper::write_options(o), "about": about});
        self.open(&ask).map(|(s, e, _)| (s, e))
    }

    /// Goes on with one it holds. All that was said since its start comes first, then [`Event::CaughtUp`].
    pub fn attach(&self, key: &str) -> io::Result<(Session, Receiver<Event>, Kept)> {
        self.open(&json!({"do": "attach", "key": key}))
    }

    fn open(&self, ask: &Value) -> io::Result<(Session, Receiver<Event>, Kept)> {
        let ask = || {
            let mut to = self.connect()?;
            writeln!(to, "{ask}")?;
            let mut from = BufReader::new(to);
            answer(&mut from).map(|known| (known, from))
        };
        // One that had nothing left to hold may end just while we connect; then a new one answers.
        let (known, from) = ask().or_else(|_| ask())?;
        if let Some(e) = known["error"].as_str() {
            return Err(io::Error::other(e.to_owned()));
        }
        let kept = Kept::read(&known);
        let mut to = from.into_inner();
        let mut hear = self.connect()?;
        writeln!(hear, "{}", json!({"do": "listen", "key": kept.key, "app": kept.app}))?;

        let (out, lines) = channel::<Option<String>>();
        thread::spawn(move || {
            while let Ok(Some(line)) = lines.recv() {
                if writeln!(to, "{line}").is_err() {
                    break;
                }
            }
        });
        let (events, inbox) = channel();
        let (over, ended) = channel();
        thread::spawn(move || {
            let mut told = false;
            for line in BufReader::new(hear).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let event = if let Some(line) = v["line"].as_str() {
                    Event::parse(line)
                } else if let Some(busy) = v["caught_up"].as_bool() {
                    Event::CaughtUp { busy }
                } else if let Some(stderr) = v["ended"].as_str() {
                    let _ = over.send(v["code"].as_i64().map(|c| c as i32));
                    if std::mem::replace(&mut told, true) {
                        continue;
                    }
                    Event::Exited { stderr: stderr.to_owned() }
                } else {
                    continue;
                };
                let _ = events.send(event);
            }
            if !told {
                let _ = events.send(Event::Exited { stderr: "The keeper of the conversations has ended".into() });
            }
        });
        let link = Link { pid: kept.pid, out, ended };
        Ok((Session::kept(link, kept.app), inbox, kept))
    }
}

fn answer(from: &mut impl BufRead) -> io::Result<Value> {
    let mut line = String::new();
    from.read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}
