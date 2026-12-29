//! Conversations that outlive the app, with the fake Claude: it asks before it writes, and is done after the answer.

use claude_link::{
    Event, Host, Options,
    console::{Piece, Program},
    is_running,
    keeper::{Alone, Left, Order, keep},
    request,
};
use serde_json::{Value, json};
use std::{
    sync::mpsc::Receiver,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-claude");
const LONG: Duration = Duration::from_secs(10);

/// With `"allow": true` it allows what is asked; with `"restart": true` a new conversation takes over after the first turn.
struct Test {
    allow: bool,
    restart: bool,
    turns: u64,
    waiting: Vec<Order>,
}

impl Alone for Test {
    fn line(&mut self, line: Option<&str>) -> Vec<Order> {
        match Event::parse(line.unwrap_or_default()) {
            Event::Ask(ask) if self.allow => vec![Order::Send(request::allow(&ask, &[]))],
            Event::TurnEnd(_) => {
                self.turns += 1;
                let again = std::mem::take(&mut self.restart);
                if again { vec![Order::Restart(Some(request::user_text("next")))] } else { Vec::new() }
            }
            _ => Vec::new(),
        }
    }
    fn tick(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.waiting)
    }
    fn about(&self) -> Value {
        json!({"turns": self.turns})
    }
}

fn decide(left: &Left) -> Box<dyn Alone> {
    let on = |key: &str| left.about[key] == true;
    let mut test = Test { allow: on("allow"), restart: on("restart"), turns: 0, waiting: Vec::new() };
    test.waiting = left.lines.iter().flat_map(|l| test.line(Some(l))).collect();
    Box::new(test)
}

fn host(name: &str) -> (Host, JoinHandle<()>) {
    let pipe = format!(r"\\.\pipe\claude-hud-test-{name}-{}", std::process::id());
    let (server, there) = (pipe.clone(), pipe.clone());
    let t = thread::spawn(move || keep(&server, decide, Duration::from_secs(2)).unwrap());
    while claude_link::pipe::connect(&there).is_err() {
        thread::sleep(Duration::from_millis(5));
    }
    (Host { pipe, exe: "none".into(), admin: false }, t)
}

fn options(dir: &tempfile::TempDir) -> Options {
    let exe = dir.path().join("9.0.0");
    std::fs::copy(FAKE, &exe).unwrap();
    Options { exe, cwd: dir.path().into(), ..Options::default() }
}

fn until(events: &Receiver<Event>, hit: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut all = Vec::new();
    loop {
        let e = events.recv_timeout(LONG).unwrap_or_else(|_| panic!("nothing more after {all:?}"));
        let done = hit(&e);
        all.push(e);
        if done {
            return all;
        }
    }
}

fn asks(all: &[Event]) -> usize {
    all.iter().filter(|e| matches!(e, Event::Ask(_))).count()
}

/// Waits for what the keeper says of its only conversation.
fn sees(host: &Host, hit: impl Fn(&claude_link::Kept) -> bool) {
    let end = Instant::now() + LONG;
    while !host.list().first().is_some_and(&hit) {
        assert!(Instant::now() < end, "{:?}", host.list());
        thread::sleep(Duration::from_millis(5));
    }
}

fn caught_up(e: &Event) -> bool {
    matches!(e, Event::CaughtUp { .. })
}

#[test]
fn an_app_comes_back_to_a_question_and_only_a_close_ends_claude() {
    let ((host, keeper), dir) = (host("back"), tempfile::tempdir().unwrap());
    let (s, events) = host.start("one", &options(&dir), &json!({"tab": 1})).unwrap();
    let pid = s.pid();
    s.say("hi");
    until(&events, |e| matches!(e, Event::Ask(_)));
    assert!(host.attach("one").is_err(), "one app at a time");
    s.about(&json!({"tab": 2}));
    drop(s);
    sees(&host, |k| !k.taken);

    let (s, events, kept) = host.attach("one").unwrap();
    assert!(is_running(pid) && s.pid() == pid && kept.busy);
    let all = until(&events, caught_up);
    assert!(matches!(&all[0], Event::Reply { request_id, .. } if request_id == "hud-0"), "{all:?}");
    let asked: Vec<_> = all.iter().filter_map(|e| if let Event::Ask(a) = e { Some(a.clone()) } else { None }).collect();
    assert_eq!(asked.len(), 1, "it still waits for the answer: {all:?}");
    s.allow(&asked[0]);
    until(&events, |e| matches!(e, Event::TurnEnd(_)));
    drop(s);
    sees(&host, |k| !k.taken && !k.busy);

    // The third time: answered, so not asked again, and unfinished text is not kept.
    let (s, events, _) = host.attach("one").unwrap();
    let all = until(&events, caught_up);
    assert_eq!(asks(&all), 0, "{all:?}");
    assert!(all.iter().any(|e| matches!(e, Event::TurnEnd(_))) && !format!("{all:?}").contains("text_delta"));
    s.close(LONG);
    assert!(!is_running(pid) && host.list().is_empty());
    keeper.join().unwrap();
}

