//! The app's side of the keeper.

use crate::{
    Event, Options, Session,
    console::{Piece, Program, our_env},
    keeper, pipe,
    session::CREATE_NO_WINDOW,
    tray::Click,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    hash::{DefaultHasher, Hasher},
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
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
    /// It has admin rights.
    pub admin: bool,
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
            admin: false,
            app: v["app"].as_u64().unwrap_or_default(),
            pid: v["pid"].as_u64().unwrap_or_default() as u32,
        }
    }
}

/// A program in a terminal that the keeper has.
#[derive(Debug, Clone, Default)]
pub struct KeptConsole {
    pub key: String,
    pub about: Value,
    pub cwd: PathBuf,
    pub taken: bool,
    /// It has admin rights.
    pub admin: bool,
    pub pid: u32,
}

impl KeptConsole {
    fn read(v: &Value) -> KeptConsole {
        KeptConsole {
            key: v["key"].as_str().unwrap_or_default().to_owned(),
            about: v["about"].clone(),
            cwd: v["cwd"].as_str().unwrap_or_default().into(),
            taken: v["taken"] == true,
            admin: false,
            pid: v["pid"].as_u64().unwrap_or_default() as u32,
        }
    }
}

/// The way to such a program. Dropping it leaves the program to the keeper.
pub struct Screen {
    pub pid: u32,
    out: Sender<Option<Piece>>,
    writer: Option<JoinHandle<()>>,
}

