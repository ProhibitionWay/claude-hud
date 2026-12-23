//! Conversations that outlive the app, with the fake Claude: it asks before it writes, and is done after the answer.

use claude_link::{
    Event, Host, Options, is_running,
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
    let t = thread::spawn(move || keep(&server, decide, Duration::from_millis(500)).unwrap());
    while claude_link::pipe::connect(&there).is_err() {
        thread::sleep(Duration::from_millis(5));
    }
    (Host { pipe, exe: "none".into() }, t)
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
    sees(&host, |k| k.about["allow"] == true && !k.busy && !k.taken);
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