#[test]
fn alone_it_goes_on_and_a_new_conversation_can_take_over() {
    let ((host, keeper), dir) = (host("alone"), tempfile::tempdir().unwrap());
    let about = json!({"allow": true, "restart": true});
    let (s, _events) = host.start("one", &options(&dir), &about).unwrap();
    let first = s.pid();
    s.set_permission_mode("plan");
    s.say("hi");
    drop(s);
    sees(&host, |k| k.about["turns"].as_u64() >= Some(1) && !k.busy && !k.taken);
    // The second process has had its turn too.
    let end = Instant::now() + LONG;
    while is_running(first) && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!is_running(first), "the old one has ended");
    sees(&host, |k| !k.busy);
    let (s, events, kept) = host.attach("one").unwrap();
    assert!(is_running(s.pid()) && s.pid() != first);
    assert!(kept.about["turns"].as_u64() >= Some(1), "{:?}", kept.about);
    let all = until(&events, caught_up);
    assert_eq!(all.iter().filter(|e| matches!(e, Event::TurnEnd(_))).count(), 1, "only the new one: {all:?}");
    s.close(LONG);
    keeper.join().unwrap();
}

/// What the program writes until `hit`, without the sizes.
fn written(pieces: &Receiver<Piece>, hit: impl Fn(&str, &Piece) -> bool) -> String {
    let mut all = String::new();
    loop {
        let piece = pieces.recv_timeout(LONG).unwrap_or_else(|_| panic!("nothing more after {all:?}"));
        if let Piece::Bytes(b) = &piece {
            all += &String::from_utf8_lossy(b);
        }
        if hit(&all, &piece) {
            return all;
        }
    }
}

#[test]
fn a_terminal_goes_on_without_the_window() {
    let ((host, keeper), dir) = (host("terminal"), tempfile::tempdir().unwrap());
    let cmd = std::env::var("ComSpec").unwrap();
    let program = Program {
        exe: cmd.into(),
        args: ["/q", "/k", "prompt $g"].map(str::to_owned).into(),
        cwd: dir.path().into(),
        env: vec![("hud_test".into(), "given".into())],
        size: (90, 20),
    };
    let (s, pieces) = host.start_console("a", &program, &json!({"open": false})).unwrap();
    let pid = s.pid;
    s.send(Piece::Bytes(b"echo [%hud_test%]\r".to_vec()));
    written(&pieces, |all, _| all.contains("[given]"));
    assert!(host.attach_console("a").is_err(), "one window at a time");
    s.send(Piece::About(json!({"open": true})));
    s.send(Piece::Size((70, 10)));
    // It goes on while nobody looks.
    s.send(Piece::Bytes(b"ping -n 2 127.0.0.1 >nul & echo [later%hud_test%]\r".to_vec()));
    drop(s);
    let end = Instant::now() + LONG;
    while host.consoles()[0].taken {
        assert!(Instant::now() < end);
    }
    // The ping takes one second, and more on a busy computer.
    thread::sleep(Duration::from_millis(4000));

    let known = &host.consoles()[0];
    assert_eq!((known.about["open"].as_bool(), known.cwd.as_path(), known.pid), (Some(true), dir.path(), pid));
    let (s, pieces) = host.attach_console("a").unwrap();
    let all = written(&pieces, |_, p| *p == Piece::Ready);
    assert!(all.contains("[given]") && all.contains("[latergiven]"), "{all:?}");
    s.close();
    written(&pieces, |_, p| *p == Piece::End);
    let end = Instant::now() + LONG;
    while is_running(pid) {
        assert!(Instant::now() < end);
    }

    // One that ends by itself says so, and is not held any more.
    let (s, pieces) = host.start_console("b", &program, &Value::Null).unwrap();
    s.send(Piece::Bytes(b"exit\r".to_vec()));
    written(&pieces, |_, p| *p == Piece::End);
    assert!(host.consoles().is_empty());
    drop(s);
    let nothing = Program { exe: "no-such.exe".into(), ..program };
    assert!(host.start_console("c", &nothing, &Value::Null).is_err());
    keeper.join().unwrap();
}

