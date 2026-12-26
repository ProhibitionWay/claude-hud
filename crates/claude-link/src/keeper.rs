//! Holds conversations for the app, so that they outlive its window. See `docs/KEEPER.md`.
//!
//! Each conversation has a key. The app starts or takes one over with one connection, on which it sends from then on, and hears of it on a
//! second one. Once the first ends, for whatever reason, the conversation is alone and its [`Alone`] decides.

use crate::{
    Host, Options, admin,
    console::{Console, Past, Piece, Program, read_env},
    keep::{self, Keep},
    pipe,
    session::{CREATE_NO_WINDOW, Process, Raw},
    tray::{Click, Doing, Status},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_secs(1);
/// One of an older version does not know the question for its projects. Each one keeps it from its end for a while, so not often.
const LATER: Duration = Duration::from_secs(60);
/// So long the app may take to close: it gives Claude 5 seconds to end.
const LEAVES: Duration = Duration::from_secs(20);

/// What to do for a conversation that is alone.
#[derive(Debug, PartialEq)]
pub enum Order {
    /// A line for Claude.
    Send(Value),
    /// A new conversation takes over in a new process; this is its first line, if it doesn't wait.
    Restart(Option<Value>),
}

/// Decides for a conversation while no app is connected.
pub trait Alone: Send {
    /// One line of Claude. `None`: the process has ended.
    fn line(&mut self, line: Option<&str>) -> Vec<Order>;
    /// About once a second.
    fn tick(&mut self) -> Vec<Order>;
    /// What the app gets to know when it is back, in the shape it gave it to us.
    fn about(&self) -> Value;
}

/// A conversation that is left alone.
pub struct Left<'a> {
    pub options: &'a Options,
    pub about: &'a Value,
    pub lines: &'a [String],
    pub busy: bool,
}

pub type Decide = fn(&Left) -> Box<dyn Alone>;

struct Held {
    options: Options,
    /// What the app wants to know when it is back; we don't look into it.
    about: Value,
    process: Option<Process>,
    /// Counts the processes: what an old one still says is dropped.
    turn: u64,
    /// What Claude said since it was started, without what is over and what the app wants out of memory (`keep.rs`).
    lines: Vec<String>,
    /// Settings the app made after the start, for a process that takes over.
    setup: Vec<Value>,
    busy: bool,
    ended: Option<String>,
    /// The app that has it: the number of its connection, and once it listens the way to it.
    app: Option<(u64, Option<Sender<String>>)>,
    alone: Option<Box<dyn Alone>>,
}

type Shared = Arc<Mutex<Held>>;

/// A program in a terminal of the app.
struct Screen {
    about: Value,
    cwd: PathBuf,
    console: Console,
    past: Past,
    app: Option<(u64, Option<Sender<Piece>>)>,
}

struct Keeper {
    held: Mutex<BTreeMap<String, Shared>>,
    screens: Arc<Mutex<BTreeMap<String, Screen>>>,
    open: Mutex<(usize, u64, Instant)>,
    decide: Decide,
    /// The apps that are open, by the number of their connection.
    apps: Mutex<BTreeMap<u64, Sender<Value>>>,
    /// How to open the app: what the last one said about itself.
    launch: Mutex<Value>,
    /// The look of the app, also after it has closed.
    look: Mutex<String>,
    /// We have admin rights, and what we hold gets them: the pipe of the keeper without.
    without: Option<String>,
    /// What the keeper with admin rights holds, as long as it tells us.
    admins: Mutex<Vec<(PathBuf, Doing)>>,
    /// The owner has ended all: no reason to wait for more.
    quit: AtomicBool,
}