impl Screen {
    /// For others who have something to say to the program.
    pub fn sender(&self) -> impl Fn(Vec<u8>) + Clone + Send + Sync + 'static {
        let out = self.out.clone();
        move |bytes| drop(out.send(Some(Piece::Bytes(bytes))))
    }

    pub fn send(&self, piece: Piece) {
        let _ = self.out.send(Some(piece));
    }

    /// Ends the program and all that is in its console.
    pub fn close(self) {
        self.send(Piece::End);
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // All has to be on its way, because the app may end right after this.
        let _ = self.out.send(None);
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

/// Where the keeper is, and how to start it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Host {
    pub pipe: String,
    /// Started as `exe --keep <pipe>`.
    pub exe: PathBuf,
    /// It has admin rights, see `admin.rs`. Then only [`Host::raise`] starts it.
    pub admin: bool,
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
        // Not the unfinished one of an app that starts at the same time.
        let is_exe = |f: &PathBuf| f.extension().is_some_and(|e| e == "exe");
        for old in fs::read_dir(&dir)?.flatten().map(|f| f.path()).filter(|f| *f != exe && is_exe(f)) {
            let _ = fs::remove_file(old);
        }
        let there = || fs::metadata(&exe).is_ok_and(|m| m.len() == bytes.len() as u64);
        if !there() {
            let new = dir.join(format!("{}.new", std::process::id()));
            fs::write(&new, &bytes)?;
            if let Err(e) = fs::rename(&new, &exe) {
                let _ = fs::remove_file(&new);
                // The other one was faster, and it runs already.
                if !there() {
                    return Err(e);
                }
            }
        }
        Ok(Host { pipe: format!(r"\\.\pipe\claude-hud-keeper-{}", pipe::user()?), exe, admin: false })
    }

    fn connect(&self) -> io::Result<File> {
        if let Ok(to) = pipe::connect(&self.pipe) {
            return Ok(to);
        }
        if self.admin {
            return Err(io::Error::other("The part with admin rights has ended. Close the project and open it again"));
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
        self.all("list").iter().map(|v| Kept { admin: self.admin, ..Kept::read(v) }).collect()
    }

    /// The programs in terminals it holds. Does not start it.
    pub fn consoles(&self) -> Vec<KeptConsole> {
        self.all("consoles").iter().map(|v| KeptConsole { admin: self.admin, ..KeptConsole::read(v) }).collect()
    }

    fn all(&self, what: &str) -> Vec<Value> {
        let ask = || {
            let mut to = pipe::connect(&self.pipe)?;
            writeln!(to, "{}", json!({"do": what}))?;
            answer(&mut BufReader::new(to))
        };
        ask().ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
    }

    /// Tells the keeper that the app is open, until our process ends or `on` is false, and how to open it again with `args`.
    /// `look`: that of the app; the icon by the clock follows it. `clicked`: what the owner chose on that icon.
    pub fn here(
        &self,
        exe: PathBuf,
        args: Vec<String>,
        on: Arc<AtomicBool>,
        look: Arc<Mutex<&'static str>>,
        mut clicked: impl FnMut(Click) + Send + 'static,
    ) {
        let host = self.clone();
        thread::spawn(move || {
            let look = || *look.lock().unwrap_or_else(PoisonError::into_inner);
            while on.load(Ordering::Relaxed) {
                let mut told = look();
                let said = host.connect().and_then(|mut to| {
                    writeln!(
                        to,
                        "{}",
                        json!({"do": "here", "exe": exe, "args": args, "env": our_env(), "look": told})
                    )?;
                    let mut from = BufReader::new(to);
                    answer(&mut from).map(|v| (v, from))
                });
                if let Ok((v, from)) = said {
                    // One of an older version doesn't know this.
                    if v["here"] != true {
                        return;
                    }
                    // It says something about twice a second.
                    for line in from.lines().map_while(Result::ok).take_while(|_| on.load(Ordering::Relaxed)) {
                        let v: Value = serde_json::from_str(&line).unwrap_or_default();
                        let now = look();
                        // On its own connection: this one waits for the keeper, and would keep us from writing. One of an
                        // older version refuses, which is an answer too.
                        if now != told && host.tell_look(now).is_ok() {
                            told = now;
                        }
                        if let Some(folder) = v["show"].as_str() {
                            clicked(Click::Open(Some(folder).filter(|f| !f.is_empty()).map(PathBuf::from)));
                        }
                        if v["quit"] == true {
                            clicked(Click::Quit);
                        }
                    }
                }
                // It has ended. The next one shows the icon again.
                thread::sleep(Duration::from_secs(2));
            }
        });
    }

    fn tell_look(&self, look: &str) -> io::Result<Value> {
        let mut to = pipe::connect(&self.pipe)?;
        writeln!(to, "{}", json!({"do": "look", "look": look}))?;
        answer(&mut BufReader::new(to))
    }

    /// Ends what no window has. The threads end once Claude has.
    pub fn end_rest(&self) -> Vec<JoinHandle<()>> {
        let (mut seen, mut ending) = (HashSet::new(), Vec::new());
        // What a window has let go of just now still counts as taken until the keeper notices. What another app has stays so.
        let end = Instant::now() + Duration::from_millis(500);
        loop {
            let (consoles, chats) = (self.consoles(), self.list());
            let mut taken = false;
            for k in consoles.into_iter().filter(|k| !seen.contains(&k.key)).collect::<Vec<_>>() {
                if k.taken {
                    taken = true;
                } else if let Ok((screen, _)) = self.attach_console(&k.key) {
                    screen.close();
                    seen.insert(k.key);
                }
            }
            for k in chats.into_iter().filter(|k| !seen.contains(&k.key)).collect::<Vec<_>>() {
                if k.taken {
                    taken = true;
                    continue;
                }
                seen.insert(k.key.clone());
                let host = self.clone();
                ending.push(thread::spawn(move || {
                    if let Ok((session, _, _)) = host.attach(&k.key) {
                        session.close(Duration::from_secs(5));
                    }
                }));
            }
            if !taken || Instant::now() >= end {
                return ending;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Starts a program in a console that outlives us. `env` comes on top of ours.
    pub fn start_console(&self, key: &str, p: &Program, about: &Value) -> io::Result<(Screen, Receiver<Piece>)> {
        let mut env = our_env();
        env.retain(|(k, _)| !p.env.iter().any(|(new, _)| new.eq_ignore_ascii_case(k)));
        env.extend(p.env.iter().cloned());
        let program = Program { env, ..p.clone() }.written();
        self.screen(&json!({"do": "start_console", "key": key, "program": program, "about": about}))
    }

    /// All that is on its screen comes first, then [`Piece::Ready`].
    pub fn attach_console(&self, key: &str) -> io::Result<(Screen, Receiver<Piece>)> {
        self.screen(&json!({"do": "attach_console", "key": key}))
    }

    fn screen(&self, ask: &Value) -> io::Result<(Screen, Receiver<Piece>)> {
        let (known, mut to) = self.ask(ask)?;
        let mut hear = self.connect()?;
        writeln!(hear, "{}", json!({"do": "listen_console", "key": known["key"], "app": known["app"]}))?;
        let (out, pieces) = channel::<Option<Piece>>();
        let writer = thread::spawn(move || {
            while let Ok(Some(piece)) = pieces.recv() {
                if piece.write(&mut to).is_err() {
                    break;
                }
            }
        });
        let (tx, rx) = channel();
        thread::spawn(move || {
            let mut hear = BufReader::new(hear);
            while let Ok(piece) = Piece::read(&mut hear) {
                if tx.send(piece).is_err() {
                    break;
                }
            }
        });
        let k = KeptConsole::read(&known);
        Ok((Screen { pid: k.pid, out, writer: Some(writer) }, rx))
    }

    /// Like [`Session::start`], but the conversation outlives us.
    pub fn start(&self, key: &str, o: &Options, about: &Value) -> io::Result<(Session, Receiver<Event>)> {
        let o = Options { env: if o.env.is_empty() { our_env() } else { o.env.clone() }, ..o.clone() };
        let ask = json!({"do": "start", "key": key, "options": keeper::write_options(&o), "about": about});
        self.open(&ask).map(|(s, e, _)| (s, e))
    }

    /// Goes on with one it holds. All that was said since its start comes first, then [`Event::CaughtUp`].
    pub fn attach(&self, key: &str) -> io::Result<(Session, Receiver<Event>, Kept)> {
        self.open(&json!({"do": "attach", "key": key}))
    }

    /// What it knows of the one asked for, and the connection to send on.
    fn ask(&self, ask: &Value) -> io::Result<(Value, File)> {
        let ask = || {
            let mut to = self.connect()?;
            writeln!(to, "{ask}")?;
            let mut from = BufReader::new(to);
            answer(&mut from).map(|known| (known, from.into_inner()))
        };
        // One that had nothing left to hold may end just while we connect; then a new one answers.
        let (known, to) = ask().or_else(|_| ask())?;
        match known["error"].as_str() {
            Some(e) => Err(io::Error::other(e.to_owned())),
            None => Ok((known, to)),
        }
    }

    fn open(&self, ask: &Value) -> io::Result<(Session, Receiver<Event>, Kept)> {
        let (known, mut to) = self.ask(ask)?;
        let kept = Kept::read(&known);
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
