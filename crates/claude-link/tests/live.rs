//! Runs the real Claude; uses a little Haiku usage. `cargo test --test live -- --ignored` (all at once, own folders).

use claude_link::{Ask, Event, Options, Session, TurnEnd, newest, request};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Command,
    sync::mpsc::Receiver,
    thread::sleep,
    time::{Duration, Instant},
};

struct Live {
    session: Session,
    events: Receiver<Event>,
    id: String,
}

fn options(cwd: &Path) -> Options {
    Options {
        exe: newest().expect("Claude is installed").exe,
        cwd: cwd.into(),
        model: Some("haiku".into()),
        permission_mode: Some("default".into()),
        extra_args: vec!["--setting-sources".into(), "project".into()], // without the owner's hooks
        ..Options::default()
    }
}

impl Live {
    fn start(o: &Options) -> Live {
        let (session, events) = Session::start(o).unwrap();
        let mut live = Live { session, events, id: String::new() };
        let init = live.reply("hud-0").unwrap();
        assert!(init["models"].as_array().is_some_and(|m| !m.is_empty()));
        live
    }

    fn next(&mut self) -> Event {
        let e = self.events.recv_timeout(Duration::from_secs(60)).expect("Claude went silent");
        if let Event::Init(v) = &e {
            self.id = v["session_id"].as_str().unwrap().into();
        }
        e
    }

    fn reply(&mut self, id: &str) -> Result<Value, String> {
        loop {
            match self.next() {
                Event::Reply { request_id, result } if request_id == id => return result,
                Event::Exited { stderr } => panic!("ended: {stderr}"),
                _ => {}
            }
        }
    }

    fn turn(&mut self, text: &str, mut answer: impl FnMut(&Ask) -> Value) -> TurnEnd {
        self.session.say(text);
        loop {
            match self.next() {
                Event::Ask(a) => self.session.send(answer(&a)),
                Event::TurnEnd(t) => return t,
                Event::Exited { stderr } => panic!("ended: {stderr}"),
                _ => {}
            }
        }
    }

    fn close(self) {
        assert_eq!(self.session.close(Duration::from_secs(15)), Some(0));
    }
}

fn yes(a: &Ask) -> Value {
    request::allow(a, &[])
}

#[test]
#[ignore = "uses Claude"]
fn deny_allow_rewind_resume() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    let mut c = Live::start(&options(dir.path()));
    c.turn("Use the Write tool to create a.txt containing hi. If refused, reply refused.", |a| {
        request::deny(a, "The user said no.")
    });
    assert!(!file.exists());

    c.session.say("Now I agree: use the Write tool to create a.txt containing hi. Then reply done.");
    let mut uuid = None;
    loop {
        match c.next() {
            Event::User { replay: true, uuid: u, .. } => uuid = uuid.or(u),
            Event::Ask(a) => c.session.allow(&a),
            Event::TurnEnd(_) => break,
            _ => {}
        }
    }
    assert!(file.exists());
    let id = c.session.rewind_files(&uuid.unwrap(), false);
    assert_eq!(c.reply(&id).unwrap()["canRewind"], true);
    assert!(!file.exists());

    c.turn("Remember the word pineapple. Reply ok.", yes);
    let id = c.id.clone();
    c.close();
    let mut c = Live::start(&Options { resume: Some(id.clone()), ..options(dir.path()) });
    let end = c.turn("Which word did I ask you to remember? Only the word.", yes);
    assert!(end.text.unwrap().to_lowercase().contains("pineapple"));
    assert_eq!(c.id, id, "resume keeps the session id");
    c.close();
}

#[test]
#[ignore = "uses Claude"]
fn interrupt_then_go_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Live::start(&options(dir.path()));
    c.session.say("Write a 600 word story about a robot.");
    while !matches!(c.next(), Event::Text { .. }) {}
    let id = c.session.interrupt();
    c.reply(&id).unwrap();
    loop {
        if let Event::TurnEnd(t) = c.next() {
            assert_eq!(t.reason.as_deref(), Some("aborted_streaming"));
            break;
        }
    }
    assert_eq!(c.turn("Reply with only: ok", yes).reason.as_deref(), Some("completed"));
    c.close();
}

#[test]
#[ignore = "uses Claude"]
fn switch_settings_without_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Live::start(&options(dir.path()));
    let id = c.session.set_model("sonnet");
    assert!(c.reply(&id).unwrap()["model"].as_str().unwrap().contains("sonnet"));
    let id = c.session.set_permission_mode("plan");
    assert_eq!(c.reply(&id).unwrap()["mode"], "plan");
    let id = c.session.control("apply_flag_settings", json!({"settings": {"effortLevel": "low"}}));
    println!("effort: {:?}", c.reply(&id));
    let id = c.session.control("get_settings", json!({}));
    println!("settings: {:?}", c.reply(&id).map(|v| v["applied"].clone()));
    let id = c.session.control("get_usage", json!({}));
    println!("usage keys: {:?}", c.reply(&id).map(|v| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())));
    let id = c.session.control("no_such_thing", json!({}));
    assert!(c.reply(&id).is_err());
    c.close();
}

/// Starts an endless ping through Claude, ends the session with `end`, then nothing of it may be left.
fn no_children_after(offset: u32, how: &str, end: impl FnOnce(Session)) {
    let dir = tempfile::tempdir().unwrap();
    let seconds = offset + std::process::id() % 10_000; // marks our ping in the process list
    let mut c = Live::start(&options(dir.path()));
    c.session.say(&format!("Use the PowerShell tool{how} to run exactly: ping -n {seconds} 127.0.0.1"));
    let running = || {
        let list = format!(
            "@(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | ? CommandLine -match {seconds}).Count"
        );
        let out = Command::new("powershell").args(["-NoProfile", "-Command", &list]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().unwrap()
    };
    loop {
        match c.next() {
            Event::Ask(a) => {
                c.session.allow(&a);
                break;
            }
            Event::TurnEnd(t) => panic!("no command was run: {:?}", t.text),
            _ => {}
        }
    }
    let limit = Instant::now() + Duration::from_secs(30);
    while running() == 0 {
        assert!(Instant::now() < limit, "the command never started");
        sleep(Duration::from_millis(300));
    }
    end(c.session);
    assert_eq!(running(), 0);
    while !matches!(c.events.recv_timeout(Duration::from_secs(10)).unwrap(), Event::Exited { .. }) {}
}

#[test]
#[ignore = "uses Claude"]
fn drop_leaves_no_children() {
    no_children_after(40_000, "", drop);
}

#[test]
#[ignore = "uses Claude"]
fn close_leaves_no_background_command() {
    no_children_after(60_000, " with run_in_background true", |s| {
        s.close(Duration::from_secs(10));
    });
}