#[test]
fn the_icon_knows_what_runs_and_brings_the_app() {
    use claude_link::tray::{Click, Doing};
    use std::sync::mpsc::channel;
    let pipe = format!(r"\\.\pipe\claude-hud-test-icon-{}", std::process::id());
    let ((click, clicks), (tx, news)) = (channel(), channel());
    let there = pipe.clone();
    let keeper = thread::spawn(move || {
        let show = move |s| drop(tx.send(s));
        claude_link::keeper::keep_shown(&there, decide, Duration::from_secs(2), &clicks, show).unwrap();
    });
    while claude_link::pipe::connect(&pipe).is_err() {
        thread::sleep(Duration::from_millis(5));
    }
    let host = Host { pipe: pipe.clone(), exe: "none".into(), admin: false };
    let until = |what: &str, hit: &dyn Fn(&claude_link::tray::Status) -> bool| {
        let end = Instant::now() + LONG;
        while !hit(&news.recv_timeout(LONG).unwrap()) {
            assert!(Instant::now() < end, "{what}");
        }
    };
    // The app, by hand: it is open as long as its connection is.
    let mut app = claude_link::pipe::connect(&pipe).unwrap();
    std::io::Write::write_all(&mut app, b"{\"do\":\"here\",\"exe\":\"none\"}\n").unwrap();
    until("open, and nothing runs", &|s| s.open && s.projects.is_empty() && s.shown());

    let dir = tempfile::tempdir().unwrap();
    let (s, events) = host.start("one", &options(&dir), &json!({})).unwrap();
    let is = |s: &claude_link::tray::Status, d| s.projects == [(dir.path().to_path_buf(), d)];
    until("ready", &|s| is(s, Doing::Idle));
    s.say("hi");
    until("a question", &|s| is(s, Doing::Asks) && s.open);

    click.send(Click::Open(Some(dir.path().into()))).unwrap();
    let mut lines = std::io::BufRead::lines(std::io::BufReader::new(app));
    let shown =
        lines.by_ref().map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap()).find(|v| v["show"].is_string());
    assert_eq!(shown.unwrap()["show"], json!(dir.path()));

    drop((lines, s, events));
    until("closed, and it goes on", &|s| !s.open && is(s, Doing::Asks) && s.shown());
    host.end_rest().into_iter().for_each(|t| t.join().unwrap());
    until("nothing is left", &|s| !s.shown());
    keeper.join().unwrap();
}

#[test]
fn the_icon_follows_the_look_of_the_app() {
    use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc::channel};
    let pipe = format!(r"\\.\pipe\claude-hud-test-look-{}", std::process::id());
    let ((_click, clicks), (tx, news)) = (channel(), channel());
    let there = pipe.clone();
    let keeper = thread::spawn(move || {
        let show = move |s| drop(tx.send(s));
        claude_link::keeper::keep_shown(&there, decide, Duration::from_secs(2), &clicks, show).unwrap();
    });
    let host = Host { pipe, exe: "none".into(), admin: false };
    while !host.runs() {
        thread::sleep(Duration::from_millis(5));
    }
    let until = |open: bool, look: &str| {
        let end = Instant::now() + LONG;
        loop {
            let s: claude_link::tray::Status = news.recv_timeout(LONG).expect(look);
            if s.open == open && s.look == look {
                return;
            }
            assert!(Instant::now() < end, "{open} {look}: {s:?}");
        }
    };
    let (on, look) = (Arc::new(AtomicBool::new(true)), Arc::new(Mutex::new("night")));
    host.here("none".into(), Vec::new(), on.clone(), look.clone(), |_| {});
    until(true, "night");
    *look.lock().unwrap() = "terminal";
    until(true, "terminal");
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    until(false, "terminal");
    keeper.join().unwrap();
}

/// One icon for all: that of the keeper without rights also has the projects of the one with them, which has one only when alone.
#[test]
fn one_icon_shows_the_projects_of_both_keepers() {
    thread::scope(|s| {
        s.spawn(|| one_icon(true));
        s.spawn(|| one_icon(false));
    });
}

