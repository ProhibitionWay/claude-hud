//! Holds conversations for the app, so that they outlive its window. See `docs/KEEPER.md`.
//!
//! Each conversation has a key. The app starts or takes one over with one connection, on which it sends from then on, and hears of it on a
//! second one. Once the first ends, for whatever reason, the conversation is alone and its [`Alone`] decides.

use crate::{
    Options, pipe,
    session::{Process, Raw},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_secs(1);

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
    /// What Claude said since it was started, without what is over.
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

struct Keeper {
    held: Mutex<BTreeMap<String, Shared>>,
    open: Mutex<(usize, u64, Instant)>,
    decide: Decide,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs until there was nothing to hold and nobody connected for the time `idle`. An error: another keeper is there already.
pub fn keep(name: &str, decide: Decide, idle: Duration) -> io::Result<()> {
    let mut listener = pipe::Listener::bind(name)?;
    let k = Arc::new(Keeper { held: Mutex::default(), open: Mutex::new((0, 0, Instant::now())), decide });
    let server = k.clone();
    thread::spawn(move || {
        loop {
            match listener.accept() {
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
        thread::sleep(TICK);
        let all: Vec<Shared> = lock(&k.held).values().cloned().collect();
        for h in &all {
            let mut held = lock(h);
            if let Some(orders) = held.alone.as_mut().map(|a| a.tick()) {
                held.follow(h, orders);
            }
        }
        let open = lock(&k.open);
        if all.is_empty() && open.0 == 0 && open.2.elapsed() > idle {
            return Ok(());
        }
    }
}

impl Keeper {
    fn serve(&self, mut to: File) -> io::Result<()> {
        let mut from = BufReader::new(to.try_clone()?);
        let mut line = String::new();
        from.read_line(&mut line)?;
        let v: Value = serde_json::from_str(&line)?;
        let key = v["key"].as_str().unwrap_or_default().to_owned();
        let find = || lock(&self.held).get(&key).cloned();
        match v["do"].as_str() {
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
            _ => writeln!(to, "{}", json!({"error": "unknown request"})),
        }
    }

    fn number(&self) -> u64 {
        let mut open = lock(&self.open);
        open.1 += 1;
        open.1
    }

    /// Takes what the app sends until its connection ends.
    fn hear(&self, key: &str, h: &Shared, app: u64, from: impl BufRead) {
        for line in from.lines().map_while(Result::ok) {
            let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(ms) = v["close"].as_u64() {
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
            let left = Left { options: &held.options, about: &held.about, lines: &held.lines, busy: held.busy };
            held.alone = Some((self.decide)(&left));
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
        json!({"key": key, "about": self.about, "options": write_options(&self.options), "busy": self.busy,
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

    fn say(&mut self, v: Value) {
        if v["type"] == "user" {
            self.busy = true;
        }
        let kind = |v: &Value| v["request"]["subtype"].clone();
        if ["set_permission_mode", "set_model", "apply_flag_settings"].iter().any(|k| kind(&v) == *k) {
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
        }
        self.tell(&json!({"line": line}));
        let orders = self.alone.as_mut().map(|a| a.line(Some(&line)));
        // Before a new conversation takes over, which starts with none.
        if lasting(&line) {
            self.lines.push(line);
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
        "permission_mode": o.permission_mode, "effort": o.effort, "add_dirs": o.add_dirs, "extra_args": o.extra_args})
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
    }
}