/// The app wants it to end with the window, however that goes.
fn ends(about: &Value) -> bool {
    about["ends"] == true
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs until there was nothing to hold and nobody connected for the time `idle`. An error: another keeper is there already.
pub fn keep(name: &str, decide: Decide, idle: Duration) -> io::Result<()> {
    // Nobody clicks.
    let (_never, clicks) = channel();
    keep_shown(name, decide, idle, &clicks, |_| {})
}

/// The same with an icon: `show` gets the news about once a second, `clicks` are those on it.
pub fn keep_shown(
    name: &str,
    decide: Decide,
    idle: Duration,
    clicks: &Receiver<Click>,
    mut show: impl FnMut(Status),
) -> io::Result<()> {
    let mut listener = pipe::Listener::bind(name)?;
    let open = Mutex::new((0, 0, Instant::now()));
    let k = Arc::new(Keeper {
        held: Mutex::default(),
        screens: Arc::default(),
        open,
        decide,
        apps: Mutex::default(),
        launch: Mutex::default(),
        look: Mutex::default(),
        without: admin::without(name).map(str::to_owned),
        admins: Mutex::default(),
        quit: AtomicBool::new(false),
    });
    // Until we return.
    let runs = Arc::new(());
    if k.without.is_none() {
        let (k, pipe, runs) = (k.clone(), admin::beside(name), Arc::downgrade(&runs));
        // We ask, not the one with the rights: it must not trust whoever has our pipe.
        thread::spawn(move || {
            while runs.strong_count() > 0 {
                let knows = follow_admin(&k, &pipe, &runs).unwrap_or(true);
                thread::sleep(if knows { TICK } else { LATER });
            }
        });
    }
    let (server, serves) = (k.clone(), Arc::downgrade(&runs));
    thread::spawn(move || {
        loop {
            let from = listener.accept();
            if serves.strong_count() == 0 {
                return;
            }
            match from {
                Ok(from) => {
                    let k = server.clone();
                    lock(&k.open).0 += 1;
                    thread::spawn(move || {
                        let _ = k.serve(from);
                        let mut open = lock(&k.open);
                        open.0 -= 1;
                        open.2 = Instant::now();
                    });
                }
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    });
    loop {
        match clicks.recv_timeout(TICK) {
            Ok(Click::Open(folder)) => k.open_app(folder),
            Ok(Click::Quit) => {
                let (k, pipe) = (k.clone(), name.to_owned());
                thread::spawn(move || k.end_all(pipe));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(TICK),
        }
        show(k.status());
        let all: Vec<Shared> = lock(&k.held).values().cloned().collect();
        for h in &all {
            let mut held = lock(h);
            if let Some(orders) = held.alone.as_mut().map(|a| a.tick()) {
                held.follow(h, orders);
            }
        }
        let empty = all.is_empty() && lock(&k.screens).is_empty();
        let open = lock(&k.open);
        if empty && open.0 == 0 && (open.2.elapsed() > idle || k.quit.load(Ordering::Relaxed)) {
            drop(runs);
            // Wakes the thread that listens, so that the name is free.
            let _ = pipe::connect(name);
            return Ok(());
        }
    }
}

/// Hears what the keeper with admin rights holds until it ends. Does not start it. `false`: it does not know the question.
fn follow_admin(k: &Keeper, pipe: &str, runs: &Weak<()>) -> io::Result<bool> {
    let mut to = pipe::connect(pipe)?;
    writeln!(to, "{}", json!({"do": "icon"}))?;
    let mut knows = false;
    // It says something about twice a second.
    for line in BufReader::new(to).lines().map_while(Result::ok).take_while(|_| runs.strong_count() > 0) {
        let v: Value = serde_json::from_str(&line).unwrap_or_default();
        let Some(all) = v["projects"].as_array() else { break };
        knows = true;
        let one = |p: &Value| Some((PathBuf::from(p["folder"].as_str()?), Doing::read(p["doing"].as_str()?)?));
        *lock(&k.admins) = all.iter().filter_map(one).collect();
    }
    lock(&k.admins).clear();
    Ok(knows)
}

impl Keeper {
    fn status(&self) -> Status {
        Status {
            open: !lock(&self.apps).is_empty(),
            look: lock(&self.look).clone(),
            projects: self.projects(),
            admin: self.without.is_some(),
            admins: lock(&self.admins).clone(),
            // Also when that one is too old to know of us: it runs on after an update, and two icons are worse.
            elsewhere: self.without.as_deref().is_some_and(pipe::there),
        }
    }

    /// Another keeper shows our projects for as long as this connection is.
    fn shown_elsewhere(&self, mut to: File) -> io::Result<()> {
        // It must not keep us from our end.
        lock(&self.open).0 -= 1;
        let gone = loop {
            let one = |(folder, doing): &(PathBuf, Doing)| json!({"folder": folder, "doing": doing.written()});
            let all: Vec<Value> = self.projects().iter().map(one).collect();
            if let Err(e) = writeln!(to, "{}", json!({"projects": all})) {
                break e;
            }
            thread::sleep(TICK / 2);
        };
        lock(&self.open).0 += 1;
        Err(gone)
    }

    fn projects(&self) -> Vec<(PathBuf, Doing)> {
        let mut projects: BTreeMap<PathBuf, Doing> = BTreeMap::new();
        let mut add = |folder: PathBuf, doing| {
            let now = projects.entry(folder).or_insert(doing);
            *now = doing.max(*now);
        };
        let all: Vec<Shared> = lock(&self.held).values().cloned().collect();
        for h in all {
            let held = lock(&h);
            // One that has ended only waits to be looked at.
            if held.ended.is_none() {
                add(held.options.cwd.clone(), held.doing());
            }
        }
        lock(&self.screens).values().for_each(|s| add(s.cwd.clone(), Doing::Terminal));
        projects.into_iter().collect()
    }

    /// Has the app close, then ends what we hold and what the keeper with admin rights does.
    fn end_all(&self, pipe: String) {
        lock(&self.apps).values().for_each(|to| drop(to.send(json!({"quit": true}))));
        // It ends its own conversations and saves what it has open.
        let end = Instant::now() + LEAVES;
        while !lock(&self.apps).is_empty() && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
        }
        // Like the app does it, so it also works with a keeper of another version. It never has to start one.
        let ours = Host { pipe, exe: PathBuf::new(), admin: self.without.is_some() };
        let other = self.without.is_none().then(|| ours.admin());
        let ending: Vec<_> = other.iter().chain([&ours]).flat_map(Host::end_rest).collect();
        for t in ending {
            let _ = t.join();
        }
        self.quit.store(true, Ordering::Relaxed);
    }

    /// Shows the app that is open, or starts it.
    fn open_app(&self, folder: Option<PathBuf>) {
        let folder = folder.map(|f| f.to_string_lossy().into_owned());
        let show = json!({"show": folder.as_deref().unwrap_or_default()});
        if lock(&self.apps).values().next_back().is_some_and(|to| to.send(show).is_ok()) {
            return;
        }
        let launch = lock(&self.launch).clone();
        let Some(exe) = launch["exe"].as_str() else { return };
        if self.without.is_some() {
            // The app itself must not get our rights. What the desktop starts has none; it takes no arguments for the app.
            let _ = Command::new("explorer.exe").arg(exe).spawn();
            return;
        }
        let mut c = Command::new(exe);
        c.args(launch["args"].as_array().into_iter().flatten().filter_map(Value::as_str)).args(folder);
        c.env_clear().envs(read_env(&launch["env"])).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW);
        let _ = c.spawn();
    }

    /// One of an older version does not say it.
    fn wear(&self, said: &Value) {
        *lock(&self.look) = said["look"].as_str().unwrap_or_default().to_owned();
    }

    /// An app is open for as long as this connection is.
    fn app_here(&self, mut to: File, launch: Value) -> io::Result<()> {
        writeln!(to, "{}", json!({"here": true}))?;
        self.wear(&launch);
        *lock(&self.launch) = launch;
        let (number, (tx, rx)) = (self.number(), channel());
        lock(&self.apps).insert(number, tx);
        // The empty ones show whether it is still there.
        let gone = loop {
            let say = match rx.recv_timeout(TICK / 2) {
                Ok(v) => v,
                Err(_) => json!({}),
            };
            if let Err(e) = writeln!(to, "{say}") {
                break e;
            }
        };
        lock(&self.apps).remove(&number);
        Err(gone)
    }

    fn serve(&self, mut to: File) -> io::Result<()> {
        let mut from = BufReader::new(to.try_clone()?);
        let mut line = String::new();
        from.read_line(&mut line)?;
        let v: Value = serde_json::from_str(&line)?;
        let key = v["key"].as_str().unwrap_or_default().to_owned();
        let find = || lock(&self.held).get(&key).cloned();
        match v["do"].as_str() {
            Some("here") => self.app_here(to, v),
            Some("look") => {
                self.wear(&v);
                writeln!(to, "{}", json!({"look": true}))
            }
            Some("icon") => self.shown_elsewhere(to),
            Some("list") => {
                let all: Vec<_> = lock(&self.held).iter().map(|(k, h)| (k.clone(), h.clone())).collect();
                let all: Vec<Value> = all.iter().map(|(k, h)| lock(h).known(k)).collect();
                writeln!(to, "{}", Value::from(all))
            }
            Some("start") => {
                let app = self.number();
                match Held::start(read_options(&v["options"]), v["about"].clone(), app) {
                    Ok(h) => {
                        // First: the app asks for it as soon as it has the answer.
                        lock(&self.held).insert(key.clone(), h.clone());
                        writeln!(to, "{}", with(lock(&h).known(&key), "app", app.into()))?;
                        self.hear(&key, &h, app, from);
                        Ok(())
                    }
                    Err(e) => writeln!(to, "{}", json!({"error": e.to_string()})),
                }
            }
            Some("attach") => {
                let Some(h) = find() else { return writeln!(to, "{}", json!({"error": "it is not here"})) };
                let app = self.number();
                let known = {
                    let mut held = lock(&h);
                    if held.app.is_some() {
                        return writeln!(to, "{}", json!({"error": "another window has it"}));
                    }
                    held.app = Some((app, None));
                    if let Some(a) = held.alone.take() {
                        held.about = a.about();
                    }
                    held.known(&key)
                };
                let told = writeln!(to, "{}", with(known, "app", app.into()));
                self.hear(&key, &h, app, from);
                told
            }
            Some("listen") => {
                let Some(h) = find() else { return Ok(()) };
                let lines = lock(&h).listen(v["app"].as_u64().unwrap_or_default());
                // The way to the app ends with the conversation, so this must not hold on to it.
                drop(h);
                for line in lines.into_iter().flatten() {
                    writeln!(to, "{line}")?;
                }
                Ok(())
            }
            Some("consoles") => {
                let all: Vec<Value> = lock(&self.screens).iter().map(|(k, s)| s.known(k)).collect();
                writeln!(to, "{}", Value::from(all))
            }
            Some("start_console") => {
                let (app, program) = (self.number(), Program::read(&v["program"]));
                let (console, output) = match Console::start(&program) {
                    Ok(both) => both,
                    Err(e) => return writeln!(to, "{}", json!({"error": e.to_string()})),
                };
                let past = Past::new(program.size);
                let s = Screen { about: v["about"].clone(), cwd: program.cwd, console, past, app: Some((app, None)) };
                let known = s.known(&key);
                lock(&self.screens).insert(key.clone(), s);
                self.follow_screen(&key, output);
                let told = writeln!(to, "{}", with(known, "app", app.into()));
                self.hear_screen(&key, app, from);
                told
            }
            Some("attach_console") => {
                let app = self.number();
                let known = {
                    let mut all = lock(&self.screens);
                    match all.get_mut(&key) {
                        None => return writeln!(to, "{}", json!({"error": "it is not here"})),
                        Some(s) if s.app.is_some() => {
                            return writeln!(to, "{}", json!({"error": "another window has it"}));
                        }
                        Some(s) => {
                            s.app = Some((app, None));
                            s.known(&key)
                        }
                    }
                };
                let told = writeln!(to, "{}", with(known, "app", app.into()));
                self.hear_screen(&key, app, from);
                told
            }
            Some("listen_console") => {
                let number = v["app"].as_u64().unwrap_or_default();
                let pieces = lock(&self.screens).get_mut(&key).and_then(|s| s.listen(number));
                match pieces {
                    Some(pieces) => pieces.into_iter().try_for_each(|p| p.write(&mut to)),
                    None => Piece::End.write(&mut to),
                }
            }
            _ => writeln!(to, "{}", json!({"error": "unknown request"})),
        }
    }

    fn number(&self) -> u64 {
        let mut open = lock(&self.open);
        open.1 += 1;
        open.1
    }

    /// Keeps what the program writes until it ends, and passes it on.
    fn follow_screen(&self, key: &str, mut output: File) {
        let (screens, key) = (self.screens.clone(), key.to_owned());
        thread::spawn(move || {
            let mut room = vec![0; 64 * 1024];
            while let Ok(n @ 1..) = output.read(&mut room) {
                if let Some(s) = lock(&screens).get_mut(&key) {
                    s.past.add(&room[..n]);
                    s.tell(Piece::Bytes(room[..n].to_vec()));
                }
            }
            let gone = lock(&screens).remove(&key);
            if let Some(s) = gone {
                s.tell(Piece::End);
            }
        });
    }

    fn hear_screen(&self, key: &str, app: u64, mut from: impl Read) {
        while let Ok(piece) = Piece::read(&mut from) {
            let mut all = lock(&self.screens);
            let Some(s) = all.get_mut(key) else { return };
            match piece {
                Piece::Bytes(b) => s.console.send(b),
                Piece::Size(size) => {
                    s.past.resize(size);
                    s.console.resize(size);
                }
                Piece::About(v) => s.about = v,
                Piece::Ready => {}
                Piece::End => {
                    let gone = all.remove(key);
                    drop(all);
                    // It waits for the last output, which is still read.
                    if let Some(s) = gone {
                        s.console.close();
                        s.tell(Piece::End);
                    }
                    return;
                }
            }
        }
        let mut all = lock(&self.screens);
        let Some(s) = all.get_mut(key).filter(|s| s.app.as_ref().is_some_and(|a| a.0 == app)) else { return };
        s.app = None;
        if ends(&s.about) {
            let gone = all.remove(key);
            drop(all);
            gone.into_iter().for_each(|s| s.console.close());
        }
    }

    /// Takes what the app sends until its connection ends.
    fn hear(&self, key: &str, h: &Shared, app: u64, from: impl BufRead) {
        for line in from.lines().map_while(Result::ok) {
            let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(ms) = v["close"].as_u64() {
                // The app asks to listen right after it has it. Without that it would not hear when Claude has ended.
                let end = Instant::now() + Duration::from_secs(1);
                while lock(h).app.as_ref().is_some_and(|a| a.0 == app && a.1.is_none()) && Instant::now() < end {
                    thread::sleep(Duration::from_millis(2));
                }
                lock(&self.held).remove(key);
                let process = lock(h).process.take();
                let code = process.and_then(|p| p.close(Duration::from_millis(ms)));
                lock(h).tell(&json!({"ended": "", "code": code}));
                return;
            }
            let mut held = lock(h);
            if !v["say"].is_null() {
                held.say(v["say"].take());
            } else if !v["about"].is_null() {
                held.about = v["about"].take();
            }
        }
        let mut held = lock(h);
        if held.app.as_ref().is_some_and(|a| a.0 == app) {
            held.app = None;
            if ends(&held.about) {
                let process = held.process.take();
                drop(held);
                lock(&self.held).remove(key);
                process.map(|p| p.close(Duration::from_secs(5)));
                return;
            }
            let left = Left { options: &held.options, about: &held.about, lines: &held.lines, busy: held.busy };
            held.alone = Some((self.decide)(&left));
        }
    }
}

impl Screen {
    fn known(&self, key: &str) -> Value {
        json!({"key": key, "about": self.about, "cwd": self.cwd, "pid": self.console.pid, "taken": self.app.is_some()})
    }

    /// All that is on the screen, and then what comes.
    fn listen(&mut self, app: u64) -> Option<Receiver<Piece>> {
        let (_, to) = self.app.as_mut().filter(|a| a.0 == app)?;
        let (tx, rx) = channel();
        self.past.told().into_iter().for_each(|p| drop(tx.send(p)));
        *to = Some(tx);
        Some(rx)
    }

    fn tell(&self, piece: Piece) {
        if let Some((_, Some(to))) = &self.app {
            let _ = to.send(piece);
        }
    }
}

impl Held {
    fn start(options: Options, about: Value, app: u64) -> io::Result<Shared> {
        let (process, lines) = Process::start(&options)?;
        let h = Arc::new(Mutex::new(Held {
            options,
            about,
            process: Some(process),
            turn: 0,
            lines: Vec::new(),
            setup: Vec::new(),
            busy: false,
            ended: None,
            app: Some((app, None)),
            alone: None,
        }));
        follow_lines(&h, 0, lines);
        Ok(h)
    }

    fn known(&self, key: &str) -> Value {
        let about = self.alone.as_ref().map_or_else(|| self.about.clone(), |a| a.about());
        json!({"key": key, "about": about, "options": with(write_options(&self.options), "env", Value::Null), "busy": self.busy,
            "pid": self.process.as_ref().map(Process::pid), "taken": self.app.is_some(), "ended": self.ended})
    }

    /// All that was said so far, and then what comes.
    fn listen(&mut self, app: u64) -> Option<Receiver<String>> {
        let (number, to) = self.app.as_mut()?;
        if *number != app {
            return None;
        }
        let (tx, rx) = channel();
        for line in &self.lines {
            let _ = tx.send(json!({"line": line}).to_string());
        }
        let _ = tx.send(json!({"caught_up": self.busy}).to_string());
        if let Some(e) = &self.ended {
            let _ = tx.send(json!({"ended": e}).to_string());
        }
        *to = Some(tx);
        Some(rx)
    }

    fn tell(&self, v: &Value) {
        if let Some((_, Some(to))) = &self.app {
            let _ = to.send(v.to_string());
        }
    }

    fn doing(&self) -> Doing {
        match self.busy {
            // An answered question is no longer among the lines.
            true if self.lines.iter().any(|l| is(l, "control_request")) => Doing::Asks,
            true => Doing::Working,
            false => Doing::Idle,
        }
    }

    fn say(&mut self, v: Value) {
        if v["type"] == "user" {
            self.busy = true;
        }
        let kind = |v: &Value| v["request"]["subtype"].clone();
        if ["set_permission_mode", "set_model", "apply_flag_settings", "remote_control"].iter().any(|k| kind(&v) == *k)
        {
            // The last word of each kind counts; settings can be about different things.
            self.setup.retain(|s| kind(s) != kind(&v) || kind(&v) == "apply_flag_settings");
            self.setup.push(v.clone());
        }
        if v["type"] == "control_response"
            && let Some(id) = v["response"]["request_id"].as_str()
        {
            // An answered question must not be asked again.
            self.lines.retain(|l| !(l.contains("control_request") && l.contains(id)));
        }
        if let Some(p) = &self.process {
            p.send(v);
        }
    }

    fn line(&mut self, me: &Shared, line: String) {
        if is(&line, "result") {
            self.busy = false;
        } else if line.contains("\"init\"") && is(&line, "system") {
            self.busy = true; // also when the owner wrote on the phone
        } else if is(&line, "control_cancel_request")
            && let Ok(v) = serde_json::from_str::<Value>(&line)
            && let Some(id) = v["request_id"].as_str()
        {
            // Answered on the phone.
            self.lines.retain(|l| !(l.contains("control_request") && l.contains(id)));
        }
        self.tell(&json!({"line": line}));
        let orders = self.alone.as_mut().map(|a| a.line(Some(&line)));
        // Before a new conversation takes over, which starts with none.
        if lasting(&line) {
            let compacted = keep::compacted(&line);
            self.lines.push(line);
            if compacted {
                keep::trim(&mut self.lines, Keep::read(&self.about["keep"]));
            }
        }
        self.follow(me, orders.unwrap_or_default());
    }

    fn follow(&mut self, me: &Shared, orders: Vec<Order>) {
        for order in orders {
            match order {
                Order::Send(v) => self.say(v),
                Order::Restart(first) => {
                    let options = Options { resume: None, resume_at: None, ..self.options.clone() };
                    match Process::start(&options) {
                        Ok((process, lines)) => {
                            self.turn += 1;
                            self.options = options;
                            self.lines.clear();
                            self.busy = false;
                            if let Some(old) = self.process.replace(process) {
                                thread::spawn(move || old.close(Duration::from_secs(5)));
                            }
                            for v in self.setup.clone().into_iter().chain(first) {
                                self.say(v);
                            }
                            follow_lines(me, self.turn, lines);
                        }
                        Err(e) => self.ended = Some(format!("Claude did not start: {e}")),
                    }
                }
            }
        }
    }
}

fn follow_lines(h: &Shared, turn: u64, lines: Receiver<Raw>) {
    let me = h.clone();
    thread::spawn(move || {
        for raw in lines {
            let mut held = lock(&me);
            if held.turn != turn {
                return;
            }
            match raw {
                Raw::Line(line) => held.line(&me, line),
                Raw::Exited(stderr) => {
                    held.tell(&json!({"ended": stderr}));
                    if let Some(a) = &mut held.alone {
                        a.line(None);
                    }
                    held.busy = false;
                    held.ended = Some(stderr);
                }
            }
        }
    });
}

fn is(line: &str, kind: &str) -> bool {
    line.contains(kind) && serde_json::from_str::<Value>(line).is_ok_and(|v| v["type"] == kind)
}

/// Whether it still matters to somebody who comes later.
fn lasting(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
    match v["type"].as_str() {
        Some("stream_event" | "keep_alive") => false,
        // Only what Claude told about itself at the start; the others answer an app that is gone.
        Some("control_response") => v["response"]["request_id"] == "hud-0",
        _ => true,
    }
}

fn with(mut v: Value, key: &str, value: Value) -> Value {
    v[key] = value;
    v
}

pub(crate) fn write_options(o: &Options) -> Value {
    json!({"exe": o.exe, "cwd": o.cwd, "resume": o.resume, "resume_at": o.resume_at, "model": o.model,
        "permission_mode": o.permission_mode, "effort": o.effort, "add_dirs": o.add_dirs, "extra_args": o.extra_args,
        "env": o.env, "suggest": o.suggest, "checks": o.checks})
}

pub(crate) fn read_options(v: &Value) -> Options {
    let text = |key: &str| v[key].as_str().map(str::to_owned);
    let list = |key: &str| v[key].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_owned));
    Options {
        exe: text("exe").unwrap_or_default().into(),
        cwd: text("cwd").unwrap_or_default().into(),
        resume: text("resume"),
        resume_at: text("resume_at"),
        model: text("model"),
        permission_mode: text("permission_mode"),
        effort: text("effort"),
        add_dirs: list("add_dirs").map(PathBuf::from).collect(),
        extra_args: list("extra_args").collect(),
        env: read_env(&v["env"]),
        suggest: v["suggest"] == true,
        checks: v["checks"].clone(),
    }
}