/// `app_first`: the app is closed before the project with admin rights ends.
fn one_icon(app_first: bool) {
    use claude_link::tray::{Click, Doing, Status};
    use std::sync::mpsc::{Receiver, channel};
    let pipe = format!(r"\\.\pipe\claude-hud-test-one-icon-{app_first}-{}", std::process::id());
    let plain = Host { pipe, exe: "none".into(), admin: false };
    let admin = plain.admin();
    let run = |host: &Host| {
        let ((click, clicks), (tx, news)) = (channel(), channel());
        let pipe = host.pipe.clone();
        let keeper = thread::spawn(move || {
            let show = move |s| drop(tx.send(s));
            claude_link::keeper::keep_shown(&pipe, decide, Duration::from_millis(1500), &clicks, show).unwrap();
        });
        while !host.runs() {
            thread::sleep(Duration::from_millis(5));
        }
        (keeper, news, click)
    };
    let until = |news: &Receiver<Status>, what: &str, hit: &dyn Fn(&Status) -> bool| {
        let end = Instant::now() + LONG;
        while !hit(&news.recv_timeout(LONG).expect(what)) {
            assert!(Instant::now() < end, "{what}");
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let with_rights = run(&admin);
    let (s, _events) = admin.start("one", &options(&dir), &json!({})).unwrap();
    let ours = [(dir.path().to_path_buf(), Doing::Idle)];
    until(&with_rights.1, "alone it has its own icon", &|s| s.shown() && s.projects == ours);

    let without = run(&plain);
    let mut app = claude_link::pipe::connect(&plain.pipe).unwrap();
    std::io::Write::write_all(&mut app, b"{\"do\":\"here\",\"exe\":\"none\"}\n").unwrap();
    until(&without.1, "the other one has it too", &|s| s.shown() && s.projects.is_empty() && s.admins == ours);
    until(&with_rights.1, "and its own is gone", &|s| !s.shown() && s.projects == ours);

    // Clicks on such a project go to the app like all others.
    without.2.send(Click::Open(Some(dir.path().into()))).unwrap();
    let mut lines = std::io::BufRead::lines(std::io::BufReader::new(app));
    let said = lines.by_ref().map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap());
    assert_eq!(said.into_iter().find(|v| v["show"].is_string()).unwrap()["show"], json!(dir.path()));

    if app_first {
        drop(lines);
        without.0.join().unwrap();
        until(&with_rights.1, "back when the other one has ended", &|s| s.shown() && s.projects == ours);
        s.close(LONG);
        with_rights.0.join().unwrap();
    } else {
        s.close(LONG);
        // Held by nobody, though the other keeper still listens to it.
        with_rights.0.join().unwrap();
        until(&without.1, "nothing is left", &|s| s.shown() && s.admins.is_empty());
        drop(lines);
        without.0.join().unwrap();
    }
}

/// An update does not replace a keeper that runs, and one before v0.49.2 never asks the other what it holds.
#[test]
fn beside_an_old_keeper_there_is_no_second_icon() {
    use std::sync::mpsc::channel;
    let pipe = format!(r"\\.\pipe\claude-hud-test-old-keeper-{}", std::process::id());
    let old = claude_link::pipe::Listener::bind(&pipe).unwrap();
    let admin = Host { pipe, exe: "none".into(), admin: false }.admin();
    let ((_click, clicks), (tx, news)) = (channel(), channel());
    let name = admin.pipe.clone();
    let keeper = thread::spawn(move || {
        let show = move |s| drop(tx.send(s));
        claude_link::keeper::keep_shown(&name, decide, Duration::from_millis(1500), &clicks, show).unwrap();
    });
    while !admin.runs() {
        thread::sleep(Duration::from_millis(5));
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = admin.start("one", &options(&dir), &json!({})).unwrap();
    // Longer than it ever waited for the question.
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        assert!(!news.recv_timeout(LONG).unwrap().shown(), "the old one has an icon already");
    }
    drop(old);
    let end = Instant::now() + LONG;
    while !news.recv_timeout(LONG).unwrap().shown() {
        assert!(Instant::now() < end, "back when the old one has ended");
    }
    s.close(LONG);
    keeper.join().unwrap();
}

/// "Close Claude in the background" on the icon: the app is told to close, then all ends, in both keepers.
#[test]
fn the_icon_ends_all() {
    use claude_link::tray::Click;
    use std::sync::mpsc::channel;
    let pipe = format!(r"\\.\pipe\claude-hud-test-quit-{}", std::process::id());
    let plain = Host { pipe, exe: "none".into(), admin: false };
    let admin = plain.admin();
    // The one without rights would wait for long; the other has nobody who tells it that all is over.
    let run = |host: &Host, idle| {
        let ((click, clicks), pipe) = (channel(), host.pipe.clone());
        let keeper = thread::spawn(move || claude_link::keeper::keep_shown(&pipe, decide, idle, &clicks, |_| {}));
        while !host.runs() {
            thread::sleep(Duration::from_millis(5));
        }
        (keeper, click)
    };
    let (ours, click) = run(&plain, Duration::from_secs(600));
    let (theirs, _click) = run(&admin, Duration::from_secs(2));
    let mut app = claude_link::pipe::connect(&plain.pipe).unwrap();
    std::io::Write::write_all(&mut app, b"{\"do\":\"here\",\"exe\":\"none\"}\n").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let o = options(&dir);
    let (busy, _events) = plain.start("one", &o, &json!({})).unwrap();
    busy.say("hi");
    let (idle, _more) = admin.start("two", &o, &json!({})).unwrap();
    let pids = [busy.pid(), idle.pid()];
    let known = claude_link::programs(|name| o.exe.ends_with(name));
    assert!(pids.iter().all(|pid| known.iter().any(|p| p.pid == *pid)), "{known:?}");

    click.send(Click::Quit).unwrap();
    let mut lines = std::io::BufRead::lines(std::io::BufReader::new(app));
    let mut said = lines.by_ref().map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap());
    assert!(said.any(|v| v["quit"] == true));
    assert!(pids.iter().all(|p| is_running(*p)), "the app closes first");
    drop((busy, idle, lines));
    ours.join().unwrap().unwrap();
    theirs.join().unwrap().unwrap();
    // That takes seconds: by now a new program may have the number of one that has ended.
    let left = claude_link::programs(|name| o.exe.ends_with(name));
    assert!(!left.iter().any(|p| pids.contains(&p.pid)), "{left:?}");
}

/// The keeper here has no admin rights; it only has the name of one that does.
#[test]
fn one_with_admin_rights_never_starts_by_itself_and_is_left_when_not_needed() {
    let name = format!(r"\\.\pipe\claude-hud-test-admin-{}", std::process::id());
    let admin = Host { pipe: name, exe: FAKE.into(), admin: false }.admin();
    let dir = tempfile::tempdir().unwrap();
    assert!(!admin.runs() && admin.list().is_empty());
    let refused = admin.start("one", &options(&dir), &json!({})).err().unwrap();
    assert!(refused.to_string().contains("admin rights") && !admin.runs(), "{refused}");

    let pipe = admin.pipe.clone();
    let keeper = thread::spawn(move || keep(&pipe, decide, Duration::from_secs(2)).unwrap());
    while !admin.runs() {
        thread::sleep(Duration::from_millis(5));
    }
    let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    admin.here("none".into(), Vec::new(), on.clone(), Default::default(), |_| {});
    let (s, _events) = admin.start("one", &options(&dir), &json!({})).unwrap();
    assert!(admin.list().iter().all(|k| k.admin && k.taken) && admin.list().len() == 1);
    s.close(LONG);
    thread::sleep(Duration::from_secs(3));
    assert!(admin.runs(), "the app still wants it");
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    keeper.join().unwrap();
}

/// A window closes, and the app right after it: the keeper may not have noticed yet that nobody has the conversation.
#[test]
fn what_was_let_go_a_moment_ago_ends_with_the_rest() {
    let ((host, keeper), dir) = (host("rest"), tempfile::tempdir().unwrap());
    let options = options(&dir);
    for n in 0..20 {
        let (s, _events) = host.start(&format!("c{n}"), &options, &json!({})).unwrap();
        let pid = s.pid();
        drop(s);
        host.end_rest().into_iter().for_each(|t| t.join().unwrap());
        // Under load Windows lists a process for some milliseconds after its end.
        let end = Instant::now() + Duration::from_secs(1);
        while is_running(pid) && Instant::now() < end {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(!is_running(pid), "round {n}: {:?}", host.list());
    }
    keeper.join().unwrap();
}

#[test]
fn a_turn_from_the_phone_counts_as_work() {
    let ((host, keeper), dir) = (host("phone"), tempfile::tempdir().unwrap());
    let (s, events) = host.start("one", &options(&dir), &json!({})).unwrap();
    s.remote(Some("x"));
    until(&events, |e| matches!(e, Event::AskCancelled { .. }));
    drop(s);
    sees(&host, |k| !k.taken && k.busy);
    let (s, events, _) = host.attach("one").unwrap();
    let all = until(&events, caught_up);
    assert_eq!(asks(&all), 0, "answered on the phone: {all:?}");
    assert!(format!("{all:?}").contains("bridge_state"), "a later window knows that it is on");
    s.close(LONG);
    keeper.join().unwrap();
}
