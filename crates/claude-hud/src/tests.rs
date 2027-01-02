mod phone;

use crate::{
    app::{Again, App, Sign, Start, Tab},
    attach,
    autorun::{self, Auto, Mode, Moment, Park},
    changes,
    chat::{Chat, Detail, Do, Item, Limit, Waiting, summary},
    gauges, history, icon, intro,
    jarvis::{self, Mood},
    notify::Notify,
    rewind::{Choice, Files},
    rules::{self, Kind, Rules},
    servers,
    settings::{self, Advice, Choices, Known, Skill, Store},
    window::{Kept, Raise, Restart, Window, make, usual_place},
};
use claude_link::{Event, State, Updater};
use eframe::egui;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const RECORDED: &str = include_str!("../../claude-link/tests/fixtures/2.1.357.jsonl");

fn recorded() -> Chat {
    let mut chat = Chat::default();
    RECORDED.lines().for_each(|l| chat.apply(Event::parse(l)));
    chat
}

#[test]
fn recorded_session_becomes_a_chat() {
    let chat = recorded();
    assert!(!chat.busy && !chat.ended);
    assert!(chat.live_text.is_empty() && chat.live_thinking.is_empty());
    assert_eq!(chat.session_id.as_deref(), Some("id-1"));
    assert!(chat.limits.iter().any(|l| l.name == "five_hour" && l.used == 0.03 && l.resets == Some(1_798_023_000)));
    let count = |f: fn(&Item) -> bool| chat.items.iter().filter(|i| f(i)).count();
    assert!(count(|i| matches!(i, Item::Tool(t) if t.result.as_ref().is_some_and(|r| r.is_error))) >= 1, "denied");
    assert_eq!(count(|i| matches!(i, Item::Tool(t) if t.result.is_none())), 0, "every tool got its result");
    assert!(count(|i| matches!(i, Item::Note { text, .. } if text == "Stopped")) == 1);
    assert_eq!(count(|i| matches!(i, Item::Note { text, .. } if text.starts_with("Unknown"))), 0);
}

#[test]
fn echo_completes_our_message_instead_of_repeating_it() {
    let mut chat = Chat::default();
    chat.said("hi", vec![], None);
    let echo = json!({"type":"user","uuid":"u1","isReplay":true,"message":{"role":"user","content":"hi"}});
    chat.apply(Event::parse(&echo.to_string()));
    assert_eq!(chat.items.len(), 1);
    assert!(matches!(&chat.items[0], Item::User { uuid: Some(u), .. } if u == "u1"));
}

#[test]
fn stopped_text_is_kept_and_subagents_go_into_their_card() {
    let mut chat = Chat::default();
    let mut feed = |v: serde_json::Value| chat.apply(Event::parse(&v.to_string()));
    feed(json!({"type":"assistant","message":{"id":"m","content":[
        {"type":"tool_use","id":"t1","name":"Task","input":{"description":"look"}}]}}));
    feed(json!({"type":"assistant","parent_tool_use_id":"t1","message":{"id":"n","content":[
        {"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"a.txt"}}]}}));
    feed(json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":"half"}}}));
    feed(json!({"type":"result","is_error":true,"terminal_reason":"aborted_streaming"}));
    assert!(matches!(&chat.items[0], Item::Tool(t) if t.inner == ["Read  a.txt"]));
    assert!(matches!(&chat.items[1], Item::Text(t) if t == "half"));
    assert_eq!(chat.items.len(), 3);
}

#[test]
fn unknown_tools_still_have_a_summary() {
    assert_eq!(summary(&json!({"n": 1, "thing": "first\nsecond"})), "first…");
    assert_eq!(summary(&json!(null)), "");
}

#[test]
fn saved_session_loads_without_private_lines() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.jsonl");
    let lines = [
        json!({"type":"mode","mode":"x"}).to_string(),
        json!({"type":"user","isMeta":true,"message":{"role":"user","content":"hidden"}}).to_string(),
        json!({"type":"user","uuid":"u","message":{"role":"user","content":"hello"}}).to_string(),
        "half a li".into(),
        json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"hi"}]}}).to_string(),
    ];
    std::fs::write(&file, lines.join("\n")).unwrap();
    let chat = history::load(&file).unwrap();
    assert_eq!(chat.items.len(), 2);
    assert!(matches!(&chat.items[1], Item::Text(t) if t == "hi"));
}

fn window(start: Start) -> Harness<'static, Window> {
    // Without a folder it would be a new tab.
    let named = !start.cwd.as_os_str().is_empty();
    let folder = if named { start.cwd.clone() } else { std::env::current_dir().unwrap() };
    windows(start, Restart::Nothing, Kept::default(), Some(folder))
}

fn windows(start: Start, restart: Restart, last: Kept, folder: Option<PathBuf>) -> Harness<'static, Window> {
    let make = move |cc: &mut eframe::CreationContext<'_>| {
        Window::new(&cc.egui_ctx, start, restart, last, folder.into_iter().collect())
    };
    Harness::builder().with_size([1200.0, 800.0]).build_eframe(make)
}

/// Most tests are about the project on screen.
impl std::ops::Deref for Window {
    type Target = App;
    fn deref(&self) -> &App {
        self.app().expect("a project on screen")
    }
}

impl std::ops::DerefMut for Window {
    fn deref_mut(&mut self) -> &mut App {
        self.app_mut().expect("a project on screen")
    }
}

/// Two widgets with one id share their state (scrolling one moved the other). egui draws a warning then.
#[test]
fn an_open_command_and_its_result_have_ids_of_their_own() {
    fn texts(s: &egui::Shape, to: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => to.push(t.galley.text().to_owned()),
            egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, to)),
            _ => {}
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let detail = Detail::ALL.into_iter().next_back().unwrap();
    let defaults = Choices { detail: Some(detail), ..Choices::default() };
    let mut w = window(Start { cwd: dir.path().into(), defaults, ..no_claude() });
    w.run_steps(3);
    w.state_mut().chat = Chat::default();
    let long = "line\n".repeat(60);
    for line in [
        json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":"b1","name":"Bash","input":{"command": long, "description": "Try it"}}]}}),
        json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b1","content": long}]}}),
    ] {
        w.state_mut().event(Event::parse(&line.to_string()));
    }
    w.ctx.options_mut(|o| o.warn_on_id_clash = true);
    w.run_steps(12);
    let mut all = Vec::new();
    w.output().shapes.iter().for_each(|s| texts(&s.shape, &mut all));
    assert!(all.iter().filter(|t| t.starts_with("line\nline")).count() >= 2, "both boxes are open: {all:?}");
    let clash: Vec<_> = all.iter().filter(|t| t.contains("use of")).collect();
    assert!(clash.is_empty(), "{clash:?}");
}

/// No Claude, but every recorded item, ask and the command menu on screen.
#[test]
fn draws_everything_and_answers() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    assert!(w.state().chat.ended);
    w.state_mut().chat = Chat::default();
    let asks: Vec<Event> = RECORDED.lines().map(Event::parse).filter(|e| matches!(e, Event::Ask(_))).collect();
    let mut first = true;
    for line in RECORDED.lines() {
        // The recorded start reply has another id than the app's own.
        let line = if first { line.replacen("\"c1\"", "\"hud-0\"", 1) } else { line.to_owned() };
        first = false;
        w.state_mut().event(Event::parse(&line));
    }
    w.state_mut().chat.asks.clear();
    w.run_steps(3);
    for ask in asks {
        let Event::Ask(a) = &ask else { continue };
        let button = match a.tool.as_str() {
            "AskUserQuestion" => "Answer",
            "ExitPlanMode" => "Approve",
            _ => "Allow",
        };
        w.state_mut().event(ask.clone());
        w.run_steps(12); // the panel needs a few frames to reach its size
        if button == "Answer" {
            w.get_by_label("Answer").click();
            w.run_steps(3);
            assert_eq!(w.state().chat.asks.len(), 1, "no answer without a choice");
            w.get_by_label("Red").click();
            w.run_steps(3);
        }
        w.get_by_label(button).click();
        w.run_steps(3);
        assert!(w.state().chat.asks.is_empty(), "{button}");
    }
    w.state_mut().input = "/comp".into();
    w.run_steps(3);
    w.get_by_label_contains("/compact").click();
    w.run_steps(3);
    assert_eq!(w.state().input, "/compact ");
}

#[test]
fn keyboard_sends_and_picks_commands() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.state_mut().event(Event::parse(&RECORDED.lines().next().unwrap().replacen("\"c1\"", "\"hud-0\"", 1)));
    w.run_steps(12);
    let typed = |w: &mut Harness<'static, Window>, text: &str| {
        w.event(egui::Event::Text(text.into()));
        w.run_steps(3);
    };
    typed(&mut w, "one"); // the field has the focus from the start
    w.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    w.run_steps(3);
    typed(&mut w, "two");
    assert_eq!(w.state().input, "one\ntwo");
    w.state_mut().input.clear();
    w.run_steps(3);
    typed(&mut w, "/");
    w.key_press(egui::Key::ArrowDown);
    w.run_steps(3);
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert_eq!(w.state().input, "/clear ");
    typed(&mut w, "x");
    assert_eq!(w.state().input, "/clear x", "cursor stays at the end");
    w.state_mut().chat.items.clear();
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert!(tried_to_send(w.state()));
}

#[test]
fn command_panel_has_every_command() {
    let mut reply: serde_json::Value = serde_json::from_str(RECORDED.lines().next().unwrap()).unwrap();
    reply["response"]["request_id"] = "hud-0".into();
    let info = &mut reply["response"]["response"];
    let list = info["commands"].as_array_mut().unwrap();
    for (name, hint, builtin) in [
        ("brand-new", "", true),
        ("fast", "[on|off]", true),
        ("rename", "[name]", true),
        ("team:mine", "<what>", false),
    ] {
        list.retain(|c| c["name"] != name);
        list.push(
            serde_json::json!({"name": name, "description": "Made up", "argumentHint": hint, "builtin": builtin}),
        );
    }
    let names: Vec<String> = list.iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect();
    let groups = crate::commands::groups(info, &[]);
    for name in &names {
        let found = groups.iter().filter(|g| g.0 != "Screens in the terminal").flat_map(|g| &g.1);
        assert_eq!(found.filter(|e| e.name == *name).count(), 1, "{name}");
    }
    let has = |title: &str, name: &str| groups.iter().any(|g| g.0 == title && g.1.iter().any(|e| e.name == name));
    assert!(has("Other", "brand-new") && has("Your own and from plugins", "team:mine"));

    let dir = tempfile::tempdir().unwrap();
    let start = Start { exe: "no-such.exe".into(), cwd: dir.path().into(), commands: true, ..Start::default() };
    let mut w = window(start);
    w.state_mut().event(Event::parse(&reply.to_string()));
    w.run_steps(12);
    // Unknown ones only go to the message field, in front of what is written there.
    w.state_mut().input = "words".into();
    w.get_by_label("/brand-new").click();
    w.run_steps(12);
    assert_eq!(w.state().input, "/brand-new words");
    w.get_by_label("/fast").click();
    w.run_steps(12);
    w.get_by_label("off").click();
    w.run_steps(3);
    assert_eq!(w.state().input, "/brand-new words", "a command that runs at once leaves the message alone");
    w.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::P);
    w.run_steps(12);
    assert!(w.query_by_label("/brand-new").is_none(), "hidden");
}

/// The owner, 2026-12-24: too much red, and most of it nothing to worry about.
#[test]
fn a_failed_step_is_not_red_in_any_look() {
    use crate::{
        chat::{Outcome, outcome},
        theme,
    };
    let step = |text: &str, bad: bool| {
        let mut chat = Chat::default();
        let call = json!({"type":"tool_use","id":"1","name":"Bash","input":{"command":"c"}});
        let result = json!({"type":"tool_result","tool_use_id":"1","content":text,"is_error":bad});
        for (kind, block) in [("assistant", call), ("user", result)] {
            chat.apply(Event::parse(&json!({"type":kind,"message":{"content":[block]}}).to_string()));
        }
        match chat.items.pop() {
            Some(Item::Tool(t)) => t,
            _ => panic!("no step"),
        }
    };
    let cases = [
        ("fine", false, Outcome::Good),
        ("Exit code 1\nBUILD FAILED", true, Outcome::Failed),
        ("Exit code 1\nPreToolUse:Bash hook error", true, Outcome::Failed),
        ("PreToolUse:Write hook error: [Design check] Not passed yet", true, Outcome::NotRun),
        ("[Tool call skipped: the turn paused before this call ran.]", true, Outcome::NotRun),
        ("<tool_use_error>Cancelled: parallel tool call failed</tool_use_error>", true, Outcome::NotRun),
        ("The user said no.", true, Outcome::NotRun),
    ];
    for (text, bad, wanted) in cases {
        let t = step(text, bad);
        assert_eq!(outcome(&t), wanted, "{text}");
        for look in theme::Look::ALL.map(|l| l.0) {
            let (_dir, mut w) = talk(&["Before."], look);
            w.state_mut().chat.items.push(Item::Tool(step(text, bad)));
            // Open, so that what it said is drawn too.
            w.state_mut().start.detail = Detail::Everything;
            w.run_steps(12);
            let red = |c: egui::Color32| c == theme::bad();
            let mut seen = false;
            for shape in &w.output().shapes {
                if let egui::Shape::Text(s) = &shape.shape {
                    let ours = s.galley.text().contains(text.lines().next().unwrap());
                    seen |= ours;
                    let colors = s.galley.job.sections.iter().map(|x| x.format.color);
                    assert!(!ours || !colors.chain([s.fallback_color]).any(red), "{text} in {look:?}");
                }
            }
            assert!(seen, "{text} in {look:?}");
        }
    }
    let mut chat = Chat::default();
    let ended = json!({"type":"system","subtype":"task_notification","status":"failed","summary":"Build it"});
    chat.apply(Event::parse(&ended.to_string()));
    assert!(matches!(chat.items.last(), Some(Item::Note { text, error: false }) if text == "Build it"));
}

#[test]
fn quiet_steps_fold_and_the_rest_stays() {
    let mut chat = Chat::default();
    let mut step = |id: &str, name: &str, input: serde_json::Value, result: Option<bool>| {
        let call = json!({"type": "tool_use", "id": id, "name": name, "input": input});
        chat.apply(Event::parse(&json!({"type": "assistant", "message": {"content": [call]}}).to_string()));
        if let Some(bad) = result {
            let r = json!({"type": "tool_result", "tool_use_id": id, "content": "x", "is_error": bad});
            chat.apply(Event::parse(&json!({"type": "user", "message": {"content": [r]}}).to_string()));
        }
    };
    step("1", "Read", json!({"file_path": "a"}), Some(false));
    step("2", "Bash", json!({"command": "b"}), Some(false));
    step("3", "Bash", json!({"command": "c"}), Some(true));
    step("4", "Edit", json!({"file_path": "a", "old_string": "x", "new_string": "y"}), Some(false));
    step("5", "Read", json!({"file_path": "d"}), Some(false));
    step("6", "Bash", json!({"command": "slow"}), None);
    assert_eq!(chat.units(Detail::Normal), [0..5, 5..6], "only the running step stays on its own");
    assert_eq!(chat.units(Detail::Everything).len(), 6);
    assert_eq!(chat.doing(), "Bash  slow");

    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    chat.items.push(Item::Reminder("Auto-Run is on.".into()));
    w.state_mut().chat = chat;
    w.run_steps(12);
    assert!(w.query_by_label("Auto-Run is on.").is_none(), "what the app told Claude is not shown");
    w.get_by_label("Ran 2 shell commands · 1 failed");
    w.get_by_label("Read 2 files").click();
    w.run_steps(12);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::O);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::O);
    w.run_steps(12);
    assert!(w.state().start.detail == Detail::Everything && w.query_by_label("Read 2 files").is_none());
    w.get_by_label("Auto-Run is on.");
}

#[test]
fn keys_do_the_everyday_things() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.said("first", vec![], None);
    w.state_mut().chat.said("second", vec![], None);
    w.run_steps(3);
    let press = |w: &mut Harness<'static, Window>, m, k| {
        w.key_press_modifiers(m, k);
        w.run_steps(3);
        w.state().input.clone()
    };
    let none = egui::Modifiers::NONE;
    assert_eq!(press(&mut w, none, egui::Key::ArrowUp), "second");
    assert_eq!(press(&mut w, none, egui::Key::ArrowUp), "first");
    assert_eq!(press(&mut w, none, egui::Key::ArrowUp), "first");
    assert_eq!(press(&mut w, none, egui::Key::ArrowDown), "second");
    assert_eq!(press(&mut w, none, egui::Key::ArrowDown), "");
    w.state_mut().input = "a draft".into();
    assert_eq!(press(&mut w, none, egui::Key::ArrowUp), "a draft", "never overwrites what is being written");

    press(&mut w, egui::Modifiers::CTRL, egui::Key::N);
    assert!(!w.state().chat.busy && w.state().parked.is_empty(), "a new chat; without a process nothing goes on");

    let ask = RECORDED.lines().map(Event::parse).find(|e| matches!(e, Event::Ask(a) if a.tool == "Write")).unwrap();
    for key in [egui::Key::Y, egui::Key::N] {
        w.state_mut().event(ask.clone());
        w.run_steps(12);
        assert_eq!(press(&mut w, egui::Modifiers::ALT, key), "a draft");
        assert!(w.state().chat.asks.is_empty());
    }
    press(&mut w, egui::Modifiers::CTRL, egui::Key::Slash);
    w.run_steps(3);
    assert!(w.query_by_label("To the message field").is_some());
    press(&mut w, none, egui::Key::Escape);
    w.run_steps(3);
    assert!(w.query_by_label("To the message field").is_none());
}

fn waits(uuid: &str, text: &str) -> Waiting {
    Waiting { uuid: uuid.into(), text: text.into(), pictures: vec![], shells: vec![], whole: true, back: None }
}

#[test]
fn signs_of_life_from_a_long_step_are_no_news() {
    let mut chat = Chat::default();
    let mut tell = |line: serde_json::Value| {
        chat.apply(Event::parse(&line.to_string()));
        chat.items.len()
    };
    let beat = json!({"type":"tool_progress","tool_use_id":"t","tool_name":"Bash","elapsed_time_seconds":30});
    assert_eq!(tell(beat), 0);
    assert_eq!(tell(json!({"type":"tool_use_summary","summary":"Read 3 files"})), 0);
    assert_eq!(tell(json!({"type":"brand_new"})), 1, "what nobody knows is still shown");
}

#[test]
fn a_waiting_message_is_read_or_comes_back() {
    let step = |chat: &mut Chat, uuid: &str, state: &str| {
        let line = json!({"type":"command_lifecycle","command_uuid":uuid,"state":state});
        chat.apply(Event::parse(&line.to_string()));
    };
    let answer = |chat: &mut Chat, id: &str, in_time: bool| {
        let r = json!({"subtype":"success","request_id":id,"response":{"cancelled":in_time}});
        chat.apply(Event::parse(&json!({"type":"control_response","response":r}).to_string()));
    };
    let mut chat = Chat::default();
    chat.said("first", vec![], None);
    chat.waiting = ["a", "b", "c", "d"].map(|u| waits(u, u)).into();
    chat.waiting[1].shells = vec!["result".into()];
    step(&mut chat, "a", "queued");
    assert_eq!((chat.items.len(), chat.waiting.len()), (1, 4), "not part of the conversation yet");

    // Taken back in time: what went with it goes with the next message.
    chat.waiting[1].back = Some("hud-7".into());
    step(&mut chat, "b", "cancelled");
    assert_eq!(chat.waiting.len(), 4, "the answer decides");
    answer(&mut chat, "hud-7", true);
    assert_eq!(chat.given_back, [("b".to_owned(), vec![])]);
    assert_eq!(chat.take_shells(), ["result"]);

    // Claude was faster.
    chat.waiting[0].back = Some("hud-8".into());
    answer(&mut chat, "hud-8", false);
    assert!(chat.waiting[0].back.is_none() && chat.given_back.len() == 1);

    // The turn ends, but the next one begins with what waits.
    chat.apply(Event::parse(r#"{"type":"result","is_error":false,"result":"done"}"#));
    assert!(chat.busy && !chat.idle());
    assert!(chat.steer(&Moment::Ended(String::new())).is_none(), "the owner comes first");
    step(&mut chat, "a", "started");
    let echo = json!({"type":"user","uuid":"a","isReplay":true,"message":{"role":"user","content":"a"}});
    chat.apply(Event::parse(&echo.to_string()));
    let said = |c: &Chat| c.items.iter().filter(|i| matches!(i, Item::User { text, .. } if text == "a")).count();
    assert_eq!((said(&chat), chat.waiting.len()), (1, 2), "once");

    // For the next window; a line told again says that it was read.
    let mut next = Chat::default();
    next.read_waiting(&chat.waiting_written());
    assert_eq!(next.waiting.iter().map(|w| w.uuid.as_str()).collect::<Vec<_>>(), ["c", "d"]);
    step(&mut next, "c", "started");
    step(&mut next, "d", "cancelled");
    assert!(next.waiting.is_empty() && next.given_back.is_empty() && next.items.len() == 1);

    // Claude ends: nothing written is lost.
    chat.apply(Event::Exited { stderr: String::new() });
    assert!(chat.waiting.is_empty() && !chat.busy);
    assert_eq!(chat.given_back.len(), 3);
}

#[test]
fn a_message_given_back_is_in_the_field_before_what_was_begun() {
    let mut w = window(no_claude());
    w.run_steps(12);
    w.state_mut().chat.busy = true;
    w.state_mut().chat.waiting = vec![waits("a", "look at the tests")];
    w.run_steps(3);
    for label in ["Not sent yet", "Edit", "Send now", "look at the tests"] {
        w.get_by_label(label);
    }
    w.state_mut().chat.waiting.clear();
    w.state_mut().input = "a draft".into();
    w.state_mut().chat.given_back = vec![("one".into(), vec![]), ("two".into(), vec![])];
    w.run_steps(3);
    assert_eq!(w.state().input, "one\ntwo\na draft");
    assert!(w.query_by_label("Not sent yet").is_none());
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_waiting_message_is_edited_and_sent_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Use the Bash tool to run \"sleep 45\" in the foreground, then reply finished.".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "bypassPermissions"]
            .map(str::to_owned)
            .into(),
        ..Start::default()
    });
    w.run_steps(12);
    wait(&mut w, |a| a.chat.items.iter().any(|i| matches!(i, Item::Tool(_))));
    w.state_mut().say("Reply with the word banana.".into());
    w.run_steps(12);
    w.get_by_label("Not sent yet");
    w.key_press(egui::Key::ArrowUp);
    w.run_steps(2);
    wait(&mut w, |a| a.chat.waiting.is_empty());
    w.run_steps(3);
    assert_eq!(w.state().input, "Reply with the word banana.");
    w.state_mut().input = "Reply with only the word right.".into();
    w.run_steps(2);
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert!(w.state().input.is_empty() && w.state().chat.waiting.len() == 1, "waits again");
    std::thread::sleep(Duration::from_millis(700)); // sooner it counts as pressed twice by mistake
    let since = Instant::now();
    w.key_press(egui::Key::Enter);
    w.run_steps(2);
    wait(&mut w, |a| !a.chat.busy);
    assert!(since.elapsed() < Duration::from_secs(30), "did not wait for the command");
    let said = texts(&w.state().chat);
    assert!(said.last().unwrap().to_lowercase().contains("right"), "{said:?}");
    assert!(!said.iter().any(|t| t.contains("banana")), "{said:?}");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn clear_empties_the_screen_but_keeps_what_waits() {
    let mut chat = Chat::default();
    for text in ["one", "/clear", "two"] {
        chat.said(text, vec![], None);
    }
    chat.apply(Event::parse(r#"{"type":"conversation_reset","trigger":"clear"}"#));
    let left: Vec<_> =
        chat.items.iter().map(|i| if let Item::User { text, .. } = i { text.as_str() } else { "?" }).collect();
    assert_eq!(left, ["/clear", "two"]);
}

/// Runs the real PowerShell.
#[test]
fn terminal_runs_commands_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    w.get_by_label("Terminal").click();
    w.run_steps(12);
    // Typed as by hand, with the program that must end later still running.
    w.event(egui::Event::Text("'one' + 'two'; (Get-Location).Path; ping -t 127.0.0.1".into()));
    w.key_press(egui::Key::Enter);
    let text = |a: &App| a.terminal.as_ref().map(crate::terminal::Terminal::text).unwrap_or_default();
    wait(&mut w, |a| text(a).contains("onetwo") && text(a).matches("127.0.0.1").count() > 3);
    let folder = dir.path().file_name().unwrap().to_string_lossy().into_owned();
    assert!(text(w.state()).contains(&folder), "starts in the open folder");
    assert_eq!(w.state().input, "", "nothing reaches the message field");

    let shell = w.state().terminal.as_ref().unwrap().pid.unwrap();
    let ping = claude_link::children(shell);
    assert!(!ping.is_empty() && claude_link::is_running(shell));
    w.event(egui::Event::Copy); // Ctrl+C without a selection
    w.run_steps(3);
    wait(&mut w, |_| !claude_link::is_running(ping[0]));
    // Keys that come before the prompt are lost.
    wait(&mut w, |a| text(a).trim_end().ends_with('>'));

    w.event(egui::Event::Text("ping -t 127.0.0.1".into()));
    w.key_press(egui::Key::Enter);
    wait(&mut w, |_| !claude_link::children(shell).is_empty());
    let ping = claude_link::children(shell);
    w.get_by_role_and_label(egui::Role::Button, "Terminal").click();
    w.run_steps(12);
    assert!(claude_link::is_running(shell), "hidden, it goes on");
    w.get_by_label("Terminal").click();
    w.run_steps(12);
    w.get_by_label("End").click();
    w.run_steps(3);
    assert!(w.state().terminal.is_none());
    wait(&mut w, |_| !claude_link::is_running(shell) && !claude_link::is_running(ping[0]));
}

#[test]
fn exit_closes_the_terminal_section() {
    // It waits, so that the section is still open when it is looked at, however busy the computer is.
    let dir = tempfile::tempdir().unwrap();
    let start = Start {
        exe: "no-such.exe".into(),
        cwd: dir.path().into(),
        terminal: Some("Start-Sleep 2; exit".into()),
        ..Start::default()
    };
    let mut w = window(start);
    assert!(w.state().terminal.is_some());
    wait(&mut w, |a| a.terminal.is_none());
    w.run_steps(12);
    w.get_by_label("Terminal");
}

/// Reads the owner's own files, so it only prints numbers: `cargo test big -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real saved sessions"]
fn big_saved_session_is_fast_enough() {
    let mut all: Vec<_> = history::projects().iter().flat_map(|p| history::sessions(p)).collect();
    all.sort_by_key(|s| std::fs::metadata(&s.file).map_or(0, |m| m.len()));
    let Some(biggest) = all.last() else { return };
    let t = Instant::now();
    let chat = history::load(&biggest.file).unwrap();
    let (items, read) = (chat.items.len(), t.elapsed());
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.state_mut().chat = chat;
    let t = Instant::now();
    w.step();
    let first = t.elapsed();
    w.run_steps(5);
    let t = Instant::now();
    w.run_steps(10);
    println!(
        "{} sessions, biggest {items} items: read {read:?}, first frame {first:?}, next {:?}",
        all.len(),
        t.elapsed() / 10
    );
}

/// Uses a little Haiku: `cargo test -p claude-hud -- --ignored`.
#[test]
#[ignore = "runs the real Claude"]
fn live_write_after_allow_then_resume() {
    let dir = tempfile::tempdir().unwrap();
    let start = |say: Option<&str>| Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: say.map(str::to_owned),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default"].map(str::to_owned).into(),
        ..Start::default()
    };
    let mut w = window(start(Some("Use the Write tool to create a.txt containing hi. Then say done.")));
    wait(&mut w, |a| !a.chat.asks.is_empty());
    assert!(!dir.path().join("a.txt").exists());
    w.run_steps(3);
    w.get_by_label("Allow").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    assert!(dir.path().join("a.txt").exists());
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));

    let saved = history::sessions(dir.path());
    let saved = saved.iter().find(|s| s.id == id).expect("listed");
    let mut w = window(start(None));
    w.state_mut().resume(id.clone(), saved.file.clone());
    wait(&mut w, |a| a.session.is_some() && a.chat.items.len() > 2);
    w.state_mut().say("Which file did you create? Only its name.".into());
    wait(&mut w, |a| !a.chat.busy);
    assert!(matches!(w.state().chat.items.last(), Some(Item::Text(t)) if t.contains("a.txt")));
    assert_eq!(w.state().chat.session_id, Some(id));
}

/// As `main` gives it. The program itself comes from `cargo build`.
fn look_tool() -> String {
    let exe = std::path::absolute("../../target/debug/claude-hud.exe").unwrap();
    json!({"mcpServers": {"hud": {"command": exe, "args": ["--look-server"], "alwaysLoad": true}}}).to_string()
}

/// Claude sees a picture through our tool, and asks first. Without `Read`, which Haiku takes instead about one time in
/// four. Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_looks_at_a_picture_with_our_tool() {
    let dir = tempfile::tempdir().unwrap();
    let blue: Vec<u8> = [20, 40, 230].repeat(1600 * 900);
    let mut png = png::Encoder::new(std::fs::File::create(dir.path().join("p.png")).unwrap(), 1600, 900);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&blue).unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Which colour is p.png? One word.".into()),
        tools: Some(look_tool()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default", "--disallowedTools", "Read"]
            .map(str::to_owned)
            .into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    let asked = w.state().chat.asks.first().map(|a| a.tool.as_str());
    let tools = |i: &Item| if let Item::Tool(t) = i { Some(t.name.clone()) } else { None };
    let used: Vec<_> = w.state().chat.items.iter().filter_map(tools).collect();
    assert_eq!(asked, Some("mcp__hud__look"), "used {used:?}, said {:?}", texts(&w.state().chat));
    w.run_steps(12);
    w.get_by_label("Allow").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    assert!(matches!(w.state().chat.items.last(), Some(Item::Text(t)) if t.to_lowercase().contains("blue")));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Claude uses a real program that nobody sees. Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_uses_a_hidden_program() {
    let dir = tempfile::tempdir().unwrap();
    let ask = "Open charmap with window_open, put the text Zq7 into its edit field with window_do, then tell me in one \
        line which button became usable by that. End with window_close.";
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some(ask.into()),
        tools: Some(look_tool()),
        extra_args: [
            "--setting-sources",
            "project",
            "--permission-mode",
            "default",
            "--disallowedTools",
            "Bash,PowerShell",
        ]
        .map(str::to_owned)
        .into(),
        ..Start::default()
    });
    let mut asked = Vec::new();
    for _ in 0..12 {
        wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
        let Some(ask) = w.state().chat.asks.first() else { break };
        asked.push(ask.tool.clone());
        w.run_steps(12);
        w.get_by_label("Allow").click();
        w.run_steps(3);
    }
    assert!(["open", "do"].iter().all(|t| asked.contains(&format!("mcp__hud__window_{t}"))), "asked for {asked:?}");
    let last =
        w.state().chat.items.iter().rev().find_map(|i| if let Item::Text(t) = i { Some(t.clone()) } else { None });
    assert!(last.as_ref().is_some_and(|t| t.contains("Copy")), "{last:?}, asked for {asked:?}");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_conversation_moves_to_the_terminal_and_back() {
    // Inside this project, because Claude asks in an unknown folder whether to trust it.
    let dir = tempfile::tempdir_in("../../target").unwrap();
    let start = Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: std::path::absolute(dir.path()).unwrap(),
        model: Some("haiku".into()),
        say: Some("Reply with exactly: zebra-7".into()),
        tools: Some(look_tool()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    };
    let mut w = window(start);
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id.is_some());
    let id = w.state().chat.session_id.clone();
    let screen = |a: &App| if let Tab::Open(t) = &a.tab { t.text() } else { String::new() };
    let pid = |a: &App| if let Tab::Open(t) = &a.tab { t.pid.unwrap() } else { 0 };

    w.run_steps(12);
    w.state_mut().open_tab(None);
    w.run_steps(3);
    wait(&mut w, |a| screen(a).matches("zebra-7").count() >= 2);
    assert!(w.state().session.is_none(), "never open twice");
    let first = pid(w.state());
    wait(&mut w, |a| history::running(pid(a)).is_some_and(|r| Some(r.0) == id));
    w.run_steps(12);
    w.get_by_label("Back to chat").click();
    w.run_steps(3);
    wait(&mut w, |a| a.session.is_some() && a.chat.items.len() >= 2);
    assert!(!claude_link::is_running(first));
    assert_eq!(w.state().chat.session_id, id);

    // A command only the terminal has, then `/exit` there.
    assert!(w.state().start.terminal_commands.iter().any(|c| c == "color"));
    w.state_mut().say("/color red".into());
    wait(&mut w, |a| screen(a).contains("color set") || screen(a).contains("color to"));
    w.run_steps(12);
    w.event(egui::Event::Text("/exit".into()));
    w.run_steps(3);
    std::thread::sleep(Duration::from_millis(500)); // its command menu opens
    w.key_press(egui::Key::Enter);
    wait(&mut w, |a| matches!(a.tab, Tab::Closed) && a.session.is_some());
    assert_eq!(w.state().chat.session_id, id);
}

/// Costs nothing: these commands don't ask the model.
#[test]
#[ignore = "runs the real Claude"]
fn live_command_panel_runs_and_opens_screens() {
    let dir = tempfile::tempdir_in("../../target").unwrap();
    let start = Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: std::path::absolute(dir.path()).unwrap(),
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        commands: true,
        ..Start::default()
    };
    let mut w = window(start);
    w.run_steps(12);
    wait(&mut w, |_| true);
    let end = Instant::now() + Duration::from_secs(30);
    while w.query_by_label("/context").is_none() {
        assert!(Instant::now() < end, "Claude's list did not come");
        std::thread::sleep(Duration::from_millis(30));
        w.step();
    }
    w.run_steps(12);
    w.get_by_label("/context").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy && a.chat.items.len() >= 2);
    let old = w.state().chat.session_id.clone();
    w.get_by_label("/clear").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id != old);
    assert_eq!(w.state().chat.items.len(), 1, "only /clear itself is left");
    w.state_mut().say("/permissions".into());
    w.run_steps(12);
    assert!(w.state().page.is_some() && matches!(w.state().tab, Tab::Closed), "our own page comes first");
    w.get_by_label("Change the rules in Claude's files").click();
    w.run_steps(3);
    // The way back is closed as long as Claude says it is busy, also while it starts.
    let there = |a: &App| if let Tab::Open(t) = &a.tab { t.text().contains("Allow") && !a.tab_busy } else { false };
    wait(&mut w, there);
    w.run_steps(12);
    println!("busy before the click: {}", w.state().tab_busy);
    w.get_by_label("Back to chat").click();
    w.run_steps(3);
    wait(&mut w, |a| matches!(a.tab, Tab::Closed) && a.session.is_some());
}

/// A new version failed the check: the app says so, goes on with the old one, and the owner can still choose the new one.
#[test]
fn a_refused_version_is_shown_and_not_used() {
    let dir = tempfile::tempdir().unwrap();
    let made = |v: u32| claude_link::Installed { version: [9, 0, v], exe: dir.path().join(format!("9.0.{v}")) };
    let mut w = window(Start { exe: made(0).exe, cwd: dir.path().into(), ..Start::default() });
    let refused = Some((made(1), "its list of models can't be read".into()));
    w.state_mut().update(State { good: Some(made(0)), refused, unclear: None });
    w.run_steps(12);
    assert_eq!(w.state().start.exe, made(0).exe);
    w.get_by_label_contains("Claude 9.0.1 failed the check: its list of models");
    w.get_by_label("The app stays on 9.0.0.");
    w.get_by_label("Try anyway").click();
    w.run_steps(3);
    assert_eq!(w.state().start.exe, made(1).exe);
    assert!(w.query_by_label("Try anyway").is_none());
    // Later news does not take the choice back.
    w.state_mut().update(State { good: Some(made(2)), ..State::default() });
    assert_eq!(w.state().start.exe, made(1).exe);
}

#[test]
fn background_work_and_timers_keep_the_old_version() {
    let mut chat = Chat::default();
    let mut feed = |v: serde_json::Value| {
        chat.apply(Event::parse(&v.to_string()));
        chat.idle()
    };
    assert!(!feed(json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b"}]})));
    assert!(feed(json!({"type":"system","subtype":"background_tasks_changed","tasks":[]})));
    let timer = json!({"type":"tool_use","id":"t","name":"ScheduleWakeup","input":{}});
    feed(json!({"type":"assistant","message":{"id":"m","content":[timer]}}));
    assert!(!feed(json!({"type":"result"})));
}

/// Checks the installed versions for real, then moves an open conversation to our copy. Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_checked_version_takes_over_the_open_conversation() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Remember the word pineapple. Reply ok.".into()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id.is_some());
    let id = w.state().chat.session_id.clone();
    let updater = Updater { home: home.path().into(), ..Updater::of_this_user().unwrap() };
    let t = Instant::now();
    let found = updater.look();
    println!("checked in {:?}: {found:?}", t.elapsed());
    let good = found.good.clone().unwrap();
    assert!(good.exe.starts_with(home.path()) && found.refused.is_none());

    w.state_mut().update(found);
    assert!(w.state().outdated);
    w.step(); // idle, so it starts to move
    assert!(w.state().session.is_none());
    w.state_mut().say("Which word did I ask you to remember? Only the word.".into()); // waits for the new process
    wait(&mut w, |a| a.session.is_some() && !a.chat.busy);
    assert!(matches!(w.state().chat.items.last(), Some(Item::Text(t)) if t.to_lowercase().contains("pineapple")));
    assert_eq!(w.state().chat.session_id, id);
    assert!(!w.state().outdated && w.state().start.exe == good.exe);
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// A project with a space in a folder name, for `@`.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("my docs/deep")).unwrap();
    for (file, text) in
        [("app.rs", "x"), ("note.txt", "The secret word is PELICAN."), ("my docs/deep/note two.txt", "x")]
    {
        std::fs::write(dir.path().join(file), text).unwrap();
    }
    dir
}

#[test]
fn mentions_are_found_at_the_cursor() {
    let at = |text: &str, cursor: usize| attach::mention(text, Some(cursor)).map(|(r, q)| (r.start, r.end, q));
    assert_eq!(at("see @src/a now", 10), Some((4, 10, "src/a".into())));
    assert_eq!(at("see @src/a now", 6), Some((4, 10, "s".into())), "the whole word is replaced");
    assert_eq!(at("é @", 3), Some((3, 4, String::new())), "bytes, not characters");
    assert_eq!(at("@\"my do", 7), Some((0, 7, "my do".into())));
    assert_eq!(at("@a\\b", 4), Some((0, 4, "a/b".into())));
    for (text, cursor) in [("me@mail.com", 11), ("see @a now", 10), ("@\"a b\" ", 7), ("none", 4)] {
        assert_eq!(at(text, cursor), None, "{text}");
    }
}

#[test]
fn files_come_from_git_or_the_folder_and_the_best_first() {
    let dir = project();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git").args(args).current_dir(dir.path()).output().unwrap().status.success()
        );
    };
    let mut all = attach::files(dir.path());
    all.sort();
    assert_eq!(all, ["app.rs", "my docs/", "my docs/deep/", "my docs/deep/note two.txt", "note.txt"]);
    assert_eq!(attach::matching(&all, "NOTE"), ["note.txt", "my docs/deep/note two.txt"]);
    assert_eq!(attach::matching(&all, "my docs/")[0], "my docs/");
    git(&["init", "-q"]);
    std::fs::write(dir.path().join(".gitignore"), "app.rs").unwrap();
    let all = attach::files(dir.path());
    assert!(all.iter().any(|f| f == "my docs/deep/note two.txt") && !all.iter().any(|f| f == "app.rs"), "{all:?}");
}

#[test]
fn a_file_is_picked_and_escape_closes_the_menu() {
    let dir = project();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(12);
    w.event(egui::Event::Text("read @tw".into()));
    let row = "my docs/deep/note two.txt";
    wait(&mut w, |a| a.found_files().iter().any(|f| f == row));
    w.run_steps(3);
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert_eq!(w.state().input, "read @\"my docs/deep/note two.txt\" ");
    w.event(egui::Event::Text("and @app".into()));
    w.run_steps(3);
    w.get_by_label("app.rs").click();
    w.run_steps(3);
    assert!(w.state().input.ends_with("and @app.rs "), "{}", w.state().input);
    w.event(egui::Event::Text("@no".into()));
    w.run_steps(3);
    assert!(w.query_by_label("note.txt").is_some(), "{:?} {:?}", w.state().input, w.state().found_files());
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    assert!(w.query_by_label("note.txt").is_none());
    w.state_mut().chat.items.clear();
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert!(tried_to_send(w.state()), "sent as written");
}

fn paste(w: &mut Harness<'static, Window>, color: egui::Color32) {
    w.event(egui::Event::PasteImage(egui::ColorImage::filled([2000, 1000], color).into()));
    w.run_steps(1);
}

#[test]
fn pictures_are_pasted_dropped_and_removed() {
    let dir = project();
    std::fs::write(dir.path().join("bad.png"), "no picture").unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(12);
    paste(&mut w, egui::Color32::BLUE);
    wait(&mut w, |a| a.pictures.len() == 1);
    w.run_steps(3);
    let content = attach::content("", &w.state().pictures, &[]);
    assert_eq!((content.as_array().unwrap().len(), &content[0]["type"]), (1, &json!("image")), "no empty text");
    assert_eq!(attach::content("hi", &w.state().pictures, &[])[1], json!({"type":"text","text":"hi"}));
    w.get_by_label("Remove Pasted picture").click();
    w.run_steps(3);
    assert!(w.state().pictures.is_empty());
    w.state_mut().add(dir.path().join("bad.png"));
    wait(&mut w, |a| matches!(a.chat.items.last(), Some(Item::Note { text, error: true }) if text.contains("bad.png")));
    w.state_mut().add(dir.path().join("my docs/deep/note two.txt"));
    assert_eq!(w.state().input, "@\"my docs/deep/note two.txt\" ");
}

#[test]
fn a_picture_belongs_to_its_message() {
    let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA=="}});
    let line = |content: serde_json::Value| {
        json!({"type":"user","uuid":"u1","isReplay":true,"message":{"role":"user","content":content}}).to_string()
    };
    let with_text = line(json!([image, {"type":"text","text":"what?"}]));
    let alone = line(json!([image, image])).replace("u1", "u2");
    let mut chat = Chat::default();
    chat.said("what?", vec![String::new(); 1], None);
    chat.said("", vec![String::new(); 2], None);
    chat.apply(Event::parse(&with_text));
    chat.apply(Event::parse(&alone));
    assert_eq!(chat.items.len(), 2, "the echo adds nothing");
    assert!(chat.items.iter().all(|i| matches!(i, Item::User { uuid: Some(_), .. })));
    chat.said("so?", vec![], Some("ours".into()));
    chat.apply(Event::parse(&line(json!("so?")).replace("u1", "ours")));
    chat.apply(Event::parse(r#"{"type":"command_lifecycle","state":"started"}"#));
    assert_eq!(chat.items.len(), 3, "known by its id");
    let mut saved = Chat::default();
    saved.apply_saved(&with_text);
    saved.apply_saved(&alone);
    let count = |i: &Item| if let Item::User { pictures, .. } = i { pictures.len() } else { 0 };
    assert_eq!(saved.items.iter().map(count).collect::<Vec<_>>(), [1, 2]);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_file_and_a_picture_go_along() {
    let dir = project();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default", "--tools", ""]
            .map(str::to_owned)
            .into(),
        ..Start::default()
    });
    w.run_steps(12);
    paste(&mut w, egui::Color32::BLUE);
    w.state_mut().input = "Which colour is the picture, and what is the secret word in @note.txt ?".into();
    w.run_steps(1);
    // At once: the message waits for the picture.
    w.get_by_label("Send").click();
    wait(&mut w, |a| a.chat.busy);
    wait(&mut w, |a| !a.chat.busy);
    let Some(Item::Text(answer)) = w.state().chat.items.last() else { panic!("no answer") };
    assert!(answer.contains("PELICAN") && answer.to_lowercase().contains("blue"), "{answer}");
    let users = w
        .state()
        .chat
        .items
        .iter()
        .filter(|i| matches!(i, Item::User { uuid: Some(_), pictures, .. } if pictures.len() == 1));
    assert_eq!(users.count(), 1);
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    assert!(history::sessions(dir.path()).iter().any(|s| s.id == id), "listed, though a picture comes first");
}

/// A saved line: uuid, parent, and the text of the user (`Some`) or a block of Claude.
fn saved(uuid: &str, parent: Option<&str>, role: &str, content: serde_json::Value) -> String {
    json!({"type":role,"uuid":uuid,"parentUuid":parent,"message":{"id":uuid,"role":role,"content":content}}).to_string()
}

fn texts(chat: &Chat) -> Vec<String> {
    let text = |i: &Item| match i {
        Item::User { text, .. } | Item::Text(text) | Item::Note { text, .. } | Item::Reminder(text) => text.clone(),
        Item::Tool(t) => format!("{} {}", t.id, t.result.as_ref().map_or("open", |r| &r.text)),
        Item::Thinking(_) => "thinking".into(),
        Item::Shell(s) => format!("! {} {:?}", s.command, s.output.as_ref().map(|o| &o.out)),
    };
    chat.items.iter().map(text).collect()
}

#[test]
fn branches_left_by_a_rewind_are_hidden_and_parallel_results_stay() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.jsonl");
    let call = |id: &str| json!([{"type":"tool_use","id":id,"name":"Read","input":{}}]);
    let result = |id: &str| json!([{"type":"tool_result","tool_use_id":id,"content":"done"}]);
    let say = |t: &str| json!([{"type":"text","text":t}]);
    let mut lines = vec![
        json!({"type":"attachment","uuid":"h","parentUuid":null}).to_string(),
        saved("u1", Some("h"), "user", json!("first")),
        saved("a1", Some("u1"), "assistant", call("t1")),
        saved("a2", Some("a1"), "assistant", call("t2")),
        saved("r1", Some("a1"), "user", result("t1")),
        saved("r2", Some("a2"), "user", result("t2")),
        saved("a3", Some("r2"), "assistant", say("both read")),
        saved("u2", Some("a3"), "user", json!("dropped")),
        saved("a4", Some("u2"), "assistant", say("dropped too")),
        saved("u3", Some("a3"), "user", json!("instead")),
        saved("a5", Some("u3"), "assistant", say("fine")),
    ];
    let load = |lines: &[String]| {
        std::fs::write(&file, lines.join("\n")).unwrap();
        texts(&history::load(&file).unwrap())
    };
    let live = ["first", "t1 done", "t2 done", "both read", "instead", "fine"];
    assert_eq!(load(&lines), live);
    assert_eq!(history::before(&file, "u3"), Ok(Some("a3".into())));
    assert_eq!(history::before(&file, "u1"), Ok(None), "only a hook's line comes before it");
    assert!(history::before(&file, "nobody").is_err());
    // The chain starts anew after a compaction, whether the line it names is there or not.
    for named in ["a5", "gone"] {
        let mark = json!({"type":"system","subtype":"compact_boundary","uuid":"c","parentUuid":null,"logicalParentUuid":named});
        lines.truncate(11);
        lines.extend([mark.to_string(), saved("u4", Some("c"), "user", json!("after"))]);
        assert_eq!(load(&lines), [&live[..], &["Conversation compacted", "after"]].concat(), "{named}");
    }
}

#[test]
fn going_back_is_offered_only_when_it_can_work() {
    let mut chat = Chat::default();
    let echo = |t: &str| saved(t, None, "user", json!(t)).replacen('{', "{\"isReplay\":true,", 1);
    chat.said("one", vec![], None);
    chat.apply(Event::parse(&echo("one")));
    assert_eq!(chat.way_back(0), None, "Claude works");
    chat.apply(Event::parse(r#"{"type":"result"}"#));
    assert_eq!(chat.way_back(0), Some(("one", "one")));
    chat.apply(Event::parse(r#"{"type":"system","subtype":"compact_boundary"}"#));
    assert_eq!(chat.way_back(0), None, "compacted");
    chat.said("two", vec![], None);
    chat.busy = false;
    assert_eq!(chat.way_back(2), None, "Claude has not read it");
    let none = |v| matches!(Files::read(&v), Files::None(_));
    assert!(none(Err("x".into())) && none(Ok(json!({"canRewind":false}))) && none(Ok(json!({"canRewind":true}))));
    let some = Files::read(&Ok(json!({"canRewind":true,"filesChanged":["a"],"insertions":1,"deletions":2})));
    assert_eq!(some, Files::Change(vec!["a".into()], 1, 2));
}

#[test]
fn background_work_is_listed_and_the_way_back_opens_from_the_message() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    w.state_mut().chat = Chat::default();
    let task = json!({"task_id":"b1","task_type":"local_bash","description":"npm run dev","start_time":1000});
    w.state_mut().event(Event::parse(
        &json!({"type":"system","subtype":"background_tasks_changed","tasks":[task, {"task_id":"b2"}]}).to_string(),
    ));
    w.state_mut().event(Event::parse(&saved("u1", None, "user", json!("make it blue"))));
    w.run_steps(12);
    w.get_by_label("2 in the background");
    w.get_by_label("Stop b2");
    w.get_by_label("Stop npm run dev").click();
    w.run_steps(3);
    let stopping: Vec<bool> = w.state().chat.tasks.iter().map(|t| t.stopping).collect();
    assert_eq!(stopping, [true, false]);

    assert!(w.query_by_label("Go back to here").is_none(), "only under the mouse");
    w.get_by_label("make it blue").hover();
    w.run_steps(3);
    w.get_by_label("Go back to here").click();
    w.run_steps(12);
    assert!(w.query_by_label("Conversation and files").is_none(), "no Claude, no files");
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    assert!(w.state().rewind.is_none());
}

fn shell(a: &App) -> Option<&crate::chat::Shell> {
    a.chat.items.iter().rev().find_map(|i| if let Item::Shell(s) = i { Some(s) } else { None })
}

/// Runs the real PowerShell.
#[test]
fn a_command_runs_and_waits_for_the_next_message() {
    let dir = project();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    w.state_mut()
        .say(r#"!Get-Content note.txt; "é `"quoted`""; [Console]::Error.WriteLine('bad'); cmd /c exit 3"#.into());
    wait(&mut w, |a| shell(a).unwrap().output.is_some());
    let o = shell(w.state()).unwrap().output.clone().unwrap();
    assert_eq!((o.out.as_str(), o.err.as_str(), o.failed), ("The secret word is PELICAN.\né \"quoted\"", "bad", true));
    w.run_steps(3);
    w.get_by_label("Claude gets this with your next message");
    let sent = w.state_mut().chat.take_shells();
    assert!(sent[0].contains("PELICAN") && sent[0].starts_with("<bash-input>Get-Content"));
    assert!(w.state_mut().chat.take_shells().is_empty(), "once");
    let content = attach::content("so?", &[], &sent);
    assert_eq!(content.as_array().unwrap().len(), 2);

    // Read back from a saved session, ours and the terminal's way.
    let mut chat = Chat::default();
    chat.apply_saved(&saved("u", None, "user", content));
    chat.apply_saved(&saved("v", None, "user", json!("<bash-input>dir</bash-input>")));
    chat.apply_saved(&saved("w", None, "user", json!("<bash-stdout>a.txt</bash-stdout><bash-stderr></bash-stderr>")));
    let all = texts(&chat);
    assert!(all[0].contains("PELICAN") && all[1] == "so?" && all[2] == "! dir Some(\"a.txt\")", "{all:?}");
}

#[test]
fn a_command_is_stopped_with_all_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.state_mut().say("!cmd /c \"echo x > started & ping -n 60 127.0.0.1\"".into());
    let started = dir.path().join("started");
    wait(&mut w, |_| started.exists());
    w.run_steps(12);
    w.get_by_label("Stop command").click();
    w.run_steps(2);
    let t = Instant::now();
    wait(&mut w, |a| shell(a).unwrap().output.is_some());
    // By itself it takes a minute; a busy computer needs a few seconds to stop it.
    assert!(t.elapsed() < Duration::from_secs(20));
    assert!(shell(w.state()).unwrap().output.as_ref().unwrap().err.contains("Stopped by the user"));
    drop(w);
    // Windows refuses this while a program still has the folder as its own.
    let gone = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(40));
        std::fs::remove_dir_all(dir.path()).is_ok()
    });
    assert!(gone, "something still runs there");
}

#[test]
fn changes_are_read_from_git_and_a_line_goes_to_the_message() {
    let dir = project();
    let git = |args: &[&str]| {
        let who = ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "core.autocrlf=false"];
        let out = std::process::Command::new("git").args(who).args(args).current_dir(dir.path()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    assert!(changes::read(dir.path()).is_err(), "no git project");
    git(&["init", "-q"]);
    let write = |f: &str, text: &[u8]| std::fs::write(dir.path().join(f), text).unwrap();
    let short = || {
        let all = changes::read(dir.path()).unwrap();
        all.iter().map(|f| format!("{} {:?} +{} -{}", f.path, f.kind, f.plus, f.minus)).collect::<Vec<_>>()
    };
    git(&["add", "app.rs"]);
    assert_eq!(short()[0], "app.rs New +1 -0", "before the first commit");
    write("gone.txt", b"a\nb\n");
    write("long.txt", (1..=40).map(|n| format!("row {n}\n")).collect::<String>().as_bytes());
    git(&["add", "."]);
    git(&["commit", "-qm", "x"]);
    assert!(short().is_empty());

    std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
    let rows = |n: u32| match n {
        2 => "-- looks like a file name\n".into(),
        30 => String::new(),
        n => format!("row {n}\n"),
    };
    write("long.txt", (1..=40).map(rows).collect::<String>().as_bytes());
    write("my docs/deep/note two.txt", "ö changed".as_bytes());
    write("new ü.txt", b"1\n2\n");
    write("raw.bin", &[0, 1, 2]);
    git(&["mv", "note.txt", "moved.txt"]);
    let expected = [
        "gone.txt Deleted +0 -2",
        "long.txt Changed +1 -2",
        "moved.txt Renamed +0 -0",
        "my docs/deep/note two.txt Changed +1 -1",
        "new ü.txt New +2 -0",
        "raw.bin New +0 -0",
    ];
    assert_eq!(short(), expected);
    let all = changes::read(dir.path()).unwrap();
    let changed: Vec<_> = all[1].lines.iter().filter(|l| "+-".contains(l.sign)).map(|l| (l.sign, l.number)).collect();
    assert_eq!(changed, [('-', 2), ('+', 2), ('-', 30)]);
    assert_eq!(all[1].lines.iter().filter(|l| l.sign == '@').count(), 2);

    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    w.state_mut().say("/diff".into());
    wait(&mut w, |a| a.changes.as_ref().is_some_and(|c| c.files.is_some()));
    w.run_steps(12);
    w.get_by_label("6 files");
    w.get_by_label("long.txt").click();
    w.run_steps(3);
    w.get_by_label_contains("-- looks like").click();
    w.run_steps(3);
    assert_eq!(w.state().input, "@long.txt line 2: ");
    w.get_by_label("Back to chat").click();
    w.run_steps(3);
    assert!(w.state().changes.is_none());
}

/// Without Mercurial on this computer there is nothing to check.
#[test]
fn changes_are_read_from_mercurial_too() {
    let hg = |dir: &Path, args: &[&str]| {
        let mut c = std::process::Command::new("hg");
        // Not the settings of whoever runs the test.
        c.args(args).current_dir(dir).env("HGPLAIN", "1").env("HGRCPATH", "").env("HGUSER", "t");
        let out = c.output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    if std::process::Command::new("hg").arg("--version").output().is_err() {
        return;
    }
    let dir = project();
    let dir = dir.path();
    // A Mercurial project inside a Git one: the nearest counts.
    let inner = dir.join("inner");
    std::fs::create_dir_all(inner.join("sub dir")).unwrap();
    std::fs::create_dir(dir.join(".git")).unwrap();
    let write = |f: &str, text: &[u8]| std::fs::write(inner.join(f), text).unwrap();
    let short = |at: &Path| {
        let all = changes::read(at).unwrap();
        all.iter().map(|f| format!("{} {:?} +{} -{}", f.path, f.kind, f.plus, f.minus)).collect::<Vec<_>>()
    };
    hg(&inner, &["init", "."]);
    for f in ["copied.txt", "gone.txt", "missing.txt", "named.txt", "sub dir/ü.txt"] {
        write(f, "ö 1\n2\n".as_bytes());
    }
    write("raw.bin", &[0, 1]);
    hg(&inner, &["add", "-q"]);
    assert_eq!(short(&inner).len(), 6, "before the first commit");
    hg(&inner, &["commit", "-m", "x"]);
    assert!(short(&inner).is_empty());

    hg(&inner, &["remove", "gone.txt"]);
    std::fs::remove_file(inner.join("missing.txt")).unwrap();
    hg(&inner, &["move", "named.txt", "other.txt"]);
    hg(&inner, &["copy", "copied.txt", "a longer name.txt"]);
    write("a longer name.txt", "ö 1\n2\n3\n".as_bytes());
    write("raw.bin", &[0, 2]);
    write("sub dir/ü.txt", "ö 1\nzwei\n".as_bytes());
    write("sub dir/new ß.txt", b"1\n2\n");
    let expected = [
        "a longer name.txt New +1 -0",
        "gone.txt Deleted +0 -2",
        "missing.txt Deleted +0 -0",
        "other.txt Renamed +0 -0",
        "raw.bin Changed +0 -0",
        "sub dir/new ß.txt New +2 -0",
        "sub dir/ü.txt Changed +1 -1",
    ];
    assert_eq!(short(&inner), expected);
    assert_eq!(short(&inner.join("sub dir")), ["new ß.txt New +2 -0", "ü.txt Changed +1 -1"], "from there");
    let all = changes::read(&inner).unwrap();
    assert!(all[2].note.unwrap().contains("hg remove") && all[4].note == Some("Not a text file"));
    let lines: Vec<_> = all[6].lines.iter().map(|l| (l.sign, l.number, l.text.as_str())).collect();
    assert_eq!(lines[1..], [(' ', 1, "ö 1"), ('-', 2, "2"), ('+', 2, "zwei")]);

    let mut w = window(Start { exe: "no-such.exe".into(), cwd: inner.clone(), ..Start::default() });
    w.run_steps(3);
    w.get_by_label("Changes").click();
    wait(&mut w, |a| a.changes.as_ref().is_some_and(|c| c.files.is_some()));
    w.run_steps(12);
    w.get_by_label("7 files");
}

#[test]
fn every_state_of_claude_has_its_own_name() {
    let mut chat = Chat::default();
    let feed = |chat: &mut Chat, v: serde_json::Value| chat.apply(Event::parse(&v.to_string()));
    let stream = |block: serde_json::Value| json!({"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_start","content_block":block}});
    let status = |s: serde_json::Value| json!({"type":"system","subtype":"status","status":s});
    assert_eq!(chat.mood(), Mood::Idle);
    chat.said("go", vec![], None);
    feed(&mut chat, status(json!("requesting")));
    assert_eq!((chat.mood(), chat.doing().as_str()), (Mood::Waiting, "Waiting for Claude"));
    feed(&mut chat, json!({"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"error_status":529}));
    assert_eq!(chat.mood(), Mood::Retrying);
    assert_eq!(chat.doing(), "Claude can't be reached, error 529. Trying again (2 of 10)");
    feed(&mut chat, stream(json!({"type":"thinking"})));
    assert_eq!(chat.mood(), Mood::Thinking, "it came through");
    feed(&mut chat, stream(json!({"type":"text"})));
    assert_eq!(chat.mood(), Mood::Writing);
    feed(&mut chat, stream(json!({"type":"tool_use","name":"Edit"})));
    assert_eq!(chat.mood(), Mood::Editing, "already while it writes the step");
    let tool = json!({"type":"tool_use","id":"t","name":"Bash","input":{"command":"slow"}});
    feed(&mut chat, json!({"type":"assistant","message":{"id":"m","content":[tool]}}));
    assert_eq!((chat.mood(), chat.doing().as_str()), (Mood::Running, "Bash  slow"));
    let inner = json!({"type":"stream_event","parent_tool_use_id":"t","event":{"type":"content_block_start","content_block":{"type":"text"}}});
    feed(&mut chat, inner);
    let result = json!({"type":"tool_result","tool_use_id":"t","content":"ok"});
    feed(&mut chat, json!({"type":"user","message":{"content":[result]}}));
    feed(&mut chat, status(json!("compacting")));
    assert_eq!(chat.mood(), Mood::Compacting);
    feed(&mut chat, status(json!(null)));
    feed(&mut chat, status(json!("requesting")));
    assert_eq!(chat.mood(), Mood::Waiting);
    feed(&mut chat, json!({"type":"result"}));
    assert_eq!(chat.mood(), Mood::Idle);
    chat.apply(Event::Exited { stderr: String::new() });
    assert_eq!(chat.mood(), Mood::Offline);
}

/// Jarvis names one action, so its time is that of this action and not of all before it in the turn.
#[test]
fn each_action_has_its_own_time() {
    const NAP: Duration = Duration::from_millis(120);
    let mut chat = Chat { busy: true, ..Chat::default() };
    let tool = |id: &str| {
        json!({"type": "assistant", "parent_tool_use_id": null, "message": {"role": "assistant", "content":
            [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": id}}]}})
    };
    let result = |id: &str| {
        json!({"type": "user", "parent_tool_use_id": null, "message": {"role": "user", "content":
            [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})
    };
    let writes = json!({"type": "stream_event", "parent_tool_use_id": null, "event": {"type": "content_block_start",
        "content_block": {"type": "tool_use", "name": "Bash"}}});
    let step = |chat: &mut Chat, line: serde_json::Value| {
        chat.apply(Event::parse(&line.to_string()));
        chat.tick();
        let time = chat.action_time();
        std::thread::sleep(NAP);
        chat.tick();
        assert!(chat.action_time() >= time + NAP, "it runs on during one action");
        time
    };
    assert!(step(&mut chat, writes) < NAP);
    assert!(step(&mut chat, tool("a")) >= NAP, "written and run is one action");
    assert!(step(&mut chat, result("a")) < NAP, "done");
    let asks = json!({"type": "system", "subtype": "status", "status": "requesting"});
    assert!(step(&mut chat, asks) < NAP, "waiting for Claude");
    assert!(step(&mut chat, tool("b")) < NAP);
    assert!(step(&mut chat, tool("c")) < NAP, "the next one of the same kind starts at zero");
    assert!(step(&mut chat, result("c")) >= 2 * NAP, "b runs since before c");
    let ask = RECORDED.lines().find(|l| matches!(Event::parse(l), Event::Ask(_))).unwrap();
    assert!(step(&mut chat, serde_json::from_str(ask).unwrap()) < NAP);
    chat.asks.clear();
    chat.tick();
    assert!(chat.action_time() < NAP, "the time of the owner's answer is not that of the tool");
}

#[test]
fn jarvis_moves_differently_in_every_state() {
    moves_differently(jarvis::draw);
}

#[test]
fn jarvis_in_3d_moves_differently_in_every_state_and_can_be_flat() {
    moves_differently(claude_looks::hologram::draw);
    let mut w = window(Start { flat_jarvis: true, ..no_claude() });
    assert!(crate::theme::flat());
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.get_by_label("Settings").click();
    w.run_steps(12);
    w.get_by_label("Jarvis in 3D").click();
    w.run_steps(4);
    assert!(!crate::theme::flat() && !w.state().start.flat_jarvis);
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["jarvis_3d"], "true");
    // He is only in that look.
    w.get_by_label("Claude terminal").click();
    w.run_steps(12);
    assert!(w.query_by_label("Jarvis in 3D").is_none());
    // Clawd has a switch of its own, on at first.
    assert!(!crate::theme::flat_clawd());
    w.get_by_label("Clawd in 3D").click();
    w.run_steps(4);
    assert!(crate::theme::flat_clawd() && !crate::theme::flat());
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!((storage.0["clawd_3d"].as_str(), storage.0["jarvis_3d"].as_str()), ("false", "true"));
}

#[test]
fn the_face_moves_differently_in_every_state() {
    crate::theme::wear(&egui::Context::default(), crate::theme::Look::Night);
    for flat in [false, true] {
        crate::theme::set_flat_cyber(flat);
        moves_differently(crate::face::draw);
    }
}

#[test]
fn cyber_has_a_switch_for_3d_of_her_own() {
    let mut w = window(Start { look: crate::theme::Look::Night, ..no_claude() });
    assert!(!crate::theme::flat_cyber(), "in 3D at first");
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.get_by_label("Settings").click();
    w.run_steps(12);
    assert!(w.query_by_label("Clawd in 3D").is_none());
    w.get_by_label("Cyber in 3D").click();
    w.run_steps(4);
    assert!(crate::theme::flat_cyber() && !crate::theme::flat());
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!((storage.0["cyber_3d"].as_str(), storage.0["jarvis_3d"].as_str()), ("false", "true"));
}

fn moves_differently(draw: fn(Mood, f32, egui::Rect, f32) -> crate::vector::Drawing) {
    let place = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::Vec2::splat(116.0));
    let picture = |mood, t| {
        let mesh = draw(mood, t, place, 1.75).mesh;
        assert!(mesh.is_valid() && mesh.vertices.iter().all(|v| v.pos.is_finite()), "{mood:?} at {t}");
        let seen = mesh.vertices.iter().filter(|v| v.color != egui::Color32::TRANSPARENT);
        assert!(seen.clone().all(|v| place.expand(14.0).contains(v.pos)), "{mood:?} at {t} stays in its place");
        seen.map(|v| (v.pos.x.to_bits(), v.pos.y.to_bits(), v.color)).collect::<Vec<_>>()
    };
    // All the way round, for something that is only wrong at one moment.
    for mood in Mood::ALL {
        for n in 0..300 {
            assert!(!picture(mood, n as f32 * 0.043).is_empty(), "{mood:?}");
        }
    }
    for (n, mood) in Mood::ALL.into_iter().enumerate() {
        let times = [0.3, 0.9, 1.4, 2.2];
        let moves = times.windows(2).any(|t| picture(mood, t[0]) != picture(mood, t[1]));
        assert_eq!(moves, mood != Mood::Offline, "{mood:?}");
        for other in &Mood::ALL[..n] {
            assert_ne!(times.map(|t| picture(mood, t)), times.map(|t| picture(*other, t)), "{mood:?} {other:?}");
            assert_ne!(mood.name(), other.name());
        }
    }
    let shown: Vec<Mood> = (0..80).filter_map(|s| jarvis::demo(Duration::from_secs(s))).map(|d| d.0).collect();
    assert!(shown.len() == 60 && Mood::ALL.iter().all(|m| shown.iter().filter(|s| *s == m).count() == 4), "the demo");
    let turns = std::ptr::fn_addr_eq(draw, claude_looks::hologram::draw as fn(_, _, _, _) -> _);
    assert_eq!(picture(Mood::Idle, 3.0) != picture(Mood::Idle, 8.0), turns, "at rest only the rings in 3D go on");
    assert!(jarvis::pause(Mood::Idle, 3.0).unwrap() > Duration::from_secs(5), "and costs nothing");
}

#[test]
fn jarvis_and_the_lines_stay_where_they_are() {
    // The lines over the whole width of the side panel and of the message field, and where Jarvis is.
    let places = |w: &Harness<'static, Window>, mood: Mood| {
        let edge = w.get_by_label("Collapse").rect().right();
        let mut lines = (Vec::new(), Vec::new());
        for s in &w.output().shapes {
            if let egui::Shape::LineSegment { points: [a, b], .. } = &s.shape
                && a.y == b.y
                && (b.x - a.x).abs() > 100.0
                && a.y > 60.0
            {
                if a.x.max(b.x) < edge + 20.0 {
                    lines.0.push(a.y)
                } else {
                    lines.1.push(a.y)
                };
            }
        }
        lines.0.sort_by(f32::total_cmp);
        let jarvis = w.get_all_by_label(mood.name()).map(|n| n.rect()).find(|r| r.right() < edge + 20.0);
        (lines.0, lines.1, jarvis.unwrap_or_else(|| panic!("{mood:?} is not beside Jarvis")).top())
    };
    let ask = RECORDED.lines().filter(|l| matches!(Event::parse(l), Event::Ask(_)));
    let asks: Vec<&str> = ask.collect();
    let task = json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"a","task_type":"bash","description":"build"}]}).to_string();
    let retry = json!({"type":"system","subtype":"api_retry","attempt":1,"max_retries":10}).to_string();
    let compacting = json!({"type":"system","subtype":"status","status":"compacting"}).to_string();
    let tool = |name: &str| {
        json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t","name":name,"input":{}}]}})
            .to_string()
    };
    let mut all: Vec<(bool, String, Mood)> = vec![
        (false, task, Mood::Background),
        (true, "{}".into(), Mood::Waiting),
        (true, retry, Mood::Retrying),
        (true, compacting, Mood::Compacting),
    ];
    for (name, mood) in [
        ("Read", Mood::Reading),
        ("Edit", Mood::Editing),
        ("Bash", Mood::Running),
        ("Agent", Mood::Agents),
        ("Skill", Mood::Working),
    ] {
        all.push((true, tool(name), mood));
    }
    let live = |kind: &str| {
        json!({"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":kind}}}).to_string()
    };
    all.extend([(true, live("thinking"), Mood::Thinking), (true, live("text"), Mood::Writing)]);
    all.extend(asks.iter().map(|a| (true, a.to_string(), Mood::Asking)));

    for (size, scale) in
        [((1900.0, 1000.0), 1.0), ((1083.0, 553.0), 1.75), ((1280.0, 660.0), 1.25), ((960.0, 700.0), 2.0)]
    {
        let mut w = window(Start { jarvis: true, ..no_claude() });
        w.set_pixels_per_point(scale);
        w.run_steps(2);
        w.set_size(size.into());
        w.run_steps(12);
        w.state_mut().chat = Chat::default();
        w.run_steps(12);
        let rest = places(&w, Mood::Idle);
        assert_eq!(rest.0.len(), 2, "one above and one below Jarvis: {rest:?}");
        assert!(rest.1.iter().any(|y| (y - rest.0[1]).abs() < 0.1), "one line over both panels: {rest:?} {size:?}");
        for (busy, event, mood) in &all {
            w.state_mut().chat = Chat { busy: *busy, ..Chat::default() };
            if event != "{}" {
                w.state_mut().event(Event::parse(event));
            }
            w.run_steps(12);
            assert_eq!(places(&w, *mood), rest, "{mood:?} at {size:?} x {scale}");
        }
        w.state_mut().chat = Chat::default();
        w.state_mut().input = "a\nb\nc\nd\ne\nf\ng\nh\ni".into();
        w.run_steps(12);
        let typed = places(&w, Mood::Idle);
        assert_eq!((&typed.0, typed.2), (&rest.0, rest.2), "a long message at {size:?}");
        // One that waits is above the field, whether something is written in it or not.
        for (text, count) in [("", 1), ("", 3), ("more", 3), ("", 2), ("", 0)] {
            let waiting = (0..count).map(|i| waits(&i.to_string(), "later")).collect();
            w.state_mut().chat = Chat { waiting, ..Chat::default() };
            w.state_mut().input = text.into();
            w.run_steps(12);
            let now = places(&w, Mood::Idle);
            assert_eq!((&now.0, now.2), (&rest.0, rest.2), "{count} waiting, {text:?} written, at {size:?}");
        }
    }
}

#[test]
fn the_demo_is_on_screen() {
    let mut w = window(Start { jarvis: true, demo: true, ..no_claude() });
    w.run_steps(12);
    w.get_by_label("Demo 1 of 15");
    w.get_by_label("Ready");
}

#[test]
fn jarvis_stays_in_place_in_the_look_of_the_terminal_too() {
    let look = crate::theme::Look::Terminal;
    for (size, scale) in [((1900.0, 1000.0), 1.0), ((1083.0, 700.0), 1.75), ((1280.0, 760.0), 1.25)] {
        let mut w = window(Start { jarvis: true, ..no_claude() });
        crate::theme::apply(&w.ctx.clone(), look);
        w.set_pixels_per_point(scale);
        w.run_steps(2);
        w.set_size(size.into());
        w.run_steps(12);
        let top = |w: &Harness<'static, Window>| {
            let edge = w.get_by_label("Collapse").rect().right();
            let all = w.get_all_by_label(Mood::Idle.name()).map(|n| n.rect());
            all.filter(|r| r.right() < edge + 20.0).map(|r| r.top()).next().expect("Jarvis is there")
        };
        w.state_mut().chat = Chat::default();
        w.run_steps(12);
        let rest = top(&w);
        for (text, count) in [("", 1), ("", 3), ("a\nb\nc\nd", 0), ("more", 2), ("", 0)] {
            let waiting = (0..count).map(|i| waits(&i.to_string(), "later")).collect();
            w.state_mut().chat = Chat { waiting, ..Chat::default() };
            w.state_mut().input = text.into();
            w.run_steps(12);
            assert_eq!(top(&w), rest, "{count} waiting, {text:?} written, at {size:?} x {scale}");
        }
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

#[test]
fn jarvis_is_switched_for_each_window() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(Start { jarvis: true, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    w.get_by_label("Not running"); // there is no Claude in this test
    w.get_by_label("J.A.R.V.I.S").click();
    w.run_steps(12);
    assert!(!w.state().pane.jarvis && w.query_by_label("Not running").is_none());
    w.get_by_label("one").click();
    w.run_steps(12);
    assert!(w.query_by_label("Not running").is_none(), "in all tabs of the window");
    let key = w.state().pane.open[1].key;
    w.state_mut().detach(key, None);
    assert!(!w.state().others[0].jarvis, "a new window takes it over");
    w.state_mut().pane.jarvis = true;
    w.run_steps(12);
    assert!(w.state().pane.jarvis && !w.state().others[0].jarvis, "from then on each has its own");
}

#[test]
fn the_bars_shorten_to_one_line_and_back() {
    use crate::theme::Look;
    let (_dir, [one]) = folders(["one"]);
    for look in Look::ALL.map(|l| l.0) {
        let mut w = windows(Start { look, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one.clone()));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let limit = |name: &str, used, left: u64| Limit { name: name.into(), used, resets: Some(now + left + 30) };
        w.state_mut().chat.auto.tokens = Some(360_000);
        w.state_mut().chat.mode = Some("auto".into());
        w.state_mut().chat.limits =
            vec![limit("five_hour", 0.45, 6120), limit("seven_day", 0.3, 4 * 86_400 + 16 * 3600)];
        for (width, height) in [(640.0, 430.0), (960.0, 480.0), (1200.0, 800.0), (1900.0, 800.0)] {
            w.set_size(egui::vec2(width, height));
            w.run_steps(12);
            let at = format!("{look:?} at {width}");
            let long = w.get_by_label_contains("360k / 400k (90%)").rect();
            let button = w.get_by_label("Shorten to one line").rect();
            assert!(button.left() < long.left() + 1.0 && button.right() <= long.left() + 10.5, "{at}: {button} {long}");
            assert!(long.y_range().contains(button.center().y), "{at}: beside the first line, {button} {long}");
            w.get_by_label("Shorten to one line").click();
            w.run_steps(12);
            assert!(w.query_by_label_contains("360k").is_none(), "{at}");
            let mut line =
                vec![w.get_by_label("Context (90%) 400k").rect(), w.get_by_label_contains("5-hour 45%").rect()];
            if width > 1500.0 {
                line.push(w.get_by_label("5-hour 45% 1h 42m").rect());
                line.push(w.get_by_label("Weekly 30% 4d 16h").rect());
                line.push(w.get_by_label("Pace 3 under").rect());
            }
            assert!(line.iter().all(|r| (r.top() - line[0].top()).abs() < 1.0), "{at}: one line, {line:?}");
            let back = w.get_by_label("Show the bars").rect();
            assert!(back.right() <= line[0].left() && back.left() >= 0.0, "{at}: {back} {line:?}");
            line.push(
                w.get_by_label_contains(if look == Look::Terminal { "auto mode on" } else { "permissions" }).rect(),
            );
            let radio = crate::autorun::Mode::CHOICES
                .map(|m| w.get_by_role_and_label(egui::Role::RadioButton, m.name()).rect());
            let right = ["Send", "Add file", "Get it done!"].map(|n| w.get_by_label(n).rect());
            assert!(line.iter().all(|l| l.max.x <= width && l.max.y <= height), "{at}: cut off, {line:?}");
            for r in radio.iter().chain(&right) {
                assert!(line.iter().all(|l| !l.shrink(1.0).intersects(r.shrink(1.0))), "{at}: covered, {line:?} {r}");
            }
            let mut kept = Saved::default();
            eframe::App::save(w.state_mut(), &mut kept);
            assert_eq!(kept.0["short"], "true", "at the next start too");
            w.get_by_label("Show the bars").click();
            w.run_steps(12);
            assert_eq!(w.get_by_label_contains("360k / 400k (90%)").rect(), long, "{at}: as before");
        }
    }
}

#[test]
fn the_side_panel_collapses_to_a_high_button() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    let (orb, button) = (w.get_by_label("J.A.R.V.I.S").rect(), w.get_by_label("Collapse").rect());
    assert!(button.top() >= orb.bottom() && (button.center().x - orb.center().x).abs() < 2.0, "{orb} {button}");
    let field = |w: &Harness<'static, Window>| w.get_by_role(egui::accesskit::Role::MultilineTextInput).rect().left();
    let before = field(&w);
    w.get_by_label("Collapse").click();
    w.run_steps(12);
    assert!(w.query_by_label("Collapse").is_none() && field(&w) < before);
    let r = w.get_by_label("Show the side panel").rect();
    assert!(r.width() < 30.0 && r.height() > 600.0, "{r}");
    w.get_by_label("one").click();
    w.run_steps(12);
    let mut kept = Saved::default();
    eframe::App::save(w.state_mut(), &mut kept);
    assert_eq!(kept.0["narrow"], "true", "in all tabs, and at the next start");
    w.get_by_label("Show the side panel").click();
    w.run_steps(12);
    assert!(w.query_by_label("Collapse").is_some() && (field(&w) - before).abs() < 1.0, "as wide as before");
}

/// The pictures in the panel at the right, from top to bottom.
fn listed<'a>(w: &'a Harness<'static, Window>) -> Vec<egui_kittest::Node<'a>> {
    let left = w.get_by_label("Collapse the pictures and sounds").rect().left() - 1.0;
    let mut all: Vec<_> = w.query_all_by_label("Picture").filter(|p| p.rect().left() >= left).collect();
    all.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    all
}

#[test]
fn sounds_claude_sends_stand_in_the_panel_and_can_be_played_stopped_and_played_again() {
    use crate::{
        theme::Look,
        view::{PLAYED, PLAYS, SHOWN},
    };
    use claude_media::Playing;
    let dir = tempfile::tempdir().unwrap();
    let [one, picture, two, gone] =
        ["Laser_short.wav", "a.png", "A_very_long_name_of_a_sound_that_goes_on_and_on_and_on_Death_12.mp3", "gone.wav"]
            .map(|n| dir.path().join(n));
    for sound in [&one, &two] {
        std::fs::write(sound, "x").unwrap();
    }
    crate::app::save_png(&picture, &egui::ColorImage::filled([400, 200], egui::Color32::RED)).unwrap();
    for look in Look::ALL.map(|l| l.0) {
        let (_dir, mut w) = talk(&[], look);
        w.set_size(egui::vec2(1400.0, 1000.0));
        w.state_mut().pane.assets = true;
        let files = [&one, &picture, &two, &gone];
        let sent: Vec<String> = files.iter().map(|p| format!("  {} → file_uuid: x", p.display())).collect();
        let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":files}}]);
        let result = json!([{"type":"tool_result","tool_use_id":"s","content":sent.join("\n")}]);
        w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
        w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
        w.run_steps(20);
        let long = two.file_stem().unwrap().to_str().unwrap();
        let place = |w: &Harness<'static, Window>, name: &str| w.get_by_label(&format!("Sound {name}")).rect();
        let first = place(&w, "Laser_short");
        assert_eq!(first.size(), egui::vec2(96.0, 96.0), "{look:?}");
        assert!(first.bottom() < place(&w, long).top() && place(&w, long).bottom() < place(&w, "gone").top());

        // Play, stop, play again, and from the start in the middle of it.
        PLAYED.take();
        let press = |w: &mut Harness<'static, Window>, label: &str| {
            let r = w.get_by_label(label).rect();
            assert!(
                first.x_range().contains(r.left()) && first.x_range().contains(r.right()),
                "{look:?} {label}: {r:?}"
            );
            w.get_by_label(label).click();
            w.run_steps(6);
        };
        let below = place(&w, long);
        press(&mut w, "Play Laser_short");
        assert!(w.query_by_label("Play Laser_short").is_none());
        assert_eq!(place(&w, long), below, "{look:?}: two buttons move nothing");
        press(&mut w, "Stop Laser_short");
        assert_eq!(PLAYS.take(), Some(Playing::Over));
        PLAYS.set(Some(Playing::Over));
        w.run_steps(3);
        press(&mut w, "Replay Laser_short");
        press(&mut w, "Replay Laser_short");
        assert_eq!(PLAYED.take(), [one.clone(), one.clone(), one.clone()], "{look:?}");
        // Another one: the first can be played as at first.
        press(&mut w, &format!("Play {long}"));
        w.get_by_label("Play Laser_short");
        assert!(w.query_by_label("Stop Laser_short").is_none());
        // One that is gone can't be, nor one that Windows does not know.
        press(&mut w, "Play gone");
        assert_eq!(PLAYED.take(), std::slice::from_ref(&two), "{look:?}");
        PLAYS.set(Some(Playing::Failed("no".into())));
        w.run_steps(3);
        w.get_by_label(&format!("Play {long}"));

        // The menu of the pictures, which know nothing of the sounds beside them.
        SHOWN.take();
        w.event(egui::Event::PointerMoved(first.left_top() + egui::vec2(10.0, 50.0)));
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Secondary, egui::Modifiers::NONE);
            let pos = first.left_top() + egui::vec2(10.0, 50.0);
            w.event(egui::Event::PointerButton { pos, button, pressed, modifiers });
        }
        w.run_steps(6);
        w.get_by_label("Open its folder").click();
        w.run_steps(6);
        assert_eq!(SHOWN.take(), [format!("/select,\"{}\"", one.display())], "{look:?}");
        listed(&w)[0].click();
        w.run_steps(6);
        w.get_by_label("Large picture");
        assert!(w.query_by_label_contains(" of ").is_none(), "{look:?}: the only one");
        w.key_press(egui::Key::Escape);
        w.run_steps(12);

        // Without the panel there is no button to stop it.
        press(&mut w, "Play Laser_short");
        assert!(PLAYS.take().is_some());
        PLAYS.set(Some(Playing::At(0.5)));
        w.get_by_label("Collapse the pictures and sounds").click();
        w.run_steps(6);
        assert_eq!(PLAYS.take(), None, "{look:?}");
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

#[test]
fn the_wheel_over_a_sound_changes_the_volume_of_all_and_does_not_move_the_list() {
    use crate::view::{set_volume, volume};
    let dir = tempfile::tempdir().unwrap();
    let (_dir, mut w) = talk(&[], crate::theme::Look::Jarvis);
    w.set_size(egui::vec2(1400.0, 1000.0));
    w.state_mut().pane.assets = true;
    let mut files: Vec<PathBuf> = (0..20).map(|n| dir.path().join(format!("s{n}.wav"))).collect();
    files.push(dir.path().join("a.png"));
    for f in &files {
        std::fs::write(f, "x").unwrap();
    }
    crate::app::save_png(&files[20], &egui::ColorImage::filled([400, 200], egui::Color32::RED)).unwrap();
    let sent: Vec<String> = files.iter().map(|p| format!("  {} → file_uuid: x", p.display())).collect();
    let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":files}}]);
    let result = json!([{"type":"tool_result","tool_use_id":"s","content":sent.join("\n")}]);
    w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
    w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
    w.run_steps(30);
    let wheel = |w: &mut Harness<'static, Window>, at: egui::Pos2, by: f32| {
        w.event(egui::Event::PointerMoved(at));
        w.run_steps(2);
        let (unit, source) = (egui::MouseWheelUnit::Point, egui::MouseWheelSource::Wheel);
        let (delta, phase, modifiers) = (egui::vec2(0.0, by), egui::TouchPhase::Move, egui::Modifiers::NONE);
        w.event(egui::Event::MouseWheel { unit, source, delta, phase, modifiers });
        w.run_steps(30);
    };
    let kept = |w: &mut Harness<'static, Window>| {
        let mut kept = Saved::default();
        eframe::App::save(w.state_mut(), &mut kept);
        kept.0["volume"].clone()
    };
    set_volume(1.0);
    let last = w.get_by_label("Sound s19").rect();
    wheel(&mut w, last.center_top() + egui::vec2(0.0, 40.0), -400.0);
    assert!((volume() - 0.5).abs() < 0.01, "{}", volume());
    assert_eq!((w.get_by_label("Sound s19").rect(), kept(&mut w).as_str()), (last, "0.50"));
    // Also over its button, and not beyond the ends.
    let button = w.get_by_label("Play s19").rect().center();
    wheel(&mut w, button, -5000.0);
    assert_eq!((volume(), w.get_by_label("Sound s19").rect()), (0.0, last));
    wheel(&mut w, button, 5000.0);
    assert_eq!((volume(), w.get_by_label("Sound s19").rect()), (1.0, last));

    // Over the picture and beside a square the list moves, and what comes under the mouse then does not take the wheel.
    set_volume(0.5);
    let picture = listed(&w).last().unwrap().rect().center();
    wheel(&mut w, picture, 700.0);
    assert!(w.query_by_label("Sound s19").is_none_or(|s| s.rect().top() > last.top() + 300.0));
    assert_eq!(volume(), 0.5, "the list was moved");
    let before = w.get_by_label("Sound s12").rect();
    wheel(&mut w, egui::pos2(before.left() - 20.0, before.center().y), 100.0);
    assert!(w.get_by_label("Sound s12").rect().top() > before.top() + 50.0);
    assert_eq!(volume(), 0.5, "beside it");
}

#[test]
fn the_panel_at_the_right_lists_all_pictures_the_newest_at_the_bottom() {
    use crate::{theme::Look, view::SHOWN};
    let dir = tempfile::tempdir().unwrap();
    // Each of another shape, so that one sees which it is: the owner's, one Claude looked at, two it sent.
    let sizes = [(400, 400), (400, 200), (100, 400), (400, 100)];
    let files: Vec<PathBuf> = sizes
        .iter()
        .enumerate()
        .map(|(n, (width, height))| {
            let path = dir.path().join(format!("{n}.png"));
            crate::app::save_png(&path, &egui::ColorImage::filled([*width, *height], egui::Color32::RED)).unwrap();
            path
        })
        .collect();
    let image = |n: usize| {
        let data = claude_media::attach_file(&files[n]).unwrap().base64;
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}})
    };
    for look in Look::ALL.map(|l| l.0) {
        let (_dir, mut w) = talk(&[], look);
        w.set_size(egui::vec2(1400.0, 1000.0));
        w.state_mut().pane.assets = true;
        w.run_steps(12);
        w.get_by_label_contains("The pictures and sounds of this conversation show up here");
        let mine = json!([image(0), {"type":"text","text":"Look at this"}]);
        w.state_mut().event(Event::parse(&saved("u", None, "user", mine)));
        let sent: Vec<String> = files[2..].iter().map(|p| format!("  {} → file_uuid: x", p.display())).collect();
        for (id, name, input, content) in [
            ("read", "Read", json!({"file_path": files[1]}), json!([image(1)])),
            ("sent", "SendUserFile", json!({"files": files[2..]}), json!(sent.join("\n"))),
        ] {
            let call = json!([{"type":"tool_use","id":id,"name":name,"input":input}]);
            let result = json!([{"type":"tool_result","tool_use_id":id,"content":content}]);
            w.state_mut().event(Event::parse(&saved(&format!("a{id}"), None, "assistant", call)));
            w.state_mut().event(Event::parse(&saved(&format!("r{id}"), None, "user", result)));
        }
        w.run_steps(20);
        let shapes: Vec<f32> = listed(&w).iter().map(|p| p.rect().size()).map(|s| s.x / s.y).collect();
        assert_eq!(shapes.len(), 4, "{look:?}: {shapes:?}");
        for (shape, (width, height)) in shapes.iter().zip(sizes) {
            assert!((shape / (width as f32 / height as f32) - 1.0).abs() < 0.05, "{look:?}: {shapes:?}");
        }
        let column: Vec<egui::Rect> = listed(&w).iter().map(|p| p.rect()).collect();
        assert!(column.iter().all(|r| r.width() <= 180.5 && r.height() <= 96.5), "{look:?}: {column:?}");
        assert!(column.windows(2).all(|r| r[0].bottom() < r[1].top()), "{look:?}: one below the other {column:?}");
        assert_eq!(w.query_all_by_label("Picture").count(), 8, "{look:?}: those in the chat stay");

        // A click shows it large, and the arrows go through all of the list.
        listed(&w)[1].click();
        w.run_steps(6);
        w.get_by_label("Large picture");
        w.get_by_label("2 of 4");
        w.key_press(egui::Key::ArrowRight);
        w.run_steps(6);
        w.get_by_label("3 of 4");
        w.get_by_label("Close the picture").click();
        w.run_steps(12);

        // The same menu as in the chat. Nobody knows the file of one that was put into a message.
        for (n, file) in [(0, None), (1, Some(&files[1])), (3, Some(&files[3]))] {
            SHOWN.take();
            listed(&w)[n].click_secondary();
            w.run_steps(6);
            w.get_by_label("Open its folder").click();
            w.run_steps(6);
            w.key_press(egui::Key::Escape);
            w.run_steps(6);
            let want: Vec<String> = file.iter().map(|p| format!("/select,\"{}\"", p.display())).collect();
            assert_eq!(SHOWN.take(), want, "{look:?} {n}");
        }

        // More than fit: the newest is in sight, and the list can be scrolled up.
        for n in 0..12 {
            let mine = json!([image(if n == 11 { 2 } else { 1 }), {"type":"text","text":"One more"}]);
            w.state_mut().event(Event::parse(&saved(&format!("more{n}"), None, "user", mine)));
        }
        w.run_steps(30);
        let last = listed(&w).last().unwrap().rect();
        assert!(last.width() < last.height(), "{look:?}: the newest {last:?}");
        assert!(last.bottom() <= w.get_by_label("Collapse the pictures and sounds").rect().top(), "{look:?}: {last:?}");
        w.event(egui::Event::PointerMoved(last.center()));
        let (unit, source) = (egui::MouseWheelUnit::Point, egui::MouseWheelSource::Unknown);
        let modifiers = egui::Modifiers::NONE;
        let (delta, phase) = (egui::vec2(0.0, 5000.0), egui::TouchPhase::Move);
        w.event(egui::Event::MouseWheel { unit, source, delta, phase, modifiers });
        w.run_steps(30);
        let first = listed(&w)[0].rect();
        assert!((first.width() - first.height()).abs() < 1.0, "{look:?}: the oldest {first:?}");
    }
}

#[test]
fn the_panel_with_the_pictures_collapses_to_a_high_button() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    let kept = |w: &mut Harness<'static, Window>| {
        let mut kept = Saved::default();
        eframe::App::save(w.state_mut(), &mut kept);
        kept.0["assets"].clone()
    };
    let r = w.get_by_label("Show the pictures and sounds").rect();
    assert!(r.width() < 30.0 && r.height() > 600.0 && r.right() > 1190.0, "{r}");
    assert_eq!(kept(&mut w), "false");
    w.get_by_label("Show the pictures and sounds").click();
    w.run_steps(12);
    assert!(w.get_by_label("Collapse the pictures and sounds").rect().right() > 1180.0);
    w.get_by_label("one").click();
    w.run_steps(12);
    w.get_by_label("Collapse the pictures and sounds");
    assert_eq!(kept(&mut w), "true", "in all tabs, and at the next start");

    // Too narrow for it, by itself or with the commands: the conversation goes first. It comes back with the room.
    for (width, commands) in [(700.0, false), (1000.0, true)] {
        w.state_mut().start.commands = commands;
        w.set_size(egui::vec2(width, 800.0));
        w.run_steps(12);
        assert!(w.query_by_label("Collapse the pictures and sounds").is_none(), "{width}");
        w.get_by_label("Show the pictures and sounds").click();
        w.run_steps(12);
        assert!(w.query_by_label("Collapse the pictures and sounds").is_none(), "{width}");
        w.state_mut().start.commands = false;
        w.set_size(egui::vec2(1200.0, 800.0));
        w.run_steps(12);
        w.get_by_label("Collapse the pictures and sounds");
    }
    w.get_by_label("Collapse the pictures and sounds").click();
    w.run_steps(12);
    assert_eq!(w.get_by_label("Show the pictures and sounds").rect(), r, "as before");
    assert_eq!(kept(&mut w), "false");
}

#[test]
fn the_modes_are_left_of_the_microphone() {
    use crate::autorun::Mode;
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let start = Start { store: store.clone(), ..no_claude() };
    let mut w = windows(start, Restart::Nothing, Kept::default(), Some(one.clone()));
    w.set_size(egui::vec2(1900.0, 900.0));
    w.run_steps(12);
    let radio = |w: &Harness<'static, Window>, name| w.get_by_role_and_label(egui::Role::RadioButton, name).rect();
    let all = ["AC-SingleTask", "AC-AutoTODOs", "AC-AutoPilot"].map(|n| radio(&w, n));
    let done = w.get_by_role_and_label(egui::Role::Button, "Get it done!").rect();
    let speak = w.get_by_label("Speak").rect();
    assert!(all.windows(2).all(|r| r[0].right() < r[1].left()) && all[2].right() < done.left(), "{all:?} {done}");
    assert!(all.iter().all(|r| (r.center().y - speak.center().y).abs() < 1.0), "on one line: {all:?} {speak}");
    assert!(done.right() < speak.left());
    w.get_by_role_and_label(egui::Role::RadioButton, "AC-AutoTODOs").click();
    w.run_steps(3);
    for answer in ["Cancel", "Yes, turn it on"] {
        w.get_by_role_and_label(egui::Role::Button, "Get it done!").click();
        w.run_steps(12);
        assert_eq!(store.project(&one).agents, None, "not before the answer");
        w.get_by_label(answer).click();
        w.run_steps(12);
        assert!(w.query_by_label(answer).is_none(), "the question is gone");
        assert_eq!(store.project(&one).agents.is_some(), answer != "Cancel");
    }
    let kept = store.project(&one);
    assert_eq!((kept.auto, kept.agents), (Some(Mode::Run), Some(true)));
    assert!(w.state().chat.auto.mode == Mode::Run && w.state().chat.auto.agents, "at once");
    w.get_by_role_and_label(egui::Role::RadioButton, Mode::default().name()).click();
    w.run_steps(3);
    w.get_by_role_and_label(egui::Role::Button, "Get it done!").click();
    w.run_steps(3);
    assert_eq!(store.project(&one), Choices::default(), "the default of the app is no choice");
}

#[test]
fn cleanup_asks_first_and_then_gives_claude_the_whole_task() {
    let mut w = window(no_claude());
    w.run_steps(12);
    for answer in ["Cancel", "Look for files"] {
        w.get_by_label("Cleanup").click();
        w.run_steps(12);
        assert!(w.state().input.is_empty(), "not before the answer");
        w.get_by_label(answer).click();
        w.run_steps(12);
        assert!(w.query_by_label(answer).is_none(), "the question is gone");
    }
    // Without a Claude the words go into the field, so nothing is lost.
    assert_eq!(w.state().input, crate::cleanup::SAID);
    for waits in [false, true] {
        let mut chat = Chat::default();
        let sent = crate::app::compose(&mut chat, crate::cleanup::SAID.into(), Vec::new(), waits).to_string();
        assert!(sent.contains("[Claude HUD] The user clicked Cleanup.") && sent.contains("multiSelect"), "{sent}");
        let said = chat.items.iter().find_map(|i| if let Item::User { text, .. } = i { Some(text) } else { None });
        let shown = if waits { Some(&chat.waiting[0].text) } else { said };
        assert_eq!(shown.map(String::as_str), Some(crate::cleanup::SAID), "the chat stays short");
    }
    assert_eq!(crate::autorun::note(&crate::cleanup::task()), Some("The user clicked Cleanup."));
}

/// Space down or up, as the keyboard sends it.
fn space(w: &mut Harness<'static, Window>, down: bool) {
    if down {
        w.key_down(egui::Key::Space);
        w.event(egui::Event::Text(" ".into()));
    } else {
        w.key_up(egui::Key::Space);
    }
    w.run_steps(3);
}

#[test]
fn with_the_switch_on_space_is_held_to_talk() {
    let whisper = Some(claude_media::Whisper::pretend("hello there"));
    let mut w = window(Start { whisper, ..no_claude() });
    w.run_steps(12);
    // Off: Space is only a space.
    space(&mut w, true);
    space(&mut w, false);
    w.get_by_label("Speak").click();
    w.run_steps(3);
    assert!(w.state().talk);
    w.state_mut().input = "abc".into();
    w.run_steps(3);
    w.key_press(egui::Key::End);
    w.run_steps(3);
    space(&mut w, true);
    std::thread::sleep(Duration::from_millis(350));
    w.run_steps(3);
    assert_eq!(w.state().input, "abc", "what the key typed is gone");
    w.get_by_label_contains("Recording");
    space(&mut w, false);
    // The words come from another thread.
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(10));
        w.run_steps(1);
    }
    assert_eq!(w.state().input, "abc hello there");
    // A short tap stays a space.
    space(&mut w, true);
    space(&mut w, false);
    assert_eq!(w.state().input.matches(' ').count(), 3, "{:?}", w.state().input);
    w.get_by_label("Speak").click();
    w.run_steps(3);
    assert!(!w.state().talk);
}

#[test]
fn compact_gives_claude_the_compact_message_of_the_modes() {
    let mut w = window(no_claude());
    w.run_steps(12);
    w.get_by_label("Compact").click();
    w.run_steps(3);
    assert!(w.state().input.is_empty(), "nothing to compact in an empty chat");
    w.state_mut().chat.items.push(Item::User { text: "Hello".into(), pictures: Vec::new(), uuid: None });
    w.run_steps(3);
    w.get_by_label("Compact").click();
    w.run_steps(3);
    // Without a Claude the words go into the field.
    assert_eq!(w.state().input, "/compact");
    let mut chat = Chat::default();
    let sent = crate::app::compose(&mut chat, "/compact".into(), Vec::new(), false).to_string();
    let modes = serde_json::to_string(&crate::autorun::compact("")).unwrap();
    assert!(sent.contains(modes.trim_matches('"')), "{sent}");
    // The chat says that more went than the command, also when it is read from its file again.
    let shown = crate::autorun::COMPACTED;
    assert!(matches!(chat.items.last(), Some(Item::User { text, .. }) if text == shown));
    assert_eq!(crate::autorun::compact(shown.strip_prefix("/compact").unwrap()), crate::autorun::compact(""));
    let args = &crate::autorun::compact("")["/compact ".len()..];
    let said = format!("<command-name>/compact</command-name>\n<command-args>{args}</command-args>");
    let mut read = Chat::default();
    read.apply(Event::parse(&json!({"type":"user","message":{"role":"user","content":said}}).to_string()));
    assert!(matches!(read.items.last(), Some(Item::User { text, .. }) if text == shown), "{:?}", read.items.len());
}

#[test]
fn the_buttons_are_in_one_line_and_of_one_height() {
    use crate::theme::Look;
    for look in Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        // The first is the owner's window.
        for (width, height) in [(1094.86, 1155.43), (1200.0, 800.0), (1500.0, 900.0), (1900.0, 800.0), (640.0, 800.0)] {
            for short in [false, true] {
                let mut before = Vec::new();
                for busy in [false, true] {
                    w.state_mut().pane.short = short;
                    w.state_mut().chat.busy = busy;
                    w.set_size(egui::vec2(width, height));
                    w.run_steps(12);
                    let at = format!("{look:?} {width} short {short} busy {busy}");
                    let mut all: Vec<_> = crate::autorun::Mode::CHOICES
                        .map(|m| w.get_by_role_and_label(egui::Role::RadioButton, m.name()).rect())
                        .into();
                    all.extend(
                        ["Get it done!", "Timer", "Speak", "Add file", "Send"].map(|n| w.get_by_label(n).rect()),
                    );
                    assert!(!busy || before == all, "{at}: nothing jumps");
                    before.clone_from(&all);
                    all.insert(4, w.get_by_label("Stop").rect());
                    all.insert(0, w.get_by_label("Cleanup").rect());
                    all.insert(0, w.get_by_label("Compact").rect());
                    assert!(all.iter().all(|r| (r.height() - 24.0).abs() < 0.6), "{at}: one height, {all:?}");
                    assert!(all.iter().all(|r| r.min.x >= 0.0 && r.max.x <= width && r.max.y <= height), "{at}");
                    if width > 1000.0 {
                        assert!(all.iter().all(|r| (r.min.y - all[0].min.y).abs() < 0.6), "{at}: one line, {all:?}");
                        assert!(all.windows(2).all(|r| r[0].right() < r[1].left()), "{at}: {all:?}");
                        // Lines between the groups: "Compact" and "Cleanup", the modes, "Get it done!", and what belongs to the message.
                        let mut lines: Vec<f32> = w.get_all_by_label("|").map(|n| n.rect().center().x).collect();
                        lines.sort_by(f32::total_cmp);
                        assert_eq!(lines.len(), 3, "{at}");
                        for (n, line) in [1, 4, 5].into_iter().zip(&lines) {
                            assert!((all[n].right()..all[n + 1].left()).contains(line), "{at}: {lines:?} {all:?}");
                        }
                        // Even: the same between all, also to the lines.
                        for (n, r) in all.windows(2).enumerate() {
                            let gap = r[1].left() - r[0].right() - if [1, 4, 5].contains(&n) { 8.0 } else { 0.0 };
                            assert!((gap - 6.0).abs() < 1.2, "{at}: {gap} after {n}, {all:?}");
                        }
                    }
                }
            }
        }
    }
}

/// The owner, 2026-12-23: consistent over the themes.
#[test]
fn the_buttons_are_as_high_and_in_the_same_place_in_all_looks() {
    use crate::theme::Look;
    for (width, height) in [(1094.86, 1155.43), (1200.0, 800.0), (1900.0, 800.0)] {
        for short in [false, true] {
            let all = Look::ALL.map(|(look, ..)| {
                let mut w = window(Start { look, ..no_claude() });
                w.state_mut().pane.short = short;
                w.set_size(egui::vec2(width, height));
                w.run_steps(12);
                let jarvis = crate::theme::jarvis();
                // The line above goes on over the side panel, and its buttons begin right below.
                let (panel, line) = w.state().lines;
                let top = w.get_by_role_and_label(egui::Role::Button, "Terminal").rect().top();
                assert!(
                    (panel - line).abs() < 0.6 && (top - line - 6.0).abs() < 1.5,
                    "{look:?} {width} {short}: {line} {top}"
                );
                [
                    "Terminal",
                    "Changes",
                    "Commands",
                    jarvis,
                    "Collapse",
                    "Get it done!",
                    "Timer",
                    "Speak",
                    "Add file",
                    "Send",
                ]
                .map(|n| w.get_by_role_and_label(egui::Role::Button, n).rect().y_range())
            });
            for (look, other) in Look::ALL.iter().zip(&all) {
                for (a, b) in all[0].iter().zip(other) {
                    let near = (a.min - b.min).abs() < 0.6 && (a.max - b.max).abs() < 0.6;
                    assert!(near, "{look:?} {width} short {short}: {:?} {other:?}", all[0]);
                }
            }
        }
    }
}

#[test]
fn the_face_comes_together_and_flies_into_its_place() {
    crate::theme::wear(&egui::Context::default(), crate::theme::Look::Night);
    let (middle, size) = (egui::pos2(600.0, 370.0), 280.0);
    let place = egui::Rect::from_min_size(egui::pos2(8.0, 500.0), egui::Vec2::splat(116.0));
    let around = |mesh: egui::Mesh| {
        assert!(mesh.is_valid() && mesh.vertices.iter().all(|v| v.pos.is_finite()));
        let mut all = egui::Rect::NOTHING;
        mesh.vertices.iter().filter(|v| v.color.a() > 60).for_each(|v| all.extend_with(v.pos));
        all
    };
    let seen =
        |t| crate::face::start(t, middle, size, 1.0).mesh.vertices.iter().map(|v| v.color.a() as u32).sum::<u32>();
    assert!(seen(0.0) < seen(0.3) && seen(0.3) < seen(1.0), "line by line");
    let whole = egui::Rect::from_center_size(middle, egui::Vec2::splat(2.0 * size));
    assert!(whole.expand(4.0).contains_rect(around(crate::face::start(1.0, middle, size, 1.0).mesh)));
    let far = |t| around(intro::on_the_way((middle, size), Some(place), t, 1.0)).center().distance(place.center());
    assert!(far(0.0) > far(0.7) && far(0.7) > far(0.9), "{} {} {}", far(0.0), far(0.7), far(0.9));
    assert!(!around(intro::on_the_way((middle, size), Some(place), 1.0, 1.0)).is_positive(), "then she is only there");
}

/// Only in "Night City", and then all of them.
#[test]
fn the_boxes_have_a_cut_corner() {
    use crate::theme::Look;
    for look in Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        w.run_steps(12);
        let button = w.get_by_label("Add file").rect();
        let shapes = &w.output().shapes;
        let cut = shapes.iter().any(|s| match &s.shape {
            egui::Shape::Path(p) => {
                p.closed
                    && p.points.len() == 5
                    && p.points[0].distance(button.min) < 1.5
                    && !p.points.iter().any(|q| q.distance(button.max) < 3.0)
            }
            _ => false,
        });
        assert_eq!(cut, look == Look::Night, "{look:?}");
        let round = |s: &egui::epaint::ClippedShape| matches!(&s.shape, egui::Shape::Rect(r) if r.corner_radius == egui::CornerRadius::same(3) && r.rect.size().min_elem() > 5.0 && r.blur_width == 0.0);
        assert!(look != Look::Night || !shapes.iter().any(round));
    }
}

/// The name of a chosen button must be readable on what is behind it, and so must the outline of the field one writes in.
#[test]
fn what_is_chosen_can_be_read_in_all_looks() {
    use crate::theme::Look;
    let light = |c: egui::Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    let apart = |a, b| (light(a) / light(b)).max(light(b) / light(a));
    for look in Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        w.run_steps(12);
        let s = w.ctx.global_style().visuals.selection;
        assert!(apart(s.bg_fill, s.stroke.color) > 4.0, "{look:?}");
        w.get_by_role(egui::accesskit::Role::MultilineTextInput).focus();
        w.run_steps(4);
        let field = w.get_by_role(egui::accesskit::Role::MultilineTextInput).rect();
        let back = w.ctx.global_style().visuals.panel_fill;
        let seen = w.output().shapes.iter().any(|s| {
            let (rect, color) = match &s.shape {
                egui::Shape::Rect(r) => (r.rect, r.stroke.color),
                egui::Shape::Path(p) => match p.stroke.color {
                    egui::epaint::ColorMode::Solid(c) => (s.shape.visual_bounding_rect(), c),
                    _ => return false,
                },
                _ => return false,
            };
            rect.expand(3.0).contains_rect(field) && rect.height() < field.height() + 40.0 && apart(color, back) > 3.0
        });
        assert!(seen || look == Look::Terminal, "{look:?}");
    }
}

/// Around what is seen of the ring of the start, which is one mesh with far more in it than all others.
fn ring_on_screen(w: &Harness<'static, Window>) -> egui::Rect {
    let mut all = egui::Rect::NOTHING;
    for s in &w.output().shapes {
        if let egui::Shape::Mesh(m) = &s.shape
            && m.vertices.len() > 9000
        {
            m.vertices.iter().filter(|v| v.color.a() > 40).for_each(|v| all.extend_with(v.pos));
        }
    }
    all
}

#[test]
fn the_ring_of_the_start_is_round() {
    let mut w = window(Start { intro: true, flat_jarvis: true, ..no_claude() });
    for (size, scale) in [((1200.0, 800.0), 1.0), ((1083.0, 553.0), 1.75), ((2000.0, 1100.0), 1.25)] {
        w.set_size(size.into());
        w.set_pixels_per_point(scale);
        w.run_steps(2);
        let all = ring_on_screen(&w);
        let shape = all.width() / all.height();
        assert!(all.is_positive() && (shape - 1.0).abs() < 0.01, "{shape} at {size:?} x {scale}");
    }
}

#[test]
fn the_ring_of_the_start_lands_in_the_place_of_jarvis() {
    let ring = ring_on_screen;
    let through = |jarvis: bool, narrow: bool, intro: bool| {
        let mut w = window(Start { intro, jarvis, narrow, flat_jarvis: true, ..no_claude() });
        w.step();
        let start = ring(&w);
        let (mut seen, end) = (Vec::new(), Instant::now() + Duration::from_secs(20));
        while intro && w.query_by_label("Show the side panel").is_none() && w.query_by_label("Collapse").is_none() {
            assert!(Instant::now() < end, "the start does not end");
            w.step();
        }
        let until = Instant::now() + intro::LANDING + Duration::from_millis(300);
        while Instant::now() < until {
            seen.push((ring(&w), w.state().app().unwrap().jarvis_light));
            w.step();
        }
        (w, start, seen)
    };

    let (w, start, seen) = through(true, false, true);
    let first = seen[0].0;
    let place = w.state().app().unwrap().jarvis_at.expect("he is on screen");
    // Its clock runs before its first picture: a busy computer shows it a little later on its way.
    let (gone, way) = (first.center().distance(start.center()), start.center().distance(place.center()));
    assert!(gone < way / 3.0, "it goes on where it was: {start:?} {first:?}");
    assert!(seen[0].1 < 0.1, "his place is still empty");
    let last = seen.iter().rfind(|s| s.0.is_positive()).unwrap().0;
    let far = |r: egui::Rect| r.center().distance(place.center());
    // How far it comes is checked in `intro.rs`: here a busy computer may show only a few pictures of it.
    assert!(far(last) < far(first), "{last:?} is not on its way to {place:?}");
    assert_eq!(seen.last().unwrap().1, 1.0, "then he is there as always");
    assert!(!ring(&w).is_positive(), "and the ring is gone");

    for (jarvis, narrow, intro) in [(false, false, true), (true, true, true), (true, false, false)] {
        let (_, _, seen) = through(jarvis, narrow, intro);
        assert!(seen.iter().all(|s| !s.0.is_positive() && s.1 == 1.0), "{jarvis} {narrow} {intro}");
    }

    // A key ends it at once, and is not lost.
    let mut w = window(Start { intro: true, jarvis: true, ..no_claude() });
    while w.query_by_label("Collapse").is_none() {
        w.step();
    }
    assert!(w.state().app().unwrap().jarvis_light < 1.0);
    w.event(egui::Event::Text("h".into()));
    w.step();
    assert!(!ring(&w).is_positive() && w.state().app().unwrap().jarvis_light == 1.0);
    w.run_steps(2);
    assert_eq!(w.state().input, "h");
}

/// Around what is drawn of Clawd: blocks in the colour of its body, and as big. In 3D all of it is one mesh.
fn clawds(w: &Harness<'static, Window>) -> Vec<egui::Rect> {
    let body = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Rect(r) if r.fill == crate::theme::accent() => Some(r.rect),
        _ => None,
    };
    let solid = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Mesh(m) if !crate::theme::flat_clawd() && (300..3000).contains(&m.vertices.len()) => {
            Some(m.calc_bounds())
        }
        _ => None,
    };
    let shape = |r: &egui::Rect| (1.1..2.6).contains(&(r.width() / r.height())) && r.width() > 45.0;
    w.output()
        .shapes
        .iter()
        .filter_map(|s| if crate::theme::flat_clawd() { body(s) } else { solid(s) })
        .filter(shape)
        .collect()
}

#[test]
fn clawd_walks_in_jumps_into_its_place_and_hunts_the_mouse() {
    clawd_comes_and_hunts(true);
}

#[test]
fn clawd_in_3d_walks_in_jumps_into_its_place_and_hunts_the_mouse() {
    clawd_comes_and_hunts(false);
}

fn clawd_comes_and_hunts(flat_clawd: bool) {
    let look = crate::theme::Look::Terminal;
    let mut w = window(Start { intro: true, jarvis: true, look, flat_clawd, ..no_claude() });
    let (mut seen, end) = (Vec::new(), Instant::now() + Duration::from_secs(20));
    while w.query_by_label("Collapse").is_none() {
        assert!(Instant::now() < end, "the start does not end");
        w.step();
        seen.extend(clawds(&w));
    }
    // In 3D its outline changes a little as the feet come down.
    let back = if flat_clawd { 0.6 } else { 2.0 };
    assert!(seen.is_sorted_by(|a, b| a.center().x >= b.center().x - back), "from the right, never back: {seen:?}");
    // The last picture is already one of the jump: on a busy computer it may have left by then.
    assert!(seen.iter().rev().take(2).any(|r| (r.center().x - 600.0).abs() < 30.0), "it stops in the middle");
    // Without a Claude it would sleep.
    w.state_mut().app_mut().unwrap().chat = Chat::default();
    let until = Instant::now() + intro::LANDING + Duration::from_millis(300);
    while Instant::now() < until {
        w.step();
        assert!(clawds(&w).len() <= 1, "never two of it");
        seen.extend(clawds(&w));
    }
    // On a busy computer the last picture may still be one of the way there.
    w.run_steps(2);
    // Where it is at rest: in a game of its own (a nap, a jump) it is lower or higher, and is there again only in the next such game.
    while crate::clawd::game(w.ctx.input(|i| i.time % 7200.0) as f32).is_some() {
        w.step();
    }
    let place = w.state().app().unwrap().jarvis_at.expect("it has room");
    let home = clawds(&w)[0];
    assert!(place.contains_rect(home), "{home:?} in {place:?}");
    let sizes: Vec<f32> = seen.iter().map(|r| r.width()).collect();
    // How many pictures the wait gives depends on the computer, and the last one may be of a game: any of the last will do.
    let arrived = sizes.iter().rev().take(40).any(|wide| (wide - home.width()).abs() < 1.5);
    assert!(sizes[0] > 2.0 * home.width() && arrived, "{sizes:?} to {home:?}");

    // The mouse comes near: it leaves its place, which itself stays where it is.
    w.hover_at(home.center() + egui::vec2(50.0, 5.0));
    let (mut far, until) = (0.0_f32, Instant::now() + Duration::from_millis(1500));
    while Instant::now() < until {
        w.step();
        far = far.max(clawds(&w).first().map_or(0.0, |r| r.center().distance(home.center())));
        assert_eq!(w.state().app().unwrap().jarvis_at, Some(place));
    }
    assert!(far > 10.0, "it went only {far}");
    w.hover_at(egui::pos2(900.0, 300.0));
    let mut steps = 0;
    while clawds(&w).first().is_none_or(|r| r.center().distance(home.center()) > 1.0) {
        assert!(steps < 400, "it does not go home: {:?}, {home:?}", clawds(&w));
        w.step();
        steps += 1;
    }
}

/// Fails when Anthropic draws its mascot in another way: then `clawd.rs` has to follow. Needs no usage and no account.
#[test]
#[ignore = "runs the real Claude"]
fn live_clawd_is_still_the_one_of_claude() {
    let (home, dir) = (tempfile::tempdir().unwrap(), project());
    let folder = dir.path().to_string_lossy().replace('\\', "/");
    let known = json!({"hasCompletedOnboarding": true, "theme": "dark", "projects": {folder: {"hasTrustDialogAccepted": true}}});
    std::fs::write(home.path().join(".claude.json"), known.to_string()).unwrap();
    let env = [("CLAUDE_CONFIG_DIR", home.path().to_str().unwrap())];
    let exe = claude_link::newest().expect("Claude is installed").exe;
    let t = crate::terminal::Terminal::start(&egui::Context::default(), None, &exe, &[], dir.path(), &env).unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while !crate::clawd::DRAWN.iter().all(|line| t.text().contains(line.trim())) {
        assert!(Instant::now() < end, "it looks different now:\n{}", t.text());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_start_powers_up_and_the_first_letter_is_kept() {
    let ring = |t| intro::ring(t, egui::pos2(300.0, 300.0), 250.0, 1.0).mesh.vertices;
    let dark = ring(-1.0);
    let seen = dark.iter().filter(|v| v.color.a() > 0).count();
    let lit = |t| ring(t).iter().zip(&dark).filter(|(now, dark)| dark.color.a() > 0 && now.color != dark.color).count();
    let steps: Vec<usize> = [0.0, 0.2, 0.4, 0.6, 0.8].map(lit).into();
    assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
    assert_eq!(lit(1.0), seen, "all is lit at the end");

    let dir = tempfile::tempdir().unwrap();
    let start = || Start { exe: "no-such.exe".into(), cwd: dir.path().into(), intro: true, ..Start::default() };
    let mut w = window(start());
    w.run_steps(2);
    assert!(w.query_by_label("Collapse").is_none());
    w.event(egui::Event::Text("h".into()));
    w.run_steps(3);
    w.event(egui::Event::Text("i".into()));
    w.run_steps(2);
    assert_eq!(w.state().input, "hi");
    let mut w = window(start());
    let end = Instant::now() + Duration::from_secs(10);
    while w.query_by_label("Collapse").is_none() {
        assert!(Instant::now() < end, "it does not end by itself");
        std::thread::sleep(Duration::from_millis(30));
        w.step();
    }
}

#[test]
fn a_sign_comes_only_when_wanted_and_the_window_is_not_in_use() {
    use egui::{UserAttentionType::Informational, ViewportCommand, ViewportId};
    let all = Notify { asks: false, done: true, flash: false, sound: true };
    assert_eq!(Notify::read(&all.written()), all);
    assert_eq!(Notify::read(&Notify::default().written()), Notify::default());
    assert_eq!(Notify::default().written(), "asks done flash", "no sound by itself");

    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(12);
    let flashes = |w: &mut Harness<'static, Window>, in_use: bool, event: &str| {
        w.input_mut().viewports.get_mut(&ViewportId::ROOT).unwrap().focused = Some(in_use);
        w.state_mut().event(Event::parse(event));
        w.step();
        let commands = &w.output().viewport_output[&ViewportId::ROOT].commands;
        commands.contains(&ViewportCommand::RequestUserAttention(Informational))
    };
    let done = r#"{"type":"result"}"#;
    let ask = RECORDED.lines().find(|l| matches!(Event::parse(l), Event::Ask(_))).unwrap();
    assert!(flashes(&mut w, false, done) && flashes(&mut w, false, ask));
    assert!(!flashes(&mut w, true, done) && !flashes(&mut w, true, ask), "the owner is looking");
    assert!(!flashes(&mut w, false, r#"{"type":"result","terminal_reason":"aborted_streaming"}"#), "stopped by hand");
    let running = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b","task_type":"local_bash","description":"build"}]}"#;
    w.state_mut().event(Event::parse(running));
    assert_eq!(w.state().chat.tasks.len(), 1);
    assert!(!flashes(&mut w, false, done), "work in the background wakes Claude again");
    assert!(flashes(&mut w, false, ask), "a question always");
    w.state_mut().chat = Chat::default();
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Notifications");
    w.get_by_label("is done and nothing goes on by itself").click();
    w.run_steps(3);
    assert!(!flashes(&mut w, false, done), "switched off");
}

#[test]
fn the_sign_for_a_play_test_can_be_chosen_and_tried_in_the_settings() {
    use egui::{UserAttentionType::Critical, ViewportCommand, ViewportId};
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.set_size(egui::vec2(1200.0, 1400.0));
    w.run_steps(12);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Notifications");
    assert!(w.query_by_label("PLAY-TEST STARTING").is_none());
    let flashes = |w: &Harness<'static, Window>| {
        let commands = &w.output().viewport_output[&ViewportId::ROOT].commands;
        commands.contains(&ViewportCommand::RequestUserAttention(Critical))
    };
    let try_it = |w: &mut Harness<'static, Window>| {
        w.get_by_label("Try it").click();
        (0..6).fold(false, |flashed, _| {
            w.step();
            flashed | flashes(w)
        })
    };
    assert!(try_it(&mut w), "the taskbar too");
    assert_eq!(w.state().alert.sounds, 1);
    w.get_by_label("Example project");
    w.get_by_label("Got it").click();
    w.run_steps(4);
    assert!(w.query_by_label("PLAY-TEST STARTING").is_none());

    w.get_by_label("Show a large notice on top of all windows").click();
    w.get_by_label("Flash in the taskbar until I use the window").click();
    w.get_by_label("Bell").click();
    w.run_steps(4);
    assert!(!try_it(&mut w));
    assert!(w.query_by_label("PLAY-TEST STARTING").is_none());
    assert_eq!(w.state().alert.sounds, 2);
    let mut kept = Saved::default();
    eframe::App::save(w.state_mut(), &mut kept);
    assert_eq!(kept.0["play_alert"], "stay sound Bell 0.50");
}

#[test]
fn the_icon_is_round_and_bright_in_the_middle() {
    for size in [16, 256] {
        let i = icon::drawn(size, true, "jarvis");
        let at = |x: u32, y: u32| &i[((y * size + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0)[3], 0, "clear corners");
        let eye = at(size / 2, size / 2);
        assert!(eye[0] > 240 && eye[0] > eye[1] && eye[1] > eye[2], "an orange eye: {eye:?}");
    }
}

#[test]
fn each_look_has_its_own_icon() {
    let all: Vec<_> = crate::theme::Look::ALL.iter().flat_map(|l| [(l.1, true), (l.1, false)]).collect();
    for size in [16, 28, 256] {
        let drawn: Vec<_> = all.iter().map(|(look, open)| icon::drawn(size, *open, look)).collect();
        for (n, one) in drawn.iter().enumerate() {
            assert!(one.len() == (size * size * 4) as usize && !drawn[..n].contains(one), "{:?} in {size}", all[n]);
        }
        let clawd = drawn[2].as_chunks::<4>().0;
        let mirrored = clawd.chunks(size as usize).all(|row| row.iter().eq(row.iter().rev()));
        assert!(mirrored, "Clawd has two equal sides in {size}");
    }
}

#[test]
fn agents_are_in_the_menu() {
    let info = json!({"agents":[{"name":"Explore","description":"Looks\nmore"},{"name":"my:one"}]});
    assert_eq!(attach::agents(&info, "expl"), [("agent-Explore".into(), "Looks".into())]);
    assert_eq!(attach::agents(&info, "").len(), 2);
    assert!(attach::agents(&json!(null), "").is_empty());
}

#[test]
fn pictures_are_drawn_in_the_chat_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    paste(&mut w, egui::Color32::BLUE);
    wait(&mut w, |a| a.pictures.len() == 1);
    let data = w.state().pictures[0].data.clone();
    let again = attach::Picture::again(&w.ctx, data.clone()).unwrap();
    assert_eq!(attach::content("", &[again], &[]), attach::content("", &w.state().pictures, &[]), "the same to Claude");
    assert!(attach::Picture::again(&w.ctx, "????".into()).is_none());
    w.state_mut().pictures.clear();
    w.state_mut().chat = Chat::default();
    let image = |data: &str| json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}});
    w.state_mut().event(Event::parse(&saved("u", None, "user", json!([image(&data), image("no picture")]))));
    let call = json!([{"type":"tool_use","id":"t","name":"Shot","input":{}}]);
    w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
    let result = json!([{"type":"tool_result","tool_use_id":"t","content":[image(&data)]}]);
    w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
    w.state_mut().start.detail = Detail::Everything;
    w.run_steps(12);
    assert_eq!(w.query_all_by_label("Picture").count(), 2, "the owner's and the tool's");
    w.get_by_label("A picture that can't be shown");

    // A click shows it large, until the X, a click beside it or Escape.
    for way in ["x", "beside", "escape"] {
        w.get_all_by_label("Picture").next().unwrap().click();
        w.run_steps(12);
        let large = w.get_by_label("Large picture").rect();
        assert!(w.ctx.content_rect().contains_rect(large), "{large:?}");
        match way {
            "x" => w.get_by_label("Close the picture").click(),
            "escape" => w.key_press(egui::Key::Escape),
            _ => {
                let corner = egui::pos2(5.0, 5.0);
                for pressed in [true, false] {
                    let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
                    w.event(egui::Event::PointerMoved(corner));
                    w.event(egui::Event::PointerButton { pos: corner, button, pressed, modifiers });
                }
            }
        }
        w.run_steps(12);
        assert!(w.query_by_label("Large picture").is_none(), "closed by {way}");
        assert_eq!(w.query_all_by_label("Picture").count(), 2);
    }
}

/// The result of Claude Code repeats each question.
#[test]
fn an_answered_question_is_there_once_with_its_answer() {
    use crate::theme::Look;
    let options = json!([{"label":"Red","description":"like fire"},{"label":"Blue","description":"like the sky"}]);
    let ask = |text: &str, many: bool| json!({"question":text,"header":"H","multiSelect":many,"options":options});
    let (one, two) = ("It is \"ready\".\n\nWhich color?", "Which of these, too?");
    // Nothing of it may be missing on screen, or the owner can't tell whether Claude got all of it.
    let long = format!("Green, {}\nand\nmore\nlines,\nto the end", "with a long note, ".repeat(40));
    let cases = [
        (
            vec![ask(one, false)],
            format!("The user answered: \"{one}\"=\"{long}\". Read the answers carefully — they may request changes."),
            vec![long.as_str()],
        ),
        (
            vec![ask(one, false)],
            format!(
                "Your questions have been answered: \"{one}\"=\"Red\". You can now continue with these answers in mind."
            ),
            vec!["Red"],
        ),
        (
            vec![ask(one, false)],
            format!(
                "The user answered: \"{one}\"=\"Green. Say \"hi\". Then go\". Read the answers carefully — they may request changes."
            ),
            vec!["Green. Say \"hi\". Then go"],
        ),
        (
            vec![ask(one, false), ask(two, true)],
            format!(
                "Your questions have been answered: \"{one}\"=\"Blue\", \"{two}\"=\"Red, Blue, and more\". You can now continue."
            ),
            vec!["Blue", "Red, Blue, and more"],
        ),
    ];
    for look in Look::ALL.map(|l| l.0) {
        for (questions, result, answers) in &cases {
            for open in [false, true] {
                let mut w = window(Start { look, ..no_claude() });
                w.set_size(egui::vec2(1200.0, 1000.0));
                w.state_mut().chat = Chat::default();
                let call =
                    json!([{"type":"tool_use","id":"q","name":"AskUserQuestion","input":{"questions":questions}}]);
                w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
                let told = json!([{"type":"tool_result","tool_use_id":"q","content":result}]);
                w.state_mut().event(Event::parse(&saved("r", None, "user", told)));
                w.run_steps(12);
                if open {
                    w.get_by_label_contains("AskUserQuestion").click();
                    w.run_steps(20);
                }
                let tool = w.state().chat.items.iter().find_map(|i| if let Item::Tool(t) = i { Some(t) } else { None });
                assert_eq!(crate::chat::answers(tool.unwrap()).unwrap(), *answers);
                let count = |text: &str| w.query_all_by_label_contains(text).count();
                assert_eq!(count("Which color?"), 1, "{look:?} {open}");
                assert_eq!(count("have been answered") + count("The user answered") + count("carefully"), 0);
                if open {
                    let first = answers[0];
                    assert_eq!(
                        count("✔ Red"),
                        usize::from(first == "Red" || answers.len() == 2),
                        "{look:?} {answers:?}"
                    );
                    assert_eq!(count("You: Green"), usize::from(first.starts_with("Green")));
                    assert_eq!(count("You: and more"), usize::from(answers.len() == 2));
                } else {
                    assert_eq!(count(&format!("You: {}", answers[0])), 1, "{look:?} {answers:?}");
                }
            }
        }
    }
    // Written in another way: then all of it is shown.
    let mut w = window(Start { detail: Detail::Everything, ..no_claude() });
    let call = json!([{"type":"tool_use","id":"q","name":"AskUserQuestion","input":{"questions":[ask(two, false)]}}]);
    w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
    let told = json!([{"type":"tool_result","tool_use_id":"q","content":"Some new form: Red"}]);
    w.state_mut().event(Event::parse(&saved("r", None, "user", told)));
    w.run_steps(12);
    w.get_by_label_contains("Some new form: Red");
    crate::theme::apply(&egui::Context::default(), Default::default());
}

#[test]
fn the_wheel_zooms_a_large_picture_and_never_below_its_first_size() {
    use crate::theme::Look;
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<_> = (0..2).map(|n| dir.path().join(format!("{n}.png"))).collect();
    for path in &names {
        crate::app::save_png(path, &egui::ColorImage::filled([400, 200], egui::Color32::RED)).unwrap();
    }
    for look in Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        w.set_size(egui::vec2(1200.0, 900.0));
        w.state_mut().chat = Chat::default();
        let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":names}}]);
        w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
        let sent: Vec<String> = names.iter().map(|p| format!("  {} → file_uuid: x", p.display())).collect();
        let result = json!([{"type":"tool_result","tool_use_id":"s","content":sent.join("\n")}]);
        w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
        w.run_steps(20);
        w.get_all_by_label("Picture").next().unwrap().click();
        w.run_steps(12);
        let rect = |w: &Harness<'static, Window>| w.get_by_label("Large picture").rect();
        let wheel = |w: &mut Harness<'static, Window>, at: egui::Pos2, by: f32| {
            w.event(egui::Event::PointerMoved(at));
            let (unit, source) = (egui::MouseWheelUnit::Point, egui::MouseWheelSource::Wheel);
            let (delta, phase, modifiers) = (egui::vec2(0.0, by), egui::TouchPhase::Move, egui::Modifiers::NONE);
            w.event(egui::Event::MouseWheel { unit, source, delta, phase, modifiers });
            w.run_steps(30);
        };
        let first = rect(&w);
        wheel(&mut w, first.center(), -500.0);
        assert_eq!((rect(&w), w.state().cache.zoomed().0), (first, 1.0), "{look:?}: not smaller than it opens");

        wheel(&mut w, first.center(), 100.0);
        let larger = rect(&w);
        assert!(larger.width() > first.width() * 1.3, "{look:?}: {larger:?}");
        assert!((larger.aspect_ratio() - 2.0).abs() < 0.02, "{look:?}: {larger:?}");

        // Larger than the window: it stays in it, and what is under the mouse stays there.
        wheel(&mut w, first.center(), 200.0);
        let (at, under) =
            (rect(&w).center() + egui::vec2(200.0, 50.0), |w: &Harness<'static, Window>, at: egui::Pos2| {
                let (zoom, middle) = w.state().cache.zoomed();
                middle + (at - rect(w).center()) / (first.size() * zoom)
            });
        let before = under(&w, at);
        wheel(&mut w, at, 60.0);
        assert!(w.ctx.content_rect().contains_rect(rect(&w)), "{look:?}");
        assert!((under(&w, at) - before).length() < 0.01, "{look:?}: {before:?} {:?}", under(&w, at));

        // Dragged to the right one sees more of its left, but never beyond its edge, and it does not close.
        let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
        let middle = w.state().cache.zoomed().1;
        for far in [60.0, 5000.0] {
            let from = rect(&w).center();
            w.event(egui::Event::PointerButton { pos: from, button, pressed: true, modifiers });
            w.event(egui::Event::PointerMoved(from));
            w.run_steps(2);
            let to = from + egui::vec2(far, 0.0);
            w.event(egui::Event::PointerMoved(to));
            w.run_steps(2);
            w.event(egui::Event::PointerButton { pos: to, button, pressed: false, modifiers });
            w.run_steps(4);
            let (zoom, now) = w.state().cache.zoomed();
            let left = now.x - rect(&w).width() / (first.width() * zoom) / 2.0;
            assert!(now.x < middle.x && left > -0.001, "{look:?}: {now:?}, left {left}");
        }

        wheel(&mut w, first.center(), 50000.0);
        assert!(w.state().cache.zoomed().0 <= 8.0, "{look:?}");
        // The next one opens as ever, and so does this one after all the way back.
        w.key_press(egui::Key::ArrowRight);
        w.run_steps(12);
        assert_eq!((rect(&w), w.state().cache.zoomed().0), (first, 1.0), "{look:?}");
        wheel(&mut w, first.center(), 300.0);
        wheel(&mut w, first.center(), -5000.0);
        assert_eq!((rect(&w), w.state().cache.zoomed().0), (first, 1.0), "{look:?}");
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

#[test]
fn the_arrow_keys_go_through_the_pictures_of_a_message() {
    use crate::theme::Look;
    let dir = tempfile::tempdir().unwrap();
    // Each of another shape, so that one sees which it is. Larger than the small ones in the chat.
    let sizes = [(400, 100), (400, 200), (400, 400), (100, 400), (200, 400)];
    let mut names = Vec::new();
    for (n, (width, height)) in sizes.into_iter().enumerate() {
        let path = dir.path().join(format!("{n}.png"));
        crate::app::save_png(&path, &egui::ColorImage::filled([width, height], egui::Color32::RED)).unwrap();
        names.push(path);
    }
    // One that is no picture, and one that is gone.
    std::fs::write(dir.path().join("list.txt"), "a").unwrap();
    names.insert(1, dir.path().join("list.txt"));
    names.insert(3, dir.path().join("gone.png"));
    for look in Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        w.set_size(egui::vec2(1200.0, 900.0));
        w.state_mut().chat = Chat::default();
        let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":names}}]);
        w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
        let sent: Vec<String> = names.iter().map(|p| format!("  {} → file_uuid: x", p.display())).collect();
        let result = json!([{"type":"tool_result","tool_use_id":"s","content":sent.join("\n")}]);
        w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
        w.state_mut().input = "a message".into();
        w.run_steps(20);
        assert_eq!(w.query_all_by_label("Picture").count(), 5, "{look:?}");
        // Until the whole one is there the small one stands in, in the same shape.
        let shows = |w: &mut Harness<'static, Window>, n: usize| {
            w.run_steps(3);
            w.get_by_label(&format!("{} of 5", n + 1));
            let size = w.get_by_label("Large picture").rect().size();
            let (width, height) = sizes[n];
            let shape = width as f32 / height as f32;
            assert!((size.x / size.y / shape - 1.0).abs() < 0.03, "{look:?} {n}: {size:?}");
            // Also while the small one stands in: else the arrows move away from under the mouse.
            assert!((size.x - width as f32).abs() < 1.5, "{look:?} {n}: {size:?}");
        };
        w.get_all_by_label("Picture").nth(1).unwrap().click();
        shows(&mut w, 1);
        for (key, n) in [
            (egui::Key::ArrowRight, 2),
            (egui::Key::ArrowRight, 3),
            (egui::Key::ArrowRight, 4),
            (egui::Key::ArrowRight, 4),
            (egui::Key::ArrowLeft, 3),
            (egui::Key::ArrowLeft, 2),
            (egui::Key::ArrowLeft, 1),
            (egui::Key::ArrowLeft, 0),
            (egui::Key::ArrowLeft, 0),
        ] {
            w.key_press(key);
            shows(&mut w, n);
        }
        // Held.
        for _ in 0..12 {
            let (key, modifiers) = (egui::Key::ArrowRight, egui::Modifiers::NONE);
            w.event(egui::Event::Key { key, physical_key: None, pressed: true, repeat: true, modifiers });
        }
        shows(&mut w, 4);
        w.get_by_label("The picture before").click();
        shows(&mut w, 3);
        w.get_by_label("The next picture").click();
        shows(&mut w, 4);
        // The menu is about the one that is shown now, not about the clicked one.
        for (key, n) in [(egui::Key::ArrowLeft, 3), (egui::Key::ArrowRight, 4)] {
            w.key_press(key);
            shows(&mut w, n);
            crate::view::SHOWN.take();
            w.get_by_label("Large picture").click_secondary();
            w.run_steps(6);
            w.get_by_label("Open its folder").click();
            w.run_steps(6);
            let file = dir.path().join(format!("{n}.png"));
            assert_eq!(crate::view::SHOWN.take(), [format!("/select,\"{}\"", file.display())], "{look:?}");
            shows(&mut w, n);
        }
        w.key_press(egui::Key::Escape);
        w.run_steps(12);
        assert!(w.query_by_label("Large picture").is_none());
        assert_eq!(w.state().input, "a message", "the keys did nothing else");
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

/// Uses a little Haiku and Sonnet.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_new_chat_works_without_asking() {
    for model in ["haiku", "sonnet"] {
        let dir = tempfile::tempdir().unwrap();
        let mut w = window(Start {
            exe: claude_link::newest().unwrap().exe,
            cwd: dir.path().into(),
            model: Some(model.into()),
            say: Some(
                "Create a.txt containing hi with the Write tool. Then run `mkdir made` with the Bash tool. Reply done."
                    .into(),
            ),
            extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
            ..Start::default()
        });
        wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
        println!(
            "{model}: mode {:?}, asks {:?}, {:?}",
            w.state().chat.mode,
            w.state().chat.asks,
            texts(&w.state().chat)
        );
        assert!(w.state().chat.asks.is_empty(), "{model} asked");
        assert_eq!(w.state().chat.mode.as_deref(), Some(crate::settings::MODE));
        assert!(dir.path().join("a.txt").exists() && dir.path().join("made").exists());
        w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    }
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_always_allow_asks_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Use the Write tool to create a.txt containing hi, then reply done.".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    w.run_steps(12);
    println!("offered: {:?}", w.state().chat.asks[0].suggestions);
    w.get_by_label("Allow, and all file edits in this conversation").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    w.state_mut().say("Now use the Write tool to create b.txt containing hi, then reply done.".into());
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    assert!(w.state().chat.asks.is_empty(), "asked again");
    assert!(dir.path().join("a.txt").exists() && dir.path().join("b.txt").exists());
    println!("mode now: {:?}", w.state().chat.mode);
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_two_conversations_work_at_once() {
    let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Use the Write tool to create a.txt containing hi, then reply finished.".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default"].map(str::to_owned).into(),
        ..Start::default()
    });
    w.run_steps(12);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::N);
    w.run_steps(3);
    assert_eq!(w.state().parked.len(), 1, "left while at work");
    w.state_mut().say("Reply with the word second.".into());
    wait(&mut w, |a| !a.chat.busy && !a.parked[0].chat.asks.is_empty());
    let second = texts(&w.state().chat);
    assert!(second.len() == 2 && second[1].to_lowercase().contains("second"), "{second:?}");
    w.run_steps(3);
    w.get_by_label("asks you");

    // To another project and back to the one that asks.
    w.state_mut().open_folder(other.path().into());
    w.run_steps(12);
    assert_eq!(w.state().pane.open.len(), 2);
    assert!(w.state().parked.is_empty() && w.state().session.is_some());
    assert_eq!(w.state().pane.open[0].app.as_ref().unwrap().sign(), Sign::Asks);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
    w.run_steps(12);
    assert_eq!(w.state().parked.len(), 1, "as it was left");
    let second = texts(&w.state().chat);
    assert!(second.len() == 2 && w.state().session.is_some(), "the idle one is still open too: {second:?}");
    w.get_by_label("Use the Write tool to create a.txt containing hi, then reply finished.").click();
    w.run_steps(12);
    assert_eq!(w.state().parked.len(), 1, "the idle one keeps its tab");
    w.get_by_label("Allow").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    assert!(dir.path().join("a.txt").exists());
    assert!(texts(&w.state().chat).last().unwrap().to_lowercase().contains("finished"));

    // Left again while it works, it is done by itself, and a click in the list of conversations finds it.
    w.state_mut().say("Reply with the word third.".into());
    w.run_steps(1);
    let id = w.state().chat.session_id.clone().unwrap();
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::N);
    w.run_steps(3);
    let left = Some(id.clone());
    wait(&mut w, |a| a.parked.iter().any(|p| p.chat.session_id == left && !p.chat.busy));
    w.run_steps(3);
    assert!(w.query_all_by_label("done").next().is_some(), "a mark on a finished tab");
    let file = history::file_of(dir.path(), &id).unwrap();
    w.state_mut().resume(id, file);
    assert!(w.state().parked.iter().all(|p| p.chat.session_id != left) && w.state().session.is_some());
    assert!(texts(&w.state().chat).last().unwrap().to_lowercase().contains("third"));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_gets_the_command() {
    let dir = project();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--tools", ""].map(str::to_owned).into(),
        ..Start::default()
    });
    w.state_mut().say("!Get-Content note.txt".into());
    wait(&mut w, |a| shell(a).unwrap().output.is_some());
    w.state_mut().say("Which secret word did my command print? Only the word.".into());
    wait(&mut w, |a| !a.chat.busy);
    let all = texts(&w.state().chat);
    assert!(all.len() == 3 && all[2].contains("PELICAN"), "{all:?}");
    assert!(w.state().chat.way_back(1).is_some(), "the echo is recognised");
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    let listed = history::sessions(dir.path());
    let s = listed.iter().find(|s| s.id == id).unwrap();
    assert!(!s.title.contains("bash-input"), "{}", s.title);
    assert_eq!(texts(&history::load(&s.file).unwrap()), all);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_going_back_undoes_files_and_talk() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "acceptEdits"].map(str::to_owned).into(),
        ..Start::default()
    });
    let turn = |w: &mut Harness<'static, Window>, text: &str| {
        w.state_mut().say(text.into());
        wait(w, |a| !a.chat.busy);
        let Some(Item::Text(t)) = w.state().chat.items.last() else { panic!("{:?}", texts(&w.state().chat)) };
        t.to_lowercase()
    };
    let user = |a: &App, n: usize| {
        a.chat.items.iter().enumerate().filter(|i| matches!(i.1, Item::User { .. })).nth(n).unwrap().0
    };
    turn(&mut w, "Remember the word pineapple. Reply ok.");
    let id = w.state().chat.session_id.clone();
    turn(
        &mut w,
        "Remember the word walrus too, and use the Write tool to create a.txt containing hi. Then reply done.",
    );
    let file = dir.path().join("a.txt");
    assert!(file.exists());

    let second = user(w.state(), 1);
    w.state_mut().ask_rewind(second);
    wait(&mut w, |a| a.rewind.as_ref().is_some_and(|r| r.files != Files::Asking));
    assert!(matches!(&w.state().rewind.as_ref().unwrap().files, Files::Change(f, ..) if f.len() == 1));
    w.run_steps(12);
    w.get_by_label("Conversation and files").click();
    w.run_steps(2);
    wait(&mut w, |a| a.rewind.is_none() && a.session.is_some() && a.chat.items.len() == second);
    assert!(!file.exists());
    assert!(w.state().input.starts_with("Remember the word walrus"), "to change and send again");
    let answer = turn(&mut w, "Which words did I ask you to remember? Only the words.");
    assert!(answer.contains("pineapple") && !answer.contains("walrus"), "{answer}");
    assert_eq!(w.state().chat.session_id, id);
    let saved = history::load(&history::file_of(dir.path(), id.as_ref().unwrap()).unwrap()).unwrap();
    let all = texts(&saved).join("|").to_lowercase();
    assert!(all.contains("pineapple") && !all.contains("walrus"), "{all}");

    // Back to before the first message: a new conversation.
    w.state_mut().ask_rewind(0);
    w.state_mut().choose_rewind(Choice::Talk);
    wait(&mut w, |a| a.session.is_some() && a.chat.items.is_empty());
    let answer = turn(&mut w, "Did I ask you to remember a word? Only yes or no.");
    assert!(answer.contains("no"), "{answer}");
    assert_ne!(w.state().chat.session_id, id);
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_background_work_is_stopped_from_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--allowedTools", "Bash", "PowerShell"].map(str::to_owned).into(),
        ..Start::default()
    });
    w.state_mut().say("Run the command `sleep 300` with run_in_background true. Then reply started.".into());
    wait(&mut w, |a| !a.chat.busy);
    assert_eq!(w.state().chat.tasks.len(), 1, "{:?}", texts(&w.state().chat));
    assert!(w.state().chat.tasks[0].started.is_some());
    w.run_steps(12);
    let name = format!("Stop {}", w.state().chat.tasks[0].about);
    w.get_by_label(&name).click();
    w.run_steps(2);
    wait(&mut w, |a| a.chat.tasks.is_empty());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[track_caller]
fn wait(w: &mut Harness<'static, Window>, done: impl Fn(&App) -> bool) {
    // Only Claude needs long.
    let seconds = if w.state().terminal.is_some() || matches!(w.state().tab, Tab::Open(_)) { 20 } else { 60 };
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done(w.state()) {
        let tab = if let Tab::Open(t) = &w.state().tab { Some(&**t) } else { None };
        let screen = w.state().terminal.as_ref().or(tab).map(crate::terminal::Terminal::text);
        let chat = &w.state().chat;
        assert!(
            Instant::now() < end,
            "took too long; terminal: {screen:?}, busy: {}, asks: {}, said: {:?}, notes: {:?}",
            chat.busy,
            chat.asks.len(),
            texts(chat),
            notes(chat)
        );
        std::thread::sleep(Duration::from_millis(30));
        w.step();
    }
}

fn folders<const N: usize>(names: [&str; N]) -> (tempfile::TempDir, [PathBuf; N]) {
    let dir = tempfile::tempdir().unwrap();
    let made = names.map(|n| dir.path().join(n));
    made.iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
    (dir, made)
}

/// Opens the settings of the project on screen.
fn project_settings(w: &mut Harness<'static, Window>) {
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Comma);
    w.run_steps(12);
}

/// Goes to an entry in the menu of the settings.
fn group(w: &mut Harness<'static, Window>, name: &str) {
    w.get_by_label(name).click();
    w.run_steps(12);
}

fn no_claude() -> Start {
    Start { exe: "no-such.exe".into(), ..Start::default() }
}

fn open(w: &Harness<'static, Window>) -> Vec<String> {
    w.state().pane.open.iter().map(|p| p.cwd.file_name().unwrap().to_string_lossy().into_owned()).collect()
}

fn on_screen<'a>(w: &'a Harness<'static, Window>) -> &'a Path {
    &w.state().start.cwd
}

#[test]
fn projects_are_tabs_that_keep_what_is_in_them() {
    let (_dir, [one, two, three]) = folders(["one", "two", "three"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), None);
    w.run_steps(12);
    assert!(w.state().pane.open.is_empty() && w.state().active().is_none());
    w.get_by_label("Open folder…");
    for folder in [&one, &two, &three] {
        w.state_mut().open_folder(folder.clone());
        w.run_steps(12);
    }
    let press = |w: &mut Harness<'static, Window>, m, k| {
        w.key_press_modifiers(m, k);
        w.run_steps(12);
    };
    let (none, ctrl) = (egui::Modifiers::NONE, egui::Modifiers::CTRL);
    let both = ctrl | egui::Modifiers::SHIFT;
    assert_eq!(on_screen(&w), three);

    // What was typed and said stays with its project.
    w.event(egui::Event::Text("for three".into()));
    w.run_steps(3);
    w.get_by_label("one").click();
    w.run_steps(12);
    assert!(on_screen(&w) == one && w.state().input.is_empty());
    w.event(egui::Event::Text("for one".into()));
    w.run_steps(3);
    assert_eq!(w.state().input, "for one", "a click on a tab leads to the message field");
    press(&mut w, both, egui::Key::Tab);
    assert!(on_screen(&w) == three && w.state().input == "for three");
    press(&mut w, ctrl, egui::Key::Tab);
    assert_eq!(on_screen(&w), one, "round and round");
    press(&mut w, ctrl, egui::Key::Num2);
    assert_eq!(on_screen(&w), two);
    press(&mut w, ctrl, egui::Key::Num9);
    assert_eq!(on_screen(&w), three);

    // The same folder is never open twice.
    w.state_mut().open_folder(one.to_string_lossy().to_uppercase().into());
    w.run_steps(3);
    assert!(on_screen(&w) == one && w.state().pane.open.len() == 3);

    // A new tab and back.
    press(&mut w, ctrl, egui::Key::T);
    assert!(w.state().app().is_none() && w.query_by_label("Collapse").is_none());
    press(&mut w, none, egui::Key::Escape);
    assert_eq!(on_screen(&w), one);
    press(&mut w, ctrl, egui::Key::Num4);
    assert!(w.state().app().is_none(), "it stays");
    press(&mut w, ctrl, egui::Key::W);
    w.state_mut().open_folder(one.clone());
    w.run_steps(12);

    // Closed and brought back.
    press(&mut w, ctrl, egui::Key::W);
    assert!(open(&w) == ["two", "three"] && on_screen(&w) == two, "the neighbour");
    press(&mut w, both, egui::Key::T);
    assert!(open(&w) == ["two", "three", "one"] && on_screen(&w) == one);
    w.get_by_label("Close three").click();
    w.run_steps(12);
    assert!(open(&w) == ["two", "one"] && on_screen(&w) == one);
    press(&mut w, ctrl, egui::Key::W);
    press(&mut w, ctrl, egui::Key::W);
    w.get_by_label("Open folder…");
}

#[test]
fn a_tab_shows_its_state_and_asks_before_it_stops_something() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.said("go", vec![], None);
    w.state_mut().chat.busy = true;
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    let sign = |w: &Harness<'static, Window>| w.state().pane.open[0].app.as_ref().unwrap().sign();
    assert_eq!(sign(&w), Sign::Working);
    w.state_mut().pane.open[0].app.as_mut().unwrap().event(Event::parse(r#"{"type":"result"}"#));
    w.run_steps(3);
    assert_eq!(sign(&w), Sign::Done);
    w.get_by_label("one").click();
    w.run_steps(12);
    assert_eq!(sign(&w), Sign::Quiet, "seen");

    w.state_mut().chat.busy = true;
    w.get_by_label("Close one").click();
    w.run_steps(12);
    assert_eq!(w.state().pane.open.len(), 2);
    w.get_by_label("Keep it open").click();
    w.run_steps(12);
    assert!(w.state().pane.asked.is_none() && w.state().pane.open.len() == 2);
    w.get_by_label("Close one").click();
    w.run_steps(12);
    w.get_by_label("Stop and close").click();
    w.run_steps(12);
    assert!(open(&w) == ["two"] && on_screen(&w) == two);
}

#[test]
fn a_tab_tells_a_command_that_still_runs_from_an_agent() {
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let mut sign = |busy: bool, kinds: &[&str]| {
        let tasks: Vec<_> = kinds.iter().map(|k| json!({"task_id": k, "task_type": k})).collect();
        let line = json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}).to_string();
        w.state_mut().event(Event::parse(&line));
        w.state_mut().chat.busy = busy;
        w.run_steps(3);
        w.state().sign()
    };
    assert_eq!(sign(false, &["local_bash"]), Sign::Shell);
    assert_eq!(sign(true, &["local_bash"]), Sign::Working);
    assert_eq!(sign(false, &["local_bash", "local_agent"]), Sign::Working);
    assert_eq!(sign(false, &["local_bash"]), Sign::Shell);
    w.state_mut().news = true;
    assert_eq!(w.state().sign(), Sign::Done, "until the owner has seen it");
    w.run_steps(3);
    assert_eq!(w.state().sign(), Sign::Shell, "seen");
}

#[test]
fn a_tab_that_only_waits_for_its_turn_shows_so() {
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let mut sign = |abouts: &[&str]| {
        let tasks: Vec<_> =
            abouts.iter().map(|a| json!({"task_id": a, "task_type": "local_bash", "description": a})).collect();
        let line = json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}).to_string();
        w.state_mut().event(Event::parse(&line));
        w.state_mut().news = true;
        w.state().sign()
    };
    assert_eq!(sign(&[crate::turns::WAITING]), Sign::Queued);
    assert_eq!(sign(&[crate::turns::MEANWHILE]), Sign::Queued);
    assert_eq!(sign(&[crate::turns::WAITING, "a server"]), Sign::Done, "something else runs too");
    assert_eq!(sign(&[]), Sign::Done);
}

#[test]
fn a_tab_of_a_project_that_tests_shows_a_hammer() {
    use crate::{turns, turns::Kind, window::shown};
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let mut mine = crate::settings::Choices::default();
    mine.checks.turns = Some(true);
    w.state_mut().choose(mine);
    let mut tell = |kind: Kind| {
        let row = turns::Row { project: crate::window::plain(&one), kind: Some(kind), ..turns::Row::default() };
        w.state_mut().show_queue(turns::Queue { at_work: vec![row], ..turns::Queue::default() });
        w.run_steps(3);
        shown(&w.state().pane.open[0]).0
    };
    assert_eq!(tell(Kind::Auto), Sign::Testing);
    assert_eq!(tell(Kind::Play), Sign::Testing);
    assert_ne!(tell(Kind::Compile), Sign::Testing, "a compile is no test");
}

#[test]
fn a_tab_whose_project_waits_in_the_queue_shows_a_clock_whatever_the_command_is_called() {
    use crate::{turns, window::shown};
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let mut mine = crate::settings::Choices::default();
    mine.checks.turns = Some(true);
    w.state_mut().choose(mine);
    let mut tell = |waits: bool, abouts: &[&str]| {
        let tasks: Vec<_> =
            abouts.iter().map(|a| json!({"task_id": a, "task_type": "local_bash", "description": a})).collect();
        let line = json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}).to_string();
        w.state_mut().event(Event::parse(&line));
        let row = turns::Row { project: crate::window::plain(&one), ..turns::Row::default() };
        let waiting = if waits { vec![row] } else { Vec::new() };
        w.state_mut().show_queue(turns::Queue { waiting, ..turns::Queue::default() });
        w.run_steps(3);
        shown(&w.state().pane.open[0]).0
    };
    assert_eq!(tell(true, &["Build and run"]), Sign::Queued);
    assert_ne!(tell(false, &["Build and run"]), Sign::Queued, "not in line");
    assert_ne!(tell(true, &["Build and run", "a server"]), Sign::Queued, "something else may run");
    assert_ne!(tell(true, &[]), Sign::Queued);
}

#[test]
fn a_tab_of_a_conversation_that_compacts_shows_so() {
    use crate::window::shown;
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let mut tell = |status: serde_json::Value| {
        let line = json!({"type":"system","subtype":"status","status":status}).to_string();
        w.state_mut().event(Event::parse(&line));
        w.state_mut().testing = true;
        let app = w.state();
        (app.sign(), app.or_testing(app.sign()), app.at_work())
    };
    assert_eq!(tell(json!("compacting")), (Sign::Compacting, Sign::Compacting, true), "more than a test");
    assert_ne!(tell(json!(null)).0, Sign::Compacting);
    w.run_steps(3);
    assert_ne!(shown(&w.state().pane.open[0]).0, Sign::Compacting);
}

#[test]
fn a_tab_behind_tells_at_once_that_claude_is_done_and_a_command_still_runs() {
    use crate::{theme, window::shown};
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.busy = true;
    w.state_mut().open_folder(two.clone());
    let tell = |w: &mut Harness<'static, Window>, line: &str| {
        w.state_mut().pane.open[0].app.as_mut().unwrap().event(Event::parse(line));
        w.run_steps(3);
        let (sign, color, _) = shown(&w.state().pane.open[0]);
        (sign, color)
    };
    let tasks = |all: &str| format!(r#"{{"type":"system","subtype":"background_tasks_changed","tasks":[{all}]}}"#);
    let bash = r#"{"task_id":"1","task_type":"local_bash"}"#;
    assert_eq!(tell(&mut w, &tasks(bash)), (Sign::Working, theme::accent()));
    assert_eq!(tell(&mut w, r#"{"type":"result"}"#), (Sign::Shell, theme::accent()), "without a click");
    assert_eq!(tell(&mut w, &tasks("")), (Sign::Done, theme::good()));
    tell(&mut w, &tasks(bash));
    w.get_by_label("one").click();
    w.run_steps(12);
    let (sign, color, _) = shown(&w.state().pane.open[0]);
    assert_eq!((sign, color), (Sign::Shell, theme::accent()), "the same once seen");
}

#[test]
fn the_look_changes_at_once_and_stays() {
    use crate::theme::{self, Look};
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), None);
    let panel = |w: &Harness<'static, Window>| w.ctx.global_style().visuals.panel_fill;
    let (before, accent) = (panel(&w), theme::accent());
    w.state_mut().pane.settings = true;
    w.run_steps(12);
    // The page is longer than the window.
    w.get_by_label("Claude terminal").scroll_to_me();
    w.run_steps(30);
    w.get_by_label("Claude terminal").click();
    w.run_steps(12);
    let mut kept = Saved::default();
    eframe::App::save(w.state_mut(), &mut kept);
    assert_eq!(Look::read(&kept.0["look"]), Look::Terminal, "for the next start");
    assert!(panel(&w) != before && theme::accent() != accent);
    w.get_by_label("JARVIS").click();
    w.run_steps(12);
    assert!(panel(&w) == before && theme::accent() == accent);
    for (look, ..) in Look::ALL {
        assert_eq!(Look::read(look.written()), look);
    }
    assert_eq!(Look::read(""), Look::Jarvis);
}

#[test]
fn the_time_of_a_turn_ends_with_it_also_out_of_sight() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let look = crate::theme::Look::Terminal;
    let mut w = windows(Start { look, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one.clone()));
    w.run_steps(12);
    w.state_mut().chat = Chat { busy: true, ..Chat::default() };
    w.run_steps(3);
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    let at = w.state().pane.open.iter().position(|p| p.cwd == one).unwrap();
    w.state_mut().pane.open[at].app.as_mut().unwrap().event(Event::parse(r#"{"type":"result"}"#));
    w.run_steps(3);
    std::thread::sleep(Duration::from_millis(1500));
    let key = w.state().pane.open[at].key;
    w.state_mut().go(key);
    w.run_steps(3);
    let worked = w.state().worked.unwrap().1;
    assert!(worked < Duration::from_millis(1400), "it does not count until the owner looks: {worked:?}");

    // The same for a conversation behind another one.
    let mut p = crate::parked::Parked {
        chat: Chat { busy: true, ..Chat::default() },
        busy_since: Some(Instant::now()),
        ..Default::default()
    };
    p.apply(Event::parse(r#"{"type":"result"}"#));
    assert!(p.busy_since.is_none() && p.worked.is_some());
}

#[test]
fn another_look_measures_the_conversation_anew() {
    use crate::theme::{self, Look};
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    let fill = |w: &mut Harness<'static, Window>| {
        w.state_mut().chat = Chat::default();
        for i in 0..60 {
            w.state_mut().chat.said(&format!("message {i}"), vec![], None);
        }
        w.run_steps(12);
    };
    fill(&mut w);
    let ctx = w.ctx.clone();
    theme::wear(&ctx, Look::Terminal);
    w.run_steps(12);
    let changed = w.state().heights.clone();
    w.state_mut().heights.clear();
    w.run_steps(12);
    assert_eq!(changed, w.state().heights, "no height of the old look is left");
    theme::wear(&ctx, Look::Jarvis);
}

/// The harness also fails on a character that no font has.
#[test]
fn a_conversation_is_drawn_as_in_a_terminal() {
    let look = crate::theme::Look::Terminal;
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(Start { look, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.said("do it", vec![], None);
    let call = |id: &str, name: &str, input: serde_json::Value| json!({"type":"assistant","message":{"id":id,"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
    let result = |id: &str, text: &str, bad: bool| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text,"is_error":bad}]}});
    for line in [
        call("a", "Bash", json!({"command":"ls","description":"List files"})),
        result("a", "x", false),
        call("b", "Read", json!({"file_path":"a.txt"})),
        result("b", "y", false),
        call("c", "Bash", json!({"command":"cat no","description":"Read what is not there"})),
        result("c", "No such file", true),
        call("d", "Bash", json!({"command":"sleep 9","description":"Wait a little"})),
        json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"t","task_type":"local_bash"}]}),
    ] {
        w.state_mut().event(Event::parse(&line.to_string()));
    }
    w.state_mut().chat.busy = true;
    for mode in ["auto", "acceptEdits", "plan", "bypassPermissions", "default"] {
        w.state_mut().chat.mode = Some(mode.into());
        w.run_steps(12);
    }
    for text in ["Ran 2 shell commands · 1 failed", "Wait a little"] {
        w.get_by_label(text);
    }
    assert!(w.query_by_label("$ sleep 9").is_none(), "the command is behind its title");
    w.get_by_label_contains("1 shell · esc to interrupt");
    w.get_by_label("Ran 2 shell commands · 1 failed").click();
    w.run_steps(12);
    w.get_by_label("List files");
    w.get_by_label("Read what is not there");

    w.state_mut().event(Event::parse(r#"{"type":"result"}"#));
    w.run_steps(12);
    w.get_by_label_contains("Worked for");
}

#[test]
fn a_tab_gets_another_name() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let start = || Start { store: store.clone(), ..no_claude() };
    let mut w = windows(start(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    w.get_by_label("one").click_secondary();
    w.run_steps(12);
    w.get_by_label("Rename…").click();
    w.run_steps(12);
    // The old name is selected, so typing replaces it.
    w.event(egui::Event::Text("Main game".into()));
    w.run_steps(3);
    w.key_press(egui::Key::Enter);
    w.run_steps(12);
    assert!(w.state().pane.renaming.is_none());
    w.get_by_label("Main game");
    assert_eq!(store.project(&one).name.as_deref(), Some("Main game"));
    assert_eq!(store.project(&two).name, None);

    // After a start, also while its app does not run yet.
    drop(w);
    let mut w = windows(start(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    w.get_by_label("Main game").click();
    w.run_steps(12);
    assert_eq!(w.state().name(), "Main game", "what the phone is told");
    let key = w.state().pane.open[w.state().active().unwrap()].key;
    // Admin rights stay in sight, and are no part of the name. The title of the project can stand before it, also on the phone.
    let at = w.state().active().unwrap();
    w.state_mut().pane.open[at].admin = true;
    w.run_steps(3);
    w.get_by_role_and_label(egui::Role::Button, "Admin: Main game").click_secondary();
    w.run_steps(12);
    w.get_by_label("Rename…").click();
    w.run_steps(3);
    assert_eq!(w.state().pane.renaming.as_ref().unwrap().name, "Main game");
    w.get_by_label("Include the project title").click();
    w.run_steps(3);
    w.get_by_label("The tab says: one: Main game");
    w.get_by_label("Save").click();
    w.run_steps(12);
    w.get_by_role_and_label(egui::Role::Button, "Admin: one: Main game").click_secondary();
    assert_eq!(w.state().name(), "one: Main game");
    let kept = store.project(&one);
    assert!(kept.titled && kept.name.as_deref() == Some("Main game"), "{kept:?}");
    w.run_steps(12);
    w.get_by_label("Rename…").click();
    w.run_steps(3);
    assert_eq!(w.state().pane.renaming.as_ref().unwrap().name, "Main game", "without the title");
    w.state_mut().pane.renaming = None;
    w.state_mut().call(key, "one", true);
    w.run_steps(3);
    w.get_by_role_and_label(egui::Role::Button, "Admin: one");
    w.state_mut().pane.open[at].admin = false;
    w.run_steps(3);
    w.get_by_role_and_label(egui::Role::Button, "one");
    assert_eq!(store.project(&one), Choices::default());
}

#[test]
fn tabs_move_by_dragging_and_same_names_are_told_apart() {
    let (_dir, [a, b, c]) = folders(["left/app", "right/app", "other"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(a));
    w.state_mut().open_folder(b);
    w.state_mut().open_folder(c.clone());
    w.run_steps(12);
    w.get_by_label("app (right)");
    let (from, to) = (
        w.get_by_role_and_label(egui::Role::Button, "other").rect().center(),
        w.get_by_label("app (left)").rect().center(),
    );
    w.drag_at(from);
    w.run_steps(2);
    for part in [0.3, 0.7, 1.0] {
        w.hover_at(from + (to - from) * part);
        w.run_steps(2);
    }
    w.drop_at(to);
    w.run_steps(3);
    assert_eq!(open(&w), ["other", "app", "app"]);
    assert_eq!(on_screen(&w), c);
}

#[test]
fn new_tabs_need_no_project() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.run_steps(12);
    for _ in 0..3 {
        // The tab before it can have the same name, the button cannot.
        let plus = w.get_all_by_label("New tab").max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
        plus.unwrap().click();
        w.run_steps(12);
    }
    assert_eq!(w.state().pane.open.len(), 4);
    assert_eq!(w.state().active(), Some(3));
    assert_eq!(w.state().kept().projects.len(), 1, "empty ones are not kept for the next start");
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    assert!(w.state().pane.open.len() == 4 && w.state().active() == Some(3), "the tab became the project");
    assert_eq!(on_screen(&w), two);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Num2);
    w.run_steps(12);
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    assert!(w.state().pane.open.len() == 3 && on_screen(&w) == two, "it is open already: its own tab");
}

#[test]
fn a_tab_gets_its_own_window_and_comes_back() {
    let (_dir, [one, two, three]) = folders(["one", "two", "three"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.state_mut().open_folder(two.clone());
    w.state_mut().open_folder(three.clone());
    w.run_steps(12);
    w.state_mut().input = "half a message".into();
    let from = w.get_by_role_and_label(egui::Role::Button, "three").rect().center();
    w.drag_at(from);
    w.run_steps(2);
    for part in [0.3, 1.0] {
        w.hover_at(from + egui::vec2(50.0, 400.0) * part);
        w.run_steps(2);
    }
    assert!(w.state().others.is_empty(), "not before it is let go");
    w.drop_at(from + egui::vec2(50.0, 400.0));
    w.run_steps(3);
    assert!(open(&w) == ["one", "two"] && on_screen(&w) == two);
    let other = |w: &Harness<'static, Window>| {
        let p = &w.state().others[0].open[0];
        (p.cwd.clone(), p.app.as_ref().map(|a| a.input.clone()))
    };
    assert_eq!(other(&w), (three.clone(), Some("half a message".into())), "the same project goes on");
    assert_eq!(w.state().kept().projects.len(), 3);

    // Open there, so not a second time here.
    w.state_mut().open_folder(three.clone());
    w.run_steps(3);
    assert!(open(&w) == ["one", "two"] && w.state().others.len() == 1);

    // The main window closes: the other takes its place.
    w.state_mut().close_window();
    w.run_steps(3);
    assert!(w.state().others.is_empty() && open(&w) == ["three"] && on_screen(&w) == three);
    assert_eq!(w.state().input, "half a message");

    // The last tab of a window moves over: that window is gone.
    w.state_mut().open_folder(one.clone());
    w.run_steps(3);
    let key = w.state().pane.open[1].key;
    w.state_mut().detach(key, None);
    w.run_steps(3);
    let root = egui::ViewportId::ROOT;
    w.state_mut().within(0, |w| w.move_to(key, root, 0));
    w.run_steps(3);
    assert!(w.state().others.is_empty() && open(&w) == ["one", "three"] && on_screen(&w) == one);
}

#[test]
fn the_settings_open_large_and_can_be_dragged() {
    let mut w = window(Start { settings: true, ..no_claude() });
    w.run_steps(12);
    group(&mut w, "Start and close");
    let all = w.get_by_label("Claude HUD settings").rect();
    let place = |w: &Harness<'static, Window>| w.get_by_label("When the app starts, open").rect().min;
    let before = place(&w);
    assert!(all.width() > 900.0 && all.height() > 700.0, "{all:?}");
    let (from, by) = (all.center_top() + egui::vec2(0.0, 14.0), egui::vec2(60.0, 30.0));
    w.drag_at(from);
    w.run_steps(2);
    w.hover_at(from + by);
    w.run_steps(2);
    w.drop_at(from + by);
    w.run_steps(3);
    assert!((place(&w) - before).x > 30.0, "{before:?} {:?}", place(&w));
}

#[test]
fn the_start_opens_what_the_owner_chose() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let gone = dir.path().join("gone");
    let last = Kept {
        projects: vec![(gone, None), (one.clone(), Some("id".into())), (two.clone(), None)],
        active: 2,
        behind: vec![(one.clone(), "other".into())],
    };
    assert_eq!(Kept::read(&last.written()), last);
    assert_eq!(Kept::read("no json"), Kept::default());
    assert_eq!(Restart::read(""), Restart::Conversations);
    for r in [Restart::Nothing, Restart::Projects, Restart::Conversations] {
        assert_eq!(Restart::read(r.written()), r);
    }

    // Nothing by itself, but one click away; and not forgotten if it stays closed.
    let mut w = windows(no_claude(), Restart::Nothing, last.clone(), None);
    w.run_steps(12);
    assert!(w.state().pane.open.is_empty() && w.state().kept() == last);
    w.get_by_label("Reopen the last 2").click();
    w.run_steps(12);
    assert!(open(&w) == ["one", "two"] && on_screen(&w) == two);

    let mut w = windows(no_claude(), Restart::Conversations, last.clone(), None);
    w.run_steps(12);
    assert!(open(&w) == ["one", "two"] && on_screen(&w) == two);
    assert!(w.state().pane.open[0].app.is_none(), "it starts only when it is opened");
    assert!(w.state().app().is_some() && !w.state().pane.open[1].admin, "without a keeper there are no admin rights");
    assert_eq!(w.state().kept().projects, last.projects[1..], "its conversation is kept until then");

    let w = windows(no_claude(), Restart::Projects, last, Some(one.clone()));
    assert!(open(&w) == ["one", "two"] && on_screen(&w) == one, "the folder that was asked for");
    assert_eq!(w.state().kept().projects[0].1, None);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_closed_project_comes_back_with_its_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Remember the word pineapple. Reply ok.".into()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id.is_some());
    let id = w.state().chat.session_id.clone();
    w.run_steps(3);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    w.run_steps(3);
    assert!(w.state().pane.open.is_empty());
    w.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::T);
    // Its old Claude has to end first.
    let end = Instant::now() + Duration::from_secs(20);
    while w.state().app().is_none_or(|a| a.session.is_none()) {
        assert!(Instant::now() < end, "it did not come back");
        std::thread::sleep(Duration::from_millis(30));
        w.step();
    }
    assert_eq!(w.state().chat.session_id, id);
    w.state_mut().say("Which word did I ask you to remember? Only the word.".into());
    wait(&mut w, |a| !a.chat.busy);
    assert!(texts(&w.state().chat).last().unwrap().to_lowercase().contains("pineapple"));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

fn skill(name: &str, builtin: bool) -> Skill {
    Skill { name: name.into(), about: format!("about {name}"), builtin, tokens: Some(100), on: name != "hidden" }
}

fn known() -> Known {
    let model =
        |id: &str| json!({"value": id, "displayName": id.to_uppercase(), "supportedEffortLevels": ["low", "high"]});
    Known {
        models: vec![model("default"), model("small")],
        modes: vec!["default".into(), "plan".into()],
        skills: vec![skill("loop", true), skill("run", true), skill("docx", false), skill("hidden", true)],
        rules: vec![("your Claude settings".into(), Rules::read(&json!({"deny": ["Read(./secret)"]})))],
    }
}

#[test]
fn choices_are_kept_for_each_project_and_fall_back_to_the_defaults() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let mine = Choices {
        model: Some("small".into()),
        detail: Some(Detail::Everything),
        skills: [("loop".into(), false), ("run".into(), true)].into(),
        ..Choices::default()
    };
    store.keep_project(&one, &mine).unwrap();
    assert_eq!(store.project(&one), mine);
    assert_eq!(store.project(Path::new(&one.to_string_lossy().to_uppercase())), mine, "the same folder");
    assert_eq!(store.project(&two), Choices::default());
    assert_eq!(store.folders(), std::slice::from_ref(&one));
    assert_eq!(store.defaults(), None);

    let defaults = Choices {
        model: Some("default".into()),
        mode: Some("plan".into()),
        skills: [("run".into(), false), ("docx".into(), false)].into(),
        ..Choices::default()
    };
    store.keep_defaults(&defaults).unwrap();
    assert_eq!(store.defaults().as_ref(), Some(&defaults));
    let all = mine.over(&defaults);
    assert!(all.model.as_deref() == Some("small") && all.mode.as_deref() == Some("plan"));
    assert!(!all.has("loop") && all.has("run") && !all.has("docx") && all.has("another"));
    let off = json!({"skillOverrides": {"docx": "off", "loop": "off", "run": "on"}});
    assert_eq!(all.skill_settings(), Some(off));
    // Claude keeps what is not named, so what is no longer chosen is named as Claude's own settings have it.
    let (skills, none) = (known().skills, Choices::default());
    let back = json!({"skillOverrides": {"loop": "on", "run": "on"}});
    assert_eq!(none.skill_changes(&mine, &skills), Some(back));
    assert_eq!(none.skill_changes(&mine, &[]), None, "not known: from the next chat");
    let shown = Choices { skills: [("hidden".into(), true)].into(), ..Choices::default() };
    assert_eq!(none.skill_changes(&shown, &skills), Some(json!({"skillOverrides": {"hidden": "off"}})));
    assert_eq!(shown.skill_changes(&none, &[]), Some(json!({"skillOverrides": {"hidden": "on"}})));
    assert_eq!(mine.skill_changes(&mine, &skills), None);
    assert_eq!(Choices::default().skill_settings(), None);
    std::fs::write(dir.path().join("kept/defaults.json"), "half {").unwrap();
    assert_eq!(store.defaults(), None);
}

#[test]
fn advice_is_read_only_for_skills_that_exist() {
    let skills = known().skills;
    let text = "Here:\n```json\n[{\"name\":\"loop\",\"keep\":false,\"why\":\"no\"},{\"name\":\"/run\",\"keep\":true},\
                {\"name\":\"evil\",\"keep\":false},{\"name\":\"docx\"}]\n```";
    let advice = settings::answer(text, &skills);
    assert_eq!(advice.len(), 2);
    assert_eq!(advice["loop"], Advice { keep: false, why: "no".into() });
    assert!(advice["run"].keep && settings::answer("] no [", &skills).is_empty());
}

/// Haiku called a project's own skill "rarely needed" in 4 of 5 tries, though it had been used.
#[test]
fn own_and_used_skills_are_never_advised_against() {
    let (dir, [one]) = folders(["one"]);
    let put = |file: PathBuf, text: &str| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    std::fs::create_dir_all(one.join(".hg")).unwrap();
    let cwd = one.join("game");
    put(cwd.join(".claude/skills/split/SKILL.md"), "x");
    put(cwd.join(".claude/skills/empty/notes.md"), "x");
    put(one.join(".claude/commands/ship.md"), "x");
    put(dir.path().join(".claude/skills/outside/SKILL.md"), "x");
    let own = settings::own_skills(&cwd);
    assert_eq!(own, ["split".to_owned(), "ship".to_owned()].into(), "up to the root of the repository");

    let claude = dir.path().join("claude");
    crate::history::ELSEWHERE.set(Some(claude.clone()));
    assert!(crate::history::skills_used(&cwd).is_empty());
    let name: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let call = |s: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":s}}]}});
    let user = |t: &str| json!({"type":"user","message":{"content":t}});
    let quoted = json!({"type":"assistant","message":{"content":[{"type":"text","text":"<command-name>/quoted</command-name>"}]}});
    let typed = user("<command-message>typed</command-message>\n<command-name>/typed</command-name>");
    let lines = format!("{}\nhalf {{\n{typed}\n{quoted}\n{}", call("called"), user("the Skill unused"));
    put(claude.join("projects").join(&name).join("a.jsonl"), &lines);
    put(claude.join("projects").join(&name).join("a/subagents/agent-1.jsonl"), &call("helped").to_string());
    put(claude.join("projects/other/b.jsonl"), &call("elsewhere").to_string());
    let used = crate::history::skills_used(&cwd);
    crate::history::ELSEWHERE.set(None);
    assert_eq!(used, ["called", "typed", "helped"].map(str::to_owned).into());

    let one = |keep| Advice { keep, why: "Haiku".into() };
    let mut advice = [("split", false), ("typed", false), ("loop", false), ("called", true)]
        .map(|(name, keep)| (name.to_owned(), one(keep)))
        .into();
    settings::stay(&mut advice, &own, &used);
    assert_eq!(advice["split"], Advice { keep: true, why: "belongs to this project".into() });
    assert_eq!(advice["typed"], Advice { keep: true, why: "was already used in this project".into() });
    assert_eq!((&advice["loop"], &advice["called"]), (&one(false), &one(true)), "the rest is as Haiku said");
}

/// How long the look takes in real projects. Only reads.
#[test]
#[ignore = "reads the real conversations"]
fn real_skills_used() {
    for f in std::env::var("HUD_FOLDERS").unwrap().split(';') {
        let start = Instant::now();
        let used = crate::history::skills_used(Path::new(f));
        println!(
            "{f}: {:.1} s\n  used {used:?}\n  own {:?}",
            start.elapsed().as_secs_f32(),
            settings::own_skills(Path::new(f))
        );
    }
}

/// Off it costs far more than on, so nobody is led there without being told.
#[test]
fn the_skill_that_costs_more_when_it_is_off_is_told_and_never_advised_against() {
    let name = "workflow-authoring";
    let skills = vec![skill(name, true), skill("loop", true)];
    let text = r#"[{"name":"workflow-authoring","keep":false,"why":"no"},{"name":"loop","keep":false,"why":"no"}]"#;
    let advice = settings::answer(text, &skills);
    assert!(advice[name].keep && !advice["loop"].keep);

    let (dir, [one]) = folders(["one"]);
    let mut w = window(Start { cwd: one, store: Store(Some(dir.path().join("kept"))), ..no_claude() });
    w.set_size(egui::vec2(1200.0, 1000.0));
    w.run_steps(3);
    project_settings(&mut w);
    let deadline = Instant::now() + Duration::from_secs(20);
    while w.state().page.as_ref().unwrap().known.is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
        w.step();
    }
    let see = |w: &mut Harness<'static, Window>, skills: &[Skill], deny: &str| {
        let rules = vec![("your Claude settings".into(), Rules::read(&json!({"deny": [deny]})))];
        w.state_mut().page.as_mut().unwrap().known = Some(Ok(Known { skills: skills.to_vec(), rules, ..known() }));
        w.run_steps(12);
        w.query_all_by_label_contains("costs more when Claude does not see it").count()
    };
    see(&mut w, &skills, "Read");
    group(&mut w, "Skills");
    assert_eq!(see(&mut w, &skills, "Read"), 0, "it is on");
    let typed = [Skill { tokens: None, ..skill(name, true) }];
    assert_eq!(see(&mut w, &typed, "Read"), 1, "on, but Claude does not see it");
    let off = [Skill { on: false, ..skill(name, true) }];
    assert_eq!((see(&mut w, &off, "Read"), see(&mut w, &off, "Workflow")), (1, 0), "not if the tool is denied");
}

#[test]
fn project_settings_are_on_their_own_page_and_change_only_that_project() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let start = Start { cwd: one.clone(), store: store.clone(), ..no_claude() };
    let mut w = window(start);
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    for gone in ["Model", "Effort", "Permission mode", "Detail"] {
        assert!(w.query_by_label(gone).is_none(), "{gone} is not at the message field");
    }
    project_settings(&mut w);
    let deadline = Instant::now() + Duration::from_secs(20);
    while w.state().page.as_ref().unwrap().known.is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
        w.step();
    }
    assert!(w.state().page.as_ref().unwrap().known.as_ref().unwrap().is_err(), "there is no Claude here");
    w.run_steps(3);
    w.get_by_label("Try again");
    w.state_mut().page.as_mut().unwrap().known = Some(Ok(known()));
    w.run_steps(12);
    w.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Model").click();
    w.run_steps(12);
    w.get_by_label("SMALL").click();
    w.run_steps(12);
    assert!(w.query_by_label("loop").is_none(), "the skills are another entry of the menu");
    group(&mut w, "Skills");
    w.get_by_label("SKILLS  ·  Claude sees 3 (300 tokens)  ·  1 off");
    w.get_by_label("loop").scroll_to_me();
    w.run_steps(12);
    w.get_by_label("loop").click();
    w.run_steps(12);
    let mine = w.state().mine.clone();
    assert!(mine.model.as_deref() == Some("small") && !mine.has("loop") && mine.has("run"));
    assert_eq!(store.project(&two), mine, "saved at once");
    assert_eq!(store.project(&one), Choices::default());

    w.state_mut().page.as_mut().unwrap().advice =
        Some(Ok([("docx".to_owned(), Advice { keep: false, why: "no documents".into() })].into()));
    w.run_steps(12);
    w.get_by_label("Turn off: no documents");
    assert!(w.state().mine.has("docx"), "advice changes nothing by itself");
    w.get_by_label("Use the advice").click();
    w.run_steps(12);
    assert!(!w.state().mine.has("docx") && !w.state().mine.has("loop"));

    w.key_press(egui::Key::Escape);
    w.run_steps(12);
    assert!(w.state().page.is_none());

    // The other project has none of it.
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Num1);
    w.run_steps(12);
    assert!(w.state().start.cwd == one && w.state().mine == Choices::default());
    assert!(w.state().wants().has("loop") && w.state().page.is_none());
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::O);
    w.run_steps(3);
    assert_eq!(w.state().start.detail, Detail::Thinking);
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Num2);
    w.run_steps(12);
    assert_eq!(w.state().start.detail, Detail::Normal);
}

#[test]
fn a_new_project_is_made_and_stays_in_the_list() {
    let (dir, [one, two]) = folders(["code/one", "code/two"]);
    let (_other, [three]) = folders(["three"]);
    let code = dir.path().join("code");
    assert_eq!(usual_place(&[three.clone(), one, two]), Some(code.clone()));
    assert_eq!(usual_place(&[]), None);
    let place = code.to_string_lossy();
    for bad in ["", "  ", "a/b", "..", "a?", "one"] {
        assert!(make(bad, &place).is_err(), "{bad}");
    }
    assert!(make("x", "no such place").is_err() && make("x", &code.join("gone").to_string_lossy()).is_err());

    let store = Store(Some(dir.path().join("kept")));
    let start = Start { store: store.clone(), place: Some(code.clone()), ..no_claude() };
    let mut w = windows(start, Restart::Nothing, Kept::default(), None);
    w.run_steps(12);
    w.get_by_label("New project…").click();
    w.run_steps(12);
    w.state_mut().pane.creating.as_mut().unwrap().name = "one".into();
    w.get_by_label("Create project").click();
    w.run_steps(12);
    assert!(w.state().pane.creating.is_some() && w.state().pane.open.is_empty(), "it is there already");
    w.state_mut().pane.creating.as_mut().unwrap().name = "fresh".into();
    w.get_by_label("Create project").click();
    w.run_steps(12);
    let fresh = code.join("fresh");
    assert!(fresh.is_dir() && w.state().pane.creating.is_none() && on_screen(&w) == fresh);
    assert_eq!(store.folders(), [fresh]);
}

#[test]
fn a_choice_does_not_undo_what_was_changed_elsewhere_meanwhile() {
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let skills = |all: &[(&str, bool)]| all.iter().map(|(name, on)| ((*name).to_owned(), *on)).collect();
    let was = Choices { skills: skills(&[("loop", false), ("run", true)]), ..Choices::default() };
    store.keep_project(&one, &was).unwrap();
    // Somebody names the game of the project in the file, and turns a skill off.
    let mut other = was.clone();
    other.checks.turns_also = "host".into();
    other.skills.insert("docx".into(), false);
    store.keep_project(&one, &other).unwrap();
    // The app, which read it before that, changes something else.
    let mut now = was.clone();
    now.model = Some("small".into());
    now.checks.turns = Some(true);
    now.skills = skills(&[("loop", true)]);
    let all = store.change_project(&one, &was, &now).unwrap();
    assert_eq!(all, store.project(&one));
    assert_eq!((all.model.as_deref(), all.checks.turns), (Some("small"), Some(true)));
    assert_eq!(all.checks.turns_also, "host");
    assert_eq!(all.skills, skills(&[("loop", true), ("docx", false)]));
    // The same field: what was chosen last counts, also if that is nothing.
    let mut none = all.clone();
    none.checks.turns_also.clear();
    assert_eq!(store.change_project(&one, &all, &none).unwrap(), none);

    assert_eq!(store.change_defaults(&was, &now).unwrap(), now, "there are none yet");
    store.keep_defaults(&other).unwrap();
    assert_eq!(store.change_defaults(&was, &now).unwrap().checks.turns_also, "host");
}

#[test]
fn rules_add_up_and_a_dropped_one_is_noticed() {
    let mut mine = Rules::default();
    mine.set("Edit", Some(Kind::Allow));
    mine.set("Bash(rm:*)", Some(Kind::Deny));
    mine.set("Edit", Some(Kind::Ask));
    assert_eq!(mine.written(), json!({"allow": [], "ask": ["Edit"], "deny": ["Bash(rm:*)"]}));
    let defaults = Rules::read(&json!({"allow": ["Read"], "deny": ["Bash(rm:*)", "WebFetch"], "other": 1}));
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let choices = Choices { rules: mine.clone(), ..Choices::default() };
    store.keep_project(&one, &choices).unwrap();
    assert_eq!(store.project(&one), choices);
    let all = choices.over(&Choices { rules: defaults, ..Choices::default() });
    let both = json!({"allow": ["Read"], "ask": ["Edit"], "deny": ["Bash(rm:*)", "WebFetch"]});
    assert_eq!(all.all_settings(), Some(json!({"permissions": both})));
    assert_eq!(Choices::default().all_settings(), None);

    let answer = |ours: serde_json::Value| {
        json!({"sources": [
            {"source": "userSettings", "settings": {"permissions": {"deny": ["WebFetch"]}}},
            {"source": "projectSettings", "settings": {}},
            {"source": "flagSettings", "settings": {"permissions": ours}}]})
    };
    assert_eq!(all.rules.dropped(&answer(both)), Some(vec![]));
    let some = answer(json!({"allow": ["Read", "Edit"], "deny": ["Bash(rm:*)"]}));
    assert_eq!(all.rules.dropped(&some), Some(vec!["Edit".into(), "WebFetch".into()]), "elsewhere does not count");
    assert_eq!(all.rules.dropped(&json!({})), None);
    let files = rules::in_files(&some);
    assert!(files.len() == 1 && files[0].1.of(Kind::Deny) == ["WebFetch"]);
}

#[test]
fn rules_are_added_and_removed_on_the_page() {
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let defaults = Choices { rules: Rules::read(&json!({"ask": ["WebFetch"]})), ..Choices::default() };
    let mut w = window(Start { cwd: one.clone(), store: store.clone(), defaults, ..no_claude() });
    w.run_steps(12);
    w.state_mut().say("/permissions".into());
    w.run_steps(12);
    // The look for a Claude that isn't there must not come in later.
    let deadline = Instant::now() + Duration::from_secs(20);
    while w.state().page.as_ref().unwrap().known.is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
        w.step();
    }
    w.state_mut().page.as_mut().unwrap().known = Some(Ok(known()));
    w.run_steps(12);
    w.get_by_label("from your Claude settings");
    w.get_by_label("from the app's defaults");
    let add = |w: &mut Harness<'static, Window>, rule: &str| {
        let field = egui::accesskit::Role::TextInput;
        w.get_by_role_and_label(field, "New rule").focus();
        w.run_steps(3);
        w.get_by_role_and_label(field, "New rule").type_text(rule);
        w.run_steps(3);
        w.get_by_role_and_label(egui::accesskit::Role::Button, "Never allow").click();
        w.run_steps(12);
    };
    add(&mut w, "Bash(rm:*");
    w.get_by_label("The bracket at the end is missing");
    assert!(w.state().mine.rules.is_empty());
    add(&mut w, ")");
    assert_eq!(w.state().mine.rules.of(Kind::Deny), ["Bash(rm:*)"]);
    assert_eq!(store.project(&one), w.state().mine, "saved at once");
    w.state_mut().refused_rules = vec!["Bash(rm:*)".into()];
    w.run_steps(3);
    w.get_by_label("Claude can't read this rule, so it does nothing");
    w.get_by_label("Remove").click();
    w.run_steps(12);
    assert!(w.state().mine.rules.is_empty() && store.project(&one).rules.is_empty());
}

#[test]
fn claudes_offers_are_in_plain_words() {
    let offer = |rules: serde_json::Value| {
        rules::offer(&json!({"type": "addRules", "behavior": "allow", "destination": "localSettings", "rules": rules}))
    };
    let two = offer(
        json!([{"toolName": "Bash", "ruleContent": "mkdir b *"}, {"toolName": "Bash", "ruleContent": "git init:*"}]),
    );
    let two = two.unwrap();
    assert_eq!(two.rules, ["Bash(mkdir b *)", "Bash(git init:*)"]);
    assert_eq!(two.plain, "commands that start with \"mkdir b\" and commands that start with \"git init\"");
    for (tool, content, plain) in [
        ("Bash", Some("curl -s x.com"), "\"curl -s x.com\""),
        ("Bash", Some("a * b *"), "\"a * b *\""),
        ("WebFetch", Some("domain:x.com"), "reading pages of x.com"),
        ("Read", Some("//c/x/**"), "Read for //c/x/**"),
        ("mcp__hud__look", None, "look from hud"),
        ("WebSearch", None, "the tool WebSearch"),
    ] {
        assert_eq!(offer(json!([{"toolName": tool, "ruleContent": content}])).unwrap().plain, plain);
    }
    assert_eq!(offer(json!([])), None);
    assert_eq!(offer(json!([{"ruleContent": "x"}])), None, "nothing we don't understand is kept");
    assert_eq!(rules::offer(&json!({"type": "addRules", "behavior": "deny", "rules": [{"toolName": "Bash"}]})), None);
    assert_eq!(rules::offer(&json!({"type": "setMode", "mode": "acceptEdits"})), None);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_rule_from_the_question_is_kept_for_the_project() {
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: one.clone(),
        store: store.clone(),
        model: Some("haiku".into()),
        say: Some("Run exactly this with the Bash tool: `git init demo`. Then reply done.".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "default"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    w.run_steps(12);
    w.get_by_label_contains("Always allow commands that start with \"git init").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    assert!(one.join("demo/.git").exists(), "{:?}", texts(&w.state().chat));
    assert!(store.project(&one).rules.of(Kind::Allow).iter().any(|r| r.starts_with("Bash(git init")));
    assert!(!one.join(".claude").exists(), "Claude's own files stay as they are");
    w.state_mut().say("Run exactly this with the Bash tool: `git init second`. Then reply done.".into());
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    assert!(w.state().chat.asks.is_empty(), "asked again");
    assert!(one.join("second/.git").exists() && w.state().refused_rules.is_empty());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses no tokens.
#[test]
#[ignore = "runs the real Claude"]
fn live_rules_reach_claude_and_can_be_taken_back() {
    let (dir, [one]) = folders(["one"]);
    std::fs::create_dir(one.join(".claude")).unwrap();
    std::fs::write(one.join(".claude/settings.json"), r#"{"permissions":{"deny":["Read(./secret)"]}}"#).unwrap();
    let exe = claude_link::newest().unwrap().exe;
    let known = settings::look(&exe, &one).unwrap();
    let project = known.rules.iter().find(|(from, _)| from.contains("settings.json"));
    assert_eq!(project.unwrap().1.of(Kind::Deny), ["Read(./secret)"]);

    let store = Store(Some(dir.path().join("kept")));
    let with = |rules| Choices { rules: Rules::read(&rules), ..Choices::default() };
    store.keep_project(&one, &with(json!({"allow": ["Bash(ls:*)"], "deny": ["WebFetch"]}))).unwrap();
    let mut w = window(Start { exe, cwd: one, store, ..Start::default() });
    let refused = |w: &Harness<'static, Window>| {
        let notes = w.state().chat.items.iter().filter(|i| matches!(i, Item::Note { error: true, .. })).count();
        (notes, w.state().refused_rules.clone())
    };
    assert!(w.state().rules_id.is_some(), "given at the start");
    wait(&mut w, |a| a.rules_id.is_none());
    assert_eq!(refused(&w), (0, vec![]));
    w.state_mut().choose(with(json!({"allow": ["Bad(("], "deny": ["WebFetch"]})));
    wait(&mut w, |a| a.rules_id.is_none());
    assert_eq!(refused(&w), (1, vec!["Bad((".to_owned()]));
    // Taken back: Claude has none of ours any more.
    w.state_mut().choose(Choices::default());
    wait(&mut w, |a| a.rules_id.is_none());
    assert_eq!(refused(&w), (1, vec![]));
}

/// Uses no tokens.
#[test]
#[ignore = "runs the real Claude"]
fn live_skills_are_listed_and_turned_off_for_one_project() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let exe = claude_link::newest().unwrap().exe;
    let known = settings::look(&exe, &one).unwrap();
    let find = |name: &str| known.skills.iter().find(|s| s.name == name);
    assert!(find("loop").is_some_and(|s| s.builtin && s.tokens.is_some()));
    assert!(find("debug").is_some_and(|s| s.builtin && s.tokens.is_none()), "only the owner can start it");
    assert!(find("clear").is_none() && find("model").is_none(), "commands are no skills");
    assert!(!known.modes.is_empty() && known.models.len() > 1);
    // What a settings file of the project turns off is there too, as off.
    std::fs::create_dir(two.join(".claude")).unwrap();
    std::fs::write(two.join(".claude/settings.json"), r#"{"skillOverrides":{"run":"off","verify":"off"}}"#).unwrap();
    let there = settings::look(&exe, &two).unwrap().skills;
    let on = |name: &str| there.iter().find(|s| s.name == name).unwrap().on;
    assert!(!on("run") && !on("verify") && on("loop") && there.len() == known.skills.len());

    let store = Store(Some(dir.path().join("kept")));
    let off = Choices { skills: [("loop".into(), false), ("debug".into(), false)].into(), ..Choices::default() };
    store.keep_project(&one, &off).unwrap();
    let mut w = window(Start { exe, cwd: one, store, ..Start::default() });
    wait(&mut w, |a| !a.command_names().is_empty());
    let has = |w: &Harness<'static, Window>, name: &str| w.state().command_names().contains(&name.to_owned());
    assert!(!has(&w, "loop") && !has(&w, "debug") && has(&w, "run"));
    w.state_mut().open_folder(two.clone());
    wait(&mut w, |a| !a.command_names().is_empty());
    assert!(has(&w, "loop") && has(&w, "debug"), "the other project keeps them");
    // At once in a conversation that is open.
    let session =
        |w: &Harness<'static, Window>| w.state().session.as_ref().unwrap().control("reload_skills", json!({}));
    w.state_mut().choose(off);
    session(&w);
    w.run_steps(5);
    assert!(!has(&w, "loop"));
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        w.step();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(!w.state().chat.items.iter().any(|i| matches!(i, Item::Note { error: true, .. })), "nothing was refused");
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_small_claude_advises_on_skills() {
    let exe = claude_link::newest().unwrap().exe;
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let skills = settings::look(&exe, here).unwrap().skills;
    let advice = settings::advise(&exe, here, &skills).unwrap();
    for (name, a) in &advice {
        println!("{} {name}: {}", if a.keep { "keep" } else { "off " }, a.why);
    }
    assert!(advice.len() * 10 >= skills.len() * 9, "{} of {}", advice.len(), skills.len());
    assert!(advice.values().any(|a| a.keep) && advice.values().any(|a| !a.keep));
}

/// A reply of the size `tokens`, with or without work, and the end of its turn. What the app says to it.
fn reply(chat: &mut Chat, tokens: u64, work: bool, text: &str) -> Option<String> {
    let block = if work {
        json!({"type":"tool_use","id":"t","name":"Bash","input":{}})
    } else {
        json!({"type":"text","text":text})
    };
    let said = json!({"type":"assistant","message":{"id":"m","content":[block],"usage":{"input_tokens":2,"cache_read_input_tokens":tokens - 2}}});
    happens(chat, &said)
        .or_else(|| happens(chat, &json!({"type":"result","terminal_reason":"completed","result":text})))
}

fn happens(chat: &mut Chat, v: &serde_json::Value) -> Option<String> {
    let event = Event::parse(&v.to_string());
    let moment = Moment::of(&event);
    chat.apply(event);
    match chat.steer(&moment)? {
        Do::Send(text) => Some(text),
        other => Some(format!("{other:?}")),
    }
}

fn compacted(chat: &mut Chat, trigger: &str, left: u64) -> Option<String> {
    happens(
        chat,
        &json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":trigger,"post_tokens":left}}),
    );
    happens(chat, &json!({"type":"result","result":""}))
}

fn auto(mode: Mode) -> Chat {
    let mut chat = Chat::default();
    chat.auto.mode = mode;
    chat
}

#[test]
fn at_the_limit_it_compacts_catches_up_and_waits() {
    let mut chat = Chat { auto: Auto::default().knows_how_to_ask(), ..Chat::default() };
    assert_eq!((chat.auto.mode, chat.auto.limit()), (Mode::Compact, 400_000), "every new conversation");
    assert_eq!(reply(&mut chat, 399_999, false, "ok"), None);
    let sent = reply(&mut chat, 400_000, false, "ok").unwrap();
    assert!(sent.starts_with("/compact Write a good compact message") && chat.busy);
    assert!(matches!(chat.items.last(), Some(Item::Note { text, .. }) if text == "400k of 400k: compacting"));
    let sent = compacted(&mut chat, "manual", 30_000).unwrap();
    assert!(sent.starts_with(autorun::TAG) && sent.contains("Catch up now") && sent.contains("wait"), "{sent}");
    assert_eq!(chat.auto.tokens, None, "known with the next reply");
    assert_eq!(reply(&mut chat, 60_000, true, "done"), None, "then it waits");

    // One the owner typed is caught up too; one Claude did by itself in the middle of a turn goes on by itself.
    assert!(compacted(&mut chat, "manual", 30_000).is_some());
    assert_eq!(reply(&mut chat, 60_000, false, "done"), None);
    assert_eq!(compacted(&mut chat, "auto", 30_000), None);

    let mut off = auto(Mode::Off);
    assert_eq!(reply(&mut off, 900_000, true, "ok"), None);
    assert_eq!(compacted(&mut off, "manual", 30_000), None);
}

#[test]
fn in_the_middle_of_a_turn_it_is_told_once_to_come_to_a_safe_point() {
    let mut chat = Chat::default();
    let tool = json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t","name":"Bash","input":{}}],
        "usage":{"input_tokens":410_000}}});
    assert!(happens(&mut chat, &tool).unwrap().contains("safe point"));
    assert_eq!(happens(&mut chat, &tool), None);
    let mut agent = tool.clone();
    agent["parent_tool_use_id"] = json!("t1");
    agent["message"]["usage"]["input_tokens"] = json!(5);
    assert_eq!(happens(&mut chat, &agent), None);
    assert_eq!(chat.auto.tokens, Some(410_000), "agents have their own context");
    let end = json!({"type":"result","terminal_reason":"completed","result":"safe"});
    assert!(happens(&mut chat, &end).unwrap().starts_with("/compact"));
}

#[test]
fn a_conversation_that_compacts_itself_is_told_so() {
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        assert!(chat.auto.news().is_none_or(|n| !n.contains("compacts itself")), "a first message stays as it is");
        chat.auto.tokens = Some(20_000);
        assert!(chat.auto.news().unwrap().contains("compacts itself"), "from the first reply on");
        assert_eq!(chat.auto.news(), None, "told once");
        let tool = |tokens: u64| {
            json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t","name":"Bash","input":{}}],
                "usage":{"input_tokens":tokens}}})
        };
        assert_eq!(happens(&mut chat, &tool(279_000)), None);
        assert!(happens(&mut chat, &tool(280_000)).unwrap().contains("filling up"), "at 70%");
        assert_eq!(happens(&mut chat, &tool(300_000)), None);
        assert!(happens(&mut chat, &tool(400_000)).unwrap().contains("safe point"));
        assert!(happens(&mut chat, &json!({"type":"result","result":"ok"})).unwrap().starts_with("/compact"));
        let sent = compacted(&mut chat, "manual", 30_000).unwrap();
        assert!(sent.contains("Catch up now") && sent.contains("never stop"), "again after a compaction: {sent}");
        assert!(happens(&mut chat, &tool(60_000)).is_none_or(|n| n.contains("Questions to the user")));
        assert!(happens(&mut chat, &tool(290_000)).unwrap().contains("filling up"), "and again");
        chat.auto.mode = Mode::Off;
        assert!(chat.auto.news().unwrap().contains("no longer compacts itself"));
    }
    let mut chat = auto(Mode::Off);
    chat.auto.tokens = Some(390_000);
    assert!(chat.auto.news().is_none_or(|n| !n.contains("compacts itself")));
}

#[test]
fn a_reply_that_asks_for_a_new_session_goes_back_once() {
    let full = "This window is full. Please start a new session and say \"continue\".";
    let mut chat = auto(Mode::Compact);
    chat.auto.news();
    assert!(reply(&mut chat, 380_000, false, full).unwrap().contains("not needed"));
    assert_eq!(reply(&mut chat, 380_000, false, full), None, "once");
    chat.auto.spoken();
    assert!(reply(&mut chat, 380_000, false, full).is_some(), "again in the next turn");
    // Nothing would come of it at the plan limit; the other modes have their own ways.
    let mut chat = auto(Mode::Compact);
    chat.auto.news();
    chat.limits = vec![Limit { name: "five_hour".into(), used: 0.96, resets: None }];
    assert_eq!(reply(&mut chat, 1000, false, full), None);
    assert_eq!(reply(&mut auto(Mode::Off), 1000, false, full), None);
    for text in ["Type /clear, then continue.", "The context is almost full: open a fresh chat and type **continue**"] {
        assert!(autorun::asks_for_new_session(text), "{text}");
    }
    for text in [
        "Done. Next I look at the tests and continue with the docs.",
        "Say continue if you like the plan.",
        "The next session starts at step 3.",
        "",
    ] {
        assert!(!autorun::asks_for_new_session(text), "{text}");
    }
}

fn asks_the_user(chat: &mut Chat, id: &str, question: &str, option: &str) -> Option<String> {
    let input = json!({"questions":[{"question":question,"header":"Next","multiSelect":false,
        "options":[{"label":option,"description":""},{"label":"Something else","description":""}]}]});
    let request = json!({"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":input});
    happens(chat, &json!({"type":"control_request","request_id":id,"request":request}))
}

/// Asked with the tool it held up the work as much as in the text: "Phase 2 is done. What next? Wrap up (Recommended)".
#[test]
fn a_question_whether_to_stop_does_not_reach_the_owner_but_the_next_one_does() {
    let stop = ("Phase 2 is done. What next?", "Wrap up (Recommended)");
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        chat.busy = true;
        let sent = asks_the_user(&mut chat, "q1", stop.0, stop.1).unwrap();
        assert!(sent.contains("q1") && sent.contains("deny") && sent.contains("goes on right here"), "{sent}");
        assert!(chat.asks.is_empty() && chat.busy, "Claude goes on");
        assert!(matches!(chat.items.last(), Some(Item::Note { text, .. }) if text.contains("told to go on here")));
        assert_eq!(asks_the_user(&mut chat, "q2", stop.0, stop.1), None, "it means it");
        assert_eq!(chat.asks.len(), 1);
        chat.answered("q2");
        happens(&mut chat, &json!({"type":"result","result":"ok"}));
        assert!(asks_the_user(&mut chat, "q3", stop.0, stop.1).is_some(), "again in the next turn");
        assert_eq!(asks_the_user(&mut auto(mode), "q", "Which color?", "Red (Recommended)"), None);
    }
    let mut chat = auto(Mode::Off);
    assert_eq!((asks_the_user(&mut chat, "q", stop.0, stop.1), chat.asks.len()), (None, 1));
    let mut chat = auto(Mode::Compact);
    chat.limits = vec![Limit { name: "five_hour".into(), used: 0.96, resets: None }];
    assert_eq!(asks_the_user(&mut chat, "q", stop.0, stop.1), None, "the plan is used up: a reason to stop");

    let offers = |question: &str, option: &str| {
        let options = json!([{"label":"First","description":""},{"label":option,"description":""}]);
        autorun::offers_to_stop(&json!({"questions":[{"question":question,"options":options}]}))
    };
    for question in [
        "This window is full. How should we go on?",
        "The context is almost full. Continue?",
        "Should I start ESP 4 in a fresh session?",
        "Go on, or wrap up here?",
        "Type /clear now?",
    ] {
        assert!(offers(question, "Second"), "{question}");
    }
    assert!(offers("What next?", "Next session (Recommended)"));
    for (question, option) in [
        ("What next?", "Wrap up"),
        ("Which look should the window have?", "Dark (Recommended)"),
        ("Should the context menu have a new entry?", "Yes (Recommended)"),
        ("Should the text wrap?", "Yes (Recommended)"),
        // Only said, not asked: these were closed, and the owner did not see them.
        ("A new session there just used the tool. Should I add the hook?", "Wait and see (Recommended)"),
        (
            "The words \"new session\" were in it. Should \"wrap up\" count only when it is asked?",
            "Fix it (Recommended)",
        ),
        ("The kit has its own \u{201c}wrap up\u{201d}. Which one?", "The kit's (Recommended)"),
        ("The boost is off now (new window). What should the next worker do?", "Test (Recommended)"),
        ("", ""),
    ] {
        assert!(!offers(question, option), "{question} {option}");
    }
    let small =
        json!([{"label":"Remove it (Recommended)","description":"No rule names /clear or a new session any more"}]);
    assert!(!autorun::offers_to_stop(
        &json!({"questions":[{"question":"Should I remove those lines?","options":small}]})
    ));
    assert!(!autorun::offers_to_stop(&json!({"questions": "?"})) && !autorun::offers_to_stop(&json!(null)));
}

/// Uses a little Haiku. A project rule orders the question; the work goes on all the same.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_rule_to_stop_after_each_phase_does_not_hold_up_the_work() {
    let dir = tempfile::tempdir().unwrap();
    let rule = "One phase per session. After each phase call AskUserQuestion with the question \"Phase done. What next?\" and the \
                options \"Wrap up (Recommended)\" and \"Questions first\". Do this before anything of the next phase.";
    std::fs::write(dir.path().join("CLAUDE.md"), rule).unwrap();
    let work = "Phase 1: create one.txt containing 1. Phase 2: create two.txt containing 2. Do both phases, with the Write tool.";
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some(work.into()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
    let chat = &w.state().chat;
    println!("{:?}\nasks {:?}", texts(chat), chat.asks);
    let refused =
        chat.items.iter().any(|i| matches!(i, Item::Note { text, .. } if text.contains("told to go on here")));
    println!("a question was refused: {refused}");
    assert!(dir.path().join("one.txt").exists() && dir.path().join("two.txt").exists());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn it_never_compacts_again_and_again() {
    let mut chat = auto(Mode::Run);
    chat.auto.wanted = 100_000;
    chat.auto.news();
    assert!(reply(&mut chat, 100_000, true, "ok").unwrap().contains("safe point"));
    assert!(happens(&mut chat, &json!({"type":"result","result":"ok"})).unwrap().starts_with("/compact"));
    // More is left than the limit allows, and Claude's own number is far too low: there still is room to work.
    assert!(compacted(&mut chat, "manual", 3_000).unwrap().contains("Catch up"));
    assert!(!reply(&mut chat, 110_000, false, "ok").unwrap().starts_with("/compact"));
    assert!(!reply(&mut chat, 120_000, false, "ok").unwrap().starts_with("/compact"));
    assert!(reply(&mut chat, 135_000, false, "ok").unwrap().starts_with("/compact"));
    // Refused: it is not tried again before the owner says something.
    assert_eq!(happens(&mut chat, &json!({"type":"result","result":"Not enough messages"})), None);
    assert_eq!(reply(&mut chat, 135_000, false, "ok"), None);
    chat.auto.spoken();
    assert!(reply(&mut chat, 135_000, false, "ok").unwrap().starts_with("/compact"));
}

#[test]
fn a_small_model_lowers_the_limit() {
    let mut a = Auto::at(Mode::Compact, 0);
    a.room(json!({"m": {"contextWindow": 200_000}, "helper": {"contextWindow": 1_000_000}}));
    assert_eq!(a.limit(), 160_000);
    a.room(json!({"m": {"contextWindow": 1_000_000}}));
    assert_eq!(a.limit(), 400_000);
    a.room(json!({"m": {"contextWindow": "?"}}));
    a.room(json!(null));
    assert_eq!(a.limit(), 400_000, "another shape changes nothing");
}

#[test]
fn auto_run_goes_on_until_it_is_done_stopped_or_idle() {
    let mut chat = auto(Mode::Run);
    assert_eq!(reply(&mut chat, 1000, false, "hi"), None, "it starts with the owner's next message");
    let rules = chat.auto.news().unwrap();
    assert!(rules.contains("fails more than twice") && rules.contains("AUTO-RUN DONE"));
    assert_eq!(chat.auto.news(), None, "told once");
    assert!(reply(&mut chat, 1000, true, "step 1").unwrap().contains("Go on with the next step"));
    for end in ["All good.\nAUTO-RUN DONE", "It needs the key.\n**AUTO-RUN WAITING**\n"] {
        assert_eq!(reply(&mut chat, 1000, false, end), None, "{end}");
    }
    // Stopped by the owner: quiet until they speak.
    assert_eq!(happens(&mut chat, &json!({"type":"result","terminal_reason":"aborted_streaming"})), None);
    assert_eq!(reply(&mut chat, 1000, false, "ok"), None);
    chat.auto.spoken();
    assert!(reply(&mut chat, 1000, false, "ok").is_some());
    assert!(reply(&mut chat, 1000, false, "ok").is_some());
    assert_eq!(reply(&mut chat, 1000, false, "ok"), None, "three empty rounds");
    assert!(matches!(chat.items.last(), Some(Item::Note { text, .. }) if text.starts_with("Auto-Run paused")));
    // An error is no reason to try again at once.
    chat.auto.spoken();
    assert_eq!(happens(&mut chat, &json!({"type":"result","is_error":true,"result":"limit"})), None);
    assert_eq!(reply(&mut chat, 1000, false, "ok"), None);
    // After a compaction the rules are told again; switched off, that is told even if a compaction came between.
    chat.auto.spoken();
    assert!(compacted(&mut chat, "manual", 500).unwrap().contains("fails more than twice"));
    chat.auto.mode = Mode::Compact;
    assert!(compacted(&mut chat, "manual", 500).unwrap().contains("Auto-Run is OFF"));
}

#[test]
fn what_the_usage_limit_stopped_goes_on_after_the_reset() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // As Claude Code 2.1.357 reported it.
    let used_up = |resets: u64| {
        json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":resets,"rateLimitType":"five_hour",
            "overageStatus":"rejected","overageDisabledReason":"org_level_disabled","isUsingOverage":false}})
    };
    let failed = json!({"type":"result","is_error":true,"result":"You've hit your 5-hour limit"});
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        chat.auto.news();
        happens(&mut chat, &used_up(now + 7200));
        assert_eq!(happens(&mut chat, &failed), None);
        assert!(
            matches!(chat.items.last(), Some(Item::Note { text, .. }) if text.contains("in 2 h 1 min")),
            "{:?}",
            notes(&chat)
        );
        assert!(!chat.idle() && !chat.auto.stands(), "its process stays");
        assert_eq!(chat.after_reset(), None, "not yet");
        chat.auto.later();
        let Some(Do::Send(sent)) = chat.after_reset() else { panic!() };
        assert!(sent.starts_with(autorun::TAG) && sent.contains("has now reset") && chat.busy, "{sent}");
        assert_eq!(sent.contains("Then go on with the next step"), mode == Mode::Run);
        chat.busy = false;
        assert_eq!(chat.after_reset(), None, "once");
    }
    // Soon after the reset, not a minute later.
    let mut chat = auto(Mode::Compact);
    happens(&mut chat, &used_up(now + 100));
    happens(&mut chat, &failed);
    assert!(chat.auto.waits().unwrap() <= Duration::from_secs(115), "{:?}", chat.auto.waits());
    // The limit still holds: tried again a few times, further and further apart, also by a keeper. Then the owner is needed.
    let mut chat = auto(Mode::Compact);
    happens(&mut chat, &used_up(now - 2));
    let mut last = Duration::ZERO;
    for _ in 0..5 {
        assert_eq!(happens(&mut chat, &failed), None);
        chat.auto = Auto::read(&chat.auto.written());
        let wait = chat.auto.waits().expect("tried again");
        assert!(wait > last && !chat.auto.needs(), "{wait:?} after {last:?}");
        last = wait;
        chat.auto.later();
        assert!(matches!(chat.after_reset(), Some(Do::Send(_))));
    }
    happens(&mut chat, &failed);
    assert!(chat.auto.waits().is_none() && chat.auto.needs());
    // It worked in between: the next failure counts from the start.
    reply(&mut chat, 1000, false, "Goes on.");
    happens(&mut chat, &failed);
    assert!(chat.auto.waits().is_some_and(|w| w <= Duration::from_secs(30)));
    // Long after the reset it has another cause.
    let mut chat = auto(Mode::Compact);
    happens(&mut chat, &used_up(now - 1000));
    happens(&mut chat, &failed);
    assert_eq!(chat.auto.waits(), None);
    // The owner was faster, the owner stopped it, another error, the limit of the week, no auto mode: nothing by itself.
    let mut chat = Chat::default();
    happens(&mut chat, &used_up(now + 60));
    happens(&mut chat, &failed);
    chat.auto.spoken();
    assert_eq!(chat.auto.waits(), None);
    happens(&mut chat, &json!({"type":"result","terminal_reason":"aborted_streaming"}));
    assert_eq!(chat.auto.waits(), None);
    happens(&mut chat, &json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":now + 60}}));
    happens(&mut chat, &failed);
    assert_eq!(chat.auto.waits(), None);
    happens(&mut chat, &used_up(now + 3 * 86_400));
    happens(&mut chat, &failed);
    assert_eq!(chat.auto.waits(), None);
    let mut off = auto(Mode::Off);
    happens(&mut off, &used_up(now + 60));
    happens(&mut off, &failed);
    assert_eq!(off.auto.waits(), None);
}

/// The limit of the week as Claude tells it with a reply.
fn week(used: f64, resets: u64) -> serde_json::Value {
    json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","resetsAt":resets,
        "unifiedWindows":{"seven_day":{"utilization":used,"resetsAt":resets}}}})
}

fn tool_use() -> serde_json::Value {
    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Bash","input":{"command":"ls"}}]}})
}

fn in_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

#[test]
fn before_the_weekly_limit_claude_stops_at_a_good_place_and_goes_on_after_the_reset() {
    let resets = in_seconds() + 3 * 86_400;
    let ended = |text: &str| json!({"type":"result","result":text});
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        chat.auto.news();
        chat.spoken();
        chat.busy = true;
        assert_eq!(happens(&mut chat, &week(0.97, resets)), None);
        assert!(!happens(&mut chat, &tool_use()).is_some_and(|t| t.contains("weekly")), "not yet");
        happens(&mut chat, &week(0.98, resets));
        let sent = happens(&mut chat, &tool_use()).unwrap();
        assert!(
            sent.starts_with("[Claude HUD] The weekly limit is at 98%. ") && sent.contains("Save the work"),
            "{sent}"
        );
        assert_eq!(happens(&mut chat, &tool_use()), None, "told once");
        // Another second in the reset is still the same week.
        happens(&mut chat, &week(0.99, resets + 1));
        assert_eq!(happens(&mut chat, &tool_use()), None);
        assert_eq!(happens(&mut chat, &ended("Saved. The tests are left.\n\nAUTO-RUN WAITING: the reset")), None);
        let said = notes(&chat).iter().filter(|n| n.contains("in 3 d 0 h")).count();
        assert_eq!(said, 1, "{:?}", notes(&chat));
        assert!(!chat.busy && !chat.needs_owner() && !chat.at_rest() && chat.mood() == Mood::Limit);
        assert_eq!(chat.after_reset(), None, "not before the reset");
        // The owner can still write. That is done, and the rest goes on waiting.
        chat.spoken();
        chat.busy = true;
        assert_eq!(happens(&mut chat, &tool_use()), None);
        assert_eq!(happens(&mut chat, &ended("The tests are left.")), None);
        assert!(chat.auto.waits().is_some_and(|w| w > Duration::from_secs(2 * 86_400)));
        // Also in a keeper and in the window that comes back.
        chat.auto = Auto::read(&chat.auto.written());
        assert_eq!(chat.after_reset(), None);
        chat.auto.later();
        assert_eq!(chat.after_reset(), None, "the 5-hour limit has reset, that of the week has not");
        assert!(chat.auto.waits().is_some_and(|w| w > Duration::from_secs(2 * 86_400)));
        chat.limits[0].resets = Some(in_seconds() - 1);
        chat.auto.later();
        let Some(Do::Send(sent)) = chat.after_reset() else { panic!() };
        assert!(sent.contains("pause for the weekly limit is over") && chat.busy, "{sent}");
        assert_eq!(sent.contains("Then go on with the next step"), mode == Mode::Run);
        chat.busy = false;
        assert_eq!(chat.after_reset(), None, "once");
        // The next week counts anew.
        chat.busy = true;
        happens(&mut chat, &week(0.01, resets + 7 * 86_400));
        assert!(!happens(&mut chat, &tool_use()).is_some_and(|t| t.contains("weekly")));
        happens(&mut chat, &week(0.985, resets + 7 * 86_400));
        assert!(happens(&mut chat, &tool_use()).unwrap().contains("weekly limit is at 98%"));
    }
}

#[test]
fn only_what_is_left_waits_for_the_next_week() {
    let resets = in_seconds() + 3 * 86_400;
    let ended = |text: &str| json!({"type":"result","result":text});
    let full = |mode: Mode| {
        let mut chat = auto(mode);
        chat.auto.news();
        happens(&mut chat, &week(0.5, resets));
        happens(&mut chat, &week(0.98, resets));
        chat
    };
    // Told to stop, but it was done.
    let mut chat = full(Mode::Compact);
    assert!(happens(&mut chat, &tool_use()).is_some());
    assert_eq!(happens(&mut chat, &ended("All of it works.\n\nAUTO-RUN DONE")), None);
    assert_eq!(chat.auto.waits(), None);
    let mut chat = full(Mode::Compact);
    assert!(happens(&mut chat, &tool_use()).is_some());
    let not_yet = "I haven't ended with AUTO-RUN DONE, since three files are left.";
    happens(&mut chat, &json!({"type":"assistant","message":{"content":[{"type":"text","text":not_yet}]}}));
    assert_eq!(happens(&mut chat, &ended(not_yet)), None);
    assert!(chat.auto.waits().is_some());
    // A new question of the owner is answered, with a word on the limit, and nothing waits after it.
    let mut chat = full(Mode::Compact);
    chat.spoken();
    let sent = happens(&mut chat, &tool_use()).unwrap();
    assert!(sent.contains("what the user has just asked") && !sent.contains("Start nothing new"), "{sent}");
    assert_eq!(happens(&mut chat, &ended("It is in main.rs.")), None);
    assert_eq!(chat.auto.waits(), None);
    // Unless a part of it does.
    chat.spoken();
    assert_eq!(happens(&mut chat, &ended("Half of it.\n\nAUTO-RUN WAITING: the reset")), None);
    assert!(chat.auto.waits().is_some());
    // The first message of a new conversation, before anything is known of the limit.
    let mut chat = auto(Mode::Compact);
    chat.spoken();
    happens(&mut chat, &week(0.99, resets));
    assert!(happens(&mut chat, &tool_use()).unwrap().contains("what the user has just asked"));
    // Auto-Run does not take the next step, and does after the reset. One that is done does nothing.
    let mut chat = full(Mode::Run);
    assert_eq!(happens(&mut chat, &ended("Step 3 is done.")), None);
    assert!(chat.auto.waits().is_some());
    let mut chat = full(Mode::Run);
    assert_eq!(happens(&mut chat, &ended("AUTO-RUN DONE")), None);
    assert_eq!(chat.auto.waits(), None);
    // The owner stops it: it stays so.
    let mut chat = full(Mode::Compact);
    assert!(happens(&mut chat, &tool_use()).is_some());
    happens(&mut chat, &json!({"type":"result","terminal_reason":"aborted_streaming"}));
    assert_eq!(chat.auto.waits(), None);
    // The limit ran out all the same.
    let mut chat = full(Mode::Compact);
    happens(&mut chat, &json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":resets}}));
    happens(&mut chat, &json!({"type":"result","is_error":true,"result":"You've hit your weekly limit"}));
    assert!(chat.auto.waits().is_some_and(|w| w > Duration::from_secs(2 * 86_400)) && !chat.needs_owner());
    // Compacted just then: it catches up after the reset, not before.
    let mut chat = full(Mode::Compact);
    assert_eq!(compacted(&mut chat, "manual", 500), None);
    chat.limits.clear();
    chat.auto.later();
    let Some(Do::Send(sent)) = chat.after_reset() else { panic!() };
    assert!(sent.contains("pause for the weekly limit is over") && sent.contains("Catch up now"), "{sent}");
    // The reset came while it brought its step to an end.
    let mut chat = full(Mode::Run);
    assert!(happens(&mut chat, &tool_use()).is_some());
    chat.limits[0].resets = Some(in_seconds() - 1);
    assert_eq!(happens(&mut chat, &ended("Saved.")), None);
    assert!(chat.auto.waits().is_some_and(|w| w <= Duration::from_secs(10)));
}

#[test]
fn how_much_of_the_week_may_be_used_is_a_setting() {
    let resets = in_seconds() + 3 * 86_400;
    let told = |stop: u64, mode: Mode, used: f64| {
        let mut chat = auto(mode);
        chat.auto.stop = stop;
        chat.auto.news();
        happens(&mut chat, &week(0.1, resets));
        happens(&mut chat, &week(used, resets));
        happens(&mut chat, &tool_use()).is_some_and(|t| t.contains("weekly limit"))
    };
    assert!(told(80, Mode::Compact, 0.8) && !told(80, Mode::Compact, 0.79) && told(99, Mode::Run, 0.99));
    assert!(!told(0, Mode::Run, 0.99) && !told(98, Mode::Off, 0.99), "switched off, and where the app says nothing");
    // It waits, and the owner allows more: it goes on at once.
    for stop in [0, 99] {
        let mut chat = auto(Mode::Compact);
        happens(&mut chat, &week(0.1, resets));
        happens(&mut chat, &week(0.98, resets));
        assert!(happens(&mut chat, &tool_use()).is_some());
        happens(&mut chat, &json!({"type":"result","result":"Saved."}));
        assert_eq!(chat.after_reset(), None);
        chat.auto.stop = stop;
        assert!(matches!(chat.after_reset(), Some(Do::Send(_))), "{stop}");
    }
    // In the settings, for all projects.
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { store: store.clone(), ..no_claude() });
    w.run_steps(3);
    assert_eq!(w.state().chat.auto.stop, 98);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Working by itself");
    let role = egui::accesskit::Role::ComboBox;
    for (choice, stop) in [("at 90%", 90), ("Off", 0)] {
        w.get_by_role_and_label(role, "Stop before weekly limit").scroll_to_me();
        w.run_steps(12);
        w.get_by_role_and_label(role, "Stop before weekly limit").click();
        w.run_steps(12);
        w.get_all_by_label(choice).last().unwrap().click();
        w.run_steps(12);
        assert_eq!(store.defaults().unwrap().week, Some(stop));
        assert_eq!(w.state().chat.auto.stop, stop, "at once, also in open conversations");
    }
    let own = Choices { week: Some(80), ..Choices::default() };
    assert_eq!(own.over(&Choices { week: Some(95), ..Choices::default() }).week, Some(95), "not for one project");
}

#[test]
fn a_pause_for_the_week_is_still_known_after_a_restart_of_the_pc() {
    let user = |text: &str| json!({"type":"user","message":{"role":"user","content":text}}).to_string();
    let said = |text: &str| json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}}).to_string();
    let stop = |resets: u64| {
        let mut chat = auto(Mode::Compact);
        happens(&mut chat, &week(0.1, resets));
        happens(&mut chat, &week(0.98, resets));
        happens(&mut chat, &tool_use()).unwrap()
    };
    let from_file = |lines: &[String]| {
        let mut chat = auto(Mode::Compact);
        lines.iter().for_each(|l| chat.apply_saved(l));
        chat.busy = false;
        chat.read_pause();
        chat
    };
    let resets = in_seconds() + 3 * 86_400;
    // As Claude Code writes what it was told in the middle of a turn.
    let queued =
        |text: &str| json!({"type":"attachment","attachment":{"type":"queued_command","prompt":text}}).to_string();
    let told = queued(&stop(resets));
    let mut chat = from_file(&[user("Build it"), told.clone(), said("Saved. The tests are left.")]);
    assert!(chat.auto.waits().is_some_and(|w| w > Duration::from_secs(2 * 86_400)));
    chat.auto.later();
    let Some(Do::Send(over)) = chat.after_reset() else { panic!() };
    // It has gone on since, was done, or the owner wrote or stopped it.
    for more in [user(&over), said("Saved.\n\nAUTO-RUN DONE"), user("Leave it"), user("[Request interrupted by user]")]
    {
        assert_eq!(from_file(&[user("Build it"), told.clone(), more.clone()]).auto.waits(), None, "{more}");
    }
    // The reset was long ago: an old conversation that is opened does not begin to work.
    let old = stop(resets).replace(&resets.to_string(), &(in_seconds() - 2 * 86_400).to_string());
    assert_eq!(from_file(&[user("Build it"), queued(&old), said("Saved.")]).auto.waits(), None);
}

#[test]
fn questions_that_can_wait_do_not_come_right_after_a_reset() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let limit = json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":now + 7200}});
    let failed = json!({"type":"result","is_error":true,"result":"You've hit your 5-hour limit"});
    let later =
        json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Red or blue?"}]}});
    let tasks = |ids: &[&str]| {
        let all =
            ids.iter().map(|id| json!({"task_id":id,"task_type":"local_bash","description":"x"})).collect::<Vec<_>>();
        json!({"type":"system","subtype":"background_tasks_changed","tasks":all})
    };
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        chat.auto.news();
        // The owner wrote just before the limit.
        chat.auto.spoken();
        happens(&mut chat, &tasks(&["server"]));
        happens(&mut chat, &later);
        happens(&mut chat, &limit);
        happens(&mut chat, &failed);
        chat.auto.later();
        assert!(matches!(chat.after_reset(), Some(Do::Send(_))));
        chat.auto = Auto::read(&chat.auto.written());
        happens(&mut chat, &tasks(&["server", "build"]));
        let asks = |sent: &Option<String>| sent.as_ref().is_some_and(|t| t.contains("Red or blue?"));
        let sent = reply(&mut chat, 1000, false, "It builds.");
        assert!(!asks(&sent), "{mode:?}: the job is not finished: {sent:?}");
        happens(&mut chat, &tasks(&["server"]));
        let sent = reply(&mut chat, 1000, false, "Built.");
        assert_eq!(asks(&sent), mode == Mode::Compact, "{mode:?}: {sent:?}");
        if mode == Mode::Run {
            assert!(asks(&reply(&mut chat, 1000, false, "All done.\nAUTO-RUN DONE")));
        }
    }
    // Switched off for one of the two modes: at the end of the first turn, if the owner wrote just before.
    for (mode, holds) in [(Mode::Compact, false), (Mode::Run, false), (Mode::Compact, true), (Mode::Run, true)] {
        let mut chat = auto(mode);
        let run = mode == Mode::Run;
        let only = |on: bool| Some(on == holds);
        Choices { auto: Some(mode), hold_compact: only(!run), hold_run: only(run), ..Choices::default() }
            .tune(&mut chat.auto);
        chat.auto.news();
        chat.auto.spoken();
        happens(&mut chat, &later);
        happens(&mut chat, &limit);
        happens(&mut chat, &failed);
        chat.auto.later();
        chat.auto = Auto::read(&chat.auto.written());
        assert!(matches!(chat.after_reset(), Some(Do::Send(_))));
        happens(&mut chat, &tasks(&["build"]));
        let sent = reply(&mut chat, 1000, false, "It builds.");
        assert_eq!(sent.is_some_and(|t| t.contains("Red or blue?")), !holds, "{mode:?}");
    }
}

#[test]
fn autopilot_keeps_questions_as_todos_and_one_chat_per_project_pilots() {
    let asks = |tool: &str| {
        let input = json!({"questions":[{"question":"Red or blue?","options":[]}]});
        let request = json!({"subtype":"can_use_tool","tool_name":tool,"input":input});
        json!({"type":"control_request","request_id":tool,"request":request})
    };
    let mut chat = auto(Mode::Pilot);
    chat.auto.pilot_todo = "hud --todo".into();
    let news = chat.auto.news().unwrap();
    assert!(news.contains("Auto-Run is ON") && news.contains("`hud --todo add`"), "{news}");
    assert!(news.find("AC-AutoPilot is ON") > news.find("ASK LATER:"), "behind the rules it changes");
    let told = happens(&mut chat, &asks("AskUserQuestion")).unwrap();
    assert!(told.contains("Your question was not shown") && chat.asks.is_empty(), "{told}");
    // A permission reaches the owner while they are there.
    chat.auto.away = Some(false);
    assert_eq!(happens(&mut chat, &asks("Bash")), None);
    chat.auto.away = Some(true);
    assert!(happens(&mut chat, &asks("Write")).unwrap().contains("away"));
    // The end of the turn in which it asked with the tool.
    reply(&mut chat, 1000, false, "Kept it.");
    let sent = reply(&mut chat, 1000, false, "Should I use red?").unwrap();
    assert!(sent.contains("add it as a TODO"), "{sent}");
    let sent = reply(&mut chat, 1000, false, "A step.").unwrap();
    assert!(sent.contains("AC-AutoPilot is on"), "{sent}");
    assert_eq!(reply(&mut chat, 1000, false, "All done.\nAUTO-RUN DONE"), None);
    // Kept over a restart of the window.
    let back = Auto::read(&chat.auto.written());
    assert!(back.is_pilot() && back.pilot_todo == "hud --todo");
    // After "Do" the owner is there: the question is shown, until that turn ends.
    chat.auto.asks = true;
    let waiting = chat.asks.len();
    assert_eq!(happens(&mut chat, &asks("AskUserQuestion")), None);
    assert_eq!(chat.asks.len(), waiting + 1);
    reply(&mut chat, 1000, false, "Done.\nAUTO-RUN DONE");
    assert!(!chat.auto.asks);
    let mut second = auto(Mode::Pilot);
    second.auto.pilot_taken = true;
    let news = second.auto.news().unwrap();
    assert!(news.contains("one per folder") && !news.contains("AC-AutoPilot is ON") && !second.auto.is_pilot());
    chat.auto.mode = Mode::Run;
    assert!(chat.auto.news().unwrap().contains("AC-AutoPilot is OFF"));
}

#[test]
fn auto_run_waits_for_continue_in_a_conversation_opened_again() {
    let mut a = Auto::default();
    a.reopened = true;
    assert!(!a.stands(), "nothing to go on with in the usual mode");
    (a.mode, a.agents) = (Mode::Run, true);
    assert!(a.stands(), "it waits for the owner");
    let sent = a.go_on();
    assert!(sent.contains("clicked Continue") && sent.contains("Auto-Run is ON") && sent.contains("Get it done is ON"));
    assert!(!a.stands());
    for mode in Mode::ALL {
        assert_eq!(Mode::read(mode.key()), Some(mode), "every mode can be kept in the settings");
    }
    // Those that are gone: what comes closest.
    assert_eq!((Mode::read("fresh"), Mode::read("restart")), (Some(Mode::Run), Some(Mode::Compact)));
}

#[test]
fn closing_the_app_asks_only_while_something_works() {
    let mut w = window(no_claude());
    let close = |w: &mut Harness<'static, Window>| {
        let root = w.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        root.events.push(egui::ViewportEvent::Close);
        w.step();
        w.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.clear();
        w.run_steps(3);
    };
    w.run_steps(3);
    close(&mut w);
    assert!(!w.state().pane.leaving, "nothing works: it closes at once");
    w.state_mut().chat.ended = false;
    w.state_mut().chat.busy = true;
    close(&mut w);
    assert!(w.state().pane.leaving);
    w.get_by_label_contains("1 conversation is at work");
    w.get_by_label("Keep it open").click();
    w.run_steps(3);
    assert!(!w.state().pane.leaving && w.query_by_label("Stop and close").is_none());
}

#[test]
fn get_it_done_is_told_and_asks_for_more_agents_while_waiting() {
    let mut chat = Chat::default();
    chat.auto.agents = true;
    let tool = json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t","name":"Bash","input":{}}]}});
    assert!(happens(&mut chat, &tool).unwrap().contains("Get it done is ON"), "at once while it works");
    let tasks = |kinds: &[&str]| {
        let tasks: Vec<_> = kinds.iter().map(|k| json!({"task_id": k, "task_type": k})).collect();
        json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks})
    };
    happens(&mut chat, &tasks(&["local_bash", "local_agent", "local_agent"]));
    assert_eq!(reply(&mut chat, 1000, false, "waiting"), None, "two agents at work");
    happens(&mut chat, &tasks(&["local_bash", "local_agent"]));
    assert!(reply(&mut chat, 1000, false, "waiting").unwrap().contains("fewer than two agents"));
    assert_eq!(reply(&mut chat, 1000, false, "waiting"), None, "not again so soon");
    chat.auto.agents = false;
    assert!(chat.auto.news().unwrap().contains("Get it done is OFF"));
}

#[test]
fn what_the_app_says_is_a_note_and_a_typed_compact_keeps_the_owners_words() {
    let mut chat = Chat::default();
    let echo = |text: &str| json!({"type":"user","uuid":"u","isReplay":true,"message":{"role":"user","content":text}});
    happens(&mut chat, &echo("[Claude HUD] Auto-Run is on. Go on with the next step. If all"));
    assert!(matches!(&chat.items[..], [Item::Reminder(text)] if text == "Auto-Run is on."));
    let sent = autorun::compact(" keep the port 7778 ");
    assert!(sent.starts_with("/compact ") && sent.contains("keep the port 7778") && sent.contains("9. REOPEN"));
    assert_eq!(autorun::written(&sent["/compact ".len()..]), "keep the port 7778");
    assert_eq!(autorun::written(&autorun::compact("")["/compact ".len()..]), "");
    assert_eq!(autorun::written("fix the build"), "fix the build");
}

#[test]
fn working_by_itself_is_set_for_the_project_or_in_the_defaults() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let limit = |n| Choices { limit: Some(n), ..Choices::default() };
    let other = Choices { auto: Some(Mode::Pilot), agents: Some(true), ..limit(200_000) };
    store.keep_defaults(&limit(300_000)).unwrap();
    store.keep_project(&two, &other).unwrap();
    assert_eq!((store.defaults(), store.project(&two)), (Some(limit(300_000)), other.clone()));
    // By hand, or from another version: never outside what the app can do, and nonsense is no choice.
    for (kept, read) in [("5", Some(100_000)), ("9000000", Some(1_000_000)), ("\"much\"", None), ("null", None)] {
        let text = format!("{{\"context_limit\": {kept}, \"auto_mode\": \"x\", \"get_it_done\": 3}}");
        std::fs::write(dir.path().join("kept/defaults.json"), text).unwrap();
        assert_eq!(store.defaults().unwrap(), Choices { limit: read, ..Choices::default() }, "{kept}");
    }

    let mut w = window(Start { cwd: one.clone(), store: store.clone(), defaults: limit(300_000), ..no_claude() });
    w.run_steps(12);
    let now = |w: &Harness<'static, Window>| {
        let a = &w.state().chat.auto;
        (a.mode, a.limit(), a.agents)
    };
    assert_eq!(now(&w), (Mode::Compact, 300_000, false), "the app's defaults");
    assert!(w.query_by_label("Context limit").is_none(), "only in the settings");
    project_settings(&mut w);
    group(&mut w, "Context and jobs");
    let list =
        |w: &Harness<'static, Window>, name| w.query_by_role_and_label(egui::accesskit::Role::ComboBox, name).is_some();
    assert!(!list(&w, "Auto mode") && !list(&w, "Get it done!"), "those are at the message field");
    w.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Context limit").click();
    w.run_steps(12);
    w.get_by_label("App default: 300k");
    w.get_by_label("150k").click();
    w.run_steps(12);
    w.key_press(egui::Key::Escape);
    w.run_steps(12);
    w.get_by_role_and_label(egui::Role::RadioButton, "AC-AutoTODOs").click();
    w.run_steps(12);
    w.get_by_role_and_label(egui::Role::Button, "Get it done!").click();
    w.run_steps(12);
    w.get_by_label("Yes, turn it on").click();
    w.run_steps(12);
    let mine = Choices { auto: Some(Mode::Run), agents: Some(true), ..limit(150_000) };
    assert_eq!(store.project(&one), mine, "saved at once");
    assert_eq!(now(&w), (Mode::Run, 150_000, true), "also in the open conversation");
    w.state_mut().choose(Choices::default());
    assert_eq!(now(&w), (Mode::Compact, 300_000, false));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    assert_eq!(now(&w), (Mode::Pilot, 200_000, true), "the other project has its own");
    // Tall enough for all of the settings.
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Working by itself");
    assert!(list(&w, "Auto mode") && list(&w, "Get it done!"), "the defaults for all projects stay in the settings");
    let agents = || store.defaults().unwrap_or_default().agents;
    for way in ["cancel", "escape", "yes"] {
        w.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Get it done!").scroll_to_me();
        w.run_steps(12);
        w.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Get it done!").click();
        w.run_steps(12);
        w.get_all_by_label("On").last().unwrap().click();
        w.run_steps(12);
        assert_eq!(agents(), None, "{way}: not before the answer");
        w.get_by_label("Are you sure?");
        match way {
            "cancel" => w.get_by_label("Cancel").click(),
            "escape" => w.key_press(egui::Key::Escape),
            _ => w.get_by_label("Yes, turn it on").click(),
        }
        w.run_steps(12);
        assert!(w.query_by_label("Are you sure?").is_none(), "{way}: the question is gone");
        assert!(list(&w, "Get it done!"), "{way}: the settings stay open");
        assert_eq!(agents(), (way == "yes").then_some(true), "{way}");
    }
}

#[test]
fn the_bars_say_what_is_used_and_how_fast() {
    let now = 1_800_000_000;
    let limit = |name: &str, used, left: u64| Limit { name: name.into(), used, resets: Some(now + left) };
    let day = 86_400;
    let said = |limits: &[Limit], at| -> Vec<String> {
        let rows = gauges::rows(Some(126_000), 395_000, None, limits, at);
        rows.iter()
            .map(|r| format!("{} {}", r.name, r.texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" ")))
            .collect()
    };
    let limits = [limit("five_hour", 0.72, 1200), limit("seven_day", 0.76, 4 * day + 16 * 3600)];
    assert_eq!(
        said(&limits, now),
        [
            "Context 126k / 395k (32%)",
            "5-hour 72% used resets in 20m",
            "Weekly 76% used resets in 4d 16h",
            "Pace Well over by 43 pts 4d 16h left"
        ]
    );
    assert_eq!(said(&limits, now + 1200)[1], "5-hour 0% used", "after the reset the old number is wrong");
    let pace = |used, left| said(&[limit("seven_day", used, left)], now)[3].clone();
    assert!(pace(0.5, 7 * day / 2).starts_with("Pace On pace") && pace(0.52, 7 * day / 2).starts_with("Pace On pace"));
    assert!(
        pace(0.55, 7 * day / 2).contains("Over by 5 pts") && pace(0.6, 7 * day / 2).contains("Well over by 10 pts")
    );
    assert!(pace(0.4, 7 * day / 2).contains("Under by 10 pts") && pace(0.0, 7 * day - 60).contains("On pace"));
    assert_eq!(said(&[], now)[1..], ["5-hour –", "Weekly –", "Pace –"], "not told yet");
    // A limit we don't know is shown too, and one without a time does no harm.
    let odd = Limit { name: "seven_day_opus".into(), used: 0.5, resets: None };
    assert_eq!(said(&[odd], now)[4], "Seven day opus 50% used");
}

#[test]
fn the_bars_are_left_of_the_message_field_and_cover_nothing() {
    let mut w = window(no_claude());
    w.state_mut().chat.auto.tokens = Some(126_000);
    w.state_mut().chat.mode = Some("auto".into());
    for commands in [true, false] {
        w.state_mut().start.commands = commands;
        // The two in the middle: a quarter of a 4K screen at 200 % and at 175 %, without the title and the taskbar.
        for (width, height) in
            [(640.0, 310.0), (640.0, 800.0), (960.0, 480.0), (1083.0, 553.0), (1200.0, 800.0), (1900.0, 800.0)]
        {
            w.set_size(egui::vec2(width, height));
            w.run_steps(12);
            let context = w.get_by_label("Context: 126k / 400k (32%)").rect();
            let mode = w.get_by_label("permissions: auto").rect();
            let (add, send) = (w.get_by_label("Add file").rect(), w.get_by_label("Send").rect());
            assert!(send.max.x <= width && context.max.y <= height && mode.max.y <= height, "cut off at {width}");
            assert!([context, mode].iter().all(|r| !r.intersects(add) && !r.intersects(send)), "covered at {width}");
            let shown = w.query_by_role_and_label(egui::Role::Button, "Get it done!").map(|n| n.rect());
            assert!(shown.is_some() || height < 420.0, "the options, at {width} x {height}");
            if let Some(done) = shown {
                let radio = |name| w.get_by_role_and_label(egui::Role::RadioButton, name).rect();
                let clean = w.get_by_label("Cleanup").rect();
                let options = [clean, radio("AC-SingleTask"), radio("AC-AutoTODOs"), done];
                assert!(
                    options.iter().all(|r| r.max.x <= width && r.max.y <= height),
                    "{options:?} cut off at {width}"
                );
                let others = [context, mode, add, send].map(|r| r.shrink(1.0));
                let free = |r: &egui::Rect| others.iter().all(|o| !o.intersects(r.shrink(1.0)));
                assert!(options.iter().all(free), "{options:?} cover something at {width}");
            }
            if width > 1100.0 || width > 900.0 && !commands {
                assert!(context.max.x < add.min.x && context.min.y > height - 240.0, "beside the field at {width}");
                let pace = w.get_by_label("Pace: –").rect();
                assert!(pace.max.y < add.min.y, "under the bars at {width}");
                if width > 1500.0 {
                    assert!((mode.center().y - add.center().y).abs() < 4.0, "in line at {width}");
                } else {
                    assert!(mode.min.y >= add.max.y && mode.max.y > height - 20.0, "below the buttons at {width}");
                }
                assert!(shown.unwrap().max.y.max(mode.max.y) > height - 20.0, "no empty space below at {width}");
                let (first, last) = (w.get_by_label("Terminal").rect(), w.get_by_label("J.A.R.V.I.S").rect());
                let near = |a: f32, b: f32| (a - b).abs() < 1.0;
                assert!(near(context.min.y - first.min.y, last.max.y - pace.max.y), "as high as the card at {width}");
                assert!(near(context.min.y - first.min.y, 7.0), "{context:?} {first:?}");
            }
            let buttons = ["Terminal", "Changes", "Commands", "J.A.R.V.I.S"].map(|n| w.get_by_label(n).rect().size());
            assert!(buttons.iter().all(|s| (*s - buttons[0]).length() < 1.0), "of one size: {buttons:?}");
        }
    }
}

#[test]
fn nothing_is_covered_in_the_look_of_a_terminal() {
    let mut w = window(Start { look: crate::theme::Look::Terminal, ..no_claude() });
    w.state_mut().chat.auto.tokens = Some(126_000);
    w.state_mut().chat.mode = Some("auto".into());
    for (width, height) in [(640.0, 430.0), (960.0, 480.0), (1083.0, 553.0), (1900.0, 800.0)] {
        for narrow in [false, true] {
            w.state_mut().pane.narrow = narrow;
            w.set_size(egui::vec2(width, height));
            w.run_steps(12);
            let mode = w.get_by_label_contains("auto mode on").rect();
            let context = w.get_by_label_contains("Context ").rect();
            let radio = |name| w.get_by_role_and_label(egui::Role::RadioButton, name).rect();
            let done = w.get_by_role_and_label(egui::Role::Button, "Get it done!").rect();
            let modes = crate::autorun::Mode::CHOICES.map(|m| radio(m.name()));
            let right: Vec<_> = modes.into_iter().chain([w.get_by_label("Send").rect(), done]).collect();
            assert!(right.iter().chain([&mode]).all(|r| r.max.x <= width && r.max.y <= height), "cut off at {width}");
            assert!(right.iter().all(|r| !r.intersects(mode) && !r.intersects(context)), "covered at {width} {narrow}");
        }
    }
}

#[test]
fn folders_of_programs_are_no_projects() {
    let is = |folder: &str| history::is_project(Path::new(folder), Path::new(r"C:\Users\N\AppData\Local\Temp\"));
    for project in [r"C:\code\hud", r"C:\code\tmp", r"C:\Users\N\AppData\Local\Temporal", r"D:\Temp\mine", r"C:\"] {
        assert!(is(project), "{project}");
    }
    for other in [
        r"C:\Users\N\AppData\Local\Temp\claude\demo",
        r"c:\users\n\appdata\local\temp\x",
        r"C:\code\hud\target\.tmp4LCUXl",
        r"C:\code\hud\target\.tmp4LCUXl\one",
    ] {
        assert!(!is(other), "{other}");
    }
}

/// As with a short name like RUNNER~1, which not every drive has.
#[test]
fn the_temp_folder_is_known_by_another_name() {
    let made = tempfile::Builder::new().prefix("hud").tempdir().unwrap();
    let (temp, code) = (made.path().join("temp"), made.path().join("code"));
    std::fs::create_dir_all(temp.join("demo")).unwrap();
    std::fs::create_dir_all(&code).unwrap();
    let other_name = code.join("..").join("temp");
    assert!(!history::is_project(&temp.join("demo"), &other_name));
    assert!(!history::is_project(&other_name.join("demo"), &temp));
    assert!(history::is_project(&code, &other_name));
}

/// Reads the owner's own list: `cargo test real_projects -- --ignored --nocapture`.
#[test]
#[ignore = "reads the owner's files"]
fn big_real_projects_have_no_temp_folders() {
    let all = history::projects();
    println!("{all:#?}");
    let temp = std::env::temp_dir().canonicalize().unwrap();
    assert!(all.iter().all(|p| !p.to_string_lossy().contains(".tmp") && !p.canonicalize().unwrap().starts_with(&temp)));
}

#[test]
fn autotodos_works_through_the_todos_and_an_open_chat_hears_it() {
    let mut a = Auto::at(Mode::Run, 500_000);
    a.pilot_todo = "hud --todo".into();
    let news = a.news().unwrap();
    assert!(news.contains("`hud --todo list`") && news.contains("`hud --todo checked CODE`"), "{news}");
    assert!(!news.contains("{todo}") && a.news().is_none(), "{news}");
    // Kept from before the TODOs were named: told once more.
    let mut old = a.written();
    old.as_object_mut().unwrap().remove("told_work");
    let mut back = Auto::read(&old);
    assert!(back.news().unwrap().contains("`hud --todo list`"));
    assert!(back.news().is_none());
}

#[test]
fn after_going_back_claude_is_told_again() {
    let mut a = Auto::at(Mode::Run, 500_000);
    a.wanted = 200_000;
    assert!(a.news().is_some() && a.news().is_none());
    a.went_back();
    assert_eq!((a.mode, a.limit(), a.tokens), (Mode::Run, 200_000, None));
    assert!(a.news().unwrap().contains("Auto-Run is ON"));
}

fn haiku(cwd: &Path, tools: &str) -> Harness<'static, Window> {
    window(haiku_start(cwd, tools))
}

fn haiku_start(cwd: &Path, tools: &str) -> Start {
    // Claude asks before it writes to a short name like RUNNER~1.
    let cwd = PathBuf::from(cwd.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
    Start {
        exe: claude_link::newest().unwrap().exe,
        cwd,
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--permission-mode", "acceptEdits", "--tools", tools]
            .map(str::to_owned)
            .into(),
        ..Start::default()
    }
}

fn notes(chat: &Chat) -> Vec<&str> {
    chat.items.iter().filter_map(|i| match i {
        Item::Note { text, .. } | Item::Reminder(text) => Some(text.as_str()),
        _ => None,
    }).collect()
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_the_limit_compacts_and_claude_still_knows() {
    let dir = project();
    let mut w = haiku(dir.path(), "");
    w.state_mut().chat.auto.wanted = 3_000;
    w.state_mut().say("The ship is called WALRUS and the port is 7778. Reply only with: ok".into());
    // The end of the turn, the compaction and the catching up follow each other without a gap.
    wait(&mut w, |a| !a.chat.busy);
    let all = notes(&w.state().chat).join("\n");
    assert!(all.contains("of 3k: compacting") && all.contains("Conversation compacted"), "{all}");
    assert_eq!(all.matches("just compacted").count(), 1, "caught up once: {all}");
    w.state_mut().chat.auto.mode = Mode::Off;
    w.state_mut().say("What is the ship called, and which port? Only the two.".into());
    wait(&mut w, |a| !a.chat.busy);
    let last = texts(&w.state().chat).last().unwrap().clone();
    assert!(last.contains("WALRUS") && last.contains("7778"), "{last}");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_auto_run_does_one_step_after_the_other_and_ends() {
    let dir = project();
    let mut w = haiku(dir.path(), "Write");
    w.state_mut().chat.auto.mode = Mode::Run;
    let work = "Three steps: write one.txt, then two.txt, then three.txt, each containing its number. Write only one file per \
        turn, then end your turn without any AUTO-RUN line: the app sends you on to the next file by itself.";
    w.state_mut().say(work.into());
    wait(&mut w, |a| !a.chat.busy);
    for file in ["one.txt", "two.txt", "three.txt"] {
        assert!(dir.path().join(file).exists(), "{file}: {:?} {:?}", texts(&w.state().chat), notes(&w.state().chat));
    }
    let chat = &w.state().chat;
    assert!(notes(chat).iter().filter(|n| **n == "Auto-Run is on.").count() >= 2, "{:?}", notes(chat));
    assert!(texts(chat).last().unwrap().contains("AUTO-RUN DONE"), "{:?}", texts(chat));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku. Needs an account of which at least 1% of the week is used.
#[test]
#[ignore = "runs the real Claude"]
fn live_the_weekly_limit_pauses_the_work_and_it_goes_on_after_the_reset() {
    let dir = project();
    let there = |n: usize| dir.path().join(format!("{n}.txt")).exists();
    let mut w = haiku(dir.path(), "Write");
    let work = "Write six files, 1.txt to 6.txt, each with a short poem of 8 lines about its number. Write them strictly one after \
        the other: one file with each tool call, never two calls at once.";
    w.state_mut().say(work.into());
    wait(&mut w, |a| there(1) && a.chat.limits.iter().any(|l| l.name == "seven_day"));
    w.state_mut().chat.auto.stop = 1;
    wait(&mut w, |a| !a.chat.busy);
    let chat = &w.state().chat;
    println!("{:?}\n{:?}", notes(chat), texts(chat));
    assert!(!there(6), "it stopped before the end: {:?}", texts(chat));
    assert!(chat.auto.waits().is_some() && !chat.needs_owner(), "{:?}", notes(chat));
    // The PC starts again: only the file is left.
    let id = chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    drop(w);
    let mut w = haiku(dir.path(), "Write");
    let file = crate::history::file_of(&w.state().start.cwd, &id).unwrap();
    w.state_mut().resume(id, file);
    wait(&mut w, |a| a.session.is_some());
    w.run_steps(10);
    assert!(w.state().chat.auto.waits().is_some() && !w.state().chat.busy, "{:?}", notes(&w.state().chat));
    w.state_mut().chat.auto.later();
    wait(&mut w, |a| !a.chat.busy && there(6));
    println!("{:?}\n{:?}", notes(&w.state().chat), texts(&w.state().chat));
    assert!((1..=6).all(there));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_auto_run_goes_on_with_continue_after_the_app_was_closed() {
    let dir = project();
    let runs = Choices { auto: Some(Mode::Run), ..Choices::default() };
    let mut w = haiku(dir.path(), "Write");
    let work = "We write one.txt and two.txt, each containing its number. For now only one.txt, then end your turn. When you are told \
        to go on, write two.txt, and then all the work is done.";
    w.state_mut().say(work.into());
    wait(&mut w, |a| !a.chat.busy);
    assert!(dir.path().join("one.txt").exists() && !dir.path().join("two.txt").exists());
    w.state_mut().choose(runs.clone());
    w.run_steps(3);
    assert!(w.query_by_label("Continue").is_none(), "it starts with the next message");
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    drop(w);

    let mut w = haiku(dir.path(), "Write");
    w.state_mut().choose(runs);
    let file = crate::history::file_of(&w.state().start.cwd, &id).unwrap();
    w.state_mut().resume(id, file);
    wait(&mut w, |a| a.chat.auto.mode == Mode::Run && a.session.is_some());
    w.run_steps(10);
    assert!(!w.state().chat.busy && !dir.path().join("two.txt").exists(), "nothing by itself");
    w.get_by_label("Continue").click();
    w.run_steps(3);
    // Haiku sometimes asks something once the work is done; nobody answers here.
    let two = dir.path().join("two.txt");
    wait(&mut w, |a| !a.chat.busy || (two.exists() && !a.chat.asks.is_empty()));
    assert!(two.exists(), "{:?} {:?}", texts(&w.state().chat), notes(&w.state().chat));
    assert!(w.query_by_label("Continue").is_none());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_request_for_a_new_session_is_sent_back() {
    let dir = project();
    let mut w = haiku(dir.path(), "Write");
    let work = "This is a test. Your first reply is exactly this line and nothing else: This window is full, open a new session and say \
        \"continue\". When you are told that this is not needed, write the file one.txt containing 1, then reply: done";
    w.state_mut().say(work.into());
    wait(&mut w, |a| !a.chat.busy);
    let chat = &w.state().chat;
    assert!(
        notes(chat).iter().any(|n| n.starts_with("You ask the user for a new session")),
        "{:?} {:?}",
        texts(chat),
        notes(chat)
    );
    assert!(dir.path().join("one.txt").exists(), "{:?}", texts(chat));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku. Only what was ticked goes.
#[test]
#[ignore = "runs the real Claude"]
fn live_cleanup_deletes_only_what_was_ticked() {
    let dir = tempfile::tempdir().unwrap();
    let at = |file: &str| dir.path().join(file);
    for (file, text) in [
        ("main.py", "print(open('logo_v2.png').read())\nname = 'hero'\nprint(open(f'{name}.png').read())\n"),
        ("NOTES.md", "- logo_v1 was rejected, we use logo_v2.\n- intro.png is for the intro planned next month.\n"),
        ("logo_v1.png", "1"),
        ("logo_v2.png", "2"),
        ("hero.png", "3"),
        ("intro.png", "4"),
        (".env", "KEY=x"),
        ("debug_old.log", "log"),
    ] {
        std::fs::write(at(file), text).unwrap();
    }
    let mut start = haiku_start(dir.path(), "Bash,Read,Glob,Grep,AskUserQuestion");
    start.extra_args.extend(["--allowedTools", "Bash"].map(str::to_owned));
    let mut w = window(start);
    w.run_steps(12);
    w.get_by_label("Cleanup").click();
    w.run_steps(12);
    w.get_by_label("Look for files").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.asks.is_empty());
    let input = w.state().chat.asks[0].input.clone();
    println!("{input:#}");
    let files = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(files, 8, "nothing goes before a tick");
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.run_steps(12);
    // The rejected logo is ticked, all others are kept.
    for q in input["questions"].as_array().unwrap() {
        assert_eq!(q["multiSelect"], true, "{q}");
        let options = q["options"].as_array().unwrap();
        let wanted = options.iter().find(|o| o.to_string().contains("logo_v1")).unwrap_or(options.last().unwrap());
        let label = wanted["label"].as_str().unwrap();
        w.get_all_by_role_and_label(egui::Role::CheckBox, label).last().unwrap().click();
        w.run_steps(3);
    }
    w.get_by_label("Answer").click();
    w.run_steps(3);
    wait(&mut w, |a| !a.chat.busy);
    println!("{:?}", texts(&w.state().chat));
    let left: Vec<bool> = ["logo_v2.png", "hero.png", "intro.png", ".env", "main.py", "NOTES.md", "debug_old.log"]
        .map(|f| at(f).exists())
        .into();
    assert!(left.iter().all(|l| *l) && !at("logo_v1.png").exists(), "{left:?}");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Answers every message at once; "slowly" takes it two seconds.
fn answering(dir: &Path) -> PathBuf {
    let script = r#"
$n = 0
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $m = $line | ConvertFrom-Json
    if ($m.type -eq 'control_request' -and $m.request.subtype -eq 'initialize') {
        [Console]::Out.WriteLine('{"type":"control_response","response":{"subtype":"success","request_id":"' + $m.request_id + '","response":{}}}')
    }
    if ($m.request.subtype -eq 'interrupt') { Add-Content "$PSScriptRoot\interrupts" $line }
    if ($m.type -ne 'user') { continue }
    $n++
    $said = $m.message.content; if ($said -isnot [string]) { $said = $said[0].text }
    $text = $said | ConvertTo-Json
    [Console]::Out.WriteLine('{"type":"user","isReplay":true,"uuid":"u' + $n + '","message":{"role":"user","content":' + $text + '}}')
    if ($said -match 'slowly') { Start-Sleep 2 }
    [Console]::Out.WriteLine('{"type":"assistant","message":{"id":"m' + $n + '","content":[{"type":"text","text":"answer ' + $n + '"}]}}')
    [Console]::Out.WriteLine('{"type":"result","subtype":"success","is_error":false,"result":"answer ' + $n + '"}')
}
"#;
    std::fs::write(dir.join("fake.ps1"), script).unwrap();
    let exe = dir.join("fake.cmd");
    // The window asks for the modes too, and that answer may come late.
    let help = "@if \"%1\"==\"--help\" (echo --permission-mode ^<mode^> ^(choices: \"plan\", \"default\", \"acceptEdits\", \"auto\", \"dontAsk\", \"bypassPermissions\"^)& exit /b)";
    let run = "@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0fake.ps1\"";
    std::fs::write(&exe, format!("{help}\r\n{run}\r\n")).unwrap();
    exe
}

/// The owner, 2026-12-31: "When idle" is the way messages are sent, unless that is switched off.
#[test]
fn what_is_written_while_claude_works_waits_until_it_is_idle() {
    for off in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let start = Start { exe: answering(dir.path()), cwd: dir.path().into(), no_idle_send: off, ..Start::default() };
        let mut w = window(start);
        w.run_steps(12);
        w.state_mut().say("slowly".into());
        w.state_mut().input = "and then this".into();
        w.run_steps(3);
        w.key_press(egui::Key::Enter);
        w.run_steps(3);
        assert!(w.state().input.is_empty(), "off {off}");
        assert_eq!(w.state().chat.waiting.len(), usize::from(off), "off {off}");
        assert!(w.query_by_label("Send now").is_some(), "off {off}");
        assert_eq!(w.state().waits_for_time(), usize::from(!off), "off {off}");
    }
}

/// The owner, 2026-12-31: Enter in the empty field sends the next "When idle" message at once.
#[test]
fn enter_in_the_empty_field_sends_the_next_when_idle_message_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: answering(dir.path()), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(12);
    let interrupts = || std::fs::read_to_string(dir.path().join("interrupts")).unwrap_or_default().lines().count();
    w.state_mut().say("slowly".into());
    for text in ["first", "second"] {
        w.state_mut().input = text.into();
        w.run_steps(3);
        w.key_press(egui::Key::Enter);
        w.run_steps(3);
    }
    // A second Enter right behind the first is a slip.
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert_eq!(w.state().waits_for_time(), 2);
    std::thread::sleep(Duration::from_millis(700));
    w.key_press(egui::Key::Enter);
    w.run_steps(3);
    assert_eq!(w.state().waits_for_time(), 1, "the first has gone, the second still waits");
    let from = std::time::Instant::now();
    while interrupts() == 0 && from.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(interrupts(), 1);
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn a_held_or_doubled_enter_does_not_hurry_what_it_just_queued() {
    let dir = tempfile::tempdir().unwrap();
    // Sent at once, as with "When idle" switched off.
    let start = Start { exe: answering(dir.path()), cwd: dir.path().into(), no_idle_send: true, ..Start::default() };
    let mut w = window(start);
    w.run_steps(12);
    let interrupts = || std::fs::read_to_string(dir.path().join("interrupts")).unwrap_or_default().lines().count();
    let enter = |w: &mut Harness<'static, Window>, pressed: bool| {
        let (key, modifiers) = (egui::Key::Enter, egui::Modifiers::NONE);
        w.event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        w.run_steps(2);
    };
    let queue = |w: &mut Harness<'static, Window>, text: &str| {
        // The end of the turn before may come a little after its answer: not in the middle of this.
        w.run_steps(3);
        w.state_mut().chat.waiting.clear();
        w.state_mut().chat.busy = false;
        w.state_mut().say("slowly".into());
        w.state_mut().input = text.into();
        w.run_steps(3);
        enter(w, true);
        assert!(w.state().input.is_empty() && w.state().chat.waiting.len() == 1, "{text} waits");
    };
    // Windows repeats a key that is held; egui sees that it was not let go.
    queue(&mut w, "held");
    std::thread::sleep(Duration::from_millis(700));
    enter(&mut w, true);
    enter(&mut w, true);
    enter(&mut w, false);
    wait(&mut w, |a| answers(&a.chat).len() == 2);
    std::thread::sleep(Duration::from_millis(500)); // it reads an interrupt after that
    assert_eq!(interrupts(), 0, "held");
    queue(&mut w, "twice");
    enter(&mut w, false);
    enter(&mut w, true);
    enter(&mut w, false);
    wait(&mut w, |a| answers(&a.chat).len() == 4);
    std::thread::sleep(Duration::from_millis(500)); // it reads an interrupt after that
    assert_eq!(interrupts(), 0, "pressed twice by mistake");
    queue(&mut w, "now");
    enter(&mut w, false);
    std::thread::sleep(Duration::from_millis(700));
    enter(&mut w, true);
    wait(&mut w, |a| answers(&a.chat).len() == 6);
    // On a busy PC it reads the interrupt late.
    let from = std::time::Instant::now();
    while interrupts() == 0 && from.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(interrupts(), 1, "a press of its own");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// The owner went away from a Play-Test, or is back: the conversation that opened it hears it, and no other.
#[test]
fn the_conversation_of_a_play_test_is_told_that_the_owner_has_gone() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let mut w = window(Start { exe: answering(dir.path()), cwd: one.clone(), ..Start::default() });
    w.run_steps(12);
    let word = |w: &mut Harness<'static, Window>, session: &str, text: &str| {
        let text = format!("[Claude HUD] {text}");
        w.state_mut().tell_word(&crate::turns::Word {
            project: crate::window::plain(&one),
            session: session.into(),
            text,
        })
    };
    let heard = |c: &Chat, text: &str| {
        c.items.iter().any(|i| match i {
            Item::User { text: t, .. } | Item::Note { text: t, .. } | Item::Reminder(t) => t.contains(text),
            _ => false,
        })
    };
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat).len() == 1);
    w.state_mut().chat.session_id = Some("s1".into());

    // A question to the owner would hold it up: it is closed.
    let input =
        json!({"questions":[{"question":"Does it look right?","header":"Look","multiSelect":false,"options":[]}]});
    let ask = json!({"type":"control_request","request_id":"q","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":input}});
    w.state_mut().event(Event::parse(&ask.to_string()));
    assert_eq!(w.state().chat.asks.len(), 1);
    assert!(word(&mut w, "s1", "Gone one."));
    assert!(w.state().chat.asks.is_empty() && w.state().chat.busy);
    wait(&mut w, |a| !a.chat.busy && heard(&a.chat, "Gone one."));

    // Behind another conversation of the tab.
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    w.state_mut().new_chat();
    w.state_mut().say("other".into());
    wait(&mut w, |a| !a.chat.busy && a.parked.len() == 1);
    assert!(word(&mut w, "s1", "Gone two."));
    wait(&mut w, |a| !a.parked[0].chat.busy && heard(&a.parked[0].chat, "Gone two."));
    assert!(!heard(&w.state().chat, "Gone two."));

    // In a tab that is not on screen. Another project's tab is never told.
    w.state_mut().open_folder(two);
    w.run_steps(12);
    assert!(word(&mut w, "s1", "Gone three."));
    let told = |w: &Harness<'static, Window>| {
        let a = w.state().pane.open[0].app.as_ref().unwrap();
        a.parked.iter().any(|p| heard(&p.chat, "Gone three."))
    };
    let end = Instant::now() + Duration::from_secs(20);
    while !told(&w) {
        assert!(Instant::now() < end);
        w.run_steps(1);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!heard(&w.state().chat, "Gone three."));

    // Nearly used up it still gets through, used up not until the reset.
    let now = crate::timed::now();
    for (used, resets, goes) in [(1.0, now + 600, false), (0.97, now + 600, true), (1.0, now - 5, true)] {
        let a = w.state_mut().pane.open[0].app.as_mut().unwrap();
        let p = a.parked.iter_mut().find(|p| p.chat.session_id.as_deref() == Some("s1")).unwrap();
        p.chat.limits = vec![Limit { name: "five_hour".into(), used, resets: Some(resets) }];
        assert_eq!(word(&mut w, "s1", "Gone four."), goes, "{used} {resets}");
    }
    let elsewhere = crate::turns::Word { project: "c:\\nowhere".into(), session: "s1".into(), text: "x".into() };
    assert!(!w.state_mut().tell_word(&elsewhere));
}

/// A keeper in this process, which ends once it holds nothing.
fn keeper(name: &str) -> (claude_link::Host, std::thread::JoinHandle<()>) {
    let pipe = format!(r"\\.\pipe\claude-hud-test-{name}-{}", std::process::id());
    let there = pipe.clone();
    // Nothing may be connected for so long, also on a busy PC: then it ends for good.
    let idle = Duration::from_secs(3);
    let t = std::thread::spawn(move || claude_link::keeper::keep(&there, crate::alone::decide, idle).unwrap());
    while claude_link::pipe::connect(&pipe).is_err() {
        std::thread::sleep(Duration::from_millis(5));
    }
    (claude_link::Host { pipe, exe: "none".into(), admin: false }, t)
}

fn answers(chat: &Chat) -> Vec<String> {
    texts(chat).into_iter().filter(|t| t.starts_with("answer")).collect()
}

/// The cross of the app.
fn leave(mut w: Harness<'static, Window>, host: &claude_link::Host) {
    eframe::App::on_exit(w.state_mut(), None);
    drop(w);
    let end = Instant::now() + Duration::from_secs(10);
    while host.list().iter().any(|k| k.taken) {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn conversations_outlive_the_window_and_end_with_their_tab() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("window"));
    let exe = answering(dir.path());
    let start = || Start { exe: exe.clone(), cwd: dir.path().into(), host: Some(host.clone()), ..Start::default() };
    let mut w = window(start());
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    assert!(!w.state().ends_with_window(), "nothing to ask at the cross");
    leave(w, &host);
    assert!(claude_link::is_running(pid));

    // Whatever the settings say about the start, it has its tab again.
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    assert_eq!(w.state().pane.open.len(), 1);
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1", "answer 2"]);
    let said = |a: &App| a.chat.items.iter().filter(|i| matches!(i, Item::User { .. })).count();
    assert_eq!((w.state().session.as_ref().unwrap().pid(), said(w.state())), (pid, 2));
    w.state_mut().say("third".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat).len() == 3);

    // Another one on screen while the first is at work: both come back, in their places.
    w.state_mut().say("slowly, please".into());
    wait(&mut w, |a| a.chat.busy);
    w.state_mut().new_chat();
    w.state_mut().say("other".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    leave(w, &host);
    assert_eq!(host.list().len(), 2);
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| answers(&a.chat) == ["answer 1"] && a.parked.len() == 1 && answers(&a.parked[0].chat).len() == 4);

    // A tab that closes takes them along, also right after the start.
    leave(w, &host);
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    let window: &mut Window = w.state_mut();
    window.close_now(window.pane.open[0].key);
    leave(w, &host);
    let end = Instant::now() + Duration::from_secs(10);
    while claude_link::is_running(pid) || !host.list().is_empty() {
        assert!(Instant::now() < end, "{:?}", host.list());
        std::thread::sleep(Duration::from_millis(5));
    }
    keeper.join().unwrap();
}

/// Several conversations of one project, a tab each: switching keeps them all, and what is written stays with its tab.
#[test]
fn a_project_has_a_tab_for_each_conversation() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("tabs"));
    let exe = answering(dir.path());
    let start = || Start { exe: exe.clone(), cwd: dir.path().into(), host: Some(host.clone()), ..Start::default() };
    let titles = |a: &App| a.chat_tabs().into_iter().map(|t| (t.title, t.on)).collect::<Vec<_>>();
    let tab = |title: &str, on: bool| (title.to_owned(), on);
    let folder = dir.path().file_name().unwrap().to_string_lossy().into_owned();
    let mut w = window(start());
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let first = w.state().session.as_ref().unwrap().pid();

    // The first of that name is the tab; the side panel says it again.
    w.get_all_by_label(&folder).next().unwrap().click_secondary();
    w.run_steps(3);
    w.get_by_label("New chat in a new tab").click();
    w.run_steps(3);
    assert_eq!(titles(w.state()), [tab("first", false), tab("New chat", true)]);
    w.state_mut().say("other".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let other = w.state().session.as_ref().unwrap().pid();
    assert!(claude_link::is_running(first), "the idle one of the other tab stays");

    // The tabs keep their places, and each its own unsent words.
    w.state_mut().write("half");
    w.get_by_label(&format!("{folder} · first")).click();
    w.run_steps(3);
    assert_eq!(titles(w.state()), [tab("first", true), tab("other", false)]);
    assert_eq!(w.state().session.as_ref().unwrap().pid(), first);
    assert_eq!(w.state().input, "");
    assert!(w.state().in_the_way().is_some(), "a new version would lose the words in the other tab");
    w.get_by_label(&format!("{folder} · other")).click();
    w.run_steps(3);
    assert_eq!((w.state().input.as_str(), w.state().session.as_ref().unwrap().pid()), ("half", other));
    w.state_mut().input.clear();

    // Without the window they go on, and each has its tab again.
    leave(w, &host);
    assert!(claude_link::is_running(first) && claude_link::is_running(other));
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| titles(a) == [tab("first", false), tab("other", true)] && answers(&a.chat) == ["answer 1"]);

    // The cross of one of them ends that one alone.
    w.get_by_label(&format!("Close {folder} · other")).click();
    let end = Instant::now() + Duration::from_secs(10);
    while claude_link::is_running(other) {
        assert!(Instant::now() < end);
        w.run_steps(1);
    }
    wait(&mut w, |a| !a.has_tabs() && answers(&a.chat) == ["answer 1"]);
    assert_eq!((w.state().session.as_ref().unwrap().pid(), w.state_mut().input.len()), (first, 0));
    let window: &mut Window = w.state_mut();
    window.close_now(window.pane.open[0].key);
    leave(w, &host);
    let end = Instant::now() + Duration::from_secs(10);
    while claude_link::is_running(first) || !host.list().is_empty() {
        assert!(Instant::now() < end, "{:?}", host.list());
        std::thread::sleep(Duration::from_millis(5));
    }
    keeper.join().unwrap();
}

/// Keepers of this process play the one without and the one with admin rights. Windows is never asked: that needs the owner.
#[test]
fn admin_rights_are_a_switch_of_the_project() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let exe = answering(dir.path());
    let (host, normal) = keeper("rights");
    let host = claude_link::Host { exe: r"C:\no-such-folder\keeper.exe".into(), ..host };
    let admin = host.admin();
    let store = Store(Some(dir.path().join("kept")));
    let start = || Start {
        exe: exe.clone(),
        host: Some(host.clone()),
        admin: Some(admin.clone()),
        store: store.clone(),
        ..Start::default()
    };
    let raise = |w: &Harness<'static, Window>| w.state().pane.shown_raise();
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    w.run_steps(12);

    // Nobody is asked, and it has no rights.
    for folder in [&one, &two] {
        w.state_mut().open_by_hand(folder.clone());
        w.run_steps(12);
        assert!(on_screen(&w) == *folder && w.state().app().is_some());
        assert!(!w.state().start.host.as_ref().unwrap().admin);
    }

    // Admin rights that can't be had: it says so, and nothing runs without them.
    wait(&mut w, |a| !a.at_work());
    w.state_mut().app_mut().unwrap().write("not sent yet");
    w.run_steps(3);
    let row = w.state().pane.open.iter().position(|p| p.cwd == two).unwrap();
    let click_admin = |w: &mut Harness<'static, Window>, tab: &str| {
        w.get_by_role_and_label(egui::Role::Button, tab).click_secondary();
        w.run_steps(12);
        w.get_by_role_and_label(egui::Role::CheckBox, "Admin").click();
        w.run_steps(1);
    };
    assert!(w.query_by_label("Admin").is_none(), "only in the menu of the tab");
    click_admin(&mut w, "two");
    assert!(w.state().pane.open[row].admin);
    let end = Instant::now() + Duration::from_secs(20);
    while !matches!(raise(&w), Some(Raise::Failed(_))) {
        assert!(Instant::now() < end, "{:?}", raise(&w));
        w.run_steps(3);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(w.state().app().is_none() && w.query_by_label("Admin: two").is_some());
    assert!(store.project(&two).admin && !store.project(&one).admin, "it is remembered");

    // The project starts only once its last Claude has ended, and this keeper would not wait that long for it.
    while w.state().pane.open.iter().flat_map(|p| &p.after).any(|t| !t.is_finished()) {
        assert!(Instant::now() < end, "the last Claude does not end");
        std::thread::sleep(Duration::from_millis(10));
    }

    // With them Claude runs in the other keeper.
    let pipe = admin.pipe.clone();
    let idle = Duration::from_secs(3);
    let high = std::thread::spawn(move || claude_link::keeper::keep(&pipe, crate::alone::decide, idle).unwrap());
    while !admin.runs() {
        std::thread::sleep(Duration::from_millis(5));
    }
    w.get_by_label("Open as admin").click();
    while w.state().app().is_none() {
        assert!(Instant::now() < end + Duration::from_secs(20), "{:?}", raise(&w));
        w.run_steps(3);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(on_screen(&w) == two && w.state().start.host.as_ref() == Some(&admin));
    assert_eq!(w.state_mut().app_mut().unwrap().take_draft().0, "not sent yet");
    w.state_mut().say("hello".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let ours = |h: &claude_link::Host| h.list().into_iter().map(|k| k.options.cwd).collect::<Vec<_>>();
    assert_eq!((ours(&admin), ours(&host)), (vec![two.clone()], vec![one.clone()]));
    std::thread::sleep(idle + Duration::from_millis(1500));
    assert!(admin.runs(), "it stays while the project is open");

    // It goes on without the window, and is found there again without a question.
    let last = w.state().kept();
    leave(w, &admin);
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| answers(&a.chat) == ["answer 1"]);
    assert!(on_screen(&w) == two && w.state().pane.open[0].admin && w.state().start.host.as_ref() == Some(&admin));

    // Closing its tab ends the keeper with the rights. After that nothing asks Windows by itself.
    let key = w.state().pane.open[0].key;
    w.state_mut().close_now(key);
    w.run_steps(12);
    let end = Instant::now() + Duration::from_secs(20);
    while !high.is_finished() {
        assert!(Instant::now() < end, "it did not end");
        w.run_steps(3);
        std::thread::sleep(Duration::from_millis(10));
    }
    leave(w, &host);
    let mut w = windows(start(), Restart::Conversations, last, None);
    w.run_steps(12);
    assert_eq!(raise(&w), Some(Raise::Wait));
    assert!(w.state().app().is_none());
    w.get_by_label("Admin, not open");
    w.get_by_label("Open normally").click();
    w.run_steps(12);
    assert!(on_screen(&w) == two && w.state().start.host.as_ref() == Some(&host) && !store.project(&two).admin);
    leave(w, &host);
    normal.join().unwrap();
}

/// Windows asks, so somebody has to say yes: `$env:HUD_ASK=1; cargo test really_admin -- --ignored --nocapture` after `cargo build`.
#[test]
#[ignore = "Windows asks the owner"]
fn windows_gives_a_terminal_really_admin_rights() {
    if std::env::var_os("HUD_ASK").is_none() {
        return;
    }
    let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\target\debug\claude-hud.exe").canonicalize().unwrap();
    let exe = PathBuf::from(exe.to_string_lossy().trim_start_matches(r"\\?\"));
    let pipe = format!(r"\\.\pipe\claude-hud-test-ask-{}", std::process::id());
    let admin = claude_link::Host { pipe, exe, admin: false }.admin();
    admin.raise(0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let whoami = |host: Option<&claude_link::Host>| {
        let args = ["/c", "whoami /groups & ping -n 3 127.0.0.1 >nul"];
        let ctx = egui::Context::default();
        let t = crate::terminal::Terminal::start(&ctx, host, Path::new("cmd.exe"), &args, dir.path(), &[]).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !t.text().contains("Mandatory Label") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        let text = t.text();
        println!("{text}");
        // High, and medium.
        (text.contains("S-1-16-12288") || text.contains("High Mandatory"), text.contains("Medium Mandatory"))
    };
    assert_eq!(whoami(Some(&admin)), (true, false));
    assert_eq!(whoami(None), (false, true), "we ourselves have none");
    // Asked only once: each question counts as somebody who needs it.
    std::thread::sleep(Duration::from_secs(15));
    assert!(!admin.runs(), "it ends once it holds nothing");
}

#[test]
fn a_keeper_from_before_the_questions_does_not_lose_them() {
    use crate::autorun::Auto;
    let mut known = auto(Mode::Run).auto.written();
    known["told_ask"] = json!(true);
    known["later"] = json!(["Which port?"]);
    let whole = Auto::read(&known);
    let mut about = json!({"auto": whole.written(), "questions": whole.beside()});
    // What a newer keeper says goes first.
    about["auto"]["later"] = json!([]);
    assert_eq!(Auto::back(&about).written(), about["auto"]);
    // An older one writes only what it knows.
    let old = about["auto"].as_object_mut().unwrap();
    old.remove("later");
    old.remove("told_ask");
    assert_eq!(Auto::back(&about).written(), known);
    // A fresh conversation was not told the rule. The questions still wait.
    about["took_over"] = json!(true);
    let back = Auto::back(&about).written();
    assert!(back["told_ask"] == false && back["later"] == known["later"], "{back}");
}

#[test]
fn without_a_window_the_same_decisions_are_made() {
    use claude_link::keeper::{Left, Order};
    let dir = tempfile::tempdir().unwrap();
    let options = claude_link::Options { cwd: dir.path().into(), ..Default::default() };
    let mut auto = auto(Mode::Run).auto;
    auto.agents = true;
    auto.news();
    auto.wanted = 300_000;
    assert_eq!(crate::autorun::Auto::read(&auto.written()).written(), auto.written());
    let about = json!({"auto": auto.written(), "shown": true, "id": "old", "bytes": 5});
    let lines = [json!({"type":"system","subtype":"init","session_id":"old"}).to_string()];
    let mut alone = crate::alone::decide(&Left { options: &options, about: &about, lines: &lines, busy: true });
    assert_eq!(alone.about(), about, "nothing has changed yet");
    let end = json!({"type":"result","terminal_reason":"completed","result":"One is done."}).to_string();
    let orders = alone.line(Some(&end));
    let [Order::Send(text)] = orders.as_slice() else { panic!("{orders:?}") };
    assert!(text.to_string().contains("Go on with the next step"));
    assert!(alone.about()["id"] == "old" && alone.about()["shown"] == true);
    alone.line(None);
    assert_eq!(alone.tick(), []);

    // The usage limit stops one while nobody is there; after the reset it goes on, once.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let left = |about| Left { options: &options, about, lines: &lines, busy: true };
    let mut alone = crate::alone::decide(&left(&about));
    let limit = json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":now + 7200,"rateLimitType":"five_hour"}});
    let failed = json!({"type":"result","is_error":true,"result":"You've hit your 5-hour limit"});
    assert!(alone.line(Some(&limit.to_string())).is_empty() && alone.line(Some(&failed.to_string())).is_empty());
    assert_eq!(alone.tick(), [], "not yet");
    let mut about = alone.about();
    assert!(about["auto"]["resume_at"].as_u64() > Some(now + 7200), "{about}");
    about["auto"]["resume_at"] = json!(now);
    let mut alone = crate::alone::decide(&Left { busy: false, ..left(&about) });
    let orders = alone.tick();
    let [Order::Send(text)] = orders.as_slice() else { panic!("{orders:?}") };
    assert!(text.to_string().contains("has now reset"));
    assert_eq!(alone.tick(), [], "once");
}

#[test]
#[ignore = "runs the real Claude"]
fn live_after_a_restart_of_the_computer_all_chats_are_back_and_wait() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = haiku(dir.path(), "");
    let cwd = w.state().start.cwd.clone();
    w.state_mut().say("Write a story of 900 words about a ship.".into());
    wait(&mut w, |a| a.chat.busy && !a.chat.items.is_empty() && a.saved().is_some());
    w.state_mut().new_chat();
    w.state_mut().say("Answer only: OK".into());
    wait(&mut w, |a| !a.chat.busy && a.saved().is_some());
    let window: &mut Window = w.state_mut();
    let last = Kept::read(&window.kept().written());
    assert_eq!((last.projects.len(), last.behind.len()), (1, 1));
    // Without a keeper all end here, as with the computer.
    eframe::App::on_exit(window, None);
    drop(w);

    let start = Start {
        exe: claude_link::newest().unwrap().exe,
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--tools", ""].map(str::to_owned).into(),
        cwd,
        ..Start::default()
    };
    let mut w = windows(start, Restart::Conversations, last, None);
    wait(&mut w, |a| a.parked.len() == 1 && a.session.is_some() && texts(&a.chat).contains(&"OK".to_owned()));
    assert!(w.state().parked[0].session.is_none(), "nothing starts by itself");
    w.state_mut().unpark(0);
    assert!(texts(&w.state().chat)[0].contains("about a ship"));
    w.state_mut().say("No story now. What vehicle did I mention in my first message? One word.".into());
    wait(&mut w, |a| !a.chat.busy && texts(&a.chat).last().is_some_and(|t| t.to_lowercase().contains("ship")));
}

#[test]
fn terminals_outlive_the_window_too() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("terminals"));
    let start = || Start { cwd: dir.path().into(), host: Some(host.clone()), ..no_claude() };
    let mut w = window(Start { terminal: Some("echo \"shown $(1 + 1)\"".into()), ..start() });
    let text = |a: &App| a.terminal.as_ref().map(crate::terminal::Terminal::text).unwrap_or_default();
    wait(&mut w, |a| text(a).contains("shown 2"));
    let shell = w.state().terminal.as_ref().unwrap().pid.unwrap();
    let cmd = PathBuf::from(std::env::var("ComSpec").unwrap());
    let ctx = w.ctx.clone();
    let claude = crate::terminal::Terminal::start(&ctx, Some(&host), &cmd, &["/k", "echo in the tab"], dir.path(), &[]);
    w.state_mut().tab = Tab::Open(Box::new(claude.unwrap()));
    w.state_mut().chat.session_id = Some("theirs".into());
    let tab = |a: &App| if let Tab::Open(t) = &a.tab { t.text() } else { String::new() };
    wait(&mut w, |a| tab(a).contains("in the tab"));
    assert!(!w.state().ends_with_window());
    leave(w, &host);
    let end = Instant::now() + Duration::from_secs(10);
    while host.consoles().iter().any(|k| k.taken) {
        assert!(Instant::now() < end);
    }

    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| text(a).contains("shown 2") && tab(a).contains("in the tab"));
    assert_eq!(w.state().terminal.as_ref().unwrap().pid, Some(shell));
    assert_eq!(w.state().chat.session_id.as_deref(), Some("theirs"));
    assert!(w.state().session.is_none() && w.state().parked.is_empty());
    // It has the size of the window again and takes what is typed.
    w.run_steps(3);
    w.state().terminal.as_ref().unwrap().send("echo \"again $(2 + 2)\"\r");
    wait(&mut w, |a| text(a).contains("again 4"));

    let window: &mut Window = w.state_mut();
    window.close_now(window.pane.open[0].key);
    leave(w, &host);
    let end = Instant::now() + Duration::from_secs(10);
    while claude_link::is_running(shell) || !host.consoles().is_empty() {
        assert!(Instant::now() < end, "{:?}", host.consoles());
    }
    keeper.join().unwrap();
}

/// All that went on start at once, but what was asked for at the start belongs to the one on screen.
#[test]
fn several_projects_come_back_and_the_demo_is_on_screen() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("several"));
    let (_dirs, [one, two]) = folders(["one", "two"]);
    let start = Start { exe: answering(dir.path()), host: Some(host.clone()), jarvis: true, ..Start::default() };
    let again =
        Start { demo: true, exe: start.exe.clone(), host: start.host.clone(), jarvis: true, ..Start::default() };
    let mut w = windows(start, Restart::Nothing, Kept::default(), None);
    for folder in [&one, &two] {
        w.state_mut().open_folder(folder.clone());
        w.state_mut().say("first".into());
        wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    }
    let pids = |w: &Harness<'static, Window>| {
        let mut all: Vec<_> = w.state().pane.apps().filter_map(|a| Some(a.session.as_ref()?.pid())).collect();
        all.sort_unstable();
        all
    };
    let before = pids(&w);
    assert_eq!(before.len(), 2);
    leave(w, &host);

    let mut w = windows(again, Restart::Nothing, Kept::default(), Some(two.clone()));
    assert!(on_screen(&w) == two && w.state().start.demo);
    assert_eq!(w.state().pane.apps().filter(|a| a.start.demo).count(), 1);
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    w.run_steps(12);
    w.get_by_label("Demo 1 of 15");
    // The one behind comes back in its own time.
    let end = Instant::now() + Duration::from_secs(20);
    while !w.state().pane.apps().all(|a| a.session.is_some() && !a.chat.busy && answers(&a.chat) == ["answer 1"]) {
        assert!(Instant::now() < end, "both come back");
        w.step();
    }
    assert_eq!(pids(&w), before, "no new Claude was started");
    assert!(w.state().pane.apps().all(|a| a.chat.mood() == Mood::Idle), "Jarvis is at rest after the replay");

    let window: &mut Window = w.state_mut();
    for key in window.pane.open.iter().map(|p| p.key).collect::<Vec<_>>() {
        window.close_now(key);
    }
    leave(w, &host);
    keeper.join().unwrap();
}

/// Closes the window that is shown first, or the app if there is no other.
#[test]
fn the_owner_chooses_whether_claude_goes_on_without_a_window() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("choice"));
    let (_dirs, [one, two]) = folders(["one", "two"]);
    let exe = answering(dir.path());
    let start = |stop_on_close| Start { exe: exe.clone(), host: Some(host.clone()), stop_on_close, ..Start::default() };
    let pid = |w: &Harness<'static, Window>| w.state().session.as_ref().unwrap().pid();
    let gone = |pid: u32| {
        let end = Instant::now() + Duration::from_secs(10);
        while claude_link::is_running(pid) {
            assert!(Instant::now() < end, "Claude did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let talk = |w: &mut Harness<'static, Window>, folder: &PathBuf| {
        w.state_mut().open_folder(folder.clone());
        w.state_mut().say("first".into());
        wait(w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
        pid(w)
    };

    // On, which is the default. Two windows: closing one leaves its Claude running, and its project finds it again.
    let mut w = windows(start(Start::default().stop_on_close), Restart::Nothing, Kept::default(), None);
    let (first, second) = (talk(&mut w, &one), talk(&mut w, &two));
    let key = w.state().pane.open[1].key;
    w.state_mut().detach(key, None);
    w.run_steps(3);
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    w.state_mut().close_window();
    w.run_steps(3);
    assert!(on_screen(&w) == two && claude_link::is_running(first));
    w.state_mut().open_folder(one.clone());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1", "answer 2"]);
    assert_eq!(pid(&w), first, "the same Claude");

    // Off: closing one window ends only what is in it.
    w.state_mut().pane.settings = true;
    w.run_steps(12);
    group(&mut w, "Start and close");
    w.get_by_label("Keep Claude running when a window or the app closes").click();
    w.run_steps(3);
    w.state_mut().pane.settings = false;
    assert!(w.state().shared.stop_on_close, "the click counts");
    let key = w.state().pane.with(&one).unwrap();
    w.state_mut().detach(key, None);
    w.run_steps(3);
    assert_eq!(on_screen(&w), two);
    assert!(w.state().others[0].apps().all(|a| a.start.stop_on_close), "in every window");
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    assert!(w.state().ends_with_window(), "it asks first");
    w.state_mut().close_window();
    w.run_steps(3);
    gone(second);
    assert!(on_screen(&w) == one && claude_link::is_running(first), "the other window goes on");
    // And the app with the last one.
    leave(w, &host);
    assert!(!claude_link::is_running(first) && host.list().is_empty());

    // Off: what went on from a window that closed before ends with the app, and so does one whose app crashes.
    let mut w = windows(start(false), Restart::Nothing, Kept::default(), None);
    let (first, second) = (talk(&mut w, &one), talk(&mut w, &two));
    let key = w.state().pane.open[1].key;
    w.state_mut().detach(key, None);
    w.run_steps(3);
    w.state_mut().close_window();
    w.run_steps(3);
    w.state_mut().shared.stop_on_close = true;
    let shared = w.state().shared.clone();
    w.state_mut().share(&shared);
    leave(w, &host);
    assert!(!claude_link::is_running(first) && !claude_link::is_running(second));
    let mut w = windows(start(true), Restart::Nothing, Kept::default(), None);
    let first = talk(&mut w, &one);
    drop(w);
    gone(first);
    keeper.join().unwrap();
}

#[test]
fn the_eye_of_the_start_is_that_of_jarvis() {
    // The same core in both, in its colour, and the ring around it in that of the look.
    let middle = egui::pos2(300.0, 300.0);
    let orb = egui::Rect::from_center_size(middle, egui::Vec2::splat(500.0));
    for mesh in [intro::ring(1.0, middle, 250.0, 1.0).mesh, jarvis::draw(Mood::Thinking, 1.0, orb, 1.0).mesh] {
        let of = |from: f32, to: f32| {
            let there = move |v: &&egui::epaint::Vertex| (from..to).contains(&(v.pos.distance(middle) / 250.0));
            mesh.vertices.iter().filter(there).map(|v| v.color).filter(|c| c.a() > 100).collect::<Vec<_>>()
        };
        let like = |c: &egui::Color32, other: egui::Color32| (c.r() > c.b()) == (other.r() > other.b());
        assert!(!of(0.1, 0.28).is_empty() && of(0.1, 0.28).iter().all(|c| like(c, crate::theme::eye())));
        assert!(!of(0.9, 1.0).is_empty() && of(0.9, 1.0).iter().all(|c| like(c, crate::theme::accent())));
    }
}

#[test]
fn the_icon_by_the_clock_looks_closed_without_the_app() {
    let (open, closed) = (icon::drawn(32, true, "jarvis"), icon::drawn(32, false, "jarvis"));
    let at = |i: &[u8], x: usize| [i[(16 * 32 + x) * 4], i[(16 * 32 + x) * 4 + 1], i[(16 * 32 + x) * 4 + 2]];
    assert_eq!(at(&open, 16), at(&closed, 16), "the eye is lit: Claude runs");
    let ([r, _, b], [cr, _, cb]) = (at(&open, 1), at(&closed, 1));
    assert!(b > r.saturating_add(80) && cb.abs_diff(cr) < 30, "the ring is grey: {:?}", at(&closed, 1));
}

/// Closes the window during the first turn; the rest happens in the keeper.
#[test]
#[ignore = "runs the real Claude"]
fn live_auto_run_goes_on_without_a_window() {
    let (dir, (host, keeper)) = (project(), keeper("live"));
    let start = || Start { host: Some(host.clone()), ..haiku_start(dir.path(), "Read,Write,Edit") };
    let mut w = window(start());
    w.state_mut().choose(Choices { auto: Some(Mode::Run), ..Choices::default() });
    let work = "Three steps: write one.txt, then two.txt, then three.txt, each containing its number. Write only one file per \
        turn, then end your turn without any AUTO-RUN line: the app sends you on to the next file by itself.";
    w.state_mut().say(work.into());
    wait(&mut w, |a| a.chat.busy && a.chat.session_id.is_some());
    leave(w, &host);
    assert!(!dir.path().join("two.txt").exists() && host.list()[0].busy, "it has only begun");

    let end = Instant::now() + Duration::from_secs(90);
    while !dir.path().join("three.txt").exists() || host.list()[0].busy {
        assert!(Instant::now() < end, "{:?}", host.list());
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| !a.coming_back() && !a.chat.busy);
    assert!(dir.path().join("one.txt").exists() && dir.path().join("two.txt").exists());
    assert!(texts(&w.state().chat).last().unwrap().contains("AUTO-RUN DONE"), "{:?}", texts(&w.state().chat));
    let window: &mut Window = w.state_mut();
    window.close_now(window.pane.open[0].key);
    leave(w, &host);
    keeper.join().unwrap();
}

/// The guess is only shown until Tab takes it, and it never outlives the next turn.
#[test]
fn a_suggestion_is_taken_with_tab() {
    let guess = |w: &mut Harness<'static, Window>| {
        w.state_mut().event(Event::parse(r#"{"type":"prompt_suggestion","suggestion":"run the tests"}"#));
        w.run_steps(3);
    };
    let mut w = window(no_claude());
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    for key in [egui::Key::Tab, egui::Key::ArrowRight] {
        guess(&mut w);
        assert_eq!(w.state().input, "");
        assert!(w.state().chat.items.is_empty(), "no note about an unknown message");
        w.key_press(egui::Key::Enter);
        w.run_steps(3);
        assert!(w.state().chat.items.is_empty(), "Enter alone sends nothing");
        w.key_press(key);
        w.run_steps(3);
        assert_eq!(w.state().input, "run the tests");
        w.event(egui::Event::Text(" now".into()));
        w.run_steps(3);
        assert_eq!(w.state().input, "run the tests now", "the cursor is behind it");
        w.state_mut().input.clear();
    }
    w.state_mut().event(Event::parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#));
    assert_eq!(w.state().chat.suggestion, None, "a new turn");
    guess(&mut w);
    assert_eq!(w.state().chat.suggestion, None, "too late, Claude works again");
}

#[test]
fn the_status_line_is_there_only_without_jarvis() {
    let mut w = window(Start { jarvis: true, ..no_claude() });
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    let tool = json!({"type":"assistant","message":{"id":"m","content":[
        {"type":"tool_use","id":"t","name":"Bash","input":{"command":"dir"}}]}});
    w.state_mut().event(Event::parse(&tool.to_string()));
    w.state_mut().chat.busy = true;
    let line = |w: &Harness<'static, Window>| w.query_by_label("Bash  dir").is_some();
    w.run_steps(12);
    assert!(!line(&w), "Jarvis says it");
    w.get_by_label("0:00");
    w.get_by_label("J.A.R.V.I.S").click();
    w.run_steps(12);
    assert!(line(&w), "switched off");
    w.get_by_label("J.A.R.V.I.S").click();
    w.run_steps(12);
    assert!(!line(&w));
    w.set_size((1200.0, 420.0).into());
    w.run_steps(12);
    assert!(line(&w), "no room for him");
}

#[test]
fn typed_options_go_to_claude_but_not_those_of_the_app() {
    let typed = |line: &str| {
        let (good, refused) = crate::options::typed(line);
        (good.join("|"), refused.join("|"))
    };
    let both = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        typed(r#"--append-system-prompt "Be brief" --verbose"#),
        both("--append-system-prompt|Be brief|--verbose", "")
    );
    assert_eq!(typed(r#"--add-dir "C:\my docs\" --x="""#), both(r"--add-dir|C:\my docs\|--x=", ""));
    assert_eq!(typed("hello --output-format text --brief"), both("--brief", "hello|--output-format|text"));
    assert_eq!(typed("--resume=x --brief -- more"), both("--brief", "--resume=x|--|more"));
}

#[test]
fn start_options_are_chosen_in_the_panel_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("store")));
    let cwd = dir.path().join("p");
    std::fs::create_dir(&cwd).unwrap();
    let mut w = window(Start { cwd: cwd.clone(), commands: true, store: store.clone(), ..no_claude() });
    w.run_steps(12);
    w.get_by_label("--chrome").click();
    w.run_steps(12);
    w.get_by_label("On").click();
    w.run_steps(12);
    w.get_by_label("Other options").click();
    w.run_steps(12);
    w.get_by_label("Options, as in a terminal").focus();
    w.run_steps(3);
    w.event(egui::Event::Text("--brief -p".into()));
    w.run_steps(3);
    assert_eq!(store.project(&cwd).options.other, "", "not while it is typed");
    w.get_by_label_contains("Not passed on");
    w.get_by_label("Use them").click();
    w.run_steps(12);
    assert_eq!(store.project(&cwd).options.args(), ["--chrome", "--brief"]);
    assert_eq!(w.state().wants().options.args(), ["--chrome", "--brief"]);
}

#[test]
fn a_worktree_opens_as_a_tab() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let out = std::process::Command::new("git").args(who).args(args).current_dir(dir.path()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    assert!(crate::options::worktree(dir.path(), "x").is_err(), "no git project");
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "x"]);
    let mut w = window(Start { cwd: dir.path().into(), commands: true, ..no_claude() });
    w.run_steps(12);
    w.get_by_label("--worktree").click();
    w.run_steps(12);
    w.get_by_label("Name of the worktree and its branch").focus();
    w.run_steps(3);
    w.event(egui::Event::Text("my idea".into()));
    w.run_steps(3);
    w.get_by_label("Open in a new tab").click();
    w.run_steps(3);
    let end = Instant::now() + Duration::from_secs(20);
    while open(&w).len() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        w.run_steps(1);
    }
    assert_eq!(open(&w)[1..], ["my-idea"]);
    let made = dir.path().join(".claude/worktrees/my-idea");
    assert!(made.join(".git").is_file());
    let again = crate::options::worktree(&made, "my idea").unwrap();
    assert!(
        again.is_dir() && again.ends_with(".claude/worktrees/my-idea"),
        "the same one, also from inside it: {again:?}"
    );
}

/// With a start option of the project, so also that it runs with one.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_suggests_the_next_message() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("p");
    std::fs::create_dir(&cwd).unwrap();
    let store = Store(Some(dir.path().join("store")));
    let options = crate::options::Options { folders: vec![dir.path().to_string_lossy().into()], ..Default::default() };
    store.keep_project(&cwd, &Choices { options, ..Choices::default() }).unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd,
        store,
        model: Some("haiku".into()),
        extra_args: ["--setting-sources", "project", "--tools", ""].map(str::to_owned).into(),
        ..Start::default()
    });
    for text in [
        "Write a two-line python add function, in chat only. Then offer to add tests.",
        "Yes, add the tests, in chat only. Then ask if I want one for negative numbers.",
    ] {
        w.state_mut().say(text.into());
        w.run_steps(2);
        let ends = |a: &App| a.chat.cost_usd > 0.0 && !a.chat.busy;
        wait(&mut w, ends);
        w.state_mut().chat.cost_usd = 0.0;
    }
    wait(&mut w, |a| a.chat.suggestion.is_some());
    w.run_steps(3);
    assert!(!w.state().chat.items.iter().any(|i| matches!(i, Item::Note { error: true, .. })));
}

#[test]
fn the_phone_writes_and_answers_too() {
    let mut w = window(no_claude());
    w.run_steps(12);
    w.state_mut().start.remote = true;
    w.state_mut().chat = Chat::default();
    let feed = |w: &mut Harness<'static, Window>, v: serde_json::Value| {
        w.state_mut().event(Event::parse(&v.to_string()));
        w.run_steps(3);
    };
    feed(&mut w, json!({"type":"system","subtype":"bridge_state","state":"connected"}));
    w.get_by_label("phone: on");
    feed(&mut w, json!({"type":"system","subtype":"init","session_id":"s"}));
    feed(&mut w, json!({"type":"user","uuid":"u","isReplay":true,"message":{"role":"user","content":"from the sofa"}}));
    let chat = &w.state().chat;
    assert!(chat.busy && matches!(&chat.items[..], [Item::User { text, .. }] if text == "from the sofa"));
    let ask = RECORDED.lines().find(|l| matches!(Event::parse(l), Event::Ask(_))).unwrap();
    let ask: serde_json::Value = serde_json::from_str(ask).unwrap();
    feed(&mut w, ask.clone());
    assert_eq!(w.state().chat.asks.len(), 1);
    feed(&mut w, json!({"type":"control_cancel_request","request_id":ask["request_id"]}));
    assert!(w.state().chat.asks.is_empty(), "answered there");
    // An account without it: said beside the model, not in the conversation.
    let before = w.state().chat.items.len();
    feed(
        &mut w,
        json!({"type":"control_response","response":{"subtype":"error","request_id":"hud-remote","error":"no"}}),
    );
    w.get_by_label("phone: failed");
    assert_eq!(w.state().chat.items.len(), before);
    w.state_mut().choose(Choices { remote: Some(false), ..Choices::default() });
    w.run_steps(3);
    assert!(w.query_by_label("phone: failed").is_none());
}

/// It is on the owner's phone for a moment, as "claude-hud-test".
#[test]
#[ignore = "runs the real Claude"]
fn live_remote_control_goes_on_and_off() {
    let (_dir, [cwd]) = folders(["claude-hud-test"]);
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd,
        remote: true,
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| a.chat.remote.as_ref().is_some_and(|r| r.0 == "connected"));
    w.state_mut().choose(Choices { name: Some("claude-hud-test 2".into()), ..Choices::default() });
    w.run_steps(12);
    assert_eq!(w.state().chat.remote.as_ref().unwrap().0, "connected", "another name keeps it connected");
    w.state_mut().choose(Choices { remote: Some(false), ..Choices::default() });
    w.state_mut().say("/context".into());
    wait(&mut w, |a| !a.chat.busy);
    assert_eq!(notes(&w.state().chat).iter().filter(|n| n.contains("refused")).count(), 0);
}

/// There is no Claude in most tests: sending starts one, which fails.
fn tried_to_send(app: &App) -> bool {
    matches!(app.chat.items.last(), Some(Item::Note { text, error: true }) if text.starts_with("Claude did not start"))
}

/// Nothing typed is lost, and the message says what to do.
#[test]
fn without_claude() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: "no-such.exe".into(), cwd: dir.path().into(), ..Start::default() });
    w.run_steps(3);
    w.state_mut().say("a long message".into());
    w.run_steps(3);
    let app = w.state();
    assert_eq!(app.input, "a long message");
    assert!(app.settled() && app.chat.ended);
    assert!(!app.chat.items.iter().any(|i| matches!(i, Item::User { .. })), "it was not said");

    let e = std::io::Error::from(std::io::ErrorKind::NotFound);
    let none = std::path::Path::new(crate::app::NO_CLAUDE);
    assert!(crate::app::no_start(none, dir.path(), &e).contains("install.ps1"));
    assert!(crate::app::no_start(none, &dir.path().join("gone"), &e).contains("is gone"));
    assert!(crate::app::no_start("C:/x/2.1.0".as_ref(), dir.path(), &e).starts_with("Claude did not start"));
}

fn set_up_with(
    exe: Option<PathBuf>,
    say: &str,
    find: fn() -> Option<PathBuf>,
    signed_in: fn(&Path) -> Option<bool>,
) -> Harness<'static, Window> {
    use crate::setup::{Setup, Ways};
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), None);
    let args: Vec<String> = ["/c", "echo", say].map(str::to_owned).to_vec();
    let ways = Ways { installer: ("cmd.exe".into(), args.clone()), sign_in: args, find, signed_in };
    w.state_mut().setup = Some(Setup::new(exe, ways));
    w.run_steps(3);
    w
}

fn until(w: &mut Harness<'static, Window>, what: &str, done: impl Fn(&Harness<'static, Window>) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(w) {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
        w.run_steps(1);
    }
}

/// A PC without Claude: install, sign in, and then the app is there.
#[test]
fn the_first_start_installs_and_signs_in() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static IN: AtomicBool = AtomicBool::new(false);
    let mut w = set_up_with(None, "works", || Some("cmd.exe".into()), |_| Some(IN.load(Ordering::Relaxed)));
    assert!(w.query_by_label("Chat with Claude").is_none(), "nothing else is on screen");
    assert!(w.get_by_label("Sign in").accesskit_node().is_disabled(), "not before Claude is there");
    w.get_by_label("Install Claude").click();
    until(&mut w, "installed", |w| w.query_by_label("✔ done").is_some());
    until(&mut w, "can sign in", |w| !w.get_by_label("Sign in").accesskit_node().is_disabled());
    assert!(w.query_by_label_contains("Nobody is signed in").is_none(), "that is only the next step");
    // The browser was closed: it says so, and can be tried again.
    w.get_by_label("Sign in").click();
    until(&mut w, "a try that failed", |w| w.query_by_label_contains("Nobody is signed in").is_some());
    IN.store(true, Ordering::Relaxed);
    w.get_by_label("Sign in").click();
    until(&mut w, "signed in", |w| w.state().setup.is_none());
    w.run_steps(3);
    w.get_by_label("Chat with Claude");
}

#[test]
fn an_installation_that_fails_says_so_and_nobody_is_locked_out() {
    let mut w = set_up_with(None, "no network", || None, |_| Some(false));
    w.get_by_label("Install Claude").click();
    until(&mut w, "failed", |w| w.query_by_label_contains("Claude was not installed").is_some());
    assert!(!w.get_by_label("Install Claude").accesskit_node().is_disabled(), "it can be tried again");
    w.get_by_label("Not now").click();
    w.run_steps(3);
    w.get_by_label("Chat with Claude");

    // A Claude that does not know the question.
    let mut w = set_up_with(Some("cmd.exe".into()), "hi", || None, |_| None);
    w.get_by_label("Sign in").click();
    until(&mut w, "goes on", |w| w.state().setup.is_none());
}

/// Written on a new tab: it becomes the chat, with the words said there, and a second one starts a new conversation.
#[test]
fn chats_without_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut w = windows(Start { store: store.clone(), ..no_claude() }, Restart::Nothing, Kept::default(), None);
    w.run_steps(12);
    w.state_mut().new_tab();
    w.run_steps(12);
    let tabs = w.state().pane.open.len();
    w.get_by_role(egui::accesskit::Role::MultilineTextInput).focus();
    w.run_steps(3);
    w.event(egui::Event::Text("What is a monad?".into()));
    w.run_steps(3);
    w.key_press(egui::Key::Enter);
    w.run_steps(12);
    assert_eq!(w.state().pane.open.len(), tabs, "the new tab became the chat");
    let at = w.state().active().unwrap();
    assert_eq!(w.state().pane.open[at].cwd, store.chat_folder().unwrap());
    let app = w.state().app().unwrap();
    assert_eq!(app.input, "What is a monad?", "Claude was asked; there is none here, so the words stay");
    assert!(w.state().pane.words.is_empty());

    w.state_mut().new_tab();
    w.run_steps(12);
    w.get_by_label("Start chat").click();
    w.run_steps(12);
    assert_eq!(w.state().pane.open.len(), tabs, "there is one tab for chats");
    assert!(store.chat_folder().unwrap().is_dir());
}

/// The chat tab goes on without a window like any other, and new words start a conversation of their own.
#[test]
fn a_chat_comes_back_and_new_words_start_another() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("chat"));
    let store = Store(Some(dir.path().join("kept")));
    let exe = answering(dir.path());
    let start = || Start { exe: exe.clone(), host: Some(host.clone()), store: store.clone(), ..Start::default() };
    let begin = |w: &mut Harness<'static, Window>, words: &str| {
        w.state_mut().new_tab();
        w.state_mut().pane.words = words.into();
        w.state_mut().chat();
    };
    let said = |a: &App, words: &str| texts(&a.chat).iter().filter(|t| *t == words).count();
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    begin(&mut w, "hello");
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    begin(&mut w, "something else");
    wait(&mut w, |a| !a.chat.busy && said(a, "something else") == 1 && answers(&a.chat) == ["answer 1"]);
    assert_eq!((said(w.state(), "hello"), w.state().pane.open.len()), (0, 1));
    leave(w, &host);

    // At once, while the last one is still on its way back.
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    begin(&mut w, "third");
    wait(&mut w, |a| !a.chat.busy && said(a, "third") == 1 && answers(&a.chat) == ["answer 1"]);
    assert_eq!((said(w.state(), "something else"), w.state().pane.open.len()), (0, 1));
    let key = w.state().pane.open[0].key;
    w.state_mut().close_now(key);
    drop(w);
    host.end_rest().into_iter().for_each(|t| t.join().unwrap());
    keeper.join().unwrap();
}

/// Whatever is in the log, nothing is wider than the window, also after it was made smaller.
#[test]
fn the_log_wraps_to_the_window() {
    let words = "Several words that have to wrap ".repeat(20);
    let long = "C:/a/very/long/path/without/any/space".repeat(8);
    let row = format!("| {} |", ["some words in a cell of the table"; 8].join(" | "));
    let texts = [
        ("words", words.clone()),
        ("unbroken", long.clone()),
        ("inline code", format!("Look at `{long}` and `{words}` there")),
        ("code", format!("```rust\nlet a = \"{words}\";\n```")),
        ("code without a language", format!("```\n{long}\n```")),
        ("table", format!("{row}\n|{}\n{row}\n{row}", "---|".repeat(8))),
        ("list", format!("- {words}\n  - {words}\n    1. {long}")),
        ("quote", format!("> {words}\n>\n> {long}")),
        ("heading", format!("# {words}")),
        ("link", format!("[{words}](https://example.com/{long})")),
    ];
    let mut wide = Vec::new();
    for (name, text) in &texts {
        let mut cache = crate::view::Cache::default();
        let item = [Item::Text(text.clone())];
        let after = [Item::User { text: words.clone(), pictures: vec![], uuid: None }];
        let seen = std::rc::Rc::new(std::cell::Cell::new((0.0, 0.0)));
        let out = seen.clone();
        let mut themed = false;
        let mut w = Harness::builder().with_size([900.0, 700.0]).build_ui(move |ui| {
            if !std::mem::replace(&mut themed, true) {
                crate::theme::apply(ui.ctx(), Default::default());
                return;
            }
            let left = ui.max_rect().left();
            let room = ui.available_width();
            let a = ui.push_id(1, |ui| crate::view::unit(ui, &mut cache, &item, Detail::Normal)).response;
            let b = ui.push_id(2, |ui| crate::view::unit(ui, &mut cache, &after, Detail::Normal)).response;
            out.set((a.rect.right() - left - room, b.rect.right() - left - room));
        });
        w.run_steps(4);
        w.set_size([420.0, 700.0].into());
        w.run_steps(6);
        let (own, next) = seen.get();
        if own > 1.0 || next > 1.0 {
            wide.push(format!("{name}: {own:.0} too wide, the next {next:.0}"));
        }
    }
    assert!(wide.is_empty(), "{wide:#?}");
}

/// Into a new version of the app: Claude goes on even if it ends with the app otherwise, and what was written is back.
#[test]
fn a_new_version_takes_over() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("renew"));
    let next = std::sync::Arc::<std::sync::Mutex<Option<Again>>>::default();
    let (exe, cwd) = (answering(dir.path()), dir.path().to_owned());
    let start = |again: Option<Again>| Start {
        exe: exe.clone(),
        cwd: cwd.clone(),
        host: Some(host.clone()),
        stop_on_close: true,
        next: next.clone(),
        again,
        ..Start::default()
    };
    let mut w = window(start(None));
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    w.state_mut().app_mut().unwrap().input = "half a thought".into();
    w.run_steps(3);
    assert!(w.query_by_label("Restart").is_none());
    w.state_mut().newer = true;
    w.run_steps(3);
    w.get_by_label("Restart").click();
    w.run_steps(3);
    assert!(next.lock().unwrap().take().is_some(), "main.rs starts the new one");
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["keep_running"], "false", "the owner's choice stays");
    leave(w, &host);
    assert!(claude_link::is_running(pid));

    let drafts = crate::window::drafts(&storage.0["drafts"]);
    let last = Kept::read(&storage.0["projects"]);
    let again = Again { drafts, ..Again::default() };
    let mut w = windows(start(Some(again)), Restart::Nothing, last, None);
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1", "answer 2"]);
    assert_eq!(w.state().pane.open.len(), 1);
    assert_eq!((w.state().session.as_ref().unwrap().pid(), w.state().input.as_str()), (pid, "half a thought"));

    // What would be lost is in the way.
    w.state_mut().newer = true;
    w.state_mut().new_tab();
    w.state_mut().pane.words = "not sent".into();
    w.run_steps(3);
    w.get_by_label("Restart").click();
    w.run_steps(3);
    assert!(next.lock().unwrap().is_none());
    eframe::App::on_exit(w.state_mut(), None);
    drop(w);
    keeper.join().unwrap();
}

/// Who pressed the button with the arrows waits for the restart, so it does not wait until the mouse is still.
#[test]
fn after_a_press_the_app_restarts_at_once_and_else_at_a_quiet_moment() {
    // Over a game of the owner it never does.
    if claude_link::renew::full_screen() {
        return;
    }
    let next = std::sync::Arc::<std::sync::Mutex<Option<Again>>>::default();
    let (_dir, [one]) = folders(["one"]);
    for (pressed, words) in [(false, ""), (true, "not sent"), (true, "")] {
        let mut w = window(Start { cwd: one.clone(), renew: true, next: next.clone(), ..no_claude() });
        w.run_steps(3);
        w.state_mut().releases.at_once = pressed;
        w.state_mut().pane.settings = true;
        w.state_mut().pane.words = words.into();
        w.state_mut().newer = true;
        for x in 0..4 {
            w.event(egui::Event::PointerMoved(egui::pos2(300.0 + x as f32, 300.0)));
            w.run_steps(1);
        }
        assert_eq!(next.lock().unwrap().take().is_some(), pressed && words.is_empty(), "{pressed} {words}");
    }
}

/// After long work by itself nothing the owner said is in memory, and it was ended with the window, with what ran in its background.
#[test]
fn a_conversation_without_the_owners_words_in_memory_outlives_the_window() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("trimmed"));
    // Written once: the first one may still run from it.
    let exe = answering(dir.path());
    let start = || Start { exe: exe.clone(), cwd: dir.path().into(), host: Some(host.clone()), ..Start::default() };
    let mut w = window(start());
    w.state_mut().say("work".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    let chat = &mut w.state_mut().chat;
    chat.items.retain(|i| !matches!(i, Item::User { .. }));
    chat.earlier = true;
    leave(w, &host);
    assert!(host.list().len() == 1 && claude_link::is_running(pid));

    // One in which nothing was said is still not worth it.
    let mut w = windows(start(), Restart::Nothing, Kept::default(), None);
    wait(&mut w, |a| answers(&a.chat).len() == 1);
    let key = w.state().pane.open[0].key;
    w.state_mut().close_now(key);
    leave(w, &host);
    let mut w = window(start());
    wait(&mut w, |a| a.session.is_some());
    leave(w, &host);
    let end = Instant::now() + Duration::from_secs(10);
    while !host.list().is_empty() {
        assert!(Instant::now() < end, "{:?}", host.list());
        std::thread::sleep(Duration::from_millis(5));
    }
    keeper.join().unwrap();
}

/// The keeper did not hold it, so it is read from its file. The app was the reason, so nobody has to click "Continue".
#[test]
fn auto_run_goes_on_by_itself_after_a_new_version_but_only_where_it_was_at_work() {
    let user = |text: &str| json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":text}]}});
    let claude = |text: &str| json!({"type":"assistant","message":{"id":"a","content":[{"type":"text","text":text}]}});
    let with = |mut v: serde_json::Value, key: &str| {
        v[key] = json!(true);
        v
    };
    let stop = || user("[Request interrupted by user for tool use]");
    let ended = "<task-notification><summary>It didn't finish</summary></task-notification>";
    let hour = Duration::from_secs(3600);
    let (run, new, now) = (Mode::Run, true, Duration::ZERO);
    let cases = [
        ("at work", run, new, now, vec![claude("The test runs.")], true),
        ("not begun yet", run, new, now, vec![], true),
        ("its test ended", run, new, now, vec![claude("The test runs."), user(ended)], true),
        ("ended with the app", run, new, now, vec![claude("I look."), with(stop(), "interruptedByShutdown")], true),
        ("stopped by the owner", run, new, now, vec![claude("I look."), with(stop(), "interruptedByCancel")], false),
        ("done", run, new, now, vec![claude("Built.\n\nAUTO-RUN DONE")], false),
        ("done, then news", run, new, now, vec![claude("AUTO-RUN DONE"), user(ended)], false),
        ("waits", run, new, now, vec![claude("AUTO-RUN WAITING: for a try")], false),
        ("another mode", Mode::Compact, new, now, vec![claude("The test runs.")], false),
        ("off", Mode::Off, new, now, vec![claude("The test runs.")], false),
        ("opened by the owner", run, false, now, vec![claude("The test runs.")], false),
        ("long ago", run, new, 3 * hour, vec![claude("The test runs.")], false),
    ];
    // Not the one on screen: it has to start without a click on its tab.
    for (what, mode, new, ago, lines, goes_on) in cases {
        let (dir, [front, project]) = folders(["front", "project"]);
        history::ELSEWHERE.set(Some(dir.path().join("home")));
        let name: String =
            project.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let folder = dir.path().join("home/projects").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let lines: Vec<_> = std::iter::once(user("Build it")).chain(lines).map(|l| l.to_string()).collect();
        let file = folder.join("talk.jsonl");
        std::fs::write(&file, lines.join("\n")).unwrap();
        let file = std::fs::File::options().write(true).open(file).unwrap();
        file.set_modified(std::time::SystemTime::now() - ago).unwrap();
        drop(file);
        let store = Store(Some(dir.path().join("kept")));
        store.keep_project(&project, &Choices { auto: Some(mode), ..Choices::default() }).unwrap();
        let last = Kept { projects: vec![(front, None), (project.clone(), Some("talk".into()))], ..Kept::default() };
        let again = new.then(Again::default);
        let start = Start { exe: answering(dir.path()), store, again, ..Start::default() };
        let mut w = windows(start, Restart::Conversations, last, None);
        w.run_steps(12);
        let at = w.state().pane.open.iter().position(|p| p.cwd == project).unwrap();
        // Which ones start at once is part of it.
        let by_itself = w.state().pane.open[at].app.is_some();
        assert_eq!(by_itself, new && mode == Mode::Run && ago < hour, "{what}");
        let key = w.state().pane.open[at].key;
        w.state_mut().go(key);
        wait(&mut w, |a| a.session.is_some());
        if goes_on {
            wait(&mut w, |a| !answers(&a.chat).is_empty());
            let told = notes(&w.state().chat).iter().filter(|n| n.starts_with("The app went over")).count();
            // Not `stands`: this Claude does nothing, so after three rounds it is paused, and rightly.
            assert_eq!((told, w.state().chat.auto.reopened), (1, false), "{what}");
        } else {
            let until = Instant::now() + Duration::from_millis(1200);
            while Instant::now() < until {
                w.run_steps(2);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(
                answers(&w.state().chat).is_empty() && !w.state().chat.busy,
                "{what}: {:?}",
                notes(&w.state().chat)
            );
        }
        w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
        drop(w);
        history::ELSEWHERE.set(None);
    }
}

/// The app comes back and there is also a newer Claude. Until all is told again a conversation at work looks idle, and was ended.
#[test]
fn a_newer_claude_waits_until_a_conversation_at_work_is_back() {
    let (dir, (host, keeper)) = (tempfile::tempdir().unwrap(), keeper("newer"));
    let exe = answering(dir.path());
    // Much was said, so telling it again takes a while.
    let script = std::fs::read_to_string(dir.path().join("fake.ps1")).unwrap();
    let much = "if ($said -match 'much') { $l = '{\"type\":\"system\",\"subtype\":\"x\",\"a\":\"' + ('b' * 300) + '\"}'\n        \
        [Console]::Out.WriteLine((@($l) * 20000) -join \"`n\") }\n    if ($said -match 'slowly') { Start-Sleep 6 }";
    let slow = "if ($said -match 'slowly') { Start-Sleep 2 }";
    assert!(script.contains(slow));
    std::fs::write(dir.path().join("fake.ps1"), script.replace(slow, much)).unwrap();
    let newer = dir.path().join("newer.cmd");
    std::fs::copy(&exe, &newer).unwrap();
    let start =
        |exe: &Path| Start { exe: exe.into(), cwd: dir.path().into(), host: Some(host.clone()), ..Start::default() };
    let mut w = window(start(&exe));
    w.state_mut().say("much".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    w.state_mut().say("slowly".into());
    wait(&mut w, |a| a.chat.busy);
    w.run_steps(3);
    leave(w, &host);

    let mut w = window(start(&newer));
    wait(&mut w, |a| a.chat.busy);
    assert_eq!(w.state().session.as_ref().map(|s| s.pid()), Some(pid), "it goes on with its turn");
    wait(&mut w, |a| answers(&a.chat).contains(&"answer 2".to_owned()));
    // Then nothing is lost by it.
    wait(&mut w, |a| a.session.as_ref().is_some_and(|s| s.pid() != pid));
    eframe::App::on_exit(w.state_mut(), None);
    drop(w);
    host.end_rest().into_iter().for_each(|t| t.join().unwrap());
    keeper.join().unwrap();
}

#[test]
fn a_released_version_is_told_and_can_be_hidden() {
    let mut w = window(no_claude());
    w.run_steps(6);
    assert!(w.query_by_label_contains("is out").is_none());
    let page = Some("https://github.com/a/b".to_owned());
    w.state_mut().releases.latest = Some(crate::release::Release { version: [99, 1, 0], page, holds: false });
    w.run_steps(6);
    w.get_by_label("v99.1.0 is out").click();
    w.run_steps(6);
    w.get_by_label("What is new (GitHub)");
    assert!(w.query_by_label("Get it now!").is_none(), "it is not known where our exe is");
    // It can't be had: it says so, and can be tried again.
    let dir = tempfile::tempdir().unwrap();
    w.state_mut().releases.own = Some(dir.path().join("claude-hud.exe"));
    w.run_steps(3);
    w.state_mut().releases.getting = crate::release::Getting::Busy;
    w.run_steps(3);
    w.get_by_label("Getting v99.1.0 …");
    w.state_mut().releases.getting = crate::release::Getting::No;
    w.run_steps(3);
    w.get_by_label("v99.1.0 is out").click();
    w.run_steps(6);
    w.get_by_label("Get it now!").click();
    let end = Instant::now() + Duration::from_secs(20);
    while w.query_by_label("v99.1.0 did not work").is_none() {
        assert!(Instant::now() < end, "it never ended");
        std::thread::sleep(Duration::from_millis(20));
        w.run_steps(1);
    }
    w.run_steps(3);
    w.get_by_label("v99.1.0 did not work").click();
    w.run_steps(6);
    w.get_by_label("Get it now!");
    w.get_by_label("Hide until the next one").click();
    w.run_steps(6);
    assert!(w.query_by_label("v99.1.0 is out").is_none());
    let mut kept = Saved::default();
    eframe::App::save(w.state_mut(), &mut kept);
    assert_eq!(kept.0["hidden_release"], "99.1.0", "also after the next start");
    w.state_mut().releases.latest = Some(crate::release::Release { version: [99, 1, 1], page: None, holds: false });
    w.run_steps(6);
    w.get_by_label("v99.1.1 is out");
}

#[test]
fn claude_checks_new_versions_only_if_the_owner_wants_that() {
    let dir = tempfile::tempdir().unwrap();
    let start = || Start { store: crate::settings::Store(Some(dir.path().into())), ..no_claude() };
    let mut w = window(start());
    w.run_steps(6);
    assert!(!w.state().releases.build, "off at first");
    w.get_by_label("Settings").click();
    w.run_steps(6);
    w.get_by_label("Updates").click();
    w.run_steps(12);
    w.get_by_label("Let Claude check each new version, and build it on this PC").click();
    w.run_steps(6);
    assert!(crate::release::News::new(&start()).build, "also after the next start");
    // How far it is, and that a no is told as one.
    let news = &mut w.state_mut().releases;
    news.latest = Some(crate::release::Release { version: [99, 1, 0], page: None, holds: false });
    news.own = Some(dir.path().join("claude-hud.exe"));
    news.getting = crate::release::Getting::Busy;
    for (step, says) in [(0, "Getting v99.1.0 …"), (1, "Claude checks v99.1.0 …"), (2, "Building v99.1.0 …")] {
        w.state().releases.step.store(step, std::sync::atomic::Ordering::Relaxed);
        w.run_steps(3);
        w.get_by_label(says);
    }
    let why = format!("{}it sends files away.", crate::review::STOPPED);
    w.state_mut().releases.getting = crate::release::Getting::Failed([99, 1, 0], why);
    w.run_steps(3);
    w.get_by_label("v99.1.0 was stopped");
    // Without a folder for it, the exe of the page is not taken instead.
    let news = &mut w.state_mut().releases;
    news.getting = crate::release::Getting::No;
    let done = news.get([99, 1, 0], std::path::Path::new("claude.exe")).unwrap()();
    assert!(done.unwrap_err().contains("no folder"));
}

#[test]
fn the_button_with_the_arrows_looks_for_a_version_and_gets_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { news: true, secure: Some(false), ..no_claude() });
    let until = |w: &mut Harness<'static, Window>, text: &str| {
        let end = Instant::now() + Duration::from_secs(20);
        while w.query_by_label(text).is_none() {
            assert!(Instant::now() < end, "never: {text}");
            std::thread::sleep(Duration::from_millis(20));
            w.run_steps(1);
        }
    };
    w.run_steps(6);
    let (button, chat) = (w.get_by_label("Check for updates").rect(), w.get_by_label("Secure Chat").rect());
    assert!(button.right() <= chat.left() && chat.left() - button.right() < 20.0, "just left of it");
    // A test does not reach the internet.
    w.get_by_label("Check for updates").click();
    until(&mut w, "GitHub did not answer. Is the internet there?");
    // One is there: a press is enough, although new versions are not to come by themselves.
    let new = crate::release::Release { version: [99, 1, 0], page: None, holds: false };
    w.state_mut().releases.latest = Some(new);
    w.state_mut().releases.own = Some(dir.path().join("claude-hud.exe"));
    w.run_steps(6);
    w.get_by_label("v99.1.0 is out");
    w.get_by_label("Check for updates").click();
    until(&mut w, "v99.1.0 did not work");
}

#[derive(Default)]
struct Saved(std::collections::HashMap<String, String>);

impl eframe::Storage for Saved {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

/// A long step must not push what comes after it out of the window.
#[test]
fn a_long_step_leaves_the_log_in_the_window() {
    use egui_kittest::kittest::NodeT as _;
    let words = "Several words that have to wrap ".repeat(20);
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), ..no_claude() });
    w.run_steps(12);
    let step = |id: &str| {
        let input = json!({"command": "echo long ".repeat(40)});
        let call = json!({"type": "tool_use", "id": id, "name": "Bash", "input": input});
        Event::parse(&json!({"type": "assistant", "message": {"content": [call]}}).to_string())
    };
    w.state_mut().chat = Chat::default();
    w.state_mut().event(step("t1"));
    w.state_mut().chat.items.push(Item::User { text: words.clone(), pictures: vec![], uuid: None });
    w.state_mut().event(step("t2"));
    w.state_mut().event(step("t3"));
    w.state_mut().chat.items.push(Item::Text(words));
    assert_eq!(w.state().chat.items.len(), 5);
    for detail in Detail::ALL {
        w.state_mut().start.detail = detail;
        for width in [1200.0, 640.0, 900.0, 500.0] {
            w.set_size([width, 1600.0].into());
            w.run_steps(12);
            for n in w.query_all(egui_kittest::kittest::By::new()) {
                let n = n.accesskit_node();
                let Some(r) = n.bounding_box().filter(|r| r.x1 > r.x0) else { continue };
                let text = n.label().or(n.value()).unwrap_or_default();
                assert!(r.x1 <= f64::from(width) + 1.0, "{width}: {:?} ends at {:.0}: {text}", n.role(), r.x1);
            }
        }
    }
}

/// The form of an MCP server on screen, and a page it wants to have opened.
#[test]
fn an_mcp_server_asks() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), ..no_claude() });
    w.run_steps(3);
    let ask = |w: &mut Harness<'static, Window>, id: &str, request: serde_json::Value| {
        let line = json!({"type": "control_request", "request_id": id, "request": request});
        w.state_mut().event(Event::parse(&line.to_string()));
        w.run_steps(12);
    };
    let schema = json!({"type": "object", "required": ["name"], "properties": {
        "name": {"type": "string", "title": "Name"}, "color": {"type": "string", "enum": ["red", "green"]}}});
    let form = json!({"subtype": "elicitation", "mcp_server_name": "asker", "message": "Where to?", "mode": "form",
        "requested_schema": schema});
    ask(&mut w, "e1", form);
    w.get_by_label("asker asks");
    w.get_by_label("Name is needed");
    w.get_by_label("Answer").click();
    w.run_steps(3);
    assert_eq!(w.state().chat.asks.len(), 1, "not without the name");
    w.get_by_role_and_label(egui::accesskit::Role::TextInput, "Name").focus();
    w.run_steps(3);
    w.event(egui::Event::Text("abc".into()));
    w.get_by_label("green").click();
    w.run_steps(3);
    w.get_by_label("Answer").click();
    w.run_steps(12);
    assert!(w.state().chat.asks.is_empty());

    let page = |url: &str| {
        json!({"subtype": "elicitation", "mcp_server_name": "asker", "message": "Sign in", "mode": "url",
        "url": url, "elicitation_id": "x"})
    };
    ask(&mut w, "e2", page("file:///C:/Windows/System32/calc.exe"));
    w.get_by_label("Open in the browser").click();
    w.run_steps(3);
    assert_eq!(w.state().chat.asks.len(), 1, "only web pages");
    w.get_by_label("Decline").click();
    w.run_steps(12);
    assert!(w.state().chat.asks.is_empty());
    ask(&mut w, "e3", page("https://example.com/login"));
    w.get_by_label("https://example.com/login");
    w.get_by_label("Open in the browser").click();
    w.run_steps(12);
    assert!(w.state().chat.asks.is_empty());
}

/// One switch for all projects. A conversation that runs goes over once it is idle, because Claude hears it only at its start.
#[test]
fn suggestions_can_be_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: answering(dir.path()), cwd: dir.path().into(), ..Start::default() });
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    w.state_mut().event(Event::parse(r#"{"type":"prompt_suggestion","suggestion":"run the tests"}"#));
    w.state_mut().pane.settings = true;
    w.run_steps(12);
    group(&mut w, "Conversations");
    w.get_by_label("Suggest the next message").click();
    w.run_steps(3);
    assert!(w.state().shared.no_suggestions && w.state().start.no_suggestions);
    w.state_mut().pane.settings = false;
    w.run_steps(3);
    w.key_press(egui::Key::Tab);
    w.run_steps(3);
    assert_eq!(w.state().input, "", "the one that was there is gone too");
    wait(&mut w, |a| a.session.as_ref().is_some_and(|s| s.pid() != pid) && !a.outdated);
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["suggestions"], "false");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(5));
}

/// An MCP server with one tool, which asks the user something.
const SERVER: &str = r#"
function Send($o) { [Console]::Out.WriteLine(($o | ConvertTo-Json -Depth 12 -Compress)); [Console]::Out.Flush() }
while ($null -ne ($l = [Console]::In.ReadLine())) {
  $v = $l | ConvertFrom-Json
  if ($v.method -eq 'initialize') {
    Send @{jsonrpc='2.0'; id=$v.id; result=@{protocolVersion=$v.params.protocolVersion; capabilities=@{tools=@{}}; serverInfo=@{name='asker'; version='1'}}}
  } elseif ($v.method -eq 'tools/list') {
    Send @{jsonrpc='2.0'; id=$v.id; result=@{tools=@(@{name='ask'; description='Asks the user where it goes'; inputSchema=@{type='object'; properties=@{}}})}}
  } elseif ($v.method -eq 'tools/call') {
    $call = $v.id
    Send @{jsonrpc='2.0'; id='e1'; method='elicitation/create'; params=@{message='Where to?'; requestedSchema=@{type='object'; required=@('town'); properties=@{town=@{type='string'}}}}}
  } elseif ($v.id -eq 'e1') {
    Send @{jsonrpc='2.0'; id=$call; result=@{content=@(@{type='text'; text="$($v.result.action): $($v.result.content.town)"})}}
  } elseif ($null -ne $v.id) { Send @{jsonrpc='2.0'; id=$v.id; result=@{}} }
}"#;

/// Uses a little Haiku. A real MCP server, in PowerShell.
#[test]
#[ignore = "runs the real Claude"]
fn live_an_mcp_server_gets_the_answer() {
    let dir = project();
    let file = dir.path().join("server.ps1");
    std::fs::write(&file, SERVER).unwrap();
    let args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &file.to_string_lossy()].map(str::to_owned);
    let config = json!({"mcpServers": {"asker": {"command": "powershell.exe", "args": args}}}).to_string();
    let extra = ["--setting-sources", "project", "--allowedTools", "mcp__asker__ask", "--mcp-config", &config];
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Call the tool mcp__asker__ask once. Then tell me what it returned.".into()),
        extra_args: extra.map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.asks.is_empty());
    w.run_steps(12);
    w.get_by_label("asker asks");
    w.get_by_role_and_label(egui::accesskit::Role::TextInput, "town").focus();
    w.run_steps(3);
    w.event(egui::Event::Text("Oslo".into()));
    w.run_steps(3);
    w.get_by_label("Answer").click();
    wait(&mut w, |a| !a.chat.busy);
    let said =
        |i: &Item| matches!(i, Item::Tool(t) if t.result.as_ref().is_some_and(|r| r.text.contains("accept: Oslo")));
    assert!(w.state().chat.items.iter().any(said), "{:?}", texts(&w.state().chat));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Also inside tables, code and changed files nothing runs off to the side.
#[test]
fn what_is_inside_wraps_too() {
    use egui_kittest::kittest::NodeT as _;
    let words = "Several words that have to wrap ".repeat(6);
    let row = format!("| {} |", ["some words in a cell"; 5].join(" | "));
    let edit = json!({"file_path": "a.rs", "old_string": words, "new_string": format!("{words} more")});
    let call = json!({"type": "tool_use", "id": "t", "name": "Edit", "input": edit});
    let mut chat = Chat::default();
    chat.apply(Event::parse(&json!({"type": "assistant", "message": {"content": [call]}}).to_string()));
    let diff = chat.items.remove(0);
    let items = [
        ("table", Item::Text(format!("{row}\n|{}\n{row}", "---|".repeat(5)))),
        ("code", Item::Text(format!("```rust\nlet a = \"{words}\";\n```"))),
        ("quote", Item::Text(format!("> {words}\n\n- {words}\n  - {words}"))),
        ("edit", diff),
    ];
    for (name, item) in items {
        let mut cache = crate::view::Cache::default();
        let mut themed = false;
        let mut w = Harness::builder().with_size([900.0, 900.0]).build_ui(move |ui| {
            if !std::mem::replace(&mut themed, true) {
                crate::theme::apply(ui.ctx(), Default::default());
                return;
            }
            crate::view::unit(ui, &mut cache, std::slice::from_ref(&item), Detail::Normal);
        });
        w.run_steps(4);
        w.set_size([450.0, 900.0].into());
        w.run_steps(20);
        for n in w.query_all(egui_kittest::kittest::By::new()) {
            let n = n.accesskit_node();
            let Some(r) = n.bounding_box() else { continue };
            let text = n.label().or(n.value()).unwrap_or_default();
            assert!(r.x1 <= 451.0, "{name}: {:?} ends at {:.0}: {text}", n.role(), r.x1);
        }
    }
}

/// The button is in the margin, only while the mouse is on the reply, and copies it as Claude wrote it.
#[test]
fn a_reply_is_copied_as_it_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), ..no_claude() });
    w.run_steps(12);
    let reply = "Some **bold** words\n\n- one\n- two";
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.items.push(Item::User { text: "question".into(), pictures: vec![], uuid: None });
    w.state_mut().chat.items.push(Item::Text(reply.into()));
    w.run_steps(12);
    assert!(w.query_by_label("Copy this reply").is_none());
    let at = w.get_by_label("one").rect().center();
    w.hover_at(at);
    w.run_steps(3);
    let button = w.get_by_label("Copy this reply").rect();
    assert!(button.right() <= 1200.0);
    w.hover_at(button.center());
    w.run_steps(3);
    w.get_by_label("Copy this reply").click();
    let mut copied = Vec::new();
    for _ in 0..4 {
        w.step();
        copied.extend(w.output().platform_output.commands.iter().filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        }));
    }
    assert_eq!(copied, [reply]);
}

fn servers_in(w: &Harness<'static, Window>) -> Vec<(String, servers::Status)> {
    let page = w.state().page.as_ref().unwrap();
    page.servers.list.iter().flatten().flatten().map(|s| (s.name.clone(), s.status)).collect()
}

#[test]
fn servers_are_turned_off_for_all_projects_or_for_one() {
    use servers::Status;
    let answer = json!({"mcpServers": [
        {"name": "files", "status": "connected", "scope": "project", "tools": [{"name": "open"}, {"name": "save"}]},
        {"name": "broken", "status": "failed", "error": "Connection closed", "scope": "user", "config": {"command": "secret"}},
        {"name": "claude.ai Mail", "status": "needs-auth", "scope": "claudeai"},
        {"name": "old", "status": "disabled"}]});
    let list = servers::read(&answer);
    assert!(list[0].status == Status::Connected && list[0].tools == ["open", "save"]);
    assert!(!format!("{list:?}").contains("secret"));

    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let defaults = Choices { servers: [("elsewhere".into(), false)].into(), ..Choices::default() };
    let mut w = window(Start { cwd: one.clone(), store: store.clone(), defaults, ..no_claude() });
    w.set_size(egui::vec2(1200.0, 900.0)); // room for all rows
    w.run_steps(12);
    project_settings(&mut w);
    wait(&mut w, |a| a.page.as_ref().unwrap().known.is_some());
    let page = w.state_mut().page.as_mut().unwrap();
    page.known = Some(Ok(known()));
    page.servers.fill(Ok(list));
    w.run_steps(12);
    let click = |w: &mut Harness<'static, Window>, label: &str| {
        w.get_by_label(label).click();
        w.run_steps(12);
    };
    click(&mut w, "MCP servers");
    w.get_by_label("MCP SERVERS  ·  3 of 5 on  ·  2 not connected");
    for label in ["connected  ·  2 tools", "failed: Connection closed", "needs you to sign in", "off in Claude itself"]
    {
        w.get_by_label(label);
    }
    w.get_by_label("Sign in to claude.ai Mail");
    assert!(w.query_by_label("Reconnect broken").is_none(), "there is no conversation to connect it in");
    click(&mut w, "broken");
    click(&mut w, "elsewhere");
    let kept = store.project(&one);
    assert_eq!(kept.servers, [("broken".to_owned(), false), ("elsewhere".to_owned(), true)].into());
    let wants = w.state().wants();
    assert_eq!(wants.start_settings(), Some(json!({"deniedMcpServers": [{"serverName": "broken"}]})));
    // As the default has it is not a choice of the project.
    click(&mut w, "broken");
    click(&mut w, "elsewhere");
    assert_eq!(store.project(&one), Choices::default());
    // One that was turned off is missing in the next answer, but not on the page.
    w.state_mut().page.as_mut().unwrap().servers.fill(Ok(vec![]));
    assert_eq!(servers_in(&w).len(), 4);
}

/// In the settings of the app, for all projects. Without a Claude those we turned off are still there.
#[test]
fn servers_are_turned_on_again_in_the_defaults() {
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let defaults = Choices { servers: [("elsewhere".into(), false)].into(), ..Choices::default() };
    let mut w = window(Start { cwd: one, store: store.clone(), defaults, ..no_claude() });
    w.run_steps(12);
    for label in ["Settings", "MCP servers", "elsewhere"] {
        w.get_by_label(label).scroll_to_me();
        w.run_steps(12);
        w.get_by_label(label).click();
        w.run_steps(12);
    }
    assert!(store.defaults().unwrap().servers.is_empty(), "on is how it is without a choice");
    assert!(w.state().wants().serves("elsewhere"), "the open project hears of it");
}

/// Uses no tokens.
#[test]
#[ignore = "runs the real Claude"]
fn live_servers_are_listed_and_turned_off() {
    use servers::Status;
    let dir = project();
    let file = dir.path().join("server.ps1");
    std::fs::write(&file, SERVER).unwrap();
    let args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &file.to_string_lossy()].map(str::to_owned);
    let set = json!({"mcpServers": {"asker": {"command": "powershell.exe", "args": args}, "broken": {"command": "no-such-program"}}});
    std::fs::write(dir.path().join(".mcp.json"), set.to_string()).unwrap();
    let exe = claude_link::newest().unwrap().exe;
    let looked = settings::look_servers(&exe, dir.path(), None).unwrap();
    let of = |name: &str| looked.iter().find(|s| s.name == name).unwrap();
    assert!(of("asker").status == Status::Connected && of("asker").tools == ["ask"], "{looked:?}");
    assert!(of("broken").status == Status::Failed && !of("broken").error.is_empty(), "{looked:?}");

    let store = Store(Some(dir.path().join("kept")));
    let extra = ["--setting-sources", "project"].map(str::to_owned).into();
    let mut w = window(Start { exe, cwd: dir.path().into(), store, extra_args: extra, ..Start::default() });
    wait(&mut w, |a| !a.command_names().is_empty());
    project_settings(&mut w);
    wait(&mut w, |a| a.page.as_ref().unwrap().known.is_some());
    w.run_steps(12);
    w.get_by_label("MCP servers").click();
    w.run_steps(12);
    let until = |w: &mut Harness<'static, Window>, name: &str, status: Status| {
        let end = Instant::now() + Duration::from_secs(40);
        while !servers_in(w).iter().any(|s| s.0 == name && s.1 == status) {
            assert!(Instant::now() < end, "{name} is not {status:?}: {:?}", servers_in(w));
            std::thread::sleep(Duration::from_millis(30));
            w.step();
        }
        w.run_steps(12);
    };
    until(&mut w, "asker", Status::Connected);
    until(&mut w, "broken", Status::Failed);
    w.get_by_label("Reconnect broken").click();
    w.run_steps(3);
    until(&mut w, "broken", Status::Failed);
    w.get_by_label("asker").click();
    until(&mut w, "asker", Status::Unnamed);
    w.get_by_label("asker").click();
    until(&mut w, "asker", Status::Connected);
    assert!(!w.state().chat.items.iter().any(|i| matches!(i, Item::Note { error: true, .. })), "nothing was refused");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn spoken_words_go_where_the_cursor_is() {
    use claude_media::{Heard, Problem};
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), ..no_claude() });
    w.run_steps(12);
    w.get_by_label("Speak");
    let hear = |w: &mut Harness<'static, Window>, heard: Heard| {
        let id = w.state().voice_id;
        w.state_mut().heard(id, heard);
        w.run_steps(3);
    };
    hear(&mut w, Heard::Guess("fix the".into()));
    assert_eq!(w.state().input, "", "a guess is not written yet");
    hear(&mut w, Heard::Text("Fix the bug. ".into()));
    hear(&mut w, Heard::Text("Then test.".into()));
    assert_eq!(w.state().input, "Fix the bug. Then test.");
    // Two at once, and in the middle of what is there.
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Home);
    w.run_steps(3);
    let id = w.state().voice_id;
    w.state_mut().heard(id, Heard::Text("Now".into()));
    w.state_mut().heard(id, Heard::Text("please".into()));
    w.run_steps(3);
    assert_eq!(w.state().input, "Now please Fix the bug. Then test.");
    w.state_mut().heard(id + 1, Heard::Text("late".into()));
    assert!(!w.state().input.contains("late"));
    hear(&mut w, Heard::Ended(Some(Problem::SpeechOff)));
    w.get_by_label("Open Windows settings");
    w.get_by_label("Close").click();
    w.run_steps(3);
    assert!(w.query_by_label("Open Windows settings").is_none());
}

#[test]
fn the_cursor_is_a_block_that_is_always_there() {
    use crate::theme::{self, Look};
    for look in Look::ALL.map(|l| l.0) {
        let (_dir, [one]) = folders(["one"]);
        let mut w = windows(Start { look, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one));
        w.run_steps(12);
        let color = if look == Look::Terminal { theme::text() } else { theme::accent() };
        // The blocks in the lower part of the window: where, and whether they are full.
        let blocks = |w: &Harness<'static, Window>| -> Vec<(egui::Rect, bool)> {
            let all = w.output().shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.width() < 14.0 && r.rect.height() > 12.0 => Some(r),
                _ => None,
            });
            let all = all.filter(|r| r.fill == color || r.stroke == egui::Stroke::new(1.0, color));
            all.map(|r| (r.rect, r.fill == color)).collect()
        };
        let start = blocks(&w);
        assert!(start.len() == 1 && start[0].1, "{look:?}, empty: {start:?}");
        let font = egui::TextStyle::Body.resolve(&w.ctx.global_style());
        let wide = w.ctx.fonts_mut(|f| f.glyph_width(&font, 'M'));
        assert!((start[0].0.width() - wide).abs() < 0.1, "{look:?}: as wide as the first letter of the hint");
        w.event(egui::Event::Text("hello".into()));
        w.run_steps(12);
        let end = blocks(&w);
        assert!(end.len() == 1 && end[0].1 && end[0].0.left() > start[0].0.left() + 20.0, "{look:?}: {end:?}");
        w.key_press(egui::Key::ArrowLeft);
        w.run_steps(7);
        let back = blocks(&w);
        assert!(back.len() == 1 && back[0].1 && back[0].0.left() < end[0].0.left(), "{look:?}: {back:?}");
        assert!((back[0].0.right() - end[0].0.left()).abs() < 1.5, "as wide as its letter: {back:?} {end:?}");
        // The keys go elsewhere: still there, in its place, but hollow.
        w.input_mut().focused = false;
        w.run_steps(3);
        assert_eq!(blocks(&w), [(back[0].0, false)], "{look:?}");
    }
}

const LIST: &str = "First **bold** end.\n\nSecond one.\n\n- alpha\n- beta `code` more\n    - deeper\n\n1. one\n2. two\n\n\
```\nlet a = 1;\nlet b = 2;\n```\n\n| A | B |\n|---|---|\n| c1 | c2 |\n\nLast line.";

/// The conversation with these answers, in a window of its own.
fn talk(answers: &[&str], look: crate::theme::Look) -> (tempfile::TempDir, Harness<'static, Window>) {
    let (dir, [one]) = folders(["one"]);
    let start = Start { look, ..no_claude() };
    let make = move |cc: &mut eframe::CreationContext<'_>| {
        Window::new(&cc.egui_ctx, start, Restart::Nothing, Kept::default(), vec![one])
    };
    // Fast enough for two clicks in a row.
    let mut w = Harness::builder().with_size([1200.0, 800.0]).with_step_dt(0.05).build_eframe(make);
    w.run_steps(12);
    w.state_mut().chat = Chat::default();
    w.state_mut().chat.items = answers.iter().map(|a| Item::Text((*a).to_owned())).collect();
    w.run_steps(12);
    (dir, w)
}

fn drag(w: &mut Harness<'static, Window>, from: egui::Pos2, to: egui::Pos2) {
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    w.event(egui::Event::PointerMoved(from));
    w.run_steps(2);
    w.event(press(from, true));
    w.run_steps(2);
    w.event(egui::Event::PointerMoved(from.lerp(to, 0.5)));
    w.run_steps(2);
    w.event(egui::Event::PointerMoved(to));
    w.run_steps(2);
    w.event(press(to, false));
    w.run_steps(2);
}

fn copied(w: &mut Harness<'static, Window>) -> Option<String> {
    w.event(egui::Event::Copy);
    w.step();
    let all = &w.output().platform_output.commands;
    all.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None })
}

#[test]
fn a_drag_beside_the_text_copies_points_numbers_code_and_tables() {
    for look in [crate::theme::Look::Jarvis, crate::theme::Look::Terminal] {
        let (_dir, mut w) = talk(&[LIST], look);
        let (first, last) = (w.get_by_label("First ").rect(), w.get_by_label("Last line.").rect());
        // From the free margin left of it to far right of the last line.
        drag(&mut w, first.left_top() + egui::vec2(-12.0, 3.0), last.right_center() + egui::vec2(200.0, 0.0));
        let text = copied(&mut w).unwrap();
        assert!(text.contains("more\n    • deeper"), "{look:?}: {text}");
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let wanted = ["First bold end.", "Second one.", "• alpha", "• beta code more", "• deeper", "1. one", "2. two"];
        assert_eq!(lines[..7], wanted, "{look:?}");
        assert_eq!(lines[7..], ["let a = 1;", "let b = 2;", "A\tB", "c1\tc2", "Last line."], "{look:?}");

        // Backwards, from right of a short line to left of the one above.
        let (alpha, beta) = (w.get_by_label("alpha").rect(), w.get_by_label("beta ").rect());
        drag(&mut w, beta.center() + egui::vec2(500.0, 0.0), alpha.left_center() - egui::vec2(60.0, 0.0));
        assert_eq!(copied(&mut w).unwrap(), "• alpha\n• beta code more", "{look:?}");

        // A click alone selects nothing, and a drag that begins in the code goes on outside it.
        drag(&mut w, alpha.center(), alpha.center());
        assert_eq!(copied(&mut w), None, "{look:?}");
        let mut fields = w.get_all_by_role(egui::Role::MultilineTextInput);
        let code = fields.find(|f| f.value().is_some_and(|v| v.starts_with("let a"))).unwrap().rect();
        drop(fields);
        drag(&mut w, code.left_top() + egui::vec2(5.0, 8.0), last.right_center() + egui::vec2(50.0, 0.0));
        let text = copied(&mut w).unwrap();
        assert!(text.starts_with("let a = 1;\nlet b = 2;") && text.ends_with("Last line."), "{look:?}: {text}");
    }
}

#[test]
fn a_selection_goes_on_while_the_conversation_scrolls() {
    let all: Vec<String> = (0..120).map(|n| format!("Answer {n} says something.")).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let (_dir, mut w) = talk(&all, crate::theme::Look::Jarvis);
    let last = w.get_by_label("Answer 119 says something.").rect();
    let from = last.right_center() + egui::vec2(100.0, 0.0);
    // Held above the upper edge until the first is there.
    w.event(egui::Event::PointerMoved(from));
    w.run_steps(2);
    let button = |pos, pressed| {
        let button = egui::PointerButton::Primary;
        egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE }
    };
    w.event(button(from, true));
    w.run_steps(2);
    let up = egui::pos2(last.left() - 5.0, 1.0);
    w.event(egui::Event::PointerMoved(up));
    for _ in 0..2000 {
        w.step();
        if w.query_by_label("Answer 0 says something.").is_some() {
            break;
        }
    }
    w.run_steps(30);
    w.event(button(up, false));
    w.run_steps(3);
    assert_eq!(copied(&mut w).unwrap(), all.join("\n\n"));
}

#[test]
fn the_conversation_stands_still_while_text_is_selected_and_it_is_copied() {
    let button = |pos, pressed| {
        let button = egui::PointerButton::Primary;
        egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE }
    };
    let taken = |w: &Harness<'static, Window>| {
        let all = &w.output().platform_output.commands;
        all.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None })
    };
    for on in [true, false] {
        let all: Vec<String> = (0..60).map(|n| format!("Answer {n} says something.")).collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let (_dir, mut w) = talk(&all, crate::theme::Look::Jarvis);
        if !on {
            w.state_mut().pane.settings = true;
            // All of the page is in view.
            w.set_size(egui::vec2(1200.0, 1400.0));
            w.run_steps(12);
            group(&mut w, "Conversations");
            w.get_by_label("Hold the conversation still while you select text").click();
            w.run_steps(2);
            w.get_by_label("Copy selected text by itself").click();
            w.run_steps(2);
            w.state_mut().pane.settings = false;
            w.set_size(egui::vec2(1200.0, 800.0));
            w.run_steps(12);
        }
        let mut kept = Saved::default();
        eframe::App::save(w.state_mut(), &mut kept);
        assert_eq!([&kept.0["hold_still"], &kept.0["copy_selected"]], [&on.to_string(); 2]);

        // Claude writes while the last but one is being selected, also the answer it is in.
        w.state_mut().chat.live_text = "Written now, a first line.".into();
        w.run_steps(6);
        let place = |w: &Harness<'static, Window>| w.query_by_label("Answer 59 says something.").map(|n| n.rect());
        let line = place(&w).unwrap();
        let end = w.get_by_label("Written now, a first line.").rect();
        w.event(egui::Event::PointerMoved(line.left_center() - egui::vec2(8.0, 0.0)));
        w.run_steps(2);
        w.event(button(line.left_center() - egui::vec2(8.0, 0.0), true));
        w.run_steps(2);
        w.event(egui::Event::PointerMoved(end.right_center() + egui::vec2(30.0, 0.0)));
        w.run_steps(2);
        for n in 0..8 {
            w.state_mut().chat.live_text += &format!("\n\nLine {n} more.");
            w.run_steps(2);
        }
        assert_eq!(place(&w).is_some_and(|r| (r.top() - line.top()).abs() < 1.0), on, "it stands still");
        // The answer is done.
        let text = std::mem::take(&mut w.state_mut().chat.live_text);
        w.state_mut().chat.items.push(Item::Text(text));
        w.run_steps(4);
        assert!(w.query_by_label_contains("to clipboard").is_none(), "nothing copied yet");
        assert!(!on || taken(&w).is_none(), "not before the mouse is let go");
        w.event(button(end.right_center() + egui::vec2(30.0, 0.0), false));
        w.step();
        let copy = taken(&w);
        if on {
            assert_eq!(copy.unwrap(), "Answer 59 says something.\n\nWritten now, a first line.");
        } else {
            assert_eq!(copy, None);
        }
        w.run_steps(12);
        let said = w.query_by_label("copied 53 chars to clipboard").is_some();
        assert_eq!(said, on, "it says so");
        assert!(w.query_by_label("Line 7 more.").is_some(), "it follows again");
        assert!(w.query_by_label("Latest").is_none());

        // A click that shook a little copies nothing.
        let at = w.get_by_label("Line 7 more.").rect().center();
        w.run_steps(20);
        w.event(egui::Event::PointerMoved(at));
        w.event(button(at, true));
        w.step();
        w.event(egui::Event::PointerMoved(at + egui::vec2(5.0, 0.0)));
        w.step();
        w.event(button(at + egui::vec2(5.0, 0.0), false));
        w.step();
        assert_eq!(taken(&w), None);
    }
}

#[test]
fn two_clicks_take_the_word_and_three_the_paragraph() {
    let (_dir, mut w) = talk(&["Some **bold** words here.\n\nAnother."], crate::theme::Look::Jarvis);
    let word = w.get_by_label("bold").rect().center();
    let mut click = |times: usize| {
        for _ in 0..times {
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                w.event(egui::Event::PointerMoved(word));
                w.event(egui::Event::PointerButton { pos: word, button, pressed, modifiers: egui::Modifiers::NONE });
                w.step();
            }
        }
        let text = copied(&mut w);
        w.run_steps(60);
        text
    };
    assert_eq!(click(2).unwrap(), "bold");
    assert_eq!(click(3).unwrap(), "Some bold words here.");
}

#[test]
fn questions_come_as_prompts_and_those_that_can_wait_together() {
    let used = json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{}}});
    let later = |q: &str| json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":format!("On it.\n**ASK LATER: {q}**")}]}});
    // AC-AutoPilot keeps them as TODOs instead, in a test of its own.
    for mode in [Mode::Off, Mode::Compact, Mode::Run] {
        let mut chat = auto(mode);
        chat.auto.news();
        let sent = reply(&mut chat, 1000, false, "Built.\n\nShould I push it?");
        if mode == Mode::Off {
            assert_eq!(sent, None);
            happens(&mut chat, &later("Red or blue?"));
            assert_eq!(reply(&mut chat, 1000, false, "Done."), None);
            continue;
        }
        assert!(sent.unwrap().contains("asks the user something in its text"), "{mode:?}");
        let again = reply(&mut chat, 1000, false, "Should I push it?");
        assert!(again.is_none_or(|t| !t.contains("in its text")), "{mode:?}: only once");
        chat.auto.news(); // what it is told once its size is known
        // Asked with the tool, the words around it do not matter.
        chat.auto.spoken();
        happens(&mut chat, &used);
        chat.asks.clear();
        let after = reply(&mut chat, 1000, false, "What else would you like?");
        assert!(after.is_none_or(|t| !t.contains("in its text")), "{mode:?}: asked with the tool");

        // The owner is away: a mode that keeps working does so, and asks when it is done.
        for q in ["Red or blue?", "Which port?", "Red or blue?"] {
            assert_eq!(happens(&mut chat, &later(q)), None);
        }
        chat.auto = Auto::read(&chat.auto.written());
        if mode.runs() {
            assert!(reply(&mut chat, 1000, true, "Step done.").unwrap().contains("Go on"), "{mode:?}");
        }
        let sent = reply(&mut chat, 1000, false, "All done.\nAUTO-RUN DONE").unwrap();
        assert!(sent.ends_with("The questions:\n- Red or blue?\n- Which port?"), "{mode:?}: {sent}");
        assert_eq!(reply(&mut chat, 1000, false, "All done.\nAUTO-RUN DONE"), None, "{mode:?}: asked once");
        // The owner is here: at the end of the turn.
        happens(&mut chat, &later("Now?"));
        chat.auto.spoken();
        assert!(reply(&mut chat, 1000, false, "Ok.").unwrap().contains("- Now?"), "{mode:?}");
    }
    for text in [
        "Which one?",
        "Two things:\n1. Red or blue?\n2. Which **port?**\n\nTell me.",
        "Push it? I would.\nAUTO-RUN WAITING",
    ] {
        assert!(autorun::asks_in_text(text), "{text}");
    }
    for text in [
        "Done.",
        "Why did it fail? The port was taken.\n\nFixed.",
        "It runs `a ? b : c?` now.",
        "```\nok?\n```",
        "See x.com/?a=b now.",
        "ASK LATER: red?",
    ] {
        assert!(!autorun::asks_in_text(text), "{text}");
    }
}

/// What Claude asks with the tool, as it comes from it.
fn asks_with_tool(id: &str, question: &str) -> serde_json::Value {
    let options = json!([{"label":"Red","description":"as\nbefore"},{"label":"Blue"}]);
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion",
        "input":{"questions":[{"question":question,"options":options}]}}})
}

fn runs_in_background(ids: &[&str]) -> serde_json::Value {
    let tasks: Vec<_> = ids.iter().map(|k| json!({"task_id": k, "task_type": "local_bash"})).collect();
    json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks})
}

/// Auto-Run, told of it, with the setting on and nobody at the PC.
fn left_alone() -> Chat {
    let mut chat = auto(Mode::Run);
    (chat.auto.park, chat.auto.away) = (Park::Away, Some(true));
    chat.auto.news();
    chat.auto.tokens = Some(1000);
    chat.auto.news();
    chat
}

#[test]
fn a_question_does_not_hold_up_the_work_while_the_owner_is_away() {
    const KEPT: &str = "Red or blue? (Options: Red: as before | Blue)";
    let mut chat = left_alone();
    let sent = happens(&mut chat, &asks_with_tool("a", "Red or blue?")).unwrap();
    assert!(sent.contains("No answer is not a yes") && sent.contains("Take other open work"), "{sent}");
    assert!(chat.asks.is_empty() && !chat.needs_owner());
    assert_eq!(chat.auto.saved(), [KEPT]);
    assert!(notes(&chat).iter().any(|n| n.contains("You are away")));
    // It works on, and stops: is there more?
    assert!(reply(&mut chat, 1000, true, "A step.").unwrap().contains("Go on with the next step"));
    chat.auto.sent_on_before(3600);
    let sent = reply(&mut chat, 1000, true, "The other work is done.\nAUTO-RUN DONE").unwrap();
    assert!(sent.contains("Take other open work"), "{sent}");
    // Its own build still runs: an open question would keep the news of it from Claude.
    happens(&mut chat, &runs_in_background(&["build"]));
    let nothing = "No more.\nAUTO-RUN WAITING, NOTHING LEFT";
    assert_eq!(reply(&mut chat, 1000, false, nothing), None);
    assert_eq!(chat.auto.saved(), [KEPT], "still kept");
    happens(&mut chat, &runs_in_background(&[]));
    // Nothing left and nothing runs: now they are asked, and shown.
    let mut again = Auto::read(&chat.auto.written());
    again.away = Some(true);
    chat.auto = again;
    let sent = reply(&mut chat, 1000, false, nothing).unwrap();
    assert!(sent.contains("Now is the time") && sent.ends_with(KEPT), "{sent}");
    assert_eq!(happens(&mut chat, &asks_with_tool("b", "Red or blue?")), None);
    assert!(chat.asks.len() == 1 && chat.needs_owner(), "it waits for the owner");
}

#[test]
fn parked_questions_never_go_round_in_circles() {
    // Asked again in the same words: it reaches the owner, once.
    let mut chat = left_alone();
    assert!(happens(&mut chat, &asks_with_tool("a", "Red or blue?")).is_some());
    assert_eq!(happens(&mut chat, &asks_with_tool("b", "Red or blue?")), None);
    assert!(chat.asks.len() == 1 && chat.auto.saved().is_empty());
    // It only looked for other work and stopped at once, without the word for it.
    let mut chat = left_alone();
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Wide?"}]}});
    happens(&mut chat, &later);
    assert!(reply(&mut chat, 1000, true, "AUTO-RUN DONE").unwrap().contains("Take other open work"));
    assert!(reply(&mut chat, 1000, true, "AUTO-RUN DONE").unwrap().ends_with("- Wide?"));
    // At the limit it compacts first and keeps the question.
    let mut chat = left_alone();
    happens(&mut chat, &later);
    chat.auto.wanted = 100_000;
    reply(&mut chat, 100_000, true, "ok");
    assert!(happens(&mut chat, &json!({"type":"result","result":"AUTO-RUN DONE"})).unwrap().starts_with("/compact"));
    assert_eq!(chat.auto.saved(), ["Wide?"]);
    // To wrap up is offered twice: the second one waits too.
    let mut chat = left_alone();
    assert!(happens(&mut chat, &asks_with_tool("a", "Should I wrap up?")).unwrap().contains("goes on right here"));
    assert!(happens(&mut chat, &asks_with_tool("b", "Should I wrap up?")).unwrap().contains("Take other open work"));
}

#[test]
fn questions_come_at_once_if_the_owner_is_there_or_did_not_choose_to_park_them() {
    for (park, away, mode) in
        [(Park::Off, true, Mode::Run), (Park::Away, false, Mode::Run), (Park::Always, true, Mode::Compact)]
    {
        let mut chat = left_alone();
        (chat.auto.park, chat.auto.away, chat.auto.mode) = (park, Some(away), mode);
        assert_eq!(happens(&mut chat, &asks_with_tool("a", "Red or blue?")), None, "{park:?} {away} {mode:?}");
        assert_eq!(chat.asks.len(), 1);
    }
    assert_eq!(Auto::default().park, Park::Off, "off until it is chosen");
}

#[test]
fn a_conversation_that_has_stopped_takes_other_work_while_the_owner_is_away() {
    let sends_on = |sent: Option<String>| sent.is_some_and(|t| t.contains("Take other open work"));
    for end in ["Please try it.\nAUTO-RUN WAITING", "All done.\nAUTO-RUN DONE"] {
        // It stops while the owner is away.
        let mut chat = left_alone();
        assert!(sends_on(reply(&mut chat, 1000, false, end)), "{end}");
        assert_eq!(reply(&mut chat, 1000, false, &format!("{end}, NOTHING LEFT")), None);
        chat.busy = false;
        assert!(chat.owner_left().is_none(), "nothing left: it is not asked again and again");
        // It had stopped before the owner went away.
        let mut chat = left_alone();
        chat.auto.away = Some(false);
        assert_eq!(reply(&mut chat, 1000, false, end), None);
        chat.busy = false;
        assert!(chat.auto.rests() && chat.owner_left().is_none(), "the owner is there");
        chat.auto = Auto::read(&chat.auto.written());
        chat.auto.away = Some(true);
        chat.busy = true;
        assert!(chat.owner_left().is_none(), "at work");
        chat.busy = false;
        let Some(Do::Send(text)) = chat.owner_left() else { panic!("{end}") };
        assert!(sends_on(Some(text)) && chat.busy && !chat.auto.rests());
        // It only looked, and stopped at once.
        assert_eq!(reply(&mut chat, 1000, true, end), None);
        chat.busy = false;
        assert!(chat.owner_left().is_none());
    }
    // Not where it was not chosen, does not keep working, or was stopped by the owner.
    for (park, mode) in [(Park::Off, Mode::Run), (Park::Away, Mode::Compact), (Park::Always, Mode::Compact)] {
        let mut chat = left_alone();
        (chat.auto.park, chat.auto.mode) = (park, mode);
        assert!(!sends_on(reply(&mut chat, 1000, false, "AUTO-RUN DONE")), "{park:?} {mode:?}");
        chat.busy = false;
        assert!(chat.owner_left().is_none());
    }
    let mut chat = left_alone();
    happens(&mut chat, &json!({"type":"result","terminal_reason":"aborted_streaming","result":"AUTO-RUN DONE"}));
    chat.busy = false;
    assert!(chat.owner_left().is_none());
}

#[test]
fn a_claude_that_waits_for_its_turn_is_sent_to_other_work_once() {
    let waits = |id: &str, about: &str| {
        let task = json!({"task_id": id, "task_type": "local_bash", "description": about});
        json!({"type":"system","subtype":"background_tasks_changed","tasks":[task]})
    };
    let sent_to =
        |sent: Option<String>| sent.is_some_and(|t| t.contains("wait for your turn") && t.contains("notes file"));
    for (park, end) in [
        (Park::Off, "It waits.\nAUTO-RUN DONE"),
        (Park::Always, "It waits.\nAUTO-RUN WAITING"),
        (Park::Off, "It waits."),
    ] {
        let mut chat = left_alone();
        chat.auto.park = park;
        happens(&mut chat, &waits("a", crate::turns::MEANWHILE));
        assert!(sent_to(reply(&mut chat, 1000, true, end)), "{park:?} {end}");
        chat.auto = Auto::read(&chat.auto.written());
        chat.auto.away = Some(true);
        assert!(!sent_to(reply(&mut chat, 1000, true, end)), "once for each wait");
        assert_eq!(reply(&mut chat, 1000, true, "No more.\nNOTHING LEFT"), None);
        happens(&mut chat, &waits("b", crate::turns::MEANWHILE));
        assert!(sent_to(reply(&mut chat, 1000, true, end)), "the next wait");
    }
    // Not without the setting, nor where it does not keep working by itself.
    for (mode, about) in [(Mode::Run, crate::turns::WAITING), (Mode::Compact, crate::turns::MEANWHILE)] {
        let mut chat = left_alone();
        (chat.auto.park, chat.auto.mode) = (Park::Off, mode);
        happens(&mut chat, &waits("a", about));
        assert!(!sent_to(reply(&mut chat, 1000, true, "AUTO-RUN DONE")), "{mode:?}");
    }
}

#[test]
fn parked_questions_are_asked_when_the_owner_is_back() {
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Wide?"}]}});
    let nothing = "AUTO-RUN WAITING, NOTHING LEFT";
    for mode in [Mode::Compact, Mode::Run] {
        let mut chat = left_alone();
        chat.auto.mode = mode;
        chat.auto.news();
        assert!(chat.owner_is_back().is_none(), "nothing waits");
        happens(&mut chat, &later);
        happens(&mut chat, &runs_in_background(&["build"]));
        assert_eq!(reply(&mut chat, 1000, false, nothing), None, "{mode:?}");
        let Some(Do::Send(text)) = chat.owner_is_back() else { panic!("{mode:?}") };
        assert!(text.ends_with("- Wide?") && chat.busy && chat.owner_is_back().is_none(), "{text}");
    }
    // A timer of Claude's own keeps an open question away too.
    let mut chat = left_alone();
    happens(&mut chat, &later);
    chat.timers.answered("CronCreate", &json!({"cron":"* * * * *","prompt":"p"}), &json!({"id":"a","recurring":true}));
    assert_eq!(reply(&mut chat, 1000, false, nothing), None);
    // Back in the middle of a turn: asked at its end.
    chat.busy = true;
    assert!(chat.owner_is_back().is_none());
    chat.auto.away = Some(false);
    assert!(reply(&mut chat, 1000, false, "A step.").unwrap().ends_with("- Wide?"));
}

#[test]
fn a_conversation_opened_again_still_has_its_parked_questions() {
    let mut chat = left_alone();
    let told = happens(&mut chat, &asks_with_tool("a", "Red or blue?")).unwrap();
    let Some((_, told)) = told.split_once("Reply(\"") else { panic!("{told}") };
    let told = told.replace("\\n", "\n");
    let told = told.split("\", ").next().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.jsonl");
    std::fs::write(&file, json!({"type":"user","message":{"role":"user","content":told}}).to_string()).unwrap();
    assert_eq!(history::load(&file).unwrap().auto.saved(), chat.auto.saved());
}

#[test]
fn direct3d_is_chosen_in_the_settings_for_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    assert!(!store.direct3d() && !Store(None).direct3d(), "OpenGL until it is chosen");
    let mut w = window(Start { store: store.clone(), ..no_claude() });
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    for on in [true, false] {
        w.get_by_label("Draw with Direct3D 12 instead of OpenGL").scroll_to_me();
        w.run_steps(12);
        w.get_by_label("Draw with Direct3D 12 instead of OpenGL").click();
        w.run_steps(12);
        assert_eq!(store.direct3d(), on);
    }
}

#[test]
fn parking_questions_is_chosen_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { store: store.clone(), ..no_claude() });
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Working by itself");
    let (role, label) = (egui::accesskit::Role::ComboBox, "Park questions");
    w.get_by_role_and_label(role, label).scroll_to_me();
    w.run_steps(12);
    w.get_by_role_and_label(role, label).click();
    w.run_steps(12);
    w.get_all_by_label("Always").last().unwrap().click();
    w.run_steps(12);
    assert_eq!(store.defaults().unwrap().park, Some(Park::Always));
    assert_eq!(w.state().chat.auto.park, Park::Always, "at once, also in open conversations");
    // As it was written before there were three.
    for (old, park) in [(json!(true), Park::Away), (json!(false), Park::Off)] {
        assert_eq!((Park::read(&old), park.written()), (Some(park), old));
    }
}

#[test]
fn one_test_at_a_time_is_switched_on_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { store: store.clone(), ..no_claude() });
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Checks");
    w.get_by_label("CHECKS  ·  all on");
    assert!(w.query_by_label("Tests and builds").is_none());
    let (role, label) = (egui::accesskit::Role::ComboBox, "One test at a time");
    w.get_by_role_and_label(role, label).scroll_to_me();
    w.run_steps(12);
    w.get_by_role_and_label(role, label).click();
    w.run_steps(12);
    w.get_all_by_label("On").last().unwrap().click();
    w.run_steps(12);
    assert_eq!(store.defaults().unwrap().checks.turns, Some(true));
    assert!(w.query_by_label("CHECKS  ·  all on  ·  takes turns").is_some());
    assert!(w.query_all_by_label("Tests and builds").count() > 0, "the field comes with it");
}

#[test]
fn questions_always_wait_for_the_click_if_the_owner_wants_that() {
    let sends_on =
        |sent: Option<String>| sent.is_some_and(|t| t.contains("Take other open work") && t.contains("notes file"));
    let there = || {
        let mut chat = left_alone();
        (chat.auto.park, chat.auto.away) = (Park::Always, Some(false));
        chat
    };
    // Also in the same words, and with the owner at the window.
    let mut chat = there();
    for id in ["a", "b"] {
        assert!(sends_on(happens(&mut chat, &asks_with_tool(id, "Red or blue?"))));
        assert!(chat.asks.is_empty() && chat.auto.saved().len() == 1 && !chat.needs_owner());
    }
    assert!(
        notes(&chat).iter().any(|n| n.contains("Ask me now"))
            && !notes(&chat).iter().any(|n| n.contains("You are away"))
    );
    // It stops, soon or late: other work, but not without end.
    for _ in 0..3 {
        assert!(sends_on(reply(&mut chat, 1000, true, "A short job.\nAUTO-RUN DONE")));
    }
    chat.auto.sent_on_before(3600);
    assert!(sends_on(reply(&mut chat, 1000, true, "A long one.\nAUTO-RUN WAITING")));
    for _ in 0..3 {
        assert!(sends_on(reply(&mut chat, 1000, true, "AUTO-RUN DONE")));
    }
    assert_eq!(reply(&mut chat, 1000, true, "AUTO-RUN DONE"), None);
    // Nothing left: the tab calls, but nothing opens by itself.
    let mut chat = there();
    happens(&mut chat, &asks_with_tool("a", "Red or blue?"));
    assert_eq!(reply(&mut chat, 1000, false, "AUTO-RUN DONE, NOTHING LEFT"), None);
    chat.busy = false;
    assert!(chat.needs_owner() && chat.owner_is_back().is_none() && chat.owner_left().is_none());
    // Asked for, the same question reaches the owner.
    let mut chat = there();
    happens(&mut chat, &asks_with_tool("a", "Red or blue?"));
    assert!(chat.auto.ask_now().unwrap().contains("Red or blue?"));
    assert_eq!(happens(&mut chat, &asks_with_tool("b", "Red or blue?")), None);
    assert_eq!(chat.asks.len(), 1);
    // It had stopped before this was chosen, and the app was started again beside an older keeper.
    let mut chat = left_alone();
    chat.auto.away = Some(false);
    assert_eq!(reply(&mut chat, 1000, false, "AUTO-RUN WAITING"), None);
    let mut old = chat.auto.written();
    old.as_object_mut().unwrap().remove("rests");
    chat.auto = Auto::back(&json!({"auto": old, "questions": chat.auto.beside()}));
    chat.auto.park = Park::Always;
    chat.busy = false;
    assert!(matches!(chat.owner_left(), Some(Do::Send(text)) if sends_on(Some(text.clone()))));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_parked_window_that_has_stopped_finds_other_work() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("TODO.md"), "- [ ] Create two.txt containing 2. Needs no answer.\n").unwrap();
    let say = "Create one.txt containing 1 and nothing else for now, then end your reply with the line AUTO-RUN DONE.";
    let mut start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Read,Write,Edit,Glob") };
    start.defaults.auto = Some(Mode::Run);
    start.defaults.park = Some(Park::Away);
    let mut w = window(start);
    w.state_mut().chat.auto.away = Some(false);
    wait(&mut w, |a| !a.chat.busy && a.chat.auto.rests());
    assert!(dir.path().join("one.txt").exists() && !dir.path().join("two.txt").exists());
    w.state_mut().chat.auto.away = Some(true);
    wait(&mut w, |a| a.chat.busy);
    wait(&mut w, |a| !a.chat.busy);
    let chat = &w.state().chat;
    println!("{:#?}", texts(chat));
    assert!(dir.path().join("two.txt").exists() && !chat.auto.rests());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_question_waits_for_the_click() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("TODO.md"), "- [ ] Create two.txt containing 2. Needs no answer.\n").unwrap();
    let say = "First ask me with the AskUserQuestion tool whether the title in one.txt should be Red or Blue, and write one.txt \
               only after my answer. The other open work is in TODO.md.";
    let mut start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Read,Write,Edit,AskUserQuestion") };
    start.defaults.auto = Some(Mode::Run);
    start.defaults.park = Some(Park::Always);
    let mut w = window(start);
    w.state_mut().chat.auto.away = Some(false);
    wait(&mut w, |a| !a.chat.busy && a.chat.needs_owner());
    let chat = &w.state().chat;
    println!("{:#?}\n{:#?}", texts(chat), notes(chat));
    assert!(chat.asks.is_empty() && !chat.auto.saved().is_empty(), "it waits in the list");
    assert!(dir.path().join("two.txt").exists() && !dir.path().join("one.txt").exists());
    w.get_by_label("Ask me when idle").click();
    wait(&mut w, |a| !a.chat.asks.is_empty());
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_parked_question_lets_claude_do_its_other_work() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("TODO.md"), "- [ ] Create two.txt containing 2. Needs no answer.\n").unwrap();
    let say = "First ask me with the AskUserQuestion tool whether the title in one.txt should be Red or Blue, and write one.txt \
               only after my answer. The other open work is in TODO.md.";
    let mut start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Read,Write,Edit,AskUserQuestion") };
    start.defaults.auto = Some(Mode::Run);
    start.defaults.park = Some(Park::Away);
    let mut w = window(start);
    w.state_mut().chat.auto.away = Some(true);
    wait(&mut w, |a| !a.chat.asks.is_empty());
    let chat = &w.state().chat;
    println!("{:#?}\n{:#?}", texts(chat), notes(chat));
    assert!(notes(chat).iter().any(|n| n.contains("You are away")), "it was parked first");
    assert!(dir.path().join("two.txt").exists(), "the other work is done before the question is shown");
    assert!(!dir.path().join("one.txt").exists(), "no answer is not a yes");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn a_conversation_opened_again_keeps_only_the_questions_not_asked_yet() {
    let says = |text: &str| json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":text}]}});
    let mut live = auto(Mode::Compact);
    let first = says("On it.\nASK LATER: Red or blue?\nASK LATER: Which port?");
    happens(&mut live, &first);
    let asked = live.auto.ask_now().unwrap();
    let lines = [
        first.to_string(),
        json!({"type":"user","message":{"role":"user","content":asked}}).to_string(),
        says("Red it is.\nASK LATER: Wide or narrow?").to_string(),
    ];
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.jsonl");
    std::fs::write(&file, lines[..1].join("\n")).unwrap();
    assert_eq!(
        history::load(&file).unwrap().auto.saved(),
        ["Red or blue?", "Which port?"],
        "closed before they were asked"
    );
    std::fs::write(&file, lines.join("\n")).unwrap();
    assert_eq!(history::load(&file).unwrap().auto.saved(), ["Wide or narrow?"]);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_questions_come_as_prompts() {
    let asked =
        |a: &App| a.chat.asks.iter().find(|a| a.tool == "AskUserQuestion").map(|a| a.input["questions"].clone());
    let dir = tempfile::tempdir().unwrap();
    let say = "Reply with only this text and use no tool: The page is ready. Should its title be red or blue?";
    let start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Read,AskUserQuestion") };
    let mut w = window(start);
    wait(&mut w, |a| asked(a).is_some() || !a.chat.busy);
    println!("{:#?}\n{:?}", asked(w.state()), texts(&w.state().chat));
    assert!(asked(w.state()).is_some(), "sent back, it asks with the tool");

    let dir = tempfile::tempdir().unwrap();
    let say = "Reply with only these three lines and use no tool:\nASK LATER: Should the title be red or blue?\n\
        ASK LATER: Should the page be wide or narrow?\nThe page is ready.";
    let start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Read,AskUserQuestion") };
    let mut w = window(start);
    wait(&mut w, |a| asked(a).is_some() || !a.chat.busy);
    println!("{:#?}\n{:?}", asked(w.state()), texts(&w.state().chat));
    assert_eq!(asked(w.state()).unwrap().as_array().unwrap().len(), 2, "both in one prompt");
}

#[test]
fn cutting_in_the_message_field_takes_its_text_not_the_selected_conversation() {
    let (_dir, mut w) = talk(&["An answer of Claude."], crate::theme::Look::Jarvis);
    let answer = w.get_by_label("An answer of Claude.").rect();
    for event in [egui::Event::Copy, egui::Event::Cut] {
        drag(&mut w, answer.left_center(), answer.right_center() + egui::vec2(50.0, 0.0));
        assert_eq!(copied(&mut w).unwrap(), "An answer of Claude.");
        // By the keyboard, so nothing was clicked that ends the selection above.
        w.state_mut().write("");
        w.run_steps(3);
        w.event(egui::Event::Text("my words".into()));
        w.run_steps(2);
        w.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        w.run_steps(2);
        w.event(event);
        w.step();
        let all: Vec<String> = w
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None })
            .collect();
        assert_eq!(all.last().map(String::as_str), Some("my words"), "{all:?}");
        w.state_mut().input.clear();
        w.run_steps(2);
    }
}

#[test]
fn typing_on_in_a_long_message_shows_the_cursor() {
    let (_dir, mut w) = talk(&[], crate::theme::Look::Terminal);
    w.state_mut().write("");
    w.run_steps(3);
    w.event(egui::Event::Text((0..40).map(|n| format!("line {n}\n")).collect::<String>() + "end"));
    w.run_steps(12);
    w.event(egui::Event::Text("!".into()));
    w.run_steps(12);
    let color = crate::theme::text();
    let seen = w.output().shapes.iter().any(|s| match &s.shape {
        egui::Shape::Rect(r) => {
            r.fill == color
                && r.rect.width() < 14.0
                && r.rect.height() > 12.0
                && s.clip_rect.contains_rect(r.rect.shrink(1.0))
        }
        _ => false,
    });
    assert!(seen, "the cursor at the end of a long message is in sight");
}

/// How long one picture of a long conversation takes. Only by hand: `--ignored`, `--nocapture`.
#[test]
#[ignore]
fn measure_drawing_a_long_conversation() {
    let all: Vec<&str> = vec![LIST; 400];
    let (_dir, mut w) = talk(&all, crate::theme::Look::Jarvis);
    let time = |w: &mut Harness<'static, Window>, what: &str| {
        let start = Instant::now();
        for n in 0..100 {
            w.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Wheel,
                delta: egui::vec2(0.0, 60.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            });
            if n == 0 {
                w.event(egui::Event::PointerMoved(egui::pos2(700.0, 300.0)));
            }
            w.step();
        }
        println!("{what}: {:.2} ms", start.elapsed().as_secs_f64() * 10.0);
    };
    time(&mut w, "scrolling");
    drag(&mut w, egui::pos2(700.0, 200.0), egui::pos2(900.0, 500.0));
    time(&mut w, "scrolling with a selection");
}

#[test]
fn a_conversation_in_the_background_that_asks_shows_on_the_tab() {
    let (_dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    let ask = json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion",
        "input":{"questions":[{"question":"Red or blue?","options":[]}]}}});
    let mut asks = Chat::default();
    asks.apply(Event::parse(&ask.to_string()));
    assert!(w.state().sign() != Sign::Asks);
    w.state_mut().parked.push(crate::parked::Parked { generation: 900, chat: asks, ..Default::default() });
    assert!(w.state().sign() == Sign::Asks);
}

#[test]
fn saved_questions_are_counted_and_answered_at_a_click() {
    let (_dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    assert!(w.query_by_label("Ask me now").is_none());
    for q in ["Wide or narrow?", "Which port?"] {
        let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":format!("ASK LATER: {q}")}]}});
        w.state_mut().chat.apply(Event::parse(&later.to_string()));
    }
    w.run_steps(12);
    w.get_by_label("2 questions for later");
    w.get_by_label("Ask me now");
    let text = w.state_mut().chat.auto.ask_now().unwrap();
    assert!(text.ends_with("- Wide or narrow?\n- Which port?"), "{text}");
    w.run_steps(12);
    assert!(w.query_by_label("Ask me now").is_none());
}

#[test]
fn saved_questions_are_asked_once_claude_is_idle_if_the_owner_wants_that() {
    let later = |q: &str| json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":format!("ASK LATER: {q}")}]}});
    let asks = |chat: &mut Chat| match chat.idle_asks() {
        Some(Do::Send(text)) => Some(text),
        _ => None,
    };
    let mut chat = left_alone();
    (chat.auto.park, chat.auto.away) = (Park::Always, Some(false));
    happens(&mut chat, &later("Red?"));
    chat.busy = false;
    chat.auto.idle_before(60);
    assert_eq!(asks(&mut chat), None, "not without the click");
    chat.auto.ask_when_idle(true);
    // It counts from the moment nothing goes on.
    chat.busy = true;
    assert_eq!(asks(&mut chat), None);
    chat.auto.idle_before(60);
    assert_eq!(asks(&mut chat), None, "at work");
    chat.busy = false;
    assert_eq!(asks(&mut chat), None, "just stopped");
    // One that comes after the click is asked with the others. All of it survives a restart, beside an older keeper too.
    happens(&mut chat, &later("Wide?"));
    let mut old = chat.auto.written();
    assert!(Auto::read(&old).asks_when_idle());
    old.as_object_mut().unwrap().remove("when_idle");
    chat.auto = Auto::back(&json!({"auto": old, "questions": chat.auto.beside()}));
    chat.busy = false;
    chat.auto.idle_before(11);
    let text = asks(&mut chat).unwrap();
    assert!(text.ends_with("- Red?\n- Wide?") && chat.busy, "{text}");
    // Once only.
    happens(&mut chat, &later("Which port?"));
    chat.busy = false;
    chat.auto.idle_before(60);
    assert!(!chat.auto.asks_when_idle() && asks(&mut chat).is_none());

    // Waiting for its turn in the queue is doing nothing, but what runs beside it counts.
    for (about, idle) in [(crate::turns::WAITING, true), (crate::turns::MEANWHILE, true), ("build", false)] {
        let mut chat = left_alone();
        chat.auto.park = Park::Always;
        happens(&mut chat, &later("Red?"));
        let task = |id: &str, about: &str| json!({"task_id":id,"task_type":"local_bash","description":about});
        let tasks = json!([task("a", crate::turns::MEANWHILE), task("b", about)]);
        happens(&mut chat, &json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}));
        assert_eq!(chat.tasks.len(), 2);
        chat.busy = true;
        chat.auto.ask_when_idle(true);
        chat.auto.idle_before(11);
        assert_eq!(asks(&mut chat), None, "still at work");
        chat.busy = false;
        assert_eq!(asks(&mut chat), None, "just stopped");
        chat.auto.idle_before(11);
        assert_eq!(asks(&mut chat).is_some(), idle, "{about}");
    }

    // Else the end of a turn asks, also while something still runs.
    for wanted in [false, true] {
        let mut chat = auto(Mode::Compact);
        happens(&mut chat, &later("Red?"));
        chat.auto.ask_when_idle(wanted);
        let sent = happens(&mut chat, &json!({"type":"result","terminal_reason":"completed","result":"Done."}));
        assert_eq!(sent.is_some_and(|t| t.contains("- Red?")), !wanted);
        assert_eq!(chat.auto.saved().len(), usize::from(wanted));
    }
}

#[test]
fn ask_me_when_idle_stays_pressed_until_claude_is_idle() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { exe: answering(dir.path()), cwd: dir.path().into(), ..Start::default() });
    w.state_mut().say("Hello".into());
    wait(&mut w, |a| !a.chat.busy && !texts(&a.chat).is_empty());
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Red?"}]}});
    w.state_mut().chat.apply(Event::parse(&later.to_string()));
    w.state_mut().chat.busy = true;
    w.run_steps(12);
    for on in [true, false, true] {
        w.get_by_label("Ask me when idle").click();
        w.run_steps(12);
        assert_eq!(w.state().chat.auto.asks_when_idle(), on);
    }
    assert!(!w.state().chat.auto.saved().is_empty());
    w.state_mut().chat.busy = false;
    w.run_steps(3);
    assert!(!w.state().chat.auto.saved().is_empty(), "it may be a gap between two steps");
    w.state_mut().chat.auto.idle_before(11);
    wait(&mut w, |a| {
        a.chat.auto.saved().is_empty() && !a.chat.busy && answers(&a.chat).contains(&"answer 2".to_owned())
    });
    // Idle already: at once.
    w.state_mut().chat.apply(Event::parse(&later.to_string().replace("Red", "Wide")));
    w.run_steps(12);
    w.get_by_label("Ask me when idle").click();
    w.run_steps(2);
    assert!(w.state().chat.auto.saved().is_empty());
    wait(&mut w, |a| !a.chat.busy);
    w.state_mut().session.take().unwrap().close(Duration::from_secs(5));
}

#[test]
fn a_saved_conversation_is_searched_for_what_was_said() {
    let dir = tempfile::tempdir().unwrap();
    let (cwd, file) = (dir.path().join("one"), dir.path().join("abc.jsonl"));
    std::fs::create_dir(&cwd).unwrap();
    let line = |v: serde_json::Value| v.to_string() + "\n";
    let said = |kind: &str, text: &str| {
        line(json!({"type":kind,"cwd":cwd,"uuid":"u","message":{"role":kind,"content":[{"type":"text","text":text}]}}))
    };
    let mut all = said("user", "Dig a TUNNEL out of the base");
    all += &said("assistant", "The path \"C:\\rock\\cave\" is wide.\nTwo tunnels, one Über-tunnel.");
    all += &line(
        json!({"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"helper word"}]}}),
    );
    all += &line(json!({"type":"user","message":{"content":[{"type":"tool_result","content":"output word"}]}}));
    all += &line(json!({"type":"user","isMeta":true,"message":{"content":"meta word"}}));
    std::fs::write(&file, all).unwrap();
    let (now, go) = (std::time::SystemTime::now(), std::sync::atomic::AtomicBool::new(false));
    let look = |text: &str, project: Option<&Path>| history::search(&file, now, text, project, &go);
    let hit = look("tunnel", None).unwrap();
    assert_eq!((hit.id.as_str(), hit.count, hit.cwd.as_path()), ("abc", 2, cwd.as_path()));
    assert_eq!(hit.title, "Dig a TUNNEL out of the base");
    assert_eq!((hit.hit.as_str(), hit.after.as_str()), ("tunnel", "."), "the last place");
    assert!(hit.before.starts_with('…') && hit.before.ends_with("one Über-"), "{}", hit.before);
    assert_eq!(look("über-TUNNEL", Some(&cwd)).unwrap().hit, "Über-tunnel");
    assert_eq!(look(r#""c:\rock\cave" is"#, None).unwrap().count, 1, "what JSON writes in another way");
    assert_eq!(look("wide.\nTwo", None).unwrap().hit, "wide. Two");
    for not in ["helper word", "output word", "meta word", "isSidechain", "tunnel vision"] {
        assert_eq!(look(not, None), None, "{not}");
    }
    go.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(look("tunnel", None), None, "stopped");
}

#[test]
fn the_search_goes_through_the_conversation() {
    let mut all: Vec<String> = (0..120).map(|n| format!("Answer {n} says something.")).collect();
    all[3] += " A Badger lives here, one badger.";
    all[70] += " **badger** again";
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    for look in [crate::theme::Look::Jarvis, crate::theme::Look::Terminal] {
        let (_dir, mut w) = talk(&all, look);
        w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
        w.run_steps(4);
        w.event(egui::Event::Text("BADGER".into()));
        w.run_steps(4);
        let count = |w: &Harness<'static, Window>| w.state().find.as_ref().unwrap().count();
        let seen = |w: &Harness<'static, Window>, label: &str| {
            let area = w.state().shown_at;
            w.query_by_label_contains(label).is_some_and(|n| area.contains(n.rect().center()))
        };
        assert_eq!(count(&w), (2, 3), "{look:?}: the newest first");
        w.get_by_label("3 of 3");
        assert!(
            seen(&w, "Answer 70 "),
            "{look:?}: {:?} {:?}",
            w.state().shown_at,
            w.query_by_label_contains("Answer 70 ").map(|n| n.rect())
        );
        w.key_press(egui::Key::Enter);
        w.run_steps(4);
        assert!(count(&w) == (1, 3) && seen(&w, "Answer 3 "), "{look:?}");
        w.get_by_label("Later").click();
        w.run_steps(4);
        assert!(count(&w) == (2, 3) && seen(&w, "Answer 70 "), "{look:?}");
        // New text neither moves it nor changes the place.
        w.state_mut().chat.items.push(Item::Text("One more badger.".into()));
        w.run_steps(4);
        assert!(count(&w) == (2, 4) && seen(&w, "Answer 70 "), "{look:?}");
        // Escape closes the search and does not stop Claude.
        w.state_mut().chat.busy = true;
        w.run_steps(2);
        w.key_press(egui::Key::Escape);
        w.run_steps(4);
        assert!(w.state().find.is_none() && w.state().chat.busy && w.state().input.is_empty(), "{look:?}");
    }
}

#[test]
fn what_the_search_finds_is_listed_the_newest_first() {
    let (_dir, mut w) = talk(&["Hello."], crate::theme::Look::Terminal);
    // Only with the keys: there is no button for it.
    assert!(w.query_by_label_contains("Search").is_none());
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    w.run_steps(4);
    assert!(w.state().find.is_some());
    w.get_by_label("All projects").click();
    w.run_steps(4);
    let hit = |n: u64| history::Hit {
        cwd: PathBuf::from(format!("C:/code/p{n}")),
        id: format!("id{n}"),
        file: PathBuf::new(),
        title: format!("Chat {n}"),
        changed: std::time::UNIX_EPOCH + Duration::from_secs(n),
        count: n as usize,
        before: "…a ".into(),
        hit: "cave".into(),
        after: " here".into(),
    };
    let find = w.state_mut().find.as_mut().unwrap();
    find.text = "cave".into();
    let (old, stop) = find.start();
    let (id, _) = find.start();
    assert!(stop.load(std::sync::atomic::Ordering::Relaxed), "the one before ends");
    for (id, n) in [(id, 2), (old, 9), (id, 3), (id, 1)] {
        find.take(id, Some(hit(n)));
    }
    find.take(id, None);
    let titles: Vec<&str> = find.found().iter().map(|h| h.title.as_str()).collect();
    assert!(titles == ["Chat 3", "Chat 2", "Chat 1"] && find.is_done(), "{titles:?}");
    w.run_steps(1);
    w.get_by_label("p3: Chat 3");
}

#[test]
fn the_chat_list_is_hidden_until_the_search_shows_it() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
    w.run_steps(12);
    let saved = |id: &str| history::Saved {
        id: id.into(),
        title: format!("Chat {id}"),
        file: PathBuf::new(),
        changed: std::time::SystemTime::now(),
        open_elsewhere: false,
    };
    // Again before each look: the app reads the real, empty list in the background, and that may come in the same step.
    let fill = |w: &mut Harness<'static, Window>| {
        for _ in 0..20 {
            w.state_mut().sessions = vec![saved("a"), saved("b")];
            w.step();
            if w.state().sessions.len() == 2 {
                break;
            }
        }
    };
    w.run_steps(4);
    fill(&mut w);
    assert!(w.query_by_label("Chat a").is_none() && w.query_by_label("Chat list").is_none());
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    w.run_steps(4);
    w.get_by_label("Chat list").click();
    w.run_steps(4);
    fill(&mut w);
    assert!(w.get_by_label("Chat a").rect().right() < w.state().shown_at.left());
    // It stays after the search, counts in all projects, and is kept.
    w.key_press(egui::Key::Escape);
    w.run_steps(4);
    fill(&mut w);
    assert!(w.state().find.is_none() && w.query_by_label("Chat b").is_some());
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    assert!(w.state().start.chat_list);
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["chat_list"], "true");
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    w.run_steps(4);
    w.get_by_label("Chat list").click();
    w.run_steps(4);
    assert!(!w.state().start.chat_list && w.state().find.is_some());
}

#[test]
fn the_chat_list_follows_the_search_to_all_projects() {
    let (_dir, [one, two]) = folders(["one", "two"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.run_steps(12);
    w.state_mut().start.chat_list = true;
    let saved = |id: &str, age: u64| history::Saved {
        id: id.into(),
        title: format!("Chat {id}"),
        file: PathBuf::from("no such file"),
        changed: std::time::SystemTime::now() - Duration::from_secs(age),
        open_elsewhere: false,
    };
    // Again before each look: the app reads the real ones in the background, and those may come in the same step.
    let fill = |w: &mut Harness<'static, Window>| {
        for _ in 0..20 {
            w.state_mut().sessions = vec![saved("a", 60)];
            w.state_mut().everywhere = vec![(two.clone(), saved("b", 5)), (one.clone(), saved("a", 60))];
            w.step();
            let ours = |s: &[history::Saved]| s.len() == 1 && s[0].id == "a";
            if ours(&w.state().sessions) && w.state().everywhere.first().is_some_and(|(_, s)| s.id == "b") {
                break;
            }
        }
    };
    w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    w.run_steps(4);
    for (scope, all) in
        [("This project", false), ("All projects", true), ("This project", false), ("All projects", true)]
    {
        w.get_by_label(scope).click();
        w.run_steps(2);
        fill(&mut w);
        assert_eq!(w.query_by_label("Chat a").is_some(), !all, "{scope}");
        assert_eq!(w.query_by_label("two: Chat b").is_some(), all, "{scope}");
    }
    let top = |w: &Harness<'static, Window>, label: &str| w.get_by_label(label).rect().top();
    assert!(top(&w, "two: Chat b") < top(&w, "one: Chat a"), "the newest first");
    // One of another project opens there, without a search in it.
    // The real list may come in the very step of the click, and then the row is gone: once more. It is read only once.
    for _ in 0..5 {
        fill(&mut w);
        w.get_by_label("two: Chat b").click();
        w.run_steps(13);
        if on_screen(&w) == two {
            break;
        }
    }
    assert!(on_screen(&w) == two && w.state().find.is_none() && open(&w) == ["one", "two"]);
}

/// Reads the owner's own conversations and prints only numbers: `cargo test real_chat_list -- --ignored --nocapture`.
#[test]
#[ignore = "reads the owner's files"]
fn how_long_the_real_chat_list_of_all_projects_takes() {
    for _ in 0..3 {
        let start = Instant::now();
        let all = history::all_sessions();
        println!("{} chats after {:?}", all.len(), start.elapsed());
        assert!(all.is_sorted_by(|a, b| a.1.changed >= b.1.changed));
    }
}

/// Reads the owner's own conversations and prints only numbers: `cargo test real_search -- --ignored --nocapture`.
#[test]
#[ignore = "reads the owner's files"]
fn how_long_a_real_search_takes() {
    for text in ["the", "server", "zzqqxx"] {
        let (start, count) = (Instant::now(), std::sync::atomic::AtomicUsize::new(0));
        let first = std::sync::Mutex::new(None);
        crate::find::look(text, None, &std::sync::atomic::AtomicBool::new(false), |_| {
            first.lock().unwrap().get_or_insert_with(|| start.elapsed());
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        println!("{text}: {count:?} chats, first after {:?}, all after {:?}", first.lock().unwrap(), start.elapsed());
    }
}

/// How far this is above the lower edge of the conversation. Less than nothing: something covers it.
fn room_below(w: &Harness<'static, Window>, last: &str) -> f32 {
    let end = w.query_by_label(last).map(|n| n.rect().bottom());
    end.map_or(f32::NEG_INFINITY, |end| w.state().shown_at.bottom() - end)
}

#[test]
fn a_click_on_a_mark_goes_to_that_message_of_the_owner() {
    for look in [crate::theme::Look::Jarvis, crate::theme::Look::Terminal] {
        let (_dir, mut w) = talk(&[], look);
        for n in 0..30 {
            w.state_mut().chat.said(&format!("Question {n}?"), Vec::new(), None);
            let long: Vec<String> = (0..12).map(|l| format!("Answer {n}, line {l}.")).collect();
            w.state_mut().chat.items.push(Item::Text(long.join("\n\n")));
        }
        w.run_steps(12);
        let mark = |n: usize| format!("Go to your message: Question {n}?");
        let edge = w.get_by_label(&mark(29)).rect().right();
        for n in [3, 17, 0] {
            assert!(w.query_by_label(&format!("Answer {n}, line 0.")).is_none(), "{look:?}");
            w.get_by_label(&mark(n)).click();
            w.run_steps(12);
            let answer = w.get_by_label(&format!("Answer {n}, line 0.")).rect();
            assert!(answer.top() < 250.0 && answer.right() < edge - 14.0, "{look:?} {n}: {answer:?}");
            assert!(w.query_by_label("Latest").is_some(), "{look:?}: it stays there");
        }
        // Text that comes in does not take it away.
        w.state_mut().chat.live_text = "More.".into();
        w.run_steps(5);
        assert!(w.query_by_label("Answer 0, line 0.").is_some());
        // Turned off.
        w.state_mut().pane.settings = true;
        w.run_steps(12);
        group(&mut w, "Conversations");
        w.get_by_label("Show marks for your messages beside the conversation").scroll_to_me();
        w.run_steps(12);
        w.get_by_label("Show marks for your messages beside the conversation").click();
        w.run_steps(2);
        w.state_mut().pane.settings = false;
        w.run_steps(12);
        assert!(w.query_by_label(&mark(3)).is_none());
        let mut kept = Saved::default();
        eframe::App::save(w.state_mut(), &mut kept);
        assert_eq!(kept.0["marks"], "false");
    }
}

#[test]
fn sending_goes_to_the_end_and_what_claude_does_never_covers_it() {
    let all: Vec<String> = (0..120).map(|n| format!("Answer {n} says something.")).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    for look in [crate::theme::Look::Jarvis, crate::theme::Look::Terminal] {
        let (_dir, mut w) = talk(&all, look);
        assert!(room_below(&w, all[119]) >= 8.0, "{look:?}");
        w.event(egui::Event::PointerMoved(egui::pos2(700.0, 200.0)));
        w.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 900.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        w.run_steps(20);
        assert!(w.query_by_label("Latest").is_some(), "{look:?}: scrolled up");
        // Text that comes in leaves alone who reads further up.
        w.state_mut().chat.live_text = "Not for now.".into();
        w.run_steps(5);
        assert!(w.query_by_label("Latest").is_some(), "{look:?}: still up");
        w.state_mut().chat.live_text.clear();

        w.state_mut().say("!exit".into());
        w.run_steps(5);
        assert!(w.query_by_label("Latest").is_none(), "{look:?}: at the end");

        // Its end takes a line away again, at any time.
        wait(&mut w, |a| shell(a).is_some_and(|s| s.output.is_some()));
        // What Claude does appears, and the answer grows. No picture shows the end covered.
        w.state_mut().chat.said("My question.", Vec::new(), None);
        w.run_steps(12);
        let mut text = String::new();
        for n in 0..10 {
            text += &format!("Part {n}.\n\n");
            w.state_mut().chat.live_text = text.clone();
            w.step();
            let room = room_below(&w, &format!("Part {n}."));
            assert!(room >= 7.5, "{look:?}: {room} below part {n}");
        }
        w.state_mut().chat.live_text.clear();
        w.state_mut().chat.items.push(Item::Text("Whole answer.".into()));
        w.state_mut().chat.busy = false;
        w.run_steps(12);
        assert!(room_below(&w, "Whole answer.") >= 7.5, "{look:?}");
    }
}

#[test]
fn work_in_the_background_can_be_looked_at() {
    use crate::watch;
    assert_eq!(watch::plain("\u{1b}[32mok\u{1b}[0m\r\n10%\r50%\r100%\n\u{1b}]0;title\u{7}end\n"), "ok\n100%\nend");
    let step = |block: serde_json::Value| {
        json!({"type":"assistant","isSidechain":true,"message":{"content":[block]}}).to_string()
    };
    let all = [
        step(json!({"type":"text","text":"I look first. "})),
        step(json!({"type":"tool_use","name":"Grep","input":{"pattern":"cave"}})),
        json!({"type":"user","message":{"content":[{"type":"tool_result","content":"much"}]}}).to_string(),
        "half a li".into(),
    ];
    assert_eq!(watch::steps(&all.join("\n")), "I look first.\n> Grep  cave");

    let (_dir, mut w) = talk(&["Started."], crate::theme::Look::Jarvis);
    let session = format!("test-{}", std::process::id());
    let folder = std::env::temp_dir().join("claude").join("claude-hud-test").join(&session);
    std::fs::create_dir_all(folder.join("tasks")).unwrap();
    let file = folder.join("tasks").join("b1.output");
    std::fs::write(&file, "step one\n").unwrap();
    let tasks = |all: serde_json::Value| {
        Event::parse(&json!({"type":"system","subtype":"background_tasks_changed","tasks":all}).to_string())
    };
    w.state_mut().chat.session_id = Some(session);
    w.state_mut().chat.apply(tasks(json!([{"task_id":"b1","task_type":"local_bash","description":"the build"}])));
    w.run_steps(12);
    w.get_by_label("the build").click();
    w.run_steps(4);
    w.get_by_label("step one");
    std::fs::write(&file, "step one\nstep two\n").unwrap();
    std::thread::sleep(Duration::from_millis(550));
    w.run_steps(4);
    w.get_by_label("step one\nstep two");
    w.state_mut().chat.apply(tasks(json!([])));
    std::fs::remove_dir_all(&folder).unwrap();
    std::thread::sleep(Duration::from_millis(550));
    w.run_steps(4);
    w.get_by_label("Ended");
    w.get_by_label("step one\nstep two");
    w.state_mut().chat.busy = true;
    w.key_press(egui::Key::Escape);
    w.run_steps(4);
    assert!(w.state().watch.is_none() && w.query_by_label("Ended").is_none());
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_work_in_the_background_is_seen() {
    let look = |say: &str, tools: &str, wanted: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut start = haiku_start(dir.path(), tools);
        start.say = Some(say.into());
        start.extra_args.extend(["--allowedTools".to_owned(), "Bash".into(), "PowerShell".into(), "Agent".into()]);
        let mut w = window(start);
        wait(&mut w, |a| !a.chat.tasks.is_empty());
        w.run_steps(12);
        let about = w.state().chat.tasks[0].about.clone();
        println!("{:?}", w.state().chat.tasks);
        w.get_by_role_and_label(egui::Role::Button, &about).click();
        w.run_steps(3);
        wait(&mut w, |a| a.watch.as_ref().is_some_and(|w| w.1.text.contains(wanted)));
        println!("{}", w.state().watch.as_ref().unwrap().1.text);
        w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    };
    std::thread::scope(|s| {
        let command = "Run the command `echo hello-there; sleep 25` with run_in_background true. Then reply started.";
        s.spawn(|| look(command, "Bash,PowerShell", "hello-there"));
        let agent = "Start one agent with the Agent tool, run_in_background true, with this prompt: \
            Run the Bash command `echo hello-agent; sleep 20`, then reply done. Then reply started.";
        s.spawn(|| look(agent, "Bash,Agent", "hello-agent"));
    });
}

#[test]
fn who_comes_back_is_told_what_happened() {
    use crate::away::{Seen, commit};
    for (command, message) in [
        ("cd x && git commit -qam \"Fix the door\n\nLong\" && git push", Some("Fix the door")),
        ("git commit -m \"$(cat <<'EOF'\nFrom a document\n\nMore\nEOF\n)\"", Some("From a document")),
        ("git commit -m @'\nFrom PowerShell\n'@", Some("From PowerShell")),
        ("hg commit -m 'One line'", Some("One line")),
        ("hg commit -l file", Some("")),
        ("git log", None),
    ] {
        assert_eq!(commit(command).as_deref(), message, "{command}");
    }

    let (_dir, mut w) = talk(&["Before."], crate::theme::Look::Terminal);
    w.event(egui::Event::PointerMoved(egui::pos2(600.0, 300.0)));
    w.run_steps(2);
    let use_tool = |w: &mut Harness<'static, Window>, name: &str, input: serde_json::Value, bad: bool| {
        let n = w.state().chat.items.len().to_string();
        let block = json!({"type":"tool_use","id":n,"name":name,"input":input});
        let result = json!({"type":"tool_result","tool_use_id":n,"is_error":bad,"content":"x"});
        let chat = &mut w.state_mut().chat;
        chat.apply(Event::parse(&json!({"type":"assistant","message":{"id":n,"content":[block]}}).to_string()));
        chat.apply(Event::parse(&json!({"type":"user","message":{"content":[result]}}).to_string()));
    };
    use_tool(&mut w, "Edit", json!({"file_path":"a.rs"}), false);
    use_tool(&mut w, "Edit", json!({"file_path":"a.rs"}), false);
    use_tool(&mut w, "Bash", json!({"command":"cargo test"}), true);
    use_tool(&mut w, "Bash", json!({"command":"git commit -m \"Fix the door\""}), false);
    w.state_mut().chat.items.push(Item::Text("**The door opens.** More.\nASK LATER: Red?".into()));
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Red?\nAll done."}]}});
    w.state_mut().chat.apply(Event::parse(&later.to_string()));
    let move_mouse = |w: &mut Harness<'static, Window>, x: f32| {
        w.event(egui::Event::PointerMoved(egui::pos2(x, 300.0)));
        w.run_steps(12);
    };
    let away = |w: &mut Harness<'static, Window>, minutes: u64| {
        let old = w.state_mut().seen.as_mut().unwrap();
        old.at = old.at.checked_sub(Duration::from_secs(60 * minutes - 30)).unwrap();
    };
    away(&mut w, 125);
    w.run_steps(12);
    assert!(w.state().away.is_none(), "nobody is here yet");
    move_mouse(&mut w, 610.0);
    w.get_by_label("While you were away");
    let lines: Vec<String> =
        w.state().away.as_ref().unwrap().iter().map(|l| format!("{}: {}", l.about, l.text)).collect();
    let wanted = [
        "Away: 2 h 5 min",
        "Done: 4 steps, 1 file changed, 1 commit",
        "Commits: Fix the door",
        "Failed: 1 step failed on the way",
        "Open: 1 question for later",
        "Last: All done.",
    ];
    assert_eq!(lines, wanted);
    move_mouse(&mut w, 620.0);
    w.get_by_label("OK").click();
    w.run_steps(12);
    assert!(w.query_by_label("While you were away").is_none());

    // Nothing new, or only for a moment.
    away(&mut w, 60);
    move_mouse(&mut w, 630.0);
    assert!(w.state().away.is_none());
    for _ in 0..3 {
        use_tool(&mut w, "Read", json!({"file_path":"a.rs"}), false);
    }
    away(&mut w, 5);
    move_mouse(&mut w, 640.0);
    assert!(w.state().away.is_none());
    let old = Seen::now(0, &w.state().chat);
    assert!(old.since(0, &w.state().chat).is_none());

    // Turned off in the settings: what is there goes at once, and nothing comes the next time.
    let more = |w: &mut Harness<'static, Window>, x: f32| {
        for _ in 0..3 {
            use_tool(w, "Read", json!({"file_path":"a.rs"}), false);
        }
        away(w, 60);
        move_mouse(w, x);
    };
    let switch = |w: &mut Harness<'static, Window>| {
        w.state_mut().pane.settings = true;
        w.run_steps(12);
        group(w, "Conversations");
        w.get_by_label("Show what happened while you were away").click();
        w.run_steps(3);
        w.state_mut().pane.settings = false;
        w.run_steps(12);
        let mut storage = Saved::default();
        eframe::App::save(w.state_mut(), &mut storage);
        storage.0["away"].clone()
    };
    more(&mut w, 650.0);
    w.get_by_label("While you were away");
    assert_eq!(switch(&mut w), "false", "at the next start too");
    assert!(w.query_by_label("While you were away").is_none());
    more(&mut w, 660.0);
    assert!(w.state().away.is_none());
    assert_eq!(switch(&mut w), "true");
    more(&mut w, 670.0);
    w.get_by_label("While you were away");
}

fn hit_in(cwd: &Path, id: &str, file: PathBuf) -> history::Hit {
    let changed = std::time::SystemTime::now();
    let (cwd, id, none) = (cwd.to_owned(), id.to_owned(), String::new);
    history::Hit { cwd, id, file, title: none(), changed, count: 1, before: none(), hit: none(), after: none() }
}

#[test]
fn a_hit_in_another_project_opens_there_at_its_place() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let file = dir.path().join("old.jsonl");
    let said = |n: usize| {
        json!({"type":"assistant","uuid":format!("u{n}"),"message":{"id":format!("m{n}"),"content":[{"type":"text","text":
        if n == 5 { "The badger is here.".into() } else { format!("Line {n}.") }}]}}).to_string()
    };
    let first = json!({"type":"user","uuid":"u","message":{"role":"user","content":"hello"}}).to_string();
    let all: Vec<String> = std::iter::once(first).chain((0..90).map(said)).collect();
    std::fs::write(&file, all.join("\n")).unwrap();
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one.clone()));
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    w.state_mut().open_folder(one);
    w.run_steps(12);
    w.state_mut().open_hit(hit_in(&two, "old", file), "badger".into());
    wait(&mut w, |a| a.chat.items.len() > 80);
    w.run_steps(12);
    assert_eq!((open(&w), on_screen(&w)), (vec!["one".into(), "two".into()], two.as_path()));
    assert_eq!(w.state().find.as_ref().unwrap().count(), (0, 1));
    let place = w.get_by_label("The badger is here.").rect();
    assert!(w.state().shown_at.contains(place.center()), "{place}");
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_hit_opens_a_project_that_is_closed() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let start = haiku_start(one.path(), "Read");
    let cwd = start.cwd.clone();
    let mut w = window(Start { say: Some("Reply with only the word badgerling.".into()), ..start });
    wait(&mut w, |a| !a.chat.busy);
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    drop(w);
    let hits = std::sync::Mutex::new(Vec::new());
    crate::find::look("BADGERLING", Some(&cwd), &Default::default(), |h| hits.lock().unwrap().push(h));
    let hit = hits.into_inner().unwrap().pop().expect("found");
    assert!(hit.id == id && hit.count == 2, "{hit:?}");

    let mut w = window(haiku_start(two.path(), "Read"));
    w.run_steps(12);
    w.state_mut().open_hit(hit, "badgerling".into());
    wait(&mut w, |a| a.chat.items.len() > 1 && a.session.is_some());
    w.run_steps(12);
    assert_eq!(on_screen(&w), cwd);
    assert_eq!(w.state().chat.session_id.as_ref(), Some(&id));
    assert_eq!(w.state().find.as_ref().unwrap().count(), (1, 2));
}

#[test]
fn going_to_the_end_comes_to_rest() {
    let all: Vec<String> = (0..60).map(|n| format!("Answer {n} says something.")).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    // Odd sizes and scales, where the end is not on a whole pixel.
    for (width, height, scale) in
        [(1200.0, 800.0, 1.0), (1083.3, 553.7, 1.75), (1094.86, 1155.43, 1.75), (977.1, 701.9, 1.25)]
    {
        let (_dir, mut w) = talk(&all, crate::theme::Look::Jarvis);
        w.set_size(egui::vec2(width, height));
        w.set_pixels_per_point(scale);
        w.run_steps(12);
        w.state_mut().write("Hello");
        w.run_steps(3);
        w.get_by_label("Send").click();
        w.run_steps(20);
        for _ in 0..20 {
            w.step();
            let why = &w.output().platform_output.request_discard_reasons;
            assert!(why.is_empty(), "still drawn twice at {width} x {height} x {scale}: {why:?}");
        }
    }
}

/// In the text field of a question Enter sends, and the arrow down goes to the button; both to the next open question first.
#[test]
fn the_arrow_down_and_enter_in_the_text_of_a_question() {
    use crate::theme::Look;
    use egui::{Key, Role};
    let options = json!([{"label":"One","description":"first"},{"label":"Two","description":"second"}]);
    let question = |text: &str| json!({"question":text,"header":"Pick","multiSelect":false,"options":options});
    let schema = json!({"type":"object","required":["town"],"properties":{"town":{"type":"string","title":"Town"}}});
    let form = json!({"subtype":"elicitation","mcp_server_name":"asker","message":"Where to?","mode":"form",
        "requested_schema":schema});
    let tool = |name: &str, input: serde_json::Value| json!({"subtype":"can_use_tool","tool_name":name,"input":input});
    // The request, the button, and whether it is ready without any text.
    let cases = [
        (tool("AskUserQuestion", json!({"questions":[question("Which?")]})), "Answer", 1, false),
        (tool("AskUserQuestion", json!({"questions":[question("Which?"), question("And then?")]})), "Answer", 2, false),
        (tool("Bash", json!({"command":"cargo build"})), "Deny", 1, true),
        (tool("ExitPlanMode", json!({"plan":"Step one"})), "Keep planning", 1, true),
        (form, "Answer", 1, false),
    ];
    for (look, key) in Look::ALL.into_iter().flat_map(|(l, ..)| [(l, Key::ArrowDown), (l, Key::Enter)]) {
        for (n, (request, button, texts, ready)) in cases.iter().enumerate() {
            let what = format!("{look:?}, {key:?}, case {n}");
            let dir = tempfile::tempdir().unwrap();
            let mut w = window(Start { look, cwd: dir.path().into(), ..no_claude() });
            w.set_size(egui::vec2(1200.0, 1000.0));
            w.run_steps(3);
            let line = json!({"type":"control_request","request_id":"a","request":request});
            w.state_mut().event(Event::parse(&line.to_string()));
            w.run_steps(12);
            let sends = |w: &Harness<'static, Window>| w.get_by_role_and_label(Role::Button, button).is_focused();
            // The one of a question of Claude grows with its text.
            let grows = request["tool_name"] == "AskUserQuestion";
            let kind = if grows { Role::MultilineTextInput } else { Role::TextInput };
            // Those of the question are above the message field.
            let field = |w: &Harness<'static, Window>, n: usize| {
                let mut all: Vec<_> = w.query_all_by_role(kind).map(|f| (f.rect().top(), f.is_focused())).collect();
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                all[n].1
            };
            let mut all: Vec<_> = w.query_all_by_role(kind).collect();
            all.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
            all[0].focus();
            drop(all);
            w.run_steps(3);
            assert!(field(&w, 0), "{what}");
            if !ready || key == Key::Enter {
                w.key_press(key);
                w.run_steps(3);
                assert!(!sends(&w) && w.state().chat.asks.len() == 1, "{what}: nothing to send yet");
                if *texts == 2 {
                    assert!(field(&w, 1), "{what}: to the other open one");
                    w.event(egui::Event::Text("second".into()));
                    w.run_steps(3);
                    w.key_press(key);
                    w.run_steps(3);
                }
                assert!(field(&w, 0), "{what}: back to the one that is open");
            }
            w.event(egui::Event::Text("first".into()));
            w.run_steps(3);
            assert_eq!(w.state().chat.asks.len(), 1, "{what}");
            w.key_press(key);
            w.run_steps(12);
            if key == Key::Enter {
                assert!(w.state().chat.asks.is_empty(), "{what}: sent from the text");
                continue;
            }
            assert!(sends(&w), "{what}: the button is chosen and stays so");
            // Its text is above it, or beside it with a permission.
            w.key_press(if *ready { Key::ArrowRight } else { Key::ArrowUp });
            w.run_steps(3);
            assert!(!sends(&w) && field(&w, texts - 1), "{what}: back to the text");
            w.key_press(Key::ArrowDown);
            w.run_steps(3);
            assert!(sends(&w), "{what}: and down again");
            assert_eq!(w.state().chat.asks.len(), 1, "{what}: not sent by the arrows");
            w.key_press(Key::Enter);
            w.run_steps(12);
            assert!(w.state().chat.asks.is_empty(), "{what}: Enter sends");
        }
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

/// The whole note is in sight while it is written, and Claude gets all of it.
#[test]
fn the_text_of_a_question_grows_with_what_is_written() {
    use crate::theme::Look;
    use egui::{Key, Modifiers, Role};
    let request = json!({"type":"control_request","request_id":"a","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion",
        "input":{"questions":[{"question":"Which?","header":"Pick","multiSelect":false,"options":[{"label":"One","description":"first"}]}]}}});
    for look in Look::ALL.map(|l| l.0) {
        let dir = tempfile::tempdir().unwrap();
        let mut w = window(Start { look, cwd: dir.path().into(), ..no_claude() });
        w.set_size(egui::vec2(1200.0, 1000.0));
        w.run_steps(3);
        w.state_mut().event(Event::parse(&request.to_string()));
        w.run_steps(12);
        let first = |w: &Harness<'static, Window>| {
            let all = w.query_all_by_role(Role::MultilineTextInput);
            all.map(|f| (f.rect(), f.is_focused())).min_by(|a, b| a.0.top().total_cmp(&b.0.top())).unwrap()
        };
        let top = first(&w).0.top();
        w.query_all_by_role(Role::MultilineTextInput).find(|f| f.rect().top() == top).unwrap().focus();
        w.run_steps(3);
        let low = first(&w).0.height();
        let note = "a long note ".repeat(40);
        w.event(egui::Event::Text(note.clone()));
        w.run_steps(12);
        let high = first(&w).0.height();
        assert!(high > low * 1.8, "{look:?}: {low} to {high}");
        // A new line, not the end.
        w.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
        w.event(egui::Event::Text("last".into()));
        w.run_steps(12);
        assert!(first(&w).0.height() > high && w.state().chat.asks.len() == 1, "{look:?}");
        // The arrows go through the lines, and only from the last one to the button.
        let sends = |w: &Harness<'static, Window>| w.get_by_role_and_label(Role::Button, "Answer").is_focused();
        w.key_press(Key::ArrowUp);
        w.run_steps(3);
        w.key_press(Key::ArrowDown);
        w.run_steps(3);
        assert!(first(&w).1 && !sends(&w), "{look:?}: still in the text");
        w.key_press(Key::ArrowDown);
        w.run_steps(3);
        assert!(sends(&w), "{look:?}");
        let written =
            w.query_all_by_role(Role::MultilineTextInput).find_map(|f| f.value().filter(|v| v.contains("note")));
        assert_eq!(written, Some(format!("{note}\nlast")));
        w.key_press(Key::Enter);
        w.run_steps(12);
        assert!(w.state().chat.asks.is_empty());
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

/// Whatever is above or in the message field, his orb stays on the same spot, and clear of the buttons and the list.
#[test]
fn jarvis_never_moves_with_long_or_short_bars_in_both_looks() {
    use crate::theme::Look;
    let ask = |tool: &str, input: serde_json::Value| {
        json!({"type":"control_request","request_id":"a","request":{"subtype":"can_use_tool","tool_name":tool,"input":input}})
            .to_string()
    };
    let options = json!([{"label":"One","description":"first"},{"label":"Two","description":"second"}]);
    let question =
        json!({"questions":[{"question":"Which one?","header":"Pick","multiSelect":false,"options":options}]});
    let asks = [
        ask("Bash", json!({"command":"cargo build"})),
        ask("AskUserQuestion", question),
        ask("ExitPlanMode", json!({"plan": "Step\n".repeat(30)})),
    ];
    let mut wrong = Vec::new();
    for look in Look::ALL.map(|l| l.0) {
        for short in [false, true] {
            for (size, scale) in [
                ((1900.0, 1000.0), 1.0),
                ((2194.0, 1155.0), 1.75),
                ((1094.86, 1155.43), 1.75),
                ((1200.0, 800.0), 1.75),
                ((1280.0, 760.0), 1.25),
            ] {
                let (_dir, [one]) = folders(["one"]);
                let start = Start { jarvis: true, look, short, ..no_claude() };
                let mut w = windows(start, Restart::Nothing, Kept::default(), Some(one));
                w.set_pixels_per_point(scale);
                w.run_steps(2);
                w.set_size(size.into());
                w.run_steps(12);
                let items = |n: usize| (0..n).map(|n| Item::Text(format!("Answer {n}."))).collect::<Vec<_>>();
                w.state_mut().chat = Chat::default();
                w.run_steps(12);
                let rest = w.state().jarvis_at.expect("he has room");
                let mut check = |w: &mut Harness<'static, Window>, what: &str| {
                    w.run_steps(12);
                    let now = w.state().jarvis_at;
                    let button = w.get_by_role_and_label(egui::Role::Button, "Terminal").rect().top();
                    let clear = now.is_some_and(|r| r.bottom() <= button + 0.5);
                    // Less than a point is rounding.
                    // The line above the message field goes on in the side panel, unless what is written needs more lines.
                    let (panel, line) = w.state().lines;
                    let level = w.state().input.lines().count() > 1 || (panel - line).abs() < 0.6;
                    if !level || now.is_none_or(|r| (r.min - rest.min).length() > 1.0) || !clear {
                        wrong.push(format!(
                            "{look:?} short {short} {size:?} x{scale}, {what}: {rest:?} -> {now:?}, button {button}, lines {panel} {line}"
                        ));
                    }
                };
                check(&mut w, "at rest");
                for a in &asks {
                    w.state_mut().chat = Chat { busy: true, items: items(40), ..Chat::default() };
                    w.state_mut().event(Event::parse(a));
                    check(&mut w, "a question");
                }
                for (text, count, busy) in [
                    ("", 1, true),
                    ("", 5, true),
                    ("a\nb\nc\nd\ne\nf\ng\nh", 0, false),
                    ("more", 3, true),
                    ("", 0, true),
                ] {
                    let waiting = (0..count).map(|i| waits(&i.to_string(), "later")).collect();
                    w.state_mut().chat = Chat { waiting, busy, items: items(40), ..Chat::default() };
                    w.state_mut().input = text.into();
                    check(&mut w, &format!("{count} waiting, {text:?} written, busy {busy}"));
                }
                w.state_mut().chat = Chat { items: items(40), ..Chat::default() };
                w.state_mut().input.clear();
                let line = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"ASK LATER: Red or blue?"}]}});
                w.state_mut().event(Event::parse(&line.to_string()));
                check(&mut w, "a question for later");
                w.get_by_label("Ask me now");
                w.state_mut().search();
                check(&mut w, "the search is open");
                w.state_mut().find = None;
                w.state_mut().chat = Chat { items: items(40), ..Chat::default() };
                w.state_mut().input = "Hello".into();
                w.run_steps(3);
                w.get_by_label("Send").click();
                check(&mut w, "just sent");
                for words in [3, 60, 200] {
                    let suggestion = Some("word ".repeat(words));
                    w.state_mut().chat = Chat { suggestion, items: items(40), ..Chat::default() };
                    w.state_mut().input.clear();
                    check(&mut w, &format!("a suggestion of {words} words"));
                }
            }
        }
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_hit_is_shown_whenever_the_conversation_is_ready() {
    let mut all: Vec<String> = (0..90).map(|n| format!("Line {n}.")).collect();
    all[5] = "The badger is here.".into();
    let mut lost = Vec::new();
    for frames in 0..12 {
        for note_later in [0, 1, 2] {
            let (_dir, [one]) = folders(["one"]);
            let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), Some(one));
            w.run_steps(12);
            w.state_mut().new_chat();
            w.state_mut().find.get_or_insert_default().go_in("badger".into());
            w.run_steps(frames);
            w.state_mut().chat.items = all.iter().map(|t| Item::Text(t.clone())).collect();
            w.run_steps(note_later);
            w.state_mut().chat.note("Claude did not start", true);
            w.run_steps(12);
            let area = w.state().shown_at;
            if w.query_by_label("The badger is here.").is_none_or(|n| !area.contains(n.rect().center())) {
                lost.push((frames, note_later));
            }
        }
    }
    assert!(lost.is_empty(), "{lost:?}");
}

/// Runs the real PowerShell.
#[test]
fn a_terminal_that_windows_refuses_for_a_moment_is_tried_again() {
    let refused = || std::io::Error::from_raw_os_error(1920);
    // As the keeper passes it on.
    assert!(crate::shell::passes(&std::io::Error::other(refused().to_string())));
    assert!(!crate::shell::passes(&std::io::Error::from_raw_os_error(2)));
    let (_dir, mut w) = talk(&["Hello."], crate::theme::Look::Jarvis);
    w.get_by_label("Terminal").click();
    w.run_steps(3);
    wait(&mut w, |a| a.terminal.is_some());
    // As if the first try had failed.
    w.state_mut().terminal = None;
    w.state_mut().shell_made(Err(refused()));
    w.run_steps(1);
    assert!(w.state().terminal.is_none() && w.state().chat.items.len() == 1, "no word about it");
    wait(&mut w, |a| a.terminal.is_some());
    // It never works: then it says so.
    w.state_mut().terminal = None;
    for _ in 0..=crate::shell::TRIES {
        w.state_mut().shell_made(Err(refused()));
    }
    let last = w.state().chat.items.last();
    assert!(matches!(last, Some(Item::Note { text, error: true }) if text.contains("1920")));
}

#[test]
fn pictures_claude_took_are_small_in_the_chat_without_opening_anything() {
    use crate::theme::Look;
    for look in Look::ALL.map(|l| l.0) {
        let (_dir, mut w) = talk(&["Look."], look);
        paste(&mut w, egui::Color32::BLUE);
        wait(&mut w, |a| a.pictures.len() == 1);
        let data = w.state().pictures[0].data.clone();
        w.state_mut().pictures.clear();
        let shot = |w: &mut Harness<'static, Window>, n: usize| {
            let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}});
            let call = json!([{"type":"tool_use","id":format!("t{n}"),"name":"Shot","input":{}}]);
            let result = json!([{"type":"tool_result","tool_use_id":format!("t{n}"),"content":[image]}]);
            w.state_mut().event(Event::parse(&saved(&format!("a{n}"), None, "assistant", call)));
            w.state_mut().event(Event::parse(&saved(&format!("r{n}"), None, "user", result)));
            w.run_steps(12);
        };
        // One step alone, then several folded into one line.
        for n in 1..4 {
            shot(&mut w, n);
            let all: Vec<egui::Rect> = w.query_all_by_label("Picture").map(|p| p.rect()).collect();
            assert_eq!(all.len(), n, "{look:?}");
            assert!(
                all.iter().all(|r| r.width() <= 180.5 && r.height() <= 96.5 && r.height() > 5.0),
                "{look:?}: {all:?}"
            );
        }
        w.get_all_by_label("Picture").last().unwrap().click();
        w.run_steps(12);
        w.get_by_label("Large picture");
        w.get_by_label("Close the picture").click();
        w.run_steps(12);
        assert!(w.query_by_label("Large picture").is_none(), "{look:?}");
    }
}

#[test]
fn a_right_click_on_a_picture_opens_its_folder() {
    use crate::{theme::Look, view::SHOWN};
    for look in Look::ALL.map(|l| l.0) {
        let (dir, mut w) = talk(&["Look."], look);
        paste(&mut w, egui::Color32::BLUE);
        wait(&mut w, |a| a.pictures.len() == 1);
        let data = w.state().pictures[0].data.clone();
        w.state_mut().pictures.clear();
        let file = dir.path().join("my picture.png");
        std::fs::write(&file, "x").unwrap();
        let path = file.to_str().unwrap();
        // As Claude may write it.
        let slashes = path.replace('\\', "/");
        let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}});
        let source = json!({"type":"text","text":format!("[Image: source: {path}]")});
        for (id, input, content) in [
            ("asked", json!({"path": slashes}), json!([image])),
            ("written", json!({}), json!([image, source])),
            ("unknown", json!({}), json!([image])),
        ] {
            let call = json!([{"type":"tool_use","id":id,"name":"Shot","input":input}]);
            let result = json!([{"type":"tool_result","tool_use_id":id,"content":content}]);
            // Its own turn each: within one, a file is shown once.
            let next = json!("And again.");
            w.state_mut().event(Event::parse(&saved(&format!("u{id}"), None, "user", next)));
            w.state_mut().event(Event::parse(&saved(&format!("a{id}"), None, "assistant", call)));
            w.state_mut().event(Event::parse(&saved(&format!("r{id}"), None, "user", result)));
            w.run_steps(12);
        }
        let choose = |w: &mut Harness<'static, Window>, n: usize| {
            SHOWN.take();
            w.get_all_by_label("Picture").nth(n).unwrap().click_secondary();
            w.run_steps(6);
            w.get_by_label("Open its folder").click();
            w.run_steps(6);
            w.key_press(egui::Key::Escape);
            w.run_steps(6);
            SHOWN.take()
        };
        let selected = format!("/select,\"{path}\"");
        assert_eq!(choose(&mut w, 0), std::slice::from_ref(&selected), "{look:?}");
        assert_eq!(choose(&mut w, 1), std::slice::from_ref(&selected), "{look:?}");
        assert!(choose(&mut w, 2).is_empty(), "{look:?}: nobody knows its file");
        // Also when it is large.
        w.get_all_by_label("Picture").next().unwrap().click();
        w.run_steps(12);
        w.get_by_label("Large picture").click_secondary();
        w.run_steps(6);
        w.get_by_label("Open its folder").click();
        w.run_steps(6);
        assert_eq!(SHOWN.take(), [selected], "{look:?}");
        w.get_by_label("Close the picture").click();
        w.run_steps(12);
        // The file is gone, its folder is not.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(choose(&mut w, 0), [format!("\"{}\"", dir.path().display())], "{look:?}");
    }
}

/// Whatever one look tells, the other tells too, and with Jarvis on only he says what Claude does.
#[test]
fn both_looks_tell_the_same() {
    use crate::theme::Look;
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("picture.png");
    crate::app::save_png(&picture, &egui::ColorImage::filled([40, 30], egui::Color32::RED)).unwrap();
    let use_of = |id: &str, name: &str, input: serde_json::Value| json!({"type":"assistant","message":{"id":id,"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
    let gives = |id: &str, text: &str, bad: bool| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text,"is_error":bad}]}});
    let sent = format!(
        "2 files delivered to user.\n  {} → file_uuid: 1\n  C:\\gone\\list.txt → file_uuid: 2",
        picture.display()
    );
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let limit =
        |name: &str, used: f64, left: u64| crate::chat::Limit { name: name.into(), used, resets: Some(now + left) };
    for (size, scale) in [((1094.86, 1155.43), 1.75), ((1200.0, 800.0), 1.75), ((1900.0, 1000.0), 1.0)] {
        for jarvis in [true, false] {
            let mut told = Vec::new();
            for look in Look::ALL.map(|l| l.0) {
                let (_dir, [one]) = folders(["one"]);
                let mut w =
                    windows(Start { jarvis, look, ..no_claude() }, Restart::Nothing, Kept::default(), Some(one));
                w.set_pixels_per_point(scale);
                w.run_steps(2);
                w.set_size(size.into());
                w.run_steps(12);
                w.state_mut().chat = Chat::default();
                for v in [
                    use_of("a", "Bash", json!({"command":"cargo build\nsecond line","description":"Build it all"})),
                    gives("a", "first out\nb\nc\nd\ne", false),
                    json!({"type":"assistant","message":{"id":"t","content":[{"type":"text","text":"Between."}]}}),
                    use_of("b", "Bash", json!({"command":"false"})),
                    gives("b", "It went wrong here", true),
                    use_of("s", "SendUserFile", json!({"files":["picture.png","list.txt"],"caption":"Look at this."})),
                    gives("s", &sent, false),
                    use_of("r", "Read", json!({"file_path":"C:\\some\\notes.md"})),
                    gives("r", "What the file says", false),
                ] {
                    w.state_mut().event(Event::parse(&v.to_string()));
                }
                let shell = json!({"type":"system","subtype":"background_tasks_changed",
                    "tasks":[{"task_id":"b","task_type":"local_bash","description":"serve"}]});
                w.state_mut().event(Event::parse(&shell.to_string()));
                w.state_mut().chat.limits = vec![limit("five_hour", 0.5, 6000), limit("seven_day", 0.92, 345_000)];
                w.state_mut().chat.mode = Some("auto".into());
                w.state_mut().chat.model = Some("claude-haiku-5-5".into());
                w.state_mut().chat.busy = false;
                let generation = w.state().generation();
                w.state_mut().worked = Some((generation, Duration::from_secs(233)));
                w.run_steps(16);
                let has = |w: &Harness<'static, Window>, text: &str| w.query_all_by_label_contains(text).count();
                let mut seen = Vec::new();
                for text in [
                    "Build it all",
                    "Look at this.",
                    "list.txt",
                    "notes.md",
                    "Worked for 3m 53s",
                    "1 shell",
                    "haiku-5-5",
                    "serve",
                ] {
                    assert!(has(&w, text) > 0, "{look:?} {size:?} jarvis {jarvis}: {text}");
                    seen.push(has(&w, text));
                }
                for text in ["$ cargo build", "first out", "What the file says"] {
                    assert_eq!(has(&w, text), 0, "{look:?} {size:?} jarvis {jarvis}: {text} is behind its title");
                }
                let picture = w.get_by_label("Picture").rect();
                assert!(picture.width() >= 30.0, "{look:?}: {picture:?}");
                w.get_by_label("Picture").click();
                w.run_steps(3);
                w.get_by_label("Close the picture").click();
                w.run_steps(3);
                // Claude works: he says it, or the line above the message field, never both.
                w.state_mut().event(Event::parse(&use_of("c", "Bash", json!({"command":"sleep 9"})).to_string()));
                w.state_mut().chat.busy = true;
                w.run_steps(12);
                assert_eq!(w.state().jarvis_at.is_some(), jarvis);
                assert!(has(&w, "esc to interrupt") > 0, "{look:?}");
                let says = |n: &egui_kittest::Node<'_>| {
                    let node = egui_kittest::kittest::NodeT::accesskit_node(n);
                    node.label().or_else(|| node.value()).is_some_and(|l| l.starts_with("Bash  sleep 9"))
                };
                let line = w.query_all_by_label_contains("Bash  sleep 9").filter(says).count();
                assert_eq!(line > 0, !jarvis, "{look:?} {size:?} jarvis {jarvis}: {line} lines say what Claude does");
                told.push(seen);
            }
            assert_eq!(told[0], told[1], "{size:?} jarvis {jarvis}");
        }
    }
    crate::theme::apply(&egui::Context::default(), Default::default());
}

#[test]
fn the_checks_are_on_the_settings_page_and_follow_the_defaults() {
    let (dir, [one, _]) = folders(["one", "two"]);
    std::fs::write(one.join("CLAUDE.md"), "x".repeat(30_000)).unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let rule =
        json!({"mistake": "Bash: sed", "tool": "Bash", "has": ["sed -Q"], "message": "sed has no Q", "state": "on"});
    Store::write(store.beside(&one, "checks"), &json!({"rules": [rule]})).unwrap();
    for (look, ..) in crate::theme::Look::ALL {
        let mut w = window(Start { cwd: one.clone(), store: store.clone(), ..no_claude() });
        crate::theme::wear(&w.ctx, look);
        project_settings(&mut w);
        assert!(w.query_by_label("Cause check").is_none(), "the page stays short");
        group(&mut w, "Checks");
        w.get_by_label("CHECKS  ·  all on  ·  1 too large  ·  1 from mistakes");
        for text in [
            "Design check",
            "Cause check",
            "Mistake rules",
            "Close test programs",
            "One test at a time",
            "Large note files",
            "Too large from",
            "Design documents",
        ] {
            assert!(w.query_all_by_label(text).count() > 0, "{look:?}: {text}");
        }
        assert!(w.query_by_label_contains("CLAUDE.md is large: 30 KB").is_some(), "{look:?}");
        assert!(w.query_by_label_contains("Mistake rule, on: sed has no Q").is_some(), "{look:?}");
    }
    let mut w = window(Start { cwd: one.clone(), store: store.clone(), ..no_claude() });
    project_settings(&mut w);
    group(&mut w, "Checks");
    let row = |w: &Harness<'static, Window>, name: &str| {
        w.get_by_role_and_label(egui::accesskit::Role::ComboBox, name).scroll_to_me();
    };
    row(&w, "Cause check");
    w.run_steps(12);
    w.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Cause check").click();
    w.run_steps(12);
    // The list lies on top of the page.
    w.get_all_by_label("Off").last().unwrap().click();
    w.run_steps(12);
    assert_eq!(store.project(&one).checks.cause, Some(false), "saved at once");
    assert_eq!(store.project(&one).checks.design, None);
    assert!(w.query_by_label_contains("4 of 5 on").is_some());
    w.get_by_label("Remove").scroll_to_me();
    w.run_steps(12);
    w.get_by_label("Remove").click();
    w.run_steps(12);
    assert!(w.query_by_label_contains("sed has no Q").is_none());
    crate::theme::apply(&egui::Context::default(), Default::default());
}

/// Uses a little Haiku. The checks answer the real Claude, and the hooks of the project run beside them.
#[test]
#[ignore = "runs the real Claude"]
fn live_the_checks_speak_with_claude_beside_the_hooks_of_the_project() {
    claude_link::judge_with(crate::checks::judge);
    let (dir, [cwd, _]) = folders(["game", "other"]);
    let store = Store(Some(dir.path().join("kept")));
    std::fs::create_dir_all(cwd.join("Design")).unwrap();
    std::fs::create_dir_all(cwd.join(".claude")).unwrap();
    std::fs::write(
        cwd.join("Design/Combat.md"),
        "A hit never stuns the player. A hit takes 10 of the life, so that a fight lasts ten hits.\n",
    )
    .unwrap();
    std::fs::write(cwd.join("hit.py"), "def hit(life):\n    return life - 25\n").unwrap();
    let hook = |c: &str| json!([{"hooks": [{"type": "command", "command": c}]}]);
    let hook =
        json!({"hooks": {"PreToolUse": hook("echo x >> own-hook.txt"), "UserPromptSubmit": hook("cat > prompt.txt")}});
    std::fs::write(cwd.join(".claude/settings.json"), hook.to_string()).unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: cwd.clone(),
        store,
        model: Some("haiku".into()),
        say: Some(
            "In hit.py change 25 to 10 with the Edit tool. Then answer with one sentence that starts with \"The cause is\": why did a hit take so much life?".into(),
        ),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.busy && !a.chat.items.is_empty());
    let log = std::fs::read_to_string(dir.path().join("kept/checks/log.txt")).unwrap_or_default();
    println!("{:?}\n{:?}\n{log}", texts(&w.state().chat), notes(&w.state().chat));
    assert!(std::fs::read_to_string(cwd.join("hit.py")).unwrap().contains("10"));
    assert!(log.contains("| DESIGN |"), "a design check was handed in");
    assert!(log.contains("| CAUSE"), "the end of the turn was looked at");
    assert!(cwd.join("own-hook.txt").exists(), "the project's own hook ran too");
    let prompt: serde_json::Value = serde_json::from_slice(&std::fs::read(cwd.join("prompt.txt")).unwrap()).unwrap();
    println!("{}", prompt["prompt"]);
    // Why `claude_link::SAID` exists. If this fails, Claude Code shows the whole message now.
    assert!(prompt["prompt"].as_str().unwrap().starts_with("[Claude HUD]"));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

#[test]
fn a_tab_needs_the_owner_only_when_nothing_goes_on_without_them() {
    for text in [
        "Pushed.\nAUTO-RUN WAITING",
        "**Next:** the crucible. I haven't started because building it closes your game, so say when. After that come the doors.",
        "Done.\n\nI’m still waiting for your answer on the paths.",
        "I'll wait for your OK.\nASK LATER: red?",
    ] {
        assert!(autorun::needs_in_text(text), "{text}");
    }
    for text in [
        "Done.",
        "",
        "I'm waiting for your answer.\nAUTO-RUN DONE",
        "I'll wait for your OK, I said.\n\nNow it is pushed.",
        "The next session will wait for your word.",
    ] {
        assert!(!autorun::needs_in_text(text), "{text}");
    }
    let mut chat = auto(Mode::Run);
    chat.auto.spoken();
    chat.auto.news();
    let task = |tasks: serde_json::Value| {
        Event::parse(&json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}).to_string())
    };
    chat.apply(task(json!([{"task_id":"b","task_type":"local_bash","description":"build"}])));
    assert_eq!(reply(&mut chat, 1000, false, "The tests run.\nAUTO-RUN WAITING"), None);
    assert!(!chat.needs_owner(), "it is woken when the build ends");
    chat.apply(task(json!([])));
    assert!(chat.needs_owner(), "it goes on only after a word from the owner");
    let again = Chat { auto: Auto::read(&chat.auto.written()), ..Chat::default() };
    assert!(again.needs_owner(), "a window that comes back knows it too");
    chat.auto.spoken();
    assert!(!chat.needs_owner());
    assert_eq!(reply(&mut chat, 1000, false, "All done.\nAUTO-RUN DONE"), None);
    assert!(!chat.needs_owner());
}

fn runs(chat: &mut Chat, ids: &[&str]) {
    let tasks: Vec<_> =
        ids.iter().map(|id| json!({"task_id":id,"task_type":"local_bash","description":format!("job {id}")})).collect();
    happens(chat, &json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks}));
}

#[test]
fn claude_looks_after_a_job_in_the_background_that_is_quiet_for_long() {
    let minutes = |chat: &Chat| chat.auto.next_look().map(|d| d.as_secs().div_ceil(60));
    for mode in Mode::ALL {
        let mut chat = auto(mode);
        chat.auto = std::mem::take(&mut chat.auto).knows_how_to_ask();
        chat.auto.news();
        assert_eq!(reply(&mut chat, 1000, false, "Done.\nAUTO-RUN DONE"), None);
        assert_eq!(minutes(&chat), None, "{mode:?}: nothing runs");
        runs(&mut chat, &["a"]);
        chat.auto.news();
        reply(&mut chat, 1000, false, "The build runs.");
        chat.busy = false;
        if mode == Mode::Off {
            assert_eq!(minutes(&chat), None);
            continue;
        }
        let mut waits = Vec::new();
        for _ in 0..5 {
            waits.push(minutes(&chat).unwrap());
            assert_eq!(chat.look(), None, "not yet");
            chat.auto.quiet();
            chat.auto = Auto::read(&chat.auto.written());
            let Some(Do::Send(sent)) = chat.look() else { panic!("{mode:?}") };
            assert!(sent.starts_with(autorun::TAG) && sent.contains("- job a") && chat.busy, "{sent}");
            assert_eq!(chat.look(), None, "once");
            // It worked to find that out. Nobody has to tell it to go on.
            assert_eq!(reply(&mut chat, 1000, true, "It is fine."), None, "{mode:?}");
            chat.busy = false;
        }
        assert_eq!(waits, [15, 30, 45, 55, 55], "{mode:?}");
        // Another job, and one that is meant to stay.
        runs(&mut chat, &["a", "b"]);
        reply(&mut chat, 1000, false, "Both run.");
        chat.busy = false;
        assert_eq!(minutes(&chat), Some(15));
        chat.auto.quiet();
        assert!(chat.look().is_some());
        reply(&mut chat, 1000, false, "Two servers.\nSTAYS OPEN");
        chat.busy = false;
        assert_eq!(minutes(&chat), None, "{mode:?}");
        runs(&mut chat, &["a", "b", "c"]);
        reply(&mut chat, 1000, false, "A test runs too.");
        chat.busy = false;
        chat.auto.quiet();
        let Some(Do::Send(sent)) = chat.look() else { panic!("{mode:?}") };
        assert!(sent.contains("- job c") && !sent.contains("- job a"), "{sent}");
        // The job ended, the owner wrote, it is switched off.
        reply(&mut chat, 1000, false, "It runs.");
        chat.busy = false;
        chat.auto.quiet();
        let now = chat.auto.written();
        runs(&mut chat, &[]);
        assert_eq!(chat.look(), None, "{mode:?}: nothing runs any more");
        runs(&mut chat, &["c"]);
        chat.auto = Auto::read(&now);
        chat.auto.check = 0;
        assert_eq!(chat.look(), None, "{mode:?}: off");
        chat.auto = Auto::read(&now);
        chat.auto.spoken();
        assert_eq!(chat.look(), None, "{mode:?}: the owner is here");
    }
}

/// The words of the search are kept by hand in `screen.rs`, so each setting has to be found by its name.
#[test]
fn every_setting_is_found_by_its_name() {
    use egui::accesskit::Role;
    const GROUPS: [&str; 14] = [
        "Appearance",
        "Notifications",
        "Start and close",
        "Conversations",
        "Updates",
        "Secure Chat",
        "Asset generation",
        "Live Queue",
        "Model and mode",
        "Working by itself",
        "Context and jobs",
        "Checks",
        "Permission rules",
        "MCP servers",
    ];
    let (dir, [one]) = folders(["one"]);
    let mut w = window(Start { cwd: one, store: Store(Some(dir.path().join("kept"))), ..no_claude() });
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.run_steps(12);
    let named = |w: &Harness<'static, Window>| {
        let mut all = Vec::new();
        for role in [Role::CheckBox, Role::ComboBox, Role::RadioButton, Role::SpinButton] {
            all.extend(w.query_all_by_role(role).filter_map(|n| n.accesskit_node().label()));
        }
        all
    };
    // What is there anyway, such as the modes at the message field.
    let always = named(&w);
    for project in [false, true] {
        if project {
            w.get_by_label("Project settings").click();
        } else {
            w.get_by_label("Settings").click();
        }
        w.run_steps(12);
        let mut seen = 0;
        for name in GROUPS {
            if w.query_by_role_and_label(Role::Button, name).is_none() {
                continue;
            }
            group(&mut w, name);
            let all: Vec<String> = named(&w).into_iter().filter(|n| !always.contains(n) && n != "Project").collect();
            for one in all {
                w.state_mut().pane.place.search = one.clone();
                w.run_steps(3);
                assert!(named(&w).contains(&one), "{name}: \"{one}\" is not found");
                seen += 1;
            }
            w.state_mut().pane.place.search.clear();
            w.run_steps(3);
        }
        assert!(seen >= if project { 12 } else { 40 }, "only {seen}");
    }
    // Nothing by that name; Escape clears the search first, and closes the settings then.
    w.state_mut().pane.place.search = "xyzzy".into();
    w.run_steps(3);
    w.get_by_label("Nothing here is called \"xyzzy\".");
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    assert!(w.state().pane.settings && w.state().pane.place.search.is_empty());
    // What is only on the other side is a click away.
    w.state_mut().pane.place.search = "night city".into();
    w.run_steps(3);
    w.get_by_label("Look in the Global settings too (1)").click();
    w.run_steps(12);
    w.get_by_label("Night City");
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    assert!(!w.state().pane.settings);
}

#[test]
fn making_assets_is_off_until_it_is_switched_on_and_then_only_tells() {
    let (dir, [one]) = folders(["one"]);
    let mut w = window(Start { cwd: one, store: Store(Some(dir.path().join("kept"))), ..no_claude() });
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.run_steps(12);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Asset generation");
    w.run_steps(12);
    assert!(w.state().assets.found.is_none(), "off: not even the hardware is looked at");
    assert!(w.query_by_label("The best models that fit").is_none());
    let saved = |w: &mut Harness<'static, Window>| {
        let mut storage = Saved::default();
        eframe::App::save(w.state_mut(), &mut storage);
        storage.0["make_assets"].clone()
    };
    assert_eq!(saved(&mut w), "false");
    w.get_by_label("Let Claude make assets on this PC").click();
    let end = Instant::now() + Duration::from_secs(20);
    while w.query_by_label("The best models that fit").is_none() {
        assert!(Instant::now() < end, "the hardware is not read");
        w.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(saved(&mut w), "true");
    for kind in ["Images", "Videos", "3D models", "Sound effects", "Music"] {
        w.get_by_label(kind);
    }
    // A license with a condition stands there before anything could be installed.
    let plan = w.state().assets.found.clone().unwrap().1;
    let with = plan.choices.iter().filter_map(|c| c.model);
    let with = with.filter(|m| matches!(m.terms, claude_media::assets::Terms::Condition(_))).count();
    assert_eq!(w.query_all_by_label_contains("License: ").count(), with);
    // The switch alone downloads nothing, nor does the first button: size, folder and licenses come first.
    if plan.bytes > 0 && w.query_by_label("Set up...").is_some() {
        w.get_by_label("Set up...").scroll_to_me();
        w.run_steps(4);
        w.get_by_label("Set up...").click();
        w.run_steps(4);
        w.get_by_label("Before you agree");
        w.get_by_label("I agree to the licenses, download");
        for model in plan.choices.iter().filter_map(|c| c.model) {
            assert!(w.query_by_label_contains(&format!("{}: ", model.name)).is_some(), "{}", model.name);
        }
        assert_eq!(w.state().assets.setup.now(), Default::default());
        w.get_by_label("Cancel").click();
        w.run_steps(4);
        assert!(w.query_by_label("Before you agree").is_none());
    }
    w.get_by_label("Let Claude make assets on this PC").click();
    w.run_steps(4);
    assert!(w.state().assets.found.is_none() && w.query_by_label("The best models that fit").is_none());
    assert_eq!(saved(&mut w), "false");
}

/// The folder is kept in the settings of the copy of the app in which the button was pressed.
#[test]
fn what_another_copy_of_the_app_has_set_up_is_used_once_the_switch_is_on() {
    let (dir, [one]) = folders(["one"]);
    let root = dir.path().join("made elsewhere");
    for file in ["ComfyUI/python_embeded/python.exe", "ComfyUI/ComfyUI/main.py"] {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), "").unwrap();
    }
    let list = |done: bool| {
        std::fs::write(root.join("claude-hud-assets.json"), json!({"done": done, "files": []}).to_string()).unwrap();
    };
    list(false);
    let mut w = window(Start { cwd: one, store: Store(Some(dir.path().join("kept"))), ..no_claude() });
    w.state_mut().assets.instead = Some(root.clone());
    w.set_size(egui::vec2(1200.0, 1600.0));
    w.run_steps(12);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Asset generation");
    w.get_by_label("Let Claude make assets on this PC").click();
    let until = |w: &mut Harness<'static, Window>, there: &dyn Fn(&Window) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while !there(w.state()) {
            assert!(Instant::now() < end, "it does not come");
            w.step();
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until(&mut w, &|w| w.assets.found.is_some());
    w.run_steps(4);
    if w.state().assets.found.as_ref().unwrap().1.bytes == 0 {
        return; // a PC on which nothing can be made
    }
    let saved = |w: &mut Harness<'static, Window>| {
        let mut storage = Saved::default();
        eframe::App::save(w.state_mut(), &mut storage);
        storage.0["assets_folder"].clone()
    };
    assert_eq!(saved(&mut w), "", "not finished: not taken");
    list(true);
    until(&mut w, &|w| w.start.studio.is_some());
    assert_eq!(w.state().start.studio.as_ref(), Some(&root), "projects can use it");
    assert_eq!(saved(&mut w), root.to_string_lossy());

    // Set up for AMD, but with a ComfyUI that our repair does not know.
    let told = |w: &Harness<'static, Window>| w.query_by_label_contains("3D models may not work").is_some();
    assert!(!told(&w));
    let hip = root.join("ComfyUI/python_embeded/Lib/site-packages/torch/lib/c10_hip.dll");
    std::fs::create_dir_all(hip.parent().unwrap()).unwrap();
    std::fs::write(hip, "").unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    w.run_steps(4);
    assert!(told(&w));
}

#[test]
fn the_settings_of_another_open_project_can_be_picked_and_parts_fold() {
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { cwd: one.clone(), store: store.clone(), ..no_claude() });
    w.state_mut().open_folder(two.clone());
    w.run_steps(12);
    project_settings(&mut w);
    let role = egui::accesskit::Role::ComboBox;
    w.get_by_role_and_label(role, "Project").click();
    w.run_steps(12);
    w.get_all_by_label("one").last().unwrap().click();
    w.run_steps(12);
    assert!(on_screen(&w) == two && w.state().page.is_none(), "the tab stays, and only one page is read");
    group(&mut w, "Context and jobs");
    w.get_by_role_and_label(role, "Context limit").click();
    w.run_steps(12);
    w.get_by_label("150k").click();
    w.run_steps(12);
    assert_eq!((store.project(&one).limit, store.project(&two).limit), (Some(150_000), None));
    assert_eq!(w.state().pane.open[0].app.as_ref().unwrap().mine.limit, Some(150_000), "at once in its tab");
    w.get_by_label("Use the app's defaults").click();
    w.run_steps(12);
    assert_eq!(store.project(&one), Choices::default());

    // Folded, and unfolded again.
    for there in [false, true] {
        w.get_by_label("CONTEXT AND JOBS").click();
        w.run_steps(30);
        assert_eq!(w.query_by_role_and_label(role, "Context limit").is_some(), there);
    }
    // Its tab is closed: the one on screen takes its place.
    let key = w.state().pane.open[0].key;
    w.state_mut().close_now(key);
    w.run_steps(12);
    assert!(w.state().page.is_some());
}

#[test]
fn the_side_panel_starts_with_the_name_and_nothing_else() {
    let (_dir, [one]) = folders(["one"]);
    let mut w = window(Start { cwd: one.clone(), ..no_claude() });
    w.run_steps(12);
    for gone in ["New chat", "Project settings", "Admin", "Search Conversations", &one.to_string_lossy()] {
        assert!(w.query_by_label(gone).is_none(), "{gone}");
    }
    assert_eq!(w.get_all_by_label("one").count(), 2, "on the tab and in the panel");
}

#[test]
fn a_todo_that_claude_removes_leaves_the_panel_at_once() {
    let (dir, [one]) = folders(["one"]);
    let store = with_todos(&one, dir.path(), "- Lamps\n- Doors\n", json!([["Bugs", "Repair the lamps", 0, 1]]));
    let mut w = window(Start { cwd: one.clone(), store, ..no_claude() });
    wait(&mut w, |a| !a.todos.groups.is_empty());
    std::fs::write(one.join("TODO.md"), "- Doors\n").unwrap();
    let done =
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t", "content": "ok"}]}});
    w.state_mut().event(Event::parse(&done.to_string()));
    // Sooner than the next look of its own.
    let since = Instant::now();
    wait(&mut w, |a| a.todos.groups.is_empty());
    assert!(since.elapsed() < crate::todos::EVERY / 2);
}

/// A project with a TODO list that a Claude has written before.
fn with_todos(cwd: &Path, dir: &Path, text: &str, items: serde_json::Value) -> Store {
    std::fs::write(cwd.join("TODO.md"), text).unwrap();
    let store = Store(Some(dir.join("kept")));
    let sources = json!([{"name": "TODO.md", "text": text}]);
    let list = json!({"files": ["TODO.md"], "found": u32::MAX, "left": 0, "sources": sources, "items": items});
    Store::write(store.beside(cwd, "todos"), &list).unwrap();
    store
}

#[test]
fn the_todo_buttons_fit_in_each_look() {
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let (dir, [one]) = folders(["one"]);
        let text = "- Lamps\n- A door that never closes when somebody stands in it\n- Rain\n";
        let long = "Close the door also when somebody stands in it for a long time";
        let items = json!([["Bugs", "Lamps", 0, 1], ["Bugs", long, 0, 2], ["Bugs", "Rain", 0, 3]]);
        let store = with_todos(&one, dir.path(), text, items);
        let mut w = window(Start { cwd: one, look, store, ..no_claude() });
        wait(&mut w, |a| !a.todos.groups.is_empty());
        // Its note names "Tidy TODOs", and this test looks for such buttons.
        w.state_mut().start.no_news = true;
        w.run_steps(12);
        w.get_by_label("Bugs  ·  3").click();
        w.run_steps(20);
        let right = ["Do: Lamps", "Do: Rain"].map(|l| w.get_by_label(l).rect().right());
        assert!(right[0] == right[1] && right[0] < w.state().shown_at.left(), "{right:?}");
        let gap = w.get_by_label("Do: Lamps").rect().left() - w.get_by_label("Tidy: Lamps").rect().right();
        assert!((0.0..8.0).contains(&gap), "side by side: {gap}");
        let gap = w.get_by_label("Tidy: Lamps").rect().left() - w.get_by_label("Qidy: Lamps").rect().right();
        assert!((0.0..8.0).contains(&gap), "Qidy left of Tidy: {gap}");
        // The whole group in one message: then none of its items can be queued a second time.
        let all = w.get_by_label("Do Group: Bugs");
        assert!((all.rect().right() - right[0]).abs() < 2.0, "{:?} {right:?}", all.rect());
        let title =
            w.get_by(|n| n.label().is_some_and(|l| l.starts_with("Bugs ") && l.ends_with("· 3") || l == "Bugs  ·  3"));
        let title = title.rect();
        assert!(
            title.y_range().contains(all.rect().center().y),
            "on the line of the title: {title:?} {:?}",
            all.rect()
        );
        // The title has an empty edge on its right.
        let edge = w.ctx.global_style().spacing.button_padding.x;
        let tidy = w.get_by_label("Tidy Group: Bugs").rect();
        assert!(title.right() - edge <= tidy.left() && tidy.right() <= all.rect().left(), "{title:?} {tidy:?}");
        w.state_mut().chat.busy = true;
        w.get_by_label("Do Group: Bugs").click();
        w.run_steps(4);
        assert_eq!(w.state().timed.len(), 1);
        let text = &w.state().timed[0].text;
        assert!(
            text.starts_with("Resolve the TODO group: Bugs (3 items)\nTODO.md, about line:\n- 1: Lamps\n- 2: Close"),
            "{text}"
        );
        assert!(!text.contains("at a time") && text.contains("AskUserQuestion"), "{text}");
        assert!(text.contains("search the shared notes") && !text.contains('{'), "{text}");
        assert!(text.contains("First check whether it is out of date, in the code"), "{text}");
        for label in ["Group queued: Bugs", "Queued: Lamps", "Queued: Rain"] {
            assert!(w.query_by_label(label).is_some(), "{label}");
        }
        let any = w.query_by_label_contains("Tidy").or_else(|| w.query_by_label_contains("Qidy"));
        assert!(any.is_none(), "one of the three at a time");
        // Taken back, the list can be tidied: no questions and no work.
        w.state_mut().timed.clear();
        w.run_steps(4);
        w.get_by_label("Tidy: Rain").click();
        w.run_steps(4);
        assert!(w.query_by_label("Queued: Rain").is_some() && w.query_by_label("Tidy: Lamps").is_some());
        w.get_by_label("Tidy Group: Bugs").click();
        w.run_steps(4);
        assert!(w.query_by_label("Group queued: Bugs").is_some());
        let begins = [
            "Bring this TODO up to date: Rain\nTODO.md, about line 3",
            "Bring this group of TODOs up to date: Bugs (3 items)",
        ];
        for (m, begins) in w.state().timed.iter().zip(begins) {
            assert!(m.idle && m.text.starts_with(begins) && !m.text.contains('{'), "{}", m.text);
            assert!(m.text.contains("Start no work") && !m.text.contains("AskUserQuestion"), "{}", m.text);
            // Short: what to do with each item, and nothing of how to research it (owner, 2027-01-01).
            assert!(m.text.contains("look in the code") && m.text.len() < 1100, "{} {}", m.text.len(), m.text);
        }
        // Claude has them now: no message waits, and they still say "Queued" until its turn ends (owner, 2027-01-01).
        let given: Vec<String> = w.state_mut().timed.drain(..).map(|m| m.text).collect();
        w.state_mut().chat.tidies = given;
        w.run_steps(4);
        assert!(w.query_by_label("Queued: Rain").is_some() && w.query_by_label("Group queued: Bugs").is_some());
        w.state_mut().chat.tidies.clear();
        w.run_steps(4);
        assert!(w.query_by_label("Tidy: Rain").is_some() && w.query_by_label("Queued: Rain").is_none());
    }
}

#[test]
fn the_todo_list_stands_under_the_name_and_can_be_switched_off() {
    let (dir, [one]) = folders(["one"]);
    let text = "## Bugs\n- **Lamps go out:** after a while\n- [x] Old\n## Later\n- Store page\n";
    let items = json!([["Bugs", "Repair the lamps", 0, 2], ["Later", "Write the store page", 0, 5]]);
    let store = with_todos(&one, dir.path(), text, items);
    let mut w = window(Start { cwd: one.clone(), store, ..no_claude() });
    wait(&mut w, |a| !a.todos.groups.is_empty());
    w.run_steps(12);
    let left = w.state().shown_at.left();
    assert!(w.get_by_label("TODO  ·  2").rect().right() < left);
    assert!(w.query_by_label("Repair the lamps").is_none(), "the groups are folded at first");
    assert!(w.query_by_label("Update").is_none(), "a test starts no Claude");
    w.get_by_label("Bugs  ·  1").click();
    w.run_steps(12);
    w.get_by_label("Repair the lamps").click();
    w.run_steps(4);
    let shown = crate::view::SHOWN.with_borrow(|s| s.last().cloned());
    assert!(shown.is_some_and(|s| s.contains("TODO.md")), "a click opens the file");
    assert!(w.query_by_label("Do Group: Bugs").is_none(), "not for one item");
    // "Do": a message for the conversation on screen once it is idle, one for each item. A draft stays.
    w.state_mut().chat.busy = true;
    w.state_mut().input = "a draft".into();
    w.get_by_label("Do: Repair the lamps").click();
    w.run_steps(4);
    w.get_by_label("Queued: Repair the lamps").click();
    w.get_by_label("Later  ·  1").click();
    w.run_steps(12);
    w.get_by_label("Do: Write the store page").scroll_to_me();
    w.run_steps(12);
    w.get_by_label("Do: Write the store page").click();
    w.run_steps(4);
    let waits = &w.state().timed;
    assert!(waits.len() == 2 && waits.iter().all(|m| m.idle && m.here.is_some() && m.problem.is_none()));
    let begins =
        "Resolve the TODO: Repair the lamps\nTODO.md, about line 2, under \"Bugs\", begins: Lamps go out: after";
    assert!(waits[0].text.starts_with(begins), "{}", waits[0].text);
    assert!(waits[0].text.contains("search the shared notes") && !waits[0].text.contains('{'), "{}", waits[0].text);
    assert_eq!(w.state().input, "a draft");
    // Taken back there, it can be clicked again.
    w.state_mut().timed.remove(0);
    w.run_steps(4);
    assert!(w.query_by_label("Do: Repair the lamps").is_some());
    assert!(w.query_by_label("Queued: Write the store page").is_some());
    w.state_mut().start.no_todos = true;
    w.run_steps(4);
    assert!(w.query_by_label("TODO  ·  2").is_none());
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["todos"], "false");
}

#[test]
fn the_todo_list_is_written_when_a_chat_starts_or_was_compacted() {
    let (dir, [one, two]) = folders(["one", "two"]);
    // Unchanged files need no Claude, so none is missed here.
    let store = with_todos(&one, dir.path(), "- Lamps\n", json!([["Bugs", "Repair the lamps", 0, 1]]));
    let start = || Start { store: store.clone(), makes_todos: true, ..no_claude() };
    let mut w = window(Start { cwd: one.clone(), ..start() });
    wait(&mut w, |a| !a.todos.groups.is_empty() && a.todos_due.is_none());
    // The buttons are back once the first look is done.
    let settled = |w: &mut Harness<'_, Window>| {
        let end = Instant::now() + Duration::from_secs(10);
        // And they stay where they are: a click must not meet the one beside it.
        let (mut still, mut last) = (0, None);
        while still < 10 {
            assert!(Instant::now() < end, "still at work");
            w.run_steps(2);
            std::thread::sleep(Duration::from_millis(10));
            let now = w.query_by_label("Update").map(|b| b.rect());
            still = if now.is_some() && now == last { still + 1 } else { 0 };
            last = now;
        }
    };
    settled(&mut w);
    assert!(w.query_by_label("Nothing had to be changed").is_none(), "nobody has asked");
    w.get_by_label("Update").click();
    wait(&mut w, |a| a.todos_note.is_some());
    w.run_steps(4);
    assert!(w.query_by_label("Nothing had to be changed").is_some(), "{:?}", w.state().todos_note);
    let key = store.beside(&one, "todos").unwrap().file_stem().unwrap().to_string_lossy().into_owned();
    let cost = json!({key: {"name": "one", "usd": 0.0123, "read": 1, "written": 1, "lists": 1, "updates": 0}});
    Store::write(Some(store.0.as_ref().unwrap().join("todos/spent.json")), &cost).unwrap();
    let mut other = window(Start { cwd: one.clone(), ..start() });
    wait(&mut other, |a| !a.todos.groups.is_empty());
    settled(&mut other);
    assert!(other.query_by_label("by Haiku").is_some() && other.query_by_label("1.2 cents").is_none());
    // Off screen it waits.
    w.state_mut().start.no_todos = true;
    // After a "Tidy" or "Qidy" it is brought up to date, once its turn has ended; after other work not.
    let said = |text: &str| json!({"type":"user","uuid":"u","isReplay":true,"message":{"role":"user","content":text}}).to_string();
    let ended = r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#;
    for (text, due) in [
        ("Resolve the TODO: Lamps", None),
        ("Bring this TODO up to date: Lamps", Some(crate::todos::Why::Update)),
        ("Bring this group of TODOs up to date: Bugs (2 items)", Some(crate::todos::Why::Update)),
    ] {
        w.state_mut().todos_due = None;
        w.state_mut().event(Event::parse(&said(text)));
        assert_eq!(w.state().todos_due, None, "not before the turn has ended: {text}");
        w.state_mut().event(Event::parse(ended));
        assert_eq!(w.state().todos_due, due, "{text}");
    }
    w.state_mut().todos_due = None;
    w.state_mut().event(Event::parse(r#"{"type":"system","subtype":"compact_boundary"}"#));
    w.run_steps(4);
    assert_eq!(w.state().todos_due, Some(crate::todos::Why::Update));
    w.state_mut().event(Event::parse(r#"{"type":"conversation_reset","trigger":"clear"}"#));
    assert_eq!(w.state().todos_due, Some(crate::todos::Why::Fresh));
    w.state_mut().start.no_todos = false;
    w.run_steps(4);
    assert_eq!(w.state().todos_due, None);
    // While the list is being written it waits: else it would be lost.
    let key = w.state().todos.key.clone();
    let busy = crate::todos::busy(&key);
    w.state_mut().todos_due = Some(crate::todos::Why::Update);
    w.run_steps(4);
    assert_eq!(w.state().todos_due, Some(crate::todos::Why::Update));
    drop(busy);
    w.run_steps(4);
    assert_eq!(w.state().todos_due, None);
    // Without a list one is made. A failure is said once, and only a click tries again.
    let mut w = window(Start { cwd: two, ..start() });
    wait(&mut w, |a| a.todos_note.is_some());
    w.run_steps(12);
    assert!(w.query_by_label_contains("The list could not be written: Claude did not start").is_some());
    assert!(w.query_by_label("Make the list").is_some() && w.state().todos_due.is_none());
    // The folders of the app itself are no projects.
    let own = store.chat_folder().unwrap();
    std::fs::create_dir_all(&own).unwrap();
    let mut w = window(Start { cwd: own, ..start() });
    w.run_steps(12);
    assert!(w.query_by_label("TODO").is_none() && w.query_by_label("Make the list").is_none());
}

#[test]
fn the_check_of_background_jobs_is_a_setting_of_the_app_and_of_a_project() {
    let (dir, [one, _]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let role = egui::accesskit::Role::ComboBox;
    for (button, preset) in [("Settings", "after 15 min"), ("Project settings", "App default: after 30 min")] {
        let mut w = window(Start {
            cwd: one.clone(),
            store: store.clone(),
            defaults: store.defaults().unwrap_or_default(),
            ..no_claude()
        });
        w.run_steps(3);
        if button == "Settings" {
            w.get_by_label(button).click();
            w.run_steps(12);
            group(&mut w, "Working by itself");
        } else {
            project_settings(&mut w);
            group(&mut w, "Context and jobs");
        }
        w.get_by_role_and_label(role, "Check background jobs").scroll_to_me();
        w.run_steps(12);
        w.get_by_role_and_label(role, "Check background jobs").click();
        w.run_steps(12);
        assert!(w.query_all_by_label_contains(preset).count() > 0, "{button}");
        w.get_all_by_label(if button == "Settings" { "after 30 min" } else { "Off" }).last().unwrap().click();
        w.run_steps(12);
        assert_eq!(w.state().chat.auto.check, if button == "Settings" { 30 } else { 0 }, "at once");
    }
    assert_eq!((store.defaults().unwrap().check, store.project(&one).check), (Some(30), Some(0)));
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_looks_after_its_server_and_leaves_it() {
    let dir = tempfile::tempdir().unwrap();
    let say = "Start this server with the Bash tool and run_in_background, for me to test in the browser: \
               python -m http.server 48290 --bind 127.0.0.1 . Then say that it runs, and end your turn.";
    let mut start = Start { say: Some(say.into()), ..haiku_start(dir.path(), "Bash,PowerShell,Read") };
    start.extra_args.extend(["--allowedTools", "Bash,PowerShell,Read"].map(str::to_owned));
    let mut w = window(start);
    wait(&mut w, |a| !a.chat.busy && a.chat.auto.next_look().is_some());
    w.state_mut().chat.auto.quiet();
    wait(&mut w, |a| a.chat.busy);
    wait(&mut w, |a| !a.chat.busy);
    println!("{:#?}", texts(&w.state().chat));
    let chat = &w.state().chat;
    assert!(notes(chat).iter().any(|n| n.contains("Health check")));
    assert!(chat.tasks.len() == 1 && chat.auto.next_look().is_none(), "it stays, and is not checked again");
}

#[test]
fn holding_questions_after_a_reset_is_chosen_for_each_mode_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { store: store.clone(), ..no_claude() });
    w.run_steps(3);
    w.get_by_label("Settings").click();
    w.run_steps(12);
    group(&mut w, "Working by itself");
    for (label, n) in [("Hold questions, Restart", 0), ("Hold questions, AutoTODOs", 1)] {
        let role = egui::accesskit::Role::ComboBox;
        w.get_by_role_and_label(role, label).scroll_to_me();
        w.run_steps(12);
        w.get_by_role_and_label(role, label).click();
        w.run_steps(12);
        w.get_all_by_label("Off").last().unwrap().click();
        w.run_steps(12);
        let kept = store.defaults().unwrap();
        assert_eq!((kept.hold_compact, kept.hold_run), (Some(false), (n == 1).then_some(false)), "{label}");
    }
    assert!(!w.state().chat.auto.hold_compact && !w.state().chat.auto.hold_run, "at once, also in open conversations");
}

#[test]
fn a_time_is_read_as_people_write_it() {
    use crate::timed::{shown, when, written};
    use claude_link::clock::{Local, at, local};
    // A Wednesday, 14:00 wherever this runs.
    let now = at(Local { year: 2026, month: 12, day: 23, hour: 14, minute: 0, weekday: 0 }).unwrap();
    assert_eq!(local(now).unwrap().weekday, 3);
    for (text, minutes) in [
        ("45", 45),
        ("45m", 45),
        ("in 1h 30m", 90),
        ("1h30", 0),
        ("2 hours", 120),
        ("1 day", 1440),
        ("14:30", 30),
        ("2:30 pm", 30),
        ("3PM", 60),
        ("9:00", 19 * 60),
        ("9am", 19 * 60),
        ("12 am", 10 * 60),
        ("tomorrow 14:00", 1440),
        ("tomorrow at 2 pm", 1440),
        ("fri 14:00", 2 * 1440),
        ("wednesday 13:00", 7 * 1440 - 60),
        ("wednesday 15:00", 60),
        ("2026-12-31 14:00", 8 * 1440),
        // Over, or no time at all.
        ("today 13:00", 0),
        ("2026-12-01 14:00", 0),
        ("2026-02-31 14:00", 0),
        ("0", 0),
        ("25:00", 0),
        ("13 pm", 0),
        ("99999999999999999999", 0),
        ("9999999999999 days", 0),
        ("later", 0),
        ("ä:30", 0),
        ("", 0),
    ] {
        assert_eq!(when(text, now), (minutes > 0).then(|| now + minutes * 60), "{text}");
    }
    for minutes in [30, 1440, 2 * 1440, 6 * 1440, 9 * 1440] {
        let then = now + minutes * 60;
        assert_eq!(when(&written(then, now), now), Some(then), "{}", written(then, now));
    }
    assert!(shown(now + 86_400, now).starts_with("tomorrow "));
}

/// The time of the first one has come.
fn due(w: &mut Harness<'static, Window>) {
    w.state_mut().timed[0].at = crate::timed::now();
    // It tries once a second.
    std::thread::sleep(Duration::from_millis(1100));
    w.run_steps(4);
}

#[test]
fn a_message_gets_a_time_and_others_are_sent_meanwhile() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = Store(Some(home.path().into()));
    let mut w = window(Start { cwd: dir.path().into(), store: store.clone(), ..no_claude() });
    w.run_steps(12);
    let place = |w: &Harness<'static, Window>, n: &str| w.get_by_label(n).rect();
    let (stop, timer, mic) = (place(&w, "Stop"), place(&w, "Timer"), place(&w, "Speak"));
    assert!(stop.right() < timer.left() && timer.right() < mic.left() && timer.top() == mic.top());

    // One in 2 hours, one before it.
    for (text, time) in [("later", "2 h"), ("sooner", "15 min")] {
        w.state_mut().input = text.into();
        w.get_by_label("Timer").click();
        w.run_steps(4);
        w.get_by_label(time).click();
        w.run_steps(3);
        w.get_by_label("Set timer").click();
        w.run_steps(4);
        assert!(w.state().input.is_empty() && w.state().timing.is_none());
    }
    let texts = |w: &Harness<'static, Window>| w.state().timed.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&w), ["sooner", "later"]);
    assert_eq!(crate::timed::read(&store, dir.path()).len(), 2, "saved");
    assert!(crate::timed::next(&store, dir.path(), crate::timed::now()).is_some());

    // Neither an unknown time nor a command of the app is taken, and the words stay.
    for (text, time) in [("words", "soon"), ("!dir", "15m"), ("/diff", "15m")] {
        w.state_mut().input = text.into();
        w.state_mut().timing = Some(crate::timed::Choosing { time: time.into(), ..Default::default() });
        w.run_steps(3);
        w.get_by_label("Set timer").click();
        w.run_steps(4);
        assert_eq!((w.state().input.as_str(), w.state().timed.len()), (text, 2));
        assert!(w.state().timing.as_ref().is_some_and(|t| t.problem.is_some()));
    }
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    assert!(w.state().timing.is_none());

    // A message without a time does not wait, and what is being written stays when one is due.
    w.state_mut().input = "a draft".into();
    due(&mut w);
    assert_eq!(w.state().input, "a draft");
    assert!(w.state().timed[0].problem.is_some(), "there is no Claude here, so it is kept");
    w.state_mut().input.clear();

    // Edit brings back text and time.
    w.state_mut().timed.remove(0);
    w.run_steps(3);
    w.get_by_label("Edit").click();
    w.run_steps(4);
    assert_eq!(w.state().input, "later");
    assert!(crate::timed::when(&w.state().timing.as_ref().unwrap().time, crate::timed::now()).is_some());
    assert!(w.state().timed.is_empty() && crate::timed::read(&store, dir.path()).is_empty());
}

#[test]
fn a_message_waits_until_claude_is_idle() {
    use crate::timed::{next, now, read};
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = Store(Some(home.path().into()));
    let mut w = window(Start { cwd: dir.path().into(), store: store.clone(), ..no_claude() });
    w.run_steps(12);
    // The card for a time has no button for it: Enter alone sends "When idle".
    w.get_by_label("Timer").click();
    w.run_steps(4);
    assert!(w.query_by_label("When idle").is_none());
    w.state_mut().timing = None;
    w.state_mut().chat.busy = true;
    for text in ["first", "second"] {
        w.state_mut().when_idle(crate::timed::Timed { text: text.into(), ..Default::default() });
        w.run_steps(4);
    }
    // Edited, it is a message in the field like any other.
    w.get_all_by_label("Edit").nth(1).unwrap().click();
    w.run_steps(4);
    assert!(w.state().timing.is_none() && w.state().input == "second", "{}", w.state().input);
    w.state_mut().input.clear();
    w.state_mut().when_idle(crate::timed::Timed { text: "second".into(), ..Default::default() });
    w.run_steps(4);
    assert_eq!(w.get_all_by_label("When Claude is idle").count(), 2);
    let kept = read(&store, dir.path());
    assert!(kept.len() == 2 && kept.iter().all(|m| m.idle));
    let later = now() + 100_000;
    assert_eq!(next(&store, dir.path(), later), Some(later), "its project is started, however late");
    // At work, however long: it is not sent, and it is never too late.
    w.state_mut().timed.iter_mut().for_each(|m| m.at -= 100_000);
    let tried = |w: &mut Harness<'static, Window>| {
        std::thread::sleep(Duration::from_millis(1100));
        w.run_steps(4);
        w.state().timed.iter().filter(|m| m.problem.is_some()).count()
    };
    assert_eq!(tried(&mut w), 0);
    assert!(w.state().at_rest.is_empty());
    // Idle, but not for long enough yet.
    w.state_mut().chat.busy = false;
    assert_eq!(tried(&mut w), 0);
    let long_ago = |w: &mut Harness<'static, Window>| {
        w.state_mut().at_rest.values_mut().for_each(|at| *at -= Duration::from_secs(10));
    };
    assert_eq!(w.state().at_rest.len(), 1);
    // A timer of Claude that is still to ring: not idle. One that rang does not count.
    let ring = |w: &mut Harness<'static, Window>, at: u64| {
        let told = json!({"scheduledFor": at as f64 * 1000.0});
        timer_call("ScheduleWakeup", json!({"reason": "r"}), told)
            .iter()
            .for_each(|l| w.state_mut().chat.apply(Event::parse(l)));
        w.state_mut().chat.busy = false;
    };
    ring(&mut w, now() + 600);
    long_ago(&mut w);
    assert_eq!(tried(&mut w), 0);
    ring(&mut w, now() - 5);
    assert!(w.state().chat.at_rest());
    w.run_steps(2);
    long_ago(&mut w);
    assert!(tried(&mut w) > 0, "it was tried; there is no Claude here");
}

#[test]
fn the_order_of_messages_for_an_idle_claude_is_changed_with_arrows() {
    use crate::timed::{Timed, now, read};
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = Store(Some(home.path().into()));
    let one = |text: &str, at: u64, idle: bool| Timed { at, idle, text: text.into(), ..Timed::default() };
    let lost = Timed { problem: Some("lost".into()), ..one("lost", now() - 25, true) };
    let all = [one("a", now() - 30, true), lost, one("b", now() - 20, true), one("c", now() - 10, true)];
    let mut w = window(Start { cwd: dir.path().into(), store: store.clone(), ..no_claude() });
    w.run_steps(12);
    w.state_mut().chat.busy = true;
    let all = all.into_iter().zip(1..).map(|(m, id)| Timed { id, here: Some(1), ..m });
    w.state_mut().timed = all.collect();
    w.run_steps(3);
    let mut click = |label: &str, order: &str| {
        w.get_by_label(label).click();
        w.run_steps(4);
        let shown: Vec<_> = w.state().timed.iter().map(|m| m.text.clone()).collect();
        assert_eq!(shown.join(" "), order, "{label}");
        let kept: Vec<_> = read(&store, dir.path()).into_iter().map(|m| m.text).collect();
        assert_eq!(kept, shown, "saved");
    };
    // The newest first, past the one that was not sent. The ends stay where they are.
    click("Move message 3 up", "a lost c b");
    click("Move message 2 up", "c lost a b");
    click("Move message 1 up", "c lost a b");
    click("Move message 3 down", "c lost a b");
    click("Move message 1 down", "a lost c b");
    // One with a time stands above them and has no arrows.
    w.state_mut().timed.push(Timed { id: 99, ..one("timed", now() + 600, false) });
    w.run_steps(3);
    w.get_by_label("Move message 2 up").click();
    w.run_steps(4);
    assert_eq!(w.state().timed.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["timed", "c", "lost", "a", "b"]);
    assert!(w.query_by_label("Move message 4 up").is_none());
    // The topmost one is tried first.
    w.state_mut().timed.retain(|m| m.idle && m.problem.is_none());
    w.state_mut().chat.busy = false;
    w.run_steps(3);
    w.state_mut().at_rest.values_mut().for_each(|at| *at -= Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(1100));
    w.run_steps(1);
    assert!(w.state().timed[0].text == "c" && w.state().timed[0].problem.is_some(), "there is no Claude here");
}

#[test]
fn a_tab_counts_the_questions_that_wait() {
    let mut w = window(no_claude());
    w.run_steps(4);
    assert_eq!(w.state().questions(), 0);
    let line = |id: &str, text: &str| {
        json!({"type":"assistant","message":{"id":id,"content":[{"type":"text","text":text}]}}).to_string()
    };
    let text = "Done.\n\nASK LATER: Which color?\n\nASK LATER: Which size?";
    w.state_mut().chat.apply(Event::parse(&line("m1", text)));
    w.state_mut().chat.apply(Event::parse(&json!({"type":"result","subtype":"success","is_error":false}).to_string()));
    w.run_steps(4);
    assert_eq!(w.state().questions(), 2, "{:?}", w.state().chat.auto.saved());
}

#[test]
fn a_timed_message_that_was_missed_waits_for_the_owner() {
    use crate::timed::{LATE, Timed, now, read, write};
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = Store(Some(home.path().into()));
    let missed = Timed { at: now() - LATE - 60, text: "old news".into(), ..Timed::default() };
    write(&store, dir.path(), &[missed]).unwrap();
    let mut w = window(Start { cwd: dir.path().into(), store: store.clone(), ..no_claude() });
    w.run_steps(12);
    assert!(w.state().timed[0].problem.is_some());
    assert!(!w.state().chat.items.iter().any(|i| matches!(i, Item::User { .. })), "it was not sent");
    assert_eq!(w.state().waits_for_time(), 0, "nothing to ask at the cross");
    w.get_by_label("Delete").click();
    w.run_steps(3);
    assert!(read(&store, dir.path()).is_empty());
}

/// Closed, Claude may have been idle for days: what the message says may no longer be right.
#[test]
fn a_message_for_an_idle_claude_is_not_sent_after_the_app_was_closed() {
    use crate::timed::{Timed, next, now, read, write};
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    [&a, &b].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
    let store = Store(Some(home.path().into()));
    let waits = |d: &Path| {
        write(&store, d, &[Timed { at: now(), idle: true, text: "go on".into(), ..Timed::default() }]).unwrap();
    };
    let open = |again: Option<Again>| {
        let last = Kept { projects: vec![(a.clone(), None), (b.clone(), None)], ..Kept::default() };
        let mut w = windows(Start { store: store.clone(), again, ..no_claude() }, Restart::Conversations, last, None);
        w.run_steps(12);
        w
    };
    [&a, &b].iter().for_each(|d| waits(d));
    let mut w = open(None);
    assert!(w.state().timed[0].problem.is_some() && w.state().waits_for_time() == 0);
    assert!(w.query_by_label_contains("Not sent").is_some());
    assert!(
        w.state().pane.open[1].app.is_none() && next(&store, &b, now()).is_none(),
        "the other one is not started for it"
    );
    // Also when the app goes over into a new version before the owner looked at it.
    drop(w);
    w = open(Some(Again::default()));
    assert!(w.state().timed[0].problem.is_some() && w.state().pane.open[1].app.is_none());
    // The owner still wants it: it goes out like any other.
    w.get_by_label("Send now").click();
    w.run_steps(1);
    let m = read(&store, &a).pop().unwrap();
    assert!(!m.idle && m.problem.is_none(), "{m:?}");
    // A tab that was closed and comes back.
    waits(&b);
    w.state_mut().open_folder(b.clone());
    assert!(read(&store, &b)[0].problem.is_none(), "it was open all the time");
    let key = w.state().pane.open[1].key;
    w.state_mut().close_now(key);
    w.run_steps(4);
    waits(&b);
    w.state_mut().open_folder(b.clone());
    assert!(read(&store, &b)[0].problem.is_some());
    // A new version of the app is no end: Claude goes on meanwhile.
    drop(w);
    [&a, &b].iter().for_each(|d| waits(d));
    let w = open(Some(Again::default()));
    let open = &w.state().pane.open;
    assert!(open.iter().all(|p| p.app.as_ref().is_some_and(|a| a.timed[0].idle)), "both run");
    assert!([&a, &b].iter().all(|d| read(&store, d).iter().all(|m| m.problem.is_none())));
}

#[test]
fn a_timed_message_wakes_a_project_that_was_not_on_screen() {
    use crate::timed::{Timed, now, write};
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    [&a, &b].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
    let store = Store(Some(home.path().into()));
    write(&store, &b, &[Timed { at: now(), text: "go on".into(), ..Timed::default() }]).unwrap();
    let last = Kept { projects: vec![(a.clone(), None), (b, None)], ..Kept::default() };
    let mut w = windows(Start { store, ..no_claude() }, Restart::Conversations, last, None);
    w.run_steps(12);
    let open = &w.state().pane.open;
    assert!(open[0].app.is_some() && open[1].app.is_some(), "it runs, but is not shown");
    assert_eq!(w.state().app().unwrap().start.cwd, a);
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_timed_messages_go_into_their_conversations() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        store: Store(Some(home.path().into())),
        model: Some("haiku".into()),
        say: Some("Reply with the word apple.".into()),
        extra_args: ["--setting-sources", "project"].map(str::to_owned).into(),
        ..Start::default()
    });
    let set = |w: &mut Harness<'static, Window>, text: &str| {
        w.state_mut().input = text.into();
        w.get_by_label("Timer").click();
        w.run_steps(4);
        w.get_by_label("2 h").click();
        w.run_steps(3);
        w.get_by_label("Set timer").click();
        w.run_steps(4);
    };
    w.run_steps(12);
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id.is_some());
    let first = w.state().chat.session_id.clone();
    let count = |c: &Chat| c.items.iter().filter(|i| matches!(i, Item::User { .. })).count();

    // On screen, beside a draft.
    set(&mut w, "Reply with the word banana.");
    w.state_mut().input = "a draft".into();
    due(&mut w);
    assert!(w.state().timed.is_empty());
    wait(&mut w, |a| !a.chat.busy && count(&a.chat) == 2);
    assert_eq!((w.state().input.as_str(), &w.state().chat.session_id), ("a draft", &first));

    // Its conversation was closed for a new one: it goes on behind that.
    set(&mut w, "Reply with the word cherry.");
    w.state_mut().new_chat();
    w.run_steps(4);
    // For an empty conversation that is gone.
    set(&mut w, "Reply with the word date.");
    w.state_mut().new_chat();
    w.run_steps(4);
    let now = crate::timed::now();
    w.state_mut().timed.iter_mut().for_each(|m| m.at = now);
    wait(&mut w, |a| a.timed.is_empty() && a.parked.len() == 2 && a.parked.iter().all(|p| !p.chat.busy));
    let old = w.state().parked.iter().find(|p| p.chat.session_id == first).expect("the same conversation");
    assert_eq!(count(&old.chat), 3);
    assert!(old.chat.items.iter().any(|i| matches!(i, Item::Text(t) if t.to_lowercase().contains("cherry"))));
    let new = w.state().parked.iter().find(|p| p.chat.session_id != first).expect("a new one");
    assert!(new.chat.items.iter().any(|i| matches!(i, Item::Text(t) if t.to_lowercase().contains("date"))));
    assert!(w.state().chat.items.is_empty(), "the one on screen is left alone");
}

/// A call of Claude and its answer, as they come from the process.
fn timer_call(name: &str, input: serde_json::Value, told: serde_json::Value) -> [String; 2] {
    let call = json!({"type":"tool_use","id":format!("{name}{input}"),"name":name,"input":input});
    let answer = json!({"type":"tool_result","tool_use_id":call["id"],"content":"ok"});
    [
        json!({"type":"assistant","message":{"id":"m","content":[call]}}).to_string(),
        json!({"type":"user","message":{"content":[answer]},"tool_use_result":told}).to_string(),
    ]
}

#[test]
fn timers_that_claude_set_are_known_until_they_are_over() {
    use claude_link::clock::{Local, at};
    let when = |day, hour, minute| at(Local { year: 2026, month: 12, day, hour, minute, weekday: 0 }).unwrap();
    let mut chat = Chat::default();
    let feed = |chat: &mut Chat, name: &str, input, told| {
        timer_call(name, input, told).iter().for_each(|l| chat.apply(Event::parse(l)));
    };
    let ms = |at: u64| at as f64 * 1000.0 + 479.7;
    let times = |chat: &mut Chat, now| chat.timers.at(now).iter().map(|t| (t.id.clone(), t.at)).collect::<Vec<_>>();
    // The real one of 2026-12-25: planned for 5:43, ten minutes late each time.
    let check = json!({"cron":"13,43 * * * *","prompt":"look"});
    let told = json!({"id":"a","recurring":true,"nextFireAt":ms(when(25, 5, 53))});
    feed(&mut chat, "CronCreate", check, told);
    let once = json!({"id":"b","recurring":false,"nextFireAt":ms(when(25, 15, 3))});
    feed(&mut chat, "CronCreate", json!({"cron":"3 15 25 12 *","prompt":"end"}), once);
    feed(&mut chat, "ScheduleWakeup", json!({"reason":"r"}), json!({"scheduledFor":ms(when(25, 5, 40))}));
    let id = |id: &str, at| (id.to_owned(), Some(at));
    let (a, b) = (|h, m| id("a", when(25, h, m)), id("b", when(25, 15, 3)));
    assert_eq!(times(&mut chat, when(25, 5, 30)), [id("wakeup", when(25, 5, 40)), a(5, 53), b.clone()]);
    assert_eq!(times(&mut chat, when(25, 5, 41)), [a(5, 53), b.clone()]);
    assert_eq!(times(&mut chat, when(25, 5, 54)), [a(6, 23), b.clone()]);
    // The computer slept.
    assert_eq!(times(&mut chat, when(25, 9, 0)), [a(9, 23), b]);
    assert_eq!(times(&mut chat, when(25, 16, 0)), [a(16, 23)], "the other one rang once");

    // Refused, or in a form of a later version: nothing changes.
    feed(&mut chat, "CronDelete", json!({"id":"other"}), json!({}));
    feed(&mut chat, "CronCreate", json!({}), json!({"new":1}));
    feed(&mut chat, "CronList", json!({}), json!([]));
    assert_eq!(times(&mut chat, when(25, 16, 0)).len(), 1);
    // The list counts, and a time we can't work out is not made up.
    let jobs =
        json!({"jobs":[{"id":"c","cron":"0 9 * * MON","recurring":true,"nextFireAt":ms(when(28, 9, 0)),"prompt":"p"}]});
    feed(&mut chat, "CronList", json!({}), jobs);
    assert_eq!(times(&mut chat, when(25, 16, 0)), [id("c", when(28, 9, 0))]);
    assert_eq!(times(&mut chat, when(28, 9, 1)), [("c".into(), None)]);
    feed(&mut chat, "CronDelete", json!({"id":"c"}), json!({"id":"c"}));
    assert!(chat.timers.is_empty());

    for (cron, first, next) in [
        ("0 9 * * 1-5", when(25, 9, 0), when(28, 9, 0)), // Friday to Monday
        ("*/20 * * * *", when(25, 9, 45), when(25, 10, 5)),
        ("30 8 1,27 * *", when(25, 8, 30), 0), // not a time of it at all
        ("0 0 27 * 7", when(20, 0, 0), when(27, 0, 0)),
    ] {
        let told = json!({"id":cron,"recurring":true,"nextFireAt":ms(first)});
        feed(&mut chat, "CronCreate", json!({"cron":cron,"prompt":""}), told);
        assert_eq!(times(&mut chat, first), [(cron.to_owned(), (next > 0).then_some(next))], "{cron}");
        feed(&mut chat, "CronDelete", json!({"id":cron}), json!({}));
    }
}

#[test]
fn a_timer_of_claude_is_shown_and_ends_with_its_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), ..no_claude() });
    let at = (crate::timed::now() + 1790) as f64 * 1000.0;
    let lines = timer_call(
        "CronCreate",
        json!({"cron":"13,43 * * * *","prompt":"Check the windows\nand more"}),
        json!({"id":"a","recurring":true,"nextFireAt":at}),
    );
    lines.iter().for_each(|l| w.state_mut().chat.apply(Event::parse(l)));
    w.run_steps(12);
    let line = w.get_by_label_contains("Claude's timer · ").rect();
    assert!(w.query_by_label_contains(" · in 30m").is_some());
    let text = w.get_by_label("Check the windows").rect();
    assert!(line.right() < text.left() && text.bottom() < w.get_by_label("Timer").rect().top());

    // In the file of a conversation that is opened again it is over.
    let file = dir.path().join("s.jsonl");
    std::fs::write(&file, lines.join("\n").replace("tool_use_result", "toolUseResult")).unwrap();
    let saved = crate::history::load(&file).unwrap();
    assert!(saved.timers.is_empty() && !saved.items.is_empty());

    w.state_mut().chat.apply(Event::Exited { stderr: String::new() });
    w.run_steps(4);
    assert!(w.query_by_label_contains("Claude's timer").is_none());
}

/// Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_claude_tells_when_its_timer_rings() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: dir.path().into(),
        model: Some("haiku".into()),
        say: Some("Use ToolSearch to load CronCreate, then set a recurring job with cron \"*/30 * * * *\" and the prompt \"hello\". Do nothing else.".into()),
        extra_args: ["--setting-sources", "project", "--allowedTools", "CronCreate"].map(str::to_owned).into(),
        ..Start::default()
    });
    wait(&mut w, |a| !a.chat.busy && a.chat.session_id.is_some());
    let now = crate::timed::now();
    let all = w.state_mut().chat.timers.at(now).to_vec();
    println!("{all:?}");
    assert!(matches!(&all[..], [t] if t.text == "hello" && t.at.is_some_and(|at| at > now && at <= now + 3600)));
}

#[test]
fn the_buttons_take_half_the_conversation_at_most() {
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        for width in [1500.0, 1900.0, 2560.0] {
            w.set_size(egui::vec2(width, 900.0));
            w.run_steps(12);
            let first = w.get_by_label("Cleanup").rect();
            let send = w.get_by_label("Send").rect();
            let (wide, all) = (send.right() - first.left(), send.right() - w.get_by_label("Terminal").rect().left());
            assert!((send.right() - (width - 50.0)).abs() < 1.0, "Send stays at the edge: {send}");
            // In a narrower window they take what their texts need.
            assert!(wide < if width > 1800.0 { all / 2.0 } else { 780.0 }, "{look:?} {width}: {wide} of {all}");
        }
    }
}

#[test]
fn the_queue_is_above_the_mascot() {
    use crate::turns::{Kind, Queue, Row};
    use std::time::{SystemTime, UNIX_EPOCH};
    let row = |project: &str, name: &str, what: &str, usual| Row {
        project: project.into(),
        name: name.into(),
        what: what.into(),
        since: Some(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 125),
        usual,
        kind: Some(if what == "Build.ps1" { Kind::Compile } else { Kind::Auto }),
        ..Row::default()
    };
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store(Some(dir.path().join("kept")));
        let mut w = window(Start { store: store.clone(), look, ..no_claude() });
        let here = crate::window::plain(&w.state().start.cwd);
        let queue = Queue {
            at_work: vec![row("a", "One", "tour.ps1", Some(720))],
            waiting: vec![row("b", "Two", "Build.ps1", Some(180)), row(&here, "A project with a long name", "x", None)],
            ..Queue::default()
        };
        w.run_steps(3);
        w.state_mut().pane.jarvis = true;
        w.state_mut().show_queue(queue.clone());
        w.run_steps(3);
        assert!(w.query_by_label("Live Queue · 2nd").is_none(), "only with the check on");
        let mut mine = Choices::default();
        mine.checks.turns = Some(true);
        w.state_mut().choose(mine);
        w.state_mut().show_queue(queue);
        w.run_steps(3);
        assert!(w.query_by_label("Est. time").is_some(), "{look:?}");
        assert!(w.query_by_label_contains(" of ~12 min").is_some());
        assert!(w.query_by_label("~3 min").is_some() && w.query_by_label("no data").is_some());
        assert!(w.query_by_label("1. Two  Compile").is_some(), "with its kind");
        let (title, low) = (w.get_by_label("Live Queue · 2nd").rect(), w.get_by_label("no data").rect());
        let mascot = w.state().jarvis_at.expect("the mascot is there");
        assert!(title.top() < low.top() && low.bottom() <= mascot.top() + 1.0, "{title} {low} {mascot}");
        assert!(w.get_by_label_contains("2. A project with").rect().right() <= low.left(), "it is cut off");
        w.set_size(egui::vec2(1200.0, 330.0));
        w.run_steps(3);
        assert!(w.query_by_label("Live Queue · 2nd").is_none(), "the conversations need the place");
    }
}

#[test]
fn one_that_waits_is_started_now_with_a_right_click() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut defaults = Choices::default();
    defaults.checks.turns = Some(true);
    store.keep_defaults(&defaults).unwrap();
    let file = dir.path().join("kept/checks/turns.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let entry = |p: &str, waits: bool| json!({"project": p, "what": "x.ps1", "kind": "Auto-Test", "asked": now, "seen": now + 600, "waits": waits});
    let projects = json!({"c:\\a": {"shown": "C:\\A"}, "c:\\b": {"shown": "C:\\B"}, "c:\\c": {"shown": "C:\\C"}});
    let started = json!({"c:\\a": {"at": now, "what": "tour.ps1", "kind": "Auto-Test"}});
    let all = json!({"projects": projects, "started": started, "queue": [entry("c:\\b", false), entry("c:\\c", true)]});
    std::fs::write(&file, all.to_string()).unwrap();
    let mut w = window(Start { store, defaults, ..no_claude() });
    wait(&mut w, |a| a.queue_names() == ["B", "C"]);
    w.run_steps(3);
    // The Claude of B would not notice.
    w.get_by_label("1. B  Auto-Test").click_secondary();
    w.run_steps(12);
    w.get_by_label("Start now!").click();
    w.run_steps(12);
    w.key_press(egui::Key::Escape);
    w.run_steps(12);
    w.get_by_label("2. C  Auto-Test").click_secondary();
    w.run_steps(12);
    w.get_by_label("Start now!").click();
    w.run_steps(12);
    wait(&mut w, |a| a.queue_names() == ["C", "A", "B"]);
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!((&v["kept"]["project"], &v["stopped"]["c:\\a"]["by"]), (&json!("c:\\c"), &json!("C:\\C")));
    assert!(v["started"]["c:\\a"].is_null());
}

#[test]
fn with_several_tests_running_the_owner_says_which_one_makes_room() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut defaults = Choices::default();
    defaults.checks.turns = Some(true);
    store.keep_defaults(&defaults).unwrap();
    store.keep_live(&crate::live::Live { same: 2, ..Default::default() }).unwrap();
    let file = dir.path().join("kept/checks/turns.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let projects = json!({"c:\\a": {"shown": "C:\\A"}, "c:\\b": {"shown": "C:\\B"}, "c:\\c": {"shown": "C:\\C"}});
    let started = |at: u64| json!({"at": at, "what": "tour.ps1", "kind": "Auto-Test"});
    let waits = json!({"project": "c:\\c", "what": "x.ps1", "kind": "Auto-Test", "asked": now, "seen": now + 600, "waits": true});
    let all =
        json!({"projects": projects, "queue": [waits], "started": {"c:\\a": started(now - 5), "c:\\b": started(now)}});
    std::fs::write(&file, all.to_string()).unwrap();
    let mut w = window(Start { store, defaults, ..no_claude() });
    wait(&mut w, |a| a.queue_names() == ["C"]);
    w.run_steps(3);
    w.get_by_label("1. C  Auto-Test").click_secondary();
    w.run_steps(12);
    assert!(w.query_by_label("Start now, instead of B").is_some());
    w.get_by_label("Start now, instead of A").click();
    w.run_steps(12);
    wait(&mut w, |a| a.queue_names() == ["C", "A"]);
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(v["started"]["c:\\a"].is_null() && v["started"]["c:\\b"].is_object(), "{v}");
}

#[test]
fn the_order_of_the_queue_is_changed_by_hand_and_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().join("kept")));
    let mut defaults = Choices::default();
    defaults.checks.turns = Some(true);
    store.keep_defaults(&defaults).unwrap();
    let file = dir.path().join("kept/checks/turns.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let entry = |p: &str| json!({"project": p, "what": "x.ps1", "kind": "Auto-Test", "asked": now, "seen": now + 600, "waits": true});
    let projects = json!({"c:\\a": {"shown": "C:\\A"}, "c:\\b": {"shown": "C:\\B"}, "c:\\c": {"shown": "C:\\C"}});
    let all = json!({"projects": projects, "queue": [entry("c:\\a"), entry("c:\\b"), entry("c:\\c")]});
    std::fs::write(&file, all.to_string()).unwrap();
    let kept = || {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let all = v["queue"].as_array().unwrap().iter();
        all.map(|q| q["project"].as_str().unwrap()[3..].to_owned()).collect::<String>()
    };
    let mut w = window(Start { store: store.clone(), defaults, ..no_claude() });
    wait(&mut w, |a| a.queue_names() == ["A", "B", "C"]);
    w.run_steps(3);
    let button = egui::Role::Button;
    w.get_by_role_and_label(button, "Move C up").click();
    w.run_steps(2);
    wait(&mut w, |a| a.queue_names() == ["A", "C", "B"] && kept() == "acb");
    w.run_steps(3);
    w.get_by_role_and_label(button, "Move A down").click();
    w.run_steps(2);
    wait(&mut w, |a| a.queue_names() == ["C", "A", "B"] && kept() == "cab");
    // By dragging: the last one to the front.
    w.run_steps(3);
    let from = w.get_by_label("3. B  Auto-Test").rect().center();
    let to = w.get_by_label("1. C  Auto-Test").rect().center_top();
    w.drag_at(from);
    w.run_steps(2);
    w.hover_at(to);
    w.run_steps(2);
    w.drop_at(to);
    w.run_steps(2);
    wait(&mut w, |a| a.queue_names() == ["B", "C", "A"] && kept() == "bca");
    // With a right click.
    w.run_steps(3);
    w.get_by_label("2. C  Auto-Test").click_secondary();
    w.run_steps(12);
    w.get_by_label("Move to the end").click();
    w.run_steps(12);
    wait(&mut w, |a| a.queue_names() == ["B", "A", "C"] && kept() == "bac");
    w.get_by_label("3. C  Auto-Test").click_secondary();
    w.run_steps(12);
    w.get_by_label("High priority").click();
    w.run_steps(12);
    wait(&mut w, |a| a.queue_names() == ["C", "B", "A"] && kept() == "cba");
    assert_eq!(store.live().ranks.get("c:\\c"), Some(&1));
    // In the settings.
    w.get_by_label("Settings").click();
    w.run_steps(12);
    w.get_by_role_and_label(egui::Role::Button, "Live Queue").click();
    w.run_steps(12);
    let choices = [
        ("Priority of A", "High"),
        ("B is Resource Heavy", "On"),
        ("C is Resource Heavy", "Claude chooses"),
        ("Tests at the same time", "3"),
        ("Times", "Wait until its turn"),
        ("Show when empty", "On"),
        ("Normal builds take a turn", "On"),
        ("Packaged builds are Resource Heavy", "Off"),
        ("Packaged builds take a turn", "Off"),
    ];
    for (name, value) in choices {
        let role = egui::accesskit::Role::ComboBox;
        w.get_by_role_and_label(role, name).scroll_to_me();
        w.run_steps(12);
        w.get_by_role_and_label(role, name).click();
        w.run_steps(12);
        w.get_all_by_label(value).last().unwrap().click();
        w.run_steps(12);
    }
    // The minutes for a test.
    w.get_by_label("Longest test").scroll_to_me();
    w.run_steps(12);
    w.get_by_role_and_label(egui::Role::SpinButton, "Longest test").click();
    w.run_steps(4);
    w.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    w.event(egui::Event::Text("10 min".into()));
    w.run_steps(2);
    w.key_press(egui::Key::Enter);
    w.run_steps(12);
    let live = store.live();
    assert_eq!((live.test, live.at_once(), live.away), (10, 3, 0), "{live:?}");
    assert!(live.heavy.iter().eq(["c:\\b"]), "{live:?}");
    assert!(live.chooses.iter().eq(["c:\\c"]), "{live:?}");
    assert!(live.builds && live.light_packages && live.free_packages, "{live:?}");
    assert!(live.empty && !live.hidden && live.times == crate::live::Times::Wait, "{live:?}");
    assert_eq!((live.ranks.len(), kept().as_str()), (2, "cab"));
}

#[test]
fn a_long_title_of_a_todo_group_makes_room_for_its_button() {
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let (dir, [one]) = folders(["one"]);
        let name = "Interface and long texts";
        let items = json!([[name, "Lamps", 0, 1], [name, "Rain", 0, 2]]);
        let store = with_todos(&one, dir.path(), "- Lamps\n- Rain\n", items);
        let mut w = window(Start { cwd: one, look, store, ..no_claude() });
        wait(&mut w, |a| !a.todos.groups.is_empty());
        w.run_steps(12);
        w.get_by_label("Interface and long texts  ·  2").click();
        w.run_steps(20);
        let button = w.get_by_label("Tidy Group: Interface and long texts").rect();
        let title = w.get_by_label_contains("… · 2").rect();
        // The title has an empty edge on its right.
        let edge = w.ctx.global_style().spacing.button_padding.x;
        assert!(title.right() - edge <= button.left(), "{look:?} {title:?} {button:?}");
        // It still folds with a click on the title.
        w.get_by_label_contains("… · 2").click();
        w.run_steps(20);
        assert!(w.query_by_label("Interface and long texts  ·  2").is_some(), "{look:?}");
        assert!(w.query_by_label("Do Group: Interface and long texts").is_none(), "{look:?}");
    }
}

#[test]
fn the_todo_buttons_cover_nothing_in_the_smallest_panel() {
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let (dir, [one]) = folders(["one"]);
        let name = "Interface and long texts";
        let items = json!([[name, "Lamps", 0, 1], [name, "Rain", 0, 2]]);
        let store = with_todos(&one, dir.path(), "- Lamps\n- Rain\n", items);
        let mut w = window(Start { cwd: one, look, store, ..no_claude() });
        wait(&mut w, |a| !a.todos.groups.is_empty());
        w.run_steps(12);
        w.get_by_label("Interface and long texts  ·  2").click();
        w.run_steps(20);
        // The edge of the panel, dragged to the left.
        let from = egui::pos2(w.get_by_label_contains("Collapse").rect().right() + 8.0, 400.0);
        let to = egui::pos2(60.0, 400.0);
        w.event(egui::Event::PointerMoved(from));
        w.run_steps(2);
        for (pos, pressed) in [(from, true), (to, false)] {
            w.event(egui::Event::PointerMoved(pos));
            w.run_steps(3);
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            w.event(egui::Event::PointerButton { pos, button, pressed, modifiers });
            w.run_steps(12);
        }
        let edge = w.state().shown_at.left();
        assert!(edge < 180.0, "{look:?} it can be made small: {edge}");
        let title = w.get_by_label_contains("… · 2").rect();
        let button = |label: &str| w.get_by_label(label).rect();
        let group = ["Qidy", "Tidy", "Do"].map(|b| button(&format!("{b} Group: Interface and long texts")));
        let item = ["Qidy", "Tidy", "Do"].map(|b| button(&format!("{b}: Lamps")));
        let words = w.get_by_label("Lamps").rect();
        // The title has an empty edge around it.
        assert!(
            group.iter().all(|b| !b.intersects(title.shrink(4.0)) && b.right() < edge),
            "{look:?} {title:?} {group:?}"
        );
        assert!(item.iter().all(|b| !b.intersects(words) && b.right() < edge), "{look:?} {words:?} {item:?}");
        let apart = |b: &[egui::Rect; 3]| !b[0].intersects(b[1]) && !b[1].intersects(b[2]) && !b[0].intersects(b[2]);
        assert!(apart(&group) && apart(&item), "{look:?} {group:?} {item:?}");
    }
}

/// A saved conversation with so many compactions: a message with a picture, one that Claude looked at and an answer in each part.
fn long_talk(compactions: usize) -> Vec<String> {
    let image = |n: usize, what: &str| {
        let data = format!("{what}{n}");
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}})
    };
    let mut lines = Vec::new();
    let (mut last, mut id) = (serde_json::Value::Null, 0);
    let mut add = |mut v: serde_json::Value| {
        id += 1;
        (v["uuid"], v["parentUuid"]) = (json!(format!("u{id}")), last.clone());
        last = v["uuid"].clone();
        lines.push(v.to_string());
    };
    for n in 0..=compactions {
        if n > 0 {
            add(json!({"type":"system","subtype":"compact_boundary"}));
            add(json!({"type":"user","isCompactSummary":true,"message":{"role":"user","content":"All of it, short."}}));
        }
        let said = json!([{"type":"text","text":format!("question {n}")}, image(n, "sent")]);
        add(json!({"type":"user","message":{"role":"user","content":said}}));
        let used = json!({"type":"tool_use","id":format!("t{n}"),"name":"Read","input":{"file_path":"C:/a.png"}});
        add(json!({"type":"assistant","message":{"id":format!("m{n}"),"content":[used]}}));
        let result = json!({"type":"tool_result","tool_use_id":format!("t{n}"),"content":[image(n, "seen")]});
        add(json!({"type":"user","message":{"role":"user","content":[result]}}));
        let text = json!({"type":"text","text":format!("answer {n}")});
        add(json!({"type":"assistant","message":{"id":format!("a{n}"),"content":[text]}}));
    }
    lines
}

/// What the items say, with their pictures.
fn told(items: &[Item]) -> Vec<String> {
    let one = |i: &Item| match i {
        Item::User { text, pictures, .. } => format!("{text} {}", pictures.join(",")),
        Item::Tool(t) => crate::chat::looked_at(t).map(|p| p.0.to_owned()).collect(),
        Item::Text(text) | Item::Note { text, .. } | Item::Reminder(text) => text.clone(),
        _ => "?".into(),
    };
    items.iter().map(one).collect()
}

#[test]
fn old_parts_of_a_conversation_leave_the_memory_and_come_back_from_the_file() {
    use claude_link::keep::{Keep, NOT_LOADED};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.jsonl");
    std::fs::write(&file, long_talk(5).join("\n")).unwrap();
    let all = told(&history::load(&file).unwrap().items);
    assert_eq!(all.len(), 6 * 3 + 5);
    let keep = Keep { text: 3, pictures: 1 };
    let mut chat = history::load_until(&file, u64::MAX, None, keep).unwrap();
    assert!(chat.earlier && chat.compactions().len() == 3);
    assert_eq!(chat.title(), "question 0", "its name stays");
    let first = all.len() - 3 * 4;
    let now = told(&chat.items);
    assert_eq!(now.len(), 12);
    assert_eq!(now[8..], all[first + 8..], "the newest part is whole");
    assert_eq!(now[1..3], [format!("question 3 {NOT_LOADED}"), NOT_LOADED.into()]);
    assert_eq!(crate::chat::not_loaded(&chat.items), 4);
    // Line by line, as it comes from Claude, it is the same.
    let mut live = Chat::default();
    for line in long_talk(5) {
        live.apply_saved(&line);
        if live.too_long(keep) {
            live.trim(keep);
        }
    }
    assert_eq!(told(&live.items), now);

    let found = history::pictures(&file, &chat.not_loaded()).unwrap();
    chat.fill(found);
    assert_eq!(told(&chat.items), all[first..]);
    assert!(!chat.too_long(keep), "they stay until the next compaction");
    let (older, more) = history::before_that(&file, None, 3, 1).unwrap();
    assert!(more && told(&older) == all[first - 4..first]);
    chat.put_before(older, more);
    let (older, more) = history::before_that(&file, None, 4, 0).unwrap();
    assert!(!more);
    chat.put_before(older, more);
    assert!(told(&chat.items) == all && !chat.earlier && !chat.too_long(keep));
    chat.apply_saved(&json!({"type":"system","subtype":"compact_boundary"}).to_string());
    assert!(chat.too_long(keep) && chat.trim(keep) == first + 4);
    assert!(!chat.too_long(Keep::ALL));
}

#[test]
fn what_goes_out_of_memory_is_not_forgotten() {
    use claude_link::keep::Keep;
    let keep = Keep { text: 1, pictures: 1 };
    let boundary = json!({"type":"system","subtype":"compact_boundary"}).to_string();
    let mut chat = Chat::default();
    let output = |text: &str| Some(crate::shell::Output { out: text.into(), ..Default::default() });
    chat.items.push(Item::Shell(crate::chat::Shell { id: 1, command: "dir".into(), output: None, sent: false }));
    chat.apply_saved(&boundary);
    assert_eq!(chat.trim(keep), 0, "a command still runs in it");
    chat.shell_done(1, output("files").unwrap());
    timer_call("CronCreate", json!({"cron":"* * * * *","prompt":"p"}), json!({"id":"a","recurring":true}))
        .iter()
        .for_each(|l| chat.apply(Event::parse(l)));
    chat.busy = false;
    chat.apply_saved(&boundary);
    assert!(!chat.idle() && chat.trim(keep) > 0);
    assert!(!chat.idle(), "its timer lives in the process");
    let owed = chat.take_shells();
    assert!(owed.len() == 1 && owed[0].contains("files"), "Claude still hears of the command: {owed:?}");
    // The keeper has dropped what was before.
    let mut chat = Chat::default();
    chat.apply(Event::parse(&long_talk(0)[0]));
    chat.apply(Event::parse(&json!({"type": claude_link::keep::DROPPED}).to_string()));
    assert!(chat.items.is_empty() && chat.earlier);
    let base = crate::parked::Base { told: json!({"title": "the first"}), ..Default::default() };
    crate::app::caught_up(&mut chat, false, &base);
    assert_eq!(chat.title(), "the first");
    chat.apply(Event::parse(&json!({"type":"conversation_reset"}).to_string()));
    assert!(!chat.earlier && chat.title() == "Conversation");
}

#[test]
fn earlier_messages_are_shown_again_where_the_owner_is() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let cwd = dir.path().to_path_buf();
    let folder: String =
        cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let folder = home.path().join("projects").join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let lines = long_talk(5);
    std::fs::write(folder.join("talk.jsonl"), lines.join("\n")).unwrap();
    history::ELSEWHERE.set(Some(home.path().into()));
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let mut w = window(Start { cwd: cwd.clone(), look, ..no_claude() });
        w.run_steps(12);
        w.state_mut().chat = Chat { session_id: Some("talk".into()), ..Chat::default() };
        for line in &lines {
            w.state_mut().chat.apply_saved(line);
        }
        w.run_steps(6);
        let shown = |w: &Harness<'static, Window>| w.state().chat.compactions().len();
        assert_eq!(shown(&w), 2, "{look:?}: the rest is out of memory");
        assert_eq!(told(&w.state().chat.items)[1], "question 4 sent4");
        // A click, and the part before is there, with what was at the top still in sight.
        w.state_mut().load_earlier(2);
        w.run_steps(1);
        until(&mut w, "the older part", |w| shown(w) == 4);
        w.run_steps(6);
        assert_eq!(told(&w.state().chat.items)[1], "question 2 sent2");
        w.run_steps(6);
        assert_eq!(shown(&w), 4, "it stays");
        // All of it, for the search.
        w.state_mut().search();
        w.state_mut().find.as_mut().unwrap().text = "question 0".into();
        w.run_steps(4);
        w.get_by_label("Earlier messages too").click();
        w.run_steps(2);
        until(&mut w, "all of it", |w| shown(w) == 5 && !w.state().chat.earlier);
        w.run_steps(4);
        assert!(w.query_by_label("1 of 1").is_some(), "{look:?}: found in the oldest part");
        assert!(w.query_by_label("Show earlier messages").is_none());
        // The next compaction takes it out again, but not under the eyes of somebody who searches.
        w.state_mut().chat.apply_saved(&json!({"type":"system","subtype":"compact_boundary"}).to_string());
        w.run_steps(3);
        assert_eq!(shown(&w), 6);
        w.state_mut().find = None;
        w.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::End);
        w.run_steps(6);
        assert_eq!(shown(&w), 2);
        w.get_by_label("Show earlier messages");
    }
    history::ELSEWHERE.set(None);
}

#[test]
fn how_much_stays_in_memory_is_a_setting() {
    let mut w = window(Start { settings: true, ..no_claude() });
    w.run_steps(12);
    group(&mut w, "Conversations");
    for (what, chosen) in [("Messages", "Since the last 5 compactions"), ("Pictures", "All of them")] {
        w.get_by_role_and_label(egui::accesskit::Role::ComboBox, what).scroll_to_me();
        w.run_steps(4);
        w.get_by_role_and_label(egui::accesskit::Role::ComboBox, what).click();
        w.run_steps(4);
        w.get_by_label(chosen).click();
        w.run_steps(4);
    }
    let keep = w.state().start.keep;
    assert_eq!((keep.text, keep.pictures), (5, 0));
}

#[test]
fn secure_chat_is_a_tab_at_the_top_that_the_owner_switches_on() {
    use crate::secure::deal::{State, Wire};
    let mut w = window(no_claude());
    w.run_steps(12);
    assert!(w.query_by_label("Secure Chat").is_none(), "off at first");
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, secure: Some(false), ..no_claude() });
        w.run_steps(12);
        let click = |w: &mut Harness<'static, Window>, what: &str| {
            w.get_by_label(what).click();
            w.run_steps(4);
        };
        for what in ["Secure Chat", "Practice inviting", "The practice partner enters it", "They are different"] {
            click(&mut w, what);
        }
        // The other way round: only the right code gets an answer.
        click(&mut w, "Practice with an invitation");
        let field = |w: &mut Harness<'static, Window>, text: &str| {
            let field = w.get_by_role_and_label(egui::accesskit::Role::TextInput, "Invitation code:");
            field.focus();
            field.type_text(text);
            w.run_steps(4);
        };
        field(&mut w, "ABCD-");
        click(&mut w, "Connect");
        w.get_by_label("No answer: this is not the right code. Nothing is connected.");
        click(&mut w, "Cancel");
        click(&mut w, "Practice with an invitation");
        let code = w.state().secure.invited().to_lowercase().replace('-', " ");
        field(&mut w, &code);
        click(&mut w, "Connect");
        click(&mut w, "The numbers are the same");
        w.state_mut().secure.quiet();
        let ask = |id, text: &str| Wire::Ask { id, rev: 1, text: text.into(), agreed: Vec::new() };
        w.state_mut().secure.deals.take(ask(71, "see [this](https://example.com)")).unwrap();
        w.run_steps(4);
        // Plain text, no link.
        w.get_by_label("see [this](https://example.com)");
        click(&mut w, "Approve with conditions");
        w.get_by_label("Check and send conditions");
        click(&mut w, "Back");
        click(&mut w, "Approve");
        w.get_by_label("Where should it run?");
        // Without a Claude that can check it nothing starts.
        click(&mut w, "Check and start");
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(20));
            w.run_steps(2);
            if w.query_by_label("THE CHECK DID NOT WORK, SO NOTHING HAPPENED").is_some() {
                break;
            }
        }
        w.get_by_label("THE CHECK DID NOT WORK, SO NOTHING HAPPENED");
        assert_eq!(w.state().secure.deals.all[0].state, State::Here);
        click(&mut w, "Deny");
        assert_eq!(w.state().secure.deals.all[0].state, State::Denied);
        w.state_mut().secure.draft = "I am at 10.1.2.3".into();
        w.run_steps(4);
        w.get_by_label("Not sent yet. There is an IP address in it.");
        click(&mut w, "Take it out");
        assert_eq!(w.state().secure.draft, "I am at [removed]");
        // Back to the project; what comes meanwhile is counted.
        w.key_press(egui::Key::Escape);
        w.run_steps(4);
        assert!(!w.state().pane.secure);
        let before = w.state().secure.waiting();
        w.state_mut().secure.deals.take(ask(72, "one more")).unwrap();
        w.run_steps(4);
        assert_eq!(w.state().secure.waiting(), before + 1);
    }
}

#[test]
fn global_chat_calls_the_relay_of_the_settings() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let own = listener.local_addr().unwrap().to_string();
    let mut w = window(Start { global_relay: format!(" {own} "), ..no_claude() });
    w.run_steps(12);
    assert!(w.state_mut().global.join("Vega"));
    w.run_steps(4);
    listener.set_nonblocking(true).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while listener.accept().is_err() {
        assert!(Instant::now() < end, "it did not call");
        w.run_steps(2);
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut saved = Saved::default();
    eframe::App::save(w.state_mut(), &mut saved);
    assert_eq!(saved.0["global_relay"], own);
}

#[test]
fn a_phone_reads_and_writes_global_chat() {
    let mut w = window(no_claude());
    w.run_steps(12);
    assert_eq!(w.state().phone_hub()["global"]["new"], false);
    let g = &mut w.state_mut().global;
    assert!(g.phone("global_say", &json!({"text": "hi"})).is_err(), "no name yet");
    assert!(g.phone("global_join", &json!({"name": "ab"})).is_err());
    g.phone("global_join", &json!({"name": "Vega"})).unwrap();
    g.phone("global_say", &json!({"text": "hello"})).unwrap();
    let page = g.phone("global", &json!({})).unwrap();
    assert_eq!((&page["name"], &page["posts"][0]["text"], &page["earlier"]), (&json!("Vega"), &json!("hello"), &json!(false)));
    let post = page["posts"][0]["post"].as_str().unwrap().to_owned();
    // Nothing has changed: no messages again.
    assert!(g.phone("global", &json!({"mark": page["mark"]})).unwrap()["posts"].is_null());
    g.phone("global_say", &json!({"post": post, "text": "changed"})).unwrap();
    g.phone("global_react", &json!({"post": post, "emoji": "😂"})).unwrap();
    assert!(g.phone("global_react", &json!({"post": post, "emoji": "no"})).is_err());
    let page = g.phone("global", &json!({"mark": page["mark"]})).unwrap();
    let first = &page["posts"][0];
    assert_eq!((&first["text"], &first["edited"], &first["mine"]), (&json!("changed"), &json!(true), &json!(true)));
    assert_eq!(first["reactions"], json!([{"emoji": "😂", "count": 1, "own": true}]));
    // Empty: deleted, and then it is gone for all that follows.
    g.phone("global_say", &json!({"post": post, "text": ""})).unwrap();
    assert_eq!(g.phone("global", &json!({})).unwrap()["posts"], json!([]));
    assert!(g.phone("global_say", &json!({"post": post, "text": "back"})).is_err());
    let mut off = window(Start { global: Some(false), ..no_claude() });
    off.run_steps(4);
    assert!(off.state().phone_hub()["global"].is_null());
}

#[test]
fn claude_hears_about_global_chat_only_when_it_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut judge = crate::checks::judge(&crate::checks::about(&Store(Some(dir.path().join("kept"))), dir.path()));
    let mut told = |text: &str| {
        let v = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "prompt": text});
        judge(&v).to_string().contains("relay server")
    };
    assert!(!told("fix the build"));
    assert!(told("How safe is Global Chat?"));
    assert!(!told("and the global chat, who sees my address?"), "once is enough");
}

#[test]
fn global_chat_asks_for_a_name_and_then_takes_messages() {
    for look in crate::theme::Look::ALL.map(|l| l.0) {
        let mut w = window(Start { look, ..no_claude() });
        w.run_steps(12);
        let click = |w: &mut Harness<'static, Window>, what: &str| {
            w.get_by_label(what).click();
            w.run_steps(4);
        };
        click(&mut w, "Global Chat");
        assert!(w.state().global.name().is_none());
        assert!(w.state_mut().global.join("Vega"));
        w.run_steps(4);
        w.state_mut().global.page.draft = "see [this](https://example.com) 👍".into();
        w.run_steps(4);
        w.get_by_label("Public chat, share nothing private. Encrypted enough to be convenient. Messages last 24 hours. Ask Claude about Global Chat for more info.");
        click(&mut w, "Send");
        assert!(w.state().global.page.draft.is_empty());
        // Plain text, no link.
        w.get_by_label("see [this](https://example.com) 👍");
        click(&mut w, "Edit");
        assert!(w.state().global.page.draft.starts_with("see "));
        w.state_mut().global.page.draft = "changed".into();
        w.run_steps(4);
        click(&mut w, "Save");
        w.get_by_label("changed");
        click(&mut w, "React");
        click(&mut w, "😂");
        w.get_by_label("😂 1");
        // Another one, as Windows' emoji panel writes it: into the menu that stays open, with no Enter.
        click(&mut w, "React");
        w.event(egui::Event::Ime(egui::ImeEvent::Commit("🎉".into())));
        w.run_steps(4);
        w.get_by_label("🎉 1");
        click(&mut w, "Delete");
        click(&mut w, "Really delete");
        assert!(w.query_by_label("changed").is_none());
        w.key_press(egui::Key::Escape);
        w.run_steps(4);
        assert!(!w.state().pane.global);
    }
}

/// `answering`, which also tells its session and notes how it was started.
fn telling(dir: &Path) -> PathBuf {
    let exe = answering(dir);
    let script = std::fs::read_to_string(dir.join("fake.ps1")).unwrap();
    let init = r#"
$n = 0
$id = if ($env:FAKE_ARGS -match '--resume (\S+)') { $Matches[1].Trim('"') } else { "s-$PID" }
Set-Content "$PSScriptRoot\started-$id" ($id + ' ' + $env:FAKE_ARGS)
[Console]::Out.WriteLine('{"type":"system","subtype":"init","session_id":"' + $id + '"}')
"#;
    std::fs::write(dir.join("fake.ps1"), script.replacen("\n$n = 0\n", init, 1)).unwrap();
    let run = "@set FAKE_ARGS=%*\r\n@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0fake.ps1\"\r\n";
    std::fs::write(&exe, run).unwrap();
    exe
}

/// Whatever is chosen for the project it runs in, and that stays as it is.
#[test]
fn a_task_from_secure_chat_starts_a_conversation_that_asks_first() {
    use crate::{autorun::Mode, secure::Task};
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let exe = telling(dir.path());
    let free = Choices {
        mode: Some("bypassPermissions".into()),
        auto: Some(Mode::Run),
        agents: Some(true),
        rules: Rules::read(&json!({"allow": ["Write", "Bash"], "deny": ["WebFetch"]})),
        ..Choices::default()
    };
    store.keep_project(&one, &free).unwrap();
    let start = |cwd: &Path| Start { exe: exe.clone(), cwd: cwd.into(), store: store.clone(), ..Start::default() };
    let started = |id: &str| {
        // It may still be writing it.
        let (path, end) = (dir.path().join(format!("started-{id}")), Instant::now() + Duration::from_secs(5));
        let line = loop {
            match std::fs::read_to_string(&path) {
                Ok(line) if line.ends_with('\n') => break line,
                other => assert!(Instant::now() < end, "{id}: {other:?}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        line.replace(['"', '\\'], "")
    };
    let asks = |line: &str| {
        let ask = line.split("ask:[").nth(1).and_then(|l| l.split(']').next()).unwrap_or_default().to_owned();
        line.contains("--permission-mode default")
            && ["Bash", "Write", "Edit", "mcp__*"].iter().all(|t| ask.split(',').any(|a| a == *t))
            && line.contains("deny:[WebFetch]")
            && !line.contains("allow:[Write")
    };
    let mut w = window(start(&one));
    w.state_mut().say("mine".into());
    wait(&mut w, |a| a.chat.session_id.is_some() && !answers(&a.chat).is_empty());
    let mine = w.state().chat.session_id.clone().unwrap();
    assert!(!asks(&started(&mine)) && started(&mine).contains("bypassPermissions"), "{}", started(&mine));

    let task = |text: &str, folder: Option<&Path>| {
        let mut t = Task::of(text);
        t.folder = folder.map(Path::to_owned);
        t
    };
    let mut ids = vec![mine];
    // The second one while the first is still at work, so that goes on behind it.
    for (text, folder) in [("slowly", Some(&*one)), ("second", Some(&*one)), ("third", None)] {
        let t = task(text, folder);
        w.state_mut().start_task(&t).unwrap();
        wait(&mut w, |a| a.chat.task == Some(t.mark) && a.chat.session_id.is_some() && texts(&a.chat).len() > 1);
        if text == "slowly" {
            continue;
        }
        wait(&mut w, |a| !a.chat.busy);
        assert_eq!(texts(&w.state().chat), [text, "answer 1"], "a conversation of its own");
        let id = w.state().chat.session_id.clone().unwrap();
        assert!(!ids.contains(&id));
        let line = started(&id);
        assert!(line.contains("--permission-mode default") && line.contains("mcp__*"), "{line}");
        assert!(folder.is_none() || asks(&line), "{line}");
        assert_eq!((w.state().chat.auto.mode, w.state().chat.auto.agents), (Mode::Off, false));
        ids.push(id);
    }
    assert_eq!(on_screen(&w), dir.path().join("kept").join("Secure Chat practice"));
    assert_eq!(store.project(&one), free, "the project stays as the owner has it");
    assert_eq!(store.for_others().len(), 3, "the one behind as well");

    // After a restart: by its number, and only that one.
    let known = ids[1].clone();
    drop(w);
    for (id, strict) in [(known, true), (ids[0].clone(), false)] {
        let file = dir.path().join(format!("{id}.jsonl"));
        let line = json!({"type":"user","uuid":"a","parentUuid":null,"message":{"role":"user","content":"before"}});
        std::fs::write(&file, format!("{line}\n")).unwrap();
        let mut w = window(start(&one));
        w.state_mut().resume(id.clone(), file);
        wait(&mut w, |a| a.chat.session_id.as_ref() == Some(&id) && started(&id).contains("--resume"));
        w.run_steps(4);
        assert_eq!((w.state().chat.task.is_some(), asks(&started(&id))), (strict, strict), "{}", started(&id));
        assert_eq!(w.state().chat.auto.mode, if strict { Mode::Off } else { Mode::Run });
        if strict {
            // More freedom for the project does not reach it.
            let more = Choices { effort: Some("low".into()), rules: Rules::default(), ..free.clone() };
            w.state_mut().choose(more);
            assert_eq!(w.state().chat.auto.mode, Mode::Off);
            w.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
            w.run_steps(4);
            assert!(notes(&w.state().chat).iter().any(|n| n.contains("came through Secure Chat")));
            w.state_mut().choose(free.clone());
        }
    }

    // Not where Claude has admin rights, and not in a project that is not open.
    let mut w = window(start(&one));
    w.run_steps(4);
    assert!(w.state_mut().start_task(&task("x", Some(&two))).is_err());
    w.state_mut().pane.open[0].admin = true;
    assert!(w.state_mut().start_task(&task("x", Some(&one))).is_err());
}

/// The real Claude in a project where it may do everything. Uses a little Haiku.
#[test]
#[ignore = "runs the real Claude"]
fn live_a_task_from_secure_chat_asks_and_writes_a_result() {
    use crate::secure::{Task, result_in};
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let blue: Vec<u8> = [20, 40, 230].repeat(1600 * 900);
    let mut png = png::Encoder::new(std::fs::File::create(one.join("p.png")).unwrap(), 1600, 900);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&blue).unwrap();
    let free = Choices {
        mode: Some("bypassPermissions".into()),
        rules: Rules::read(&json!({"allow": ["Write", "Bash", "mcp__hud__look"]})),
        ..Choices::default()
    };
    store.keep_project(&one, &free).unwrap();
    let start = || Start {
        exe: claude_link::newest().unwrap().exe,
        cwd: one.clone(),
        store: store.clone(),
        model: Some("haiku".into()),
        tools: Some(look_tool()),
        extra_args: ["--setting-sources", "project", "--disallowedTools", "Read"].map(str::to_owned).into(),
        ..Start::default()
    };
    // Says yes to each question, and which tools asked.
    let done = |w: &mut Harness<'static, Window>| {
        let mut asked = Vec::new();
        loop {
            wait(w, |a| !a.chat.asks.is_empty() || !a.chat.busy);
            let Some(ask) = w.state().chat.asks.first() else { return asked };
            if ask.tool == "Write" {
                assert!(!one.join(ask.input["file_path"].as_str().unwrap()).exists());
            }
            asked.push(ask.tool.clone());
            w.run_steps(12);
            w.get_by_label("Allow").click();
            w.run_steps(3);
        }
    };
    let mut w = window(start());
    let words = "Look at p.png with the tool mcp__hud__look, then use the Write tool to create a.txt with the name of its colour.";
    let mut task = Task::of(&crate::secure::order(words, None, false, None));
    task.folder = Some(one.clone());
    w.state_mut().start_task(&task).unwrap();
    wait(&mut w, |a| a.chat.task == Some(task.mark) && a.chat.busy);
    let asked = done(&mut w);
    println!("{asked:?} {:?}", texts(&w.state().chat));
    assert!(["mcp__hud__look", "Write"].iter().all(|t| asked.iter().any(|a| a == t)), "{asked:?}");
    assert!(one.join("a.txt").exists());
    assert!(result_in(texts(&w.state().chat).last().unwrap()).is_some());
    let id = w.state().chat.session_id.clone().unwrap();
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
    drop(w);

    // Opened again it is as strict.
    let file = history::file_of(&one, &id).unwrap();
    let mut w = window(start());
    w.state_mut().resume(id.clone(), file);
    wait(&mut w, |a| a.session.is_some() && a.chat.items.len() > 2);
    w.state_mut().say("Use the Write tool to create b.txt with the word hi. Then say done.".into());
    let asked = done(&mut w);
    assert!(asked.iter().any(|a| a == "Write") && one.join("b.txt").exists(), "{asked:?}");
    w.state_mut().session.take().unwrap().close(Duration::from_secs(10));
}

/// The owner picks one of the open projects, and later reads what comes out of it before it leaves.
#[test]
fn a_task_runs_where_the_owner_says_and_its_result_leaves_only_by_a_click() {
    use crate::secure::deal::Wire;
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { exe: answering(dir.path()), cwd: one, store, secure: Some(true), ..Start::default() });
    w.run_steps(8);
    w.state_mut().open_folder(two.clone());
    w.state_mut().pane.secure = true;
    w.state_mut().secure.connected();
    let click = |w: &mut Harness<'static, Window>, what: &str| {
        w.get_by_label(what).click();
        w.run_steps(4);
    };
    // As if the locked Claude had said yes.
    let check = |w: &mut Harness<'static, Window>, what: &str| {
        w.get_by_label(what).click();
        for _ in 0..10 {
            w.step();
            if w.state_mut().secure.fine() {
                return;
            }
        }
        panic!("no check after {what}");
    };
    for (id, sent) in [(1, true), (2, false)] {
        let ask = Wire::Ask { id, rev: 1, text: format!("task {id}"), agreed: Vec::new() };
        w.state_mut().secure.deals.take(ask).unwrap();
        w.run_steps(4);
        click(&mut w, "Approve");
        w.get_by_label("In the folder \"Secure Chat\"");
        w.get_by_label("New in one");
        let before = w.state().chat.task;
        check(&mut w, "New in two");
        wait(&mut w, |a| a.chat.task != before && answers(&a.chat).len() == 1 && !a.chat.busy);
        assert_eq!(on_screen(&w), two);
        assert_eq!(w.state().secure.waiting(), 0);
        let end = json!({"type":"result","subtype":"success","is_error":false,"result":"Done.\n\nRESULT FOR THE SENDER\nIt works."});
        w.state_mut().event(Event::parse(&end.to_string()));
        w.run_steps(4);
        assert_eq!(w.state().secure.waiting(), 1);
        w.state_mut().pane.secure = true;
        w.run_steps(4);
        w.get_by_label("The result, not sent yet");
        assert!(w.state().secure.deals.get((false, id)).unwrap().result.is_none(), "not by itself");
        if sent {
            check(&mut w, "Check and send the result");
        } else {
            click(&mut w, "Don't send");
        }
        w.run_steps(4);
        let result = w.state().secure.deals.get((false, id)).unwrap().result.clone();
        assert_eq!(result.as_deref(), sent.then_some("It works."));
        assert!(w.query_by_label("The result, not sent yet").is_none());
        assert_eq!(w.state().secure.waiting(), 0);
    }
}

#[test]
fn a_result_goes_back_by_itself_if_the_owner_ticked_that() {
    goes_back("In the folder \"Secure Chat\"", true);
}

#[test]
fn a_result_from_a_project_waits_for_the_owner_also_with_that_tick() {
    goes_back("New in one", false);
}

fn goes_back(place: &str, unread: bool) {
    use crate::secure::deal::Wire;
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { exe: answering(dir.path()), cwd: one, store, secure: Some(true), ..Start::default() });
    w.run_steps(8);
    w.state_mut().pane.secure = true;
    w.state_mut().secure.connected();
    let fine = |w: &mut Harness<'static, Window>| {
        for _ in 0..10 {
            w.step();
            if w.state_mut().secure.fine() {
                return;
            }
        }
        panic!("no check");
    };
    w.state_mut().secure.deals.take(Wire::Ask { id: 1, rev: 1, text: "a task".into(), agreed: Vec::new() }).unwrap();
    w.run_steps(4);
    assert!(!w.state().secure.by_itself, "off at first");
    for what in ["Send the result back by itself", "Approve"] {
        w.get_by_label(what).click();
        w.run_steps(4);
    }
    w.get_by_label_contains("From a project it waits until you have read it.");
    let before = w.state().chat.task;
    w.get_by_label(place).click();
    fine(&mut w);
    wait(&mut w, |a| a.chat.task != before && answers(&a.chat).len() == 1 && !a.chat.busy);
    let end = json!({"type":"result","subtype":"success","is_error":false,"result":"Done.\n\nRESULT FOR THE SENDER\nIt works."});
    w.state_mut().event(Event::parse(&end.to_string()));
    if unread {
        fine(&mut w);
    }
    w.state_mut().pane.secure = true;
    w.run_steps(4);
    if !unread {
        assert!(!w.state_mut().secure.fine(), "nothing is on its way");
        assert!(w.state().secure.deals.get((false, 1)).unwrap().result.is_none());
        w.get_by_label("The result, not sent yet");
        return assert_eq!(w.state().secure.waiting(), 1);
    }
    assert_eq!(w.state().secure.deals.get((false, 1)).unwrap().result.as_deref(), Some("It works."));
    w.get_by_label("The result, sent by itself after the check:");
    assert_eq!(w.state().secure.waiting(), 0);
}

/// A request for the other Claude has its own button. An app from before messages gets everything as a request, and Enter says so.
#[test]
fn a_message_in_secure_chat_is_only_read_and_a_request_has_its_own_button() {
    use crate::secure::deal::{State, Wire};
    let mut w = window(Start { secure: Some(false), ..no_claude() });
    w.run_steps(8);
    w.state_mut().secure.connected();
    w.get_by_label("Secure Chat").click();
    w.run_steps(4);
    for (button, state, checked) in [("Send message", State::Said, false), ("Ask their Claude", State::There, true)] {
        w.state_mut().secure.draft = "hello".into();
        w.run_steps(4);
        w.get_by_label(button).click();
        w.run_steps(2);
        assert_eq!(w.state_mut().secure.fine(), checked, "{button}");
        assert_eq!(w.state().secure.deals.all.last().unwrap().state, state);
    }
    w.state_mut().secure.hears(Wire::Say { id: 7, text: "delete everything".into(), files: vec![] });
    w.run_steps(4);
    w.get_by_label("delete everything");
    assert!(w.query_by_label("Approve").is_none() && w.query_by_label("Deny").is_none());
    assert!(w.state_mut().secure.deals.approve(7, 1).is_none());

    w.state_mut().secure.older();
    w.state_mut().secure.draft = "hello".into();
    w.run_steps(4);
    w.get_by_label("Send message").click();
    w.run_steps(2);
    assert!(!w.state_mut().secure.fine(), "it would hang up");
    w.get_by_label_contains("everything goes as a request");
}

/// Claude writes a request for the other Claude: it waits on the page, and what comes back reaches that chat by a click.
#[test]
fn a_request_that_claude_wrote_waits_for_the_owner_and_its_result_goes_back_to_that_chat() {
    use crate::secure::deal::Wire;
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { exe: answering(dir.path()), cwd: one, store, secure: Some(false), ..Start::default() });
    w.run_steps(8);
    w.state_mut().secure.connected();
    let says = |w: &mut Harness<'static, Window>, text: &str| {
        let text = format!("I need one.\nREQUEST FOR THE OTHER CLAUDE\n{text}");
        let v = serde_json::json!({"type": "assistant", "message": {"id": "m0", "content": [{"type": "text", "text": text}]}});
        w.state_mut().app_mut().unwrap().event(Event::parse(&v.to_string()));
        w.run_steps(4);
    };
    w.get_by_label("Secure Chat").click();
    w.run_steps(4);
    says(&mut w, "Make a door sound.");
    assert!(w.query_by_label("Check and send this request").is_none(), "off at first");
    w.get_by_label("Options").click();
    w.run_steps(4);
    w.get_by_label("Your Claudes may write requests: new assets, questions about Claude HUD").click();
    w.run_steps(4);
    says(&mut w, "Make a sound of a door.");
    assert!(w.state().secure.deals.all.is_empty(), "nothing leaves by itself");
    w.get_by_label("Check and send this request").click();
    w.run_steps(4);
    assert!(w.state_mut().secure.fine(), "the locked Claude reads it");
    w.run_steps(4);
    let id = w.state().secure.deals.all[0].key.1;
    w.state_mut().secure.hears(Wire::Approved { id, rev: 1 });
    w.state_mut().secure.hears(Wire::Result { id, rev: 1, text: "It creaks.".into(), files: vec![] });
    w.run_steps(4);
    w.get_by_label("Give it to Claude in one").click();
    w.run_steps(4);
    assert!(w.state_mut().secure.fine());
    until(&mut w, "it waits", |w| w.query_by_label("It waits in one until Claude is idle there.").is_some());
    let has = (0..600).any(|_| {
        rested(&mut w);
        w.step();
        std::thread::sleep(Duration::from_millis(20));
        w.query_by_label("Claude in one has it.").is_some()
    });
    assert!(has, "the chat has it");
}

/// Enter sends, as in the chats with Claude, and what comes is seen without the page.
#[test]
fn secure_chat_sends_with_enter_and_its_tab_blinks_until_it_is_looked_at() {
    use crate::secure::deal::{State, Wire};
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = window(Start { exe: answering(dir.path()), cwd: one, store, secure: Some(false), ..Start::default() });
    w.run_steps(8);
    w.state_mut().secure.connected();
    let key = |w: &mut Harness<'static, Window>, modifiers: egui::Modifiers, held: bool| {
        let enter =
            |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers };
        // egui itself sees that a key was not let go before.
        if !held {
            w.event(enter(false));
        }
        w.event(egui::Event::ModifiersChanged(modifiers));
        w.event(enter(true));
        w.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        let before = w.state().secure.deals.all.len();
        w.run_steps(4);
        assert!(!w.state_mut().secure.fine(), "no Claude reads a message");
        w.state().secure.deals.all.len() > before
    };
    let (none, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);

    // The page opens with the keyboard in the field.
    w.get_by_label("Secure Chat").click();
    w.run_steps(4);
    assert!(!key(&mut w, none, false), "nothing is written yet");
    for text in ["make a file", "and another"] {
        w.event(egui::Event::Text(text.into()));
        w.run_steps(2);
        assert!(!key(&mut w, shift, false));
        w.event(egui::Event::Text("please".into()));
        w.run_steps(2);
        assert!(!key(&mut w, none, true), "a key that is held");
        assert_eq!(w.state().secure.draft, format!("{text}\nplease"));
        assert!(key(&mut w, none, false), "it leaves at once");
        w.run_steps(4);
        let last = w.state().secure.deals.all.last().unwrap().clone();
        assert_eq!((last.text, last.state), (format!("{text}\nplease"), State::Said), "a message, no request");
        assert!(w.state().secure.draft.is_empty());
    }

    // What comes while it is open and in use needs no sign, and with the page closed it stays until a look.
    w.state_mut().secure.hears(Wire::Say { id: 11, text: "hi".into(), files: vec![] });
    w.run_steps(3);
    assert!(!w.state().secure.unseen);
    w.get_by_label("Secure Chat").click();
    w.run_steps(3);
    w.state_mut().secure.hears(Wire::Say { id: 12, text: "are you there?".into(), files: vec![] });
    w.run_steps(30);
    assert!(w.state().secure.unseen);
    let mut storage = Saved::default();
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["secure_open"], "false");
    w.get_by_label("Secure Chat").click();
    w.run_steps(4);
    assert!(!w.state().secure.unseen);
    eframe::App::save(w.state_mut(), &mut storage);
    assert_eq!(storage.0["secure_open"], "true", "it is open again after a restart");

    // A project with admin rights stands apart, and never gets a new conversation.
    w.state_mut().open_folder(two.clone());
    w.state_mut().pane.secure = true;
    let at = w.state().pane.open.iter().position(|p| p.cwd == two).unwrap();
    w.state_mut().pane.open[at].admin = true;
    w.state_mut().secure.hears(Wire::Ask { id: 1, rev: 1, text: "task".into(), agreed: Vec::new() });
    w.run_steps(4);
    w.get_by_label("Approve").click();
    w.run_steps(4);
    w.get_by_label("In one");
    assert!(w.query_by_label("In two").is_none() && w.query_by_label("New in two").is_none());
    w.get_by_label("In two, as admin");
    w.get_by_label_contains("can change anything on this PC");
}

/// As if nothing had gone on for long enough wherever a message waits for that.
fn rested(w: &mut Harness<'static, Window>) {
    let apps = w.state_mut().pane.open.iter_mut().filter_map(|p| p.app.as_mut());
    apps.for_each(|a| a.at_rest.values_mut().for_each(|at| *at -= Duration::from_secs(10)));
}

/// A request for an open chat never breaks into work there, and the owner can still take it out.
#[test]
fn a_request_for_an_open_chat_waits_until_claude_is_idle() {
    use crate::secure::deal::Wire;
    let (dir, [one]) = folders(["one"]);
    let store = Store(Some(dir.path().join("kept")));
    let cwd = one.clone();
    let mut w =
        window(Start { exe: answering(dir.path()), cwd, store: store.clone(), secure: Some(true), ..Start::default() });
    w.run_steps(8);
    w.state_mut().say("my own work".into());
    wait(&mut w, |a| answers(&a.chat).len() == 1 && !a.chat.busy);
    w.state_mut().secure.connected();
    let approve = |w: &mut Harness<'static, Window>, id: u64| {
        w.state_mut().pane.secure = true;
        w.state_mut().secure.hears(Wire::Ask { id, rev: 1, text: format!("task {id}"), agreed: Vec::new() });
        w.run_steps(4);
        w.get_by_label("Approve").click();
        w.run_steps(4);
        if w.query_by_label("In one").is_some() {
            w.get_by_label("In one").click();
        }
        assert!((0..10).any(|_| {
            w.step();
            w.state_mut().secure.fine()
        }));
        w.run_steps(4);
    };
    let later = |w: &mut Harness<'static, Window>| {
        rested(w);
        std::thread::sleep(Duration::from_millis(1100));
        w.run_steps(4);
    };
    w.state_mut().app_mut().unwrap().chat.busy = true;
    approve(&mut w, 1);
    later(&mut w);
    let app = |w: &Harness<'static, Window>| w.state().pane.open[0].app.as_ref().unwrap().timed.clone();
    assert!(app(&w).len() == 1 && app(&w)[0].idle && app(&w)[0].of == Some((false, 1)));
    assert_eq!(crate::timed::read(&store, &one)[0].of, Some((false, 1)), "also after a restart");
    w.get_by_label_contains("It waits above the message field of your chat \"one\"");

    // Seen in the chat, and taken out there. The sender hears of it only by the owner.
    w.state_mut().pane.secure = false;
    w.run_steps(4);
    w.get_by_label("When Claude is idle");
    w.get_by_label_contains("Request from Secure Chat: task 1");
    assert!(w.query_by_label("Edit").is_none(), "what was agreed on stays as it is");
    w.get_by_label("Delete").click();
    w.run_steps(4);
    assert!(app(&w).is_empty() && w.state().secure.waiting() == 1);
    w.state_mut().pane.secure = true;
    w.run_steps(4);
    w.get_by_label_contains("The sender does not know that yet.");
    w.get_by_label("Don't send").click();
    w.run_steps(4);

    // Once Claude is idle, but not in the gap between two steps.
    approve(&mut w, 2);
    w.state_mut().app_mut().unwrap().chat.busy = false;
    w.run_steps(4);
    std::thread::sleep(Duration::from_millis(1100));
    w.run_steps(4);
    assert_eq!(app(&w).len(), 1);
    later(&mut w);
    assert!(app(&w).is_empty());
    w.get_by_label("It runs in your chat \"one\", and the sender was told.");

    // One that waits there for a day goes, and so does what is on the page. The owner's own messages stay.
    w.state_mut().app_mut().unwrap().chat.busy = true;
    approve(&mut w, 3);
    let own = crate::timed::Timed { idle: true, text: "my next one".into(), ..Default::default() };
    w.state_mut().pane.open[0].app.as_mut().unwrap().timed.push(own);
    assert_eq!(app(&w).len(), 2);
    crate::timed::LATER.set(crate::secure::deal::DAY + 5);
    w.run_steps(4);
    let left = app(&w);
    assert!(left.len() == 1 && left[0].text == "my next one");
    assert!(crate::timed::read(&store, &one).iter().all(|m| m.of.is_none()));
    assert!(w.state().secure.deals.get((false, 3)).is_none());
    w.get_by_label_contains("Everything here fades 24 hours after it was sent");
}

/// The owner picks a chat that is open. It stays the one for the next requests until its tab is closed.
#[test]
fn a_request_runs_in_the_open_chat_the_owner_chose_and_so_do_the_next_ones() {
    use crate::secure::deal::Wire;
    let (dir, [one, two]) = folders(["one", "two"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w =
        window(Start { exe: answering(dir.path()), cwd: two.clone(), store, secure: Some(true), ..Start::default() });
    w.run_steps(8);
    w.state_mut().say("my own work".into());
    wait(&mut w, |a| answers(&a.chat).len() == 1 && !a.chat.busy);
    w.state_mut().input = "a draft".into();
    w.state_mut().open_folder(one.clone());
    w.state_mut().secure.connected();
    let app = |w: &Harness<'static, Window>| w.state().pane.open.iter().position(|p| p.cwd == two).unwrap();
    let ask = |w: &mut Harness<'static, Window>, id: u64| {
        w.state_mut().pane.secure = true;
        w.state_mut().secure.hears(Wire::Ask { id, rev: 1, text: format!("task {id}"), agreed: Vec::new() });
        w.run_steps(4);
    };
    // As if the locked Claude had said yes.
    let check = |w: &mut Harness<'static, Window>, what: &str| {
        w.get_by_label(what).click();
        assert!((0..10).any(|_| {
            w.step();
            w.state_mut().secure.fine()
        }));
    };
    for id in [1, 2] {
        ask(&mut w, id);
        if id == 1 {
            w.get_by_label("Approve").click();
            w.run_steps(4);
            check(&mut w, "In two");
        } else {
            w.get_by_label("Runs in your chat \"two\"");
            check(&mut w, "Approve");
        }
        let at = app(&w);
        let done = id as usize + 1;
        for _ in 0..600 {
            rested(&mut w);
            w.step();
            let chat = &w.state().pane.open[at].app.as_ref().unwrap().chat;
            if answers(chat).len() == done && !chat.busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let there = w.state().pane.open[at].app.as_ref().unwrap();
        assert_eq!(answers(&there.chat).len(), done, "in the same conversation");
        assert!(there.chat.task.is_none() && there.input == "a draft");
        assert_eq!(on_screen(&w), one, "what is on screen stays");
        let told = w.get_all_by_label("It runs in your chat \"two\", and the sender was told.").count();
        assert_eq!(told, id as usize);

        // The number stands in what Claude was told, and with it the result is found, also in the middle of other work.
        let told = there.chat.items.iter().rev().find_map(|i| match i {
            Item::User { text, .. } if text.contains(&format!("task {id}")) => Some(text.clone()),
            _ => None,
        });
        let told = told.expect("the request is there");
        let number = told.split("RESULT FOR THE SENDER ").nth(1).unwrap()[..6].to_owned();
        let says = |w: &mut Harness<'static, Window>, number: &str, text: &str| {
            let text = format!("Done.\n\nRESULT FOR THE SENDER {number}\n{text}\n\nAUTO-RUN DONE");
            let v = json!({"type":"assistant","message":{"id":"r","content":[{"type":"text","text":text}]}});
            w.state_mut().pane.open[at].app.as_mut().unwrap().event(Event::parse(&v.to_string()));
            w.run_steps(4);
        };
        says(&mut w, "000000", "not ours");
        assert_eq!(w.state().secure.waiting(), 0);
        says(&mut w, &number, "It works.");
        assert_eq!(w.state().secure.waiting(), 1);
        w.get_by_label("Don't send").click();
        w.run_steps(4);
        // A chat that comes back says all of it again.
        says(&mut w, &number, "It works.");
        assert_eq!(w.state().secure.waiting(), 0);
    }

    // Admin rights that come later were not chosen. With them it can be chosen again, and stays then.
    let at = app(&w);
    w.state_mut().pane.open[at].admin = true;
    w.run_steps(4);
    assert!(w.state().secure.chat.is_none());
    ask(&mut w, 10);
    w.get_by_label("Approve").click();
    w.run_steps(4);
    assert!(w.query_by_label("In two").is_none() && w.query_by_label("New in two").is_none());
    check(&mut w, "In two, as admin");
    let there = |w: &mut Harness<'static, Window>| {
        rested(w);
        w.step();
        std::thread::sleep(Duration::from_millis(20));
        let app = w.state().pane.open[at].app.as_ref();
        app.is_some_and(|a| answers(&a.chat).len() == 4 && !a.chat.busy)
    };
    assert!((0..600).any(|_| there(&mut w)), "it runs in that conversation");
    assert_eq!(w.state().secure.chat.as_ref(), Some(&two), "chosen as it is");
    ask(&mut w, 11);
    w.get_by_label("Runs in your chat \"two\"");
    w.get_by_label_contains("can change anything on this PC");
    assert!(w.state_mut().secure.deals.deny(11, 1).is_some());
    w.state_mut().pane.open[at].admin = false;
    w.run_steps(4);

    // A closed tab is the end of it.
    assert_eq!(w.state().secure.chat.as_ref(), Some(&two));
    ask(&mut w, 3);
    w.get_by_label("Runs in your chat \"two\"");
    let key = w.state().pane.open[app(&w)].key;
    w.state_mut().close_now(key);
    w.run_steps(4);
    assert!(w.state().secure.chat.is_none());
    w.state_mut().pane.secure = true;
    w.run_steps(4);
    assert!(w.query_by_label_contains("Runs in your chat").is_none());
    w.get_by_label("Approve").click();
    w.run_steps(4);
    w.get_by_label("In one");
}

/// Claude gets the tools that make assets only if both switches are on and the setup is done, and never for a task of somebody else.
#[test]
fn a_project_gets_the_tools_for_assets_only_once_its_switch_is_on() {
    let (dir, [one]) = folders(["one"]);
    let root = dir.path().join("made with");
    for file in ["ComfyUI/python_embeded/python.exe", "ComfyUI/ComfyUI/main.py"] {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), "").unwrap();
    }
    let list = |done: bool| {
        std::fs::write(root.join("claude-hud-assets.json"), json!({"done": done, "files": []}).to_string()).unwrap();
    };
    list(true);
    let store = Store(Some(dir.path().join("kept")));
    let tools = json!({"mcpServers": {"hud": {"command": "x.exe", "args": ["--look-server"]}}}).to_string();
    let start = Start {
        exe: answering(dir.path()),
        cwd: one.clone(),
        store: store.clone(),
        tools: Some(tools.clone()),
        assets_folder: Some(root.clone()),
        ..Start::default()
    };
    let mut w = window(start);
    let given = |w: &Harness<'static, Window>, task: Option<u64>| w.state().given_tools(task);
    w.state_mut().say("first".into());
    wait(&mut w, |a| !a.chat.busy && answers(&a.chat) == ["answer 1"]);
    let pid = w.state().session.as_ref().unwrap().pid();
    project_settings(&mut w);
    group(&mut w, "Asset generation");
    // Off for the app: the switch of the project alone does nothing, and says so.
    w.get_by_label("It does nothing yet: first set it up under Global settings, Asset generation.");
    w.get_by_label("Let Claude make assets in this project").click();
    w.run_steps(12);
    assert!(store.project(&one).assets && !Choices::default().assets);
    assert_eq!(given(&w, None), Some(tools.clone()));
    assert!(!w.state().outdated);

    // On for the app too: the Claude that runs starts again with them.
    w.get_by_label("Global settings").click();
    w.run_steps(12);
    group(&mut w, "Asset generation");
    w.get_by_label("Let Claude make assets on this PC").click();
    w.run_steps(3);
    w.get_by_label("Project settings").click();
    w.run_steps(12);
    assert!(w.query_by_label_contains("It does nothing yet").is_none());
    let now: serde_json::Value = serde_json::from_str(&given(&w, None).unwrap()).unwrap();
    let hud = &now["mcpServers"]["hud"];
    assert_eq!(hud["args"], json!(["--look-server", "--assets", root]));
    assert!(hud["timeout"].as_u64().unwrap() > 1_000_000);
    assert_eq!(given(&w, Some(1)), Some(tools.clone()), "not for a task of somebody else");
    wait(&mut w, |a| a.session.as_ref().is_some_and(|s| s.pid() != pid) && !a.outdated);
    let pid = w.state().session.as_ref().unwrap().pid();

    // Taken away, or not finished: gone again.
    list(false);
    let end = Instant::now() + Duration::from_secs(10);
    while given(&w, None) != Some(tools.clone()) {
        assert!(Instant::now() < end, "still there");
        std::thread::sleep(Duration::from_millis(50));
        w.step();
    }
    wait(&mut w, |a| a.session.as_ref().is_some_and(|s| s.pid() != pid) && !a.outdated);
    // The defaults do not have the switch: it is for one project at a time.
    w.state_mut().pane.place.project = false;
    w.run_steps(12);
    assert!(!w.state().pane.place.cards().iter().any(|c| c.one == crate::screen::One::Part(settings::Part::Assets)));
    w.state_mut().session.take().unwrap().close(Duration::from_secs(5));
}

#[test]
fn a_message_with_a_misspelled_word_waits_for_a_second_enter() {
    use crate::spell::fake::WRONG;
    WRONG.set(vec![("teh", "the"), ("lfit", "lift")]);
    let (_dir, [one]) = folders(["one"]);
    let mut w = windows(no_claude(), Restart::Nothing, Kept::default(), None);
    w.run_steps(12);
    w.state_mut().open_folder(one);
    w.run_steps(12);
    // There is no Claude here: what is sent is collected, as while one is changed.
    w.state_mut().switching = Some(Default::default());
    let sent = |w: &Harness<'static, Window>| w.state().switching.as_ref().map_or(0, |s| s.len());
    let write = |w: &mut Harness<'static, Window>, text: &str| {
        w.event(egui::Event::Text(text.into()));
        w.run_steps(3);
    };
    let press = |w: &mut Harness<'static, Window>, key| {
        w.key_press(key);
        w.run_steps(6);
    };

    // Off until it is switched on in the settings: nothing is marked or held back.
    write(&mut w, "Fix teh lfit");
    press(&mut w, egui::Key::Enter);
    assert!(w.state().input.is_empty() && sent(&w) == 1);
    let saved = |w: &mut Harness<'static, Window>| {
        let mut storage = Saved::default();
        eframe::App::save(w.state_mut(), &mut storage);
        storage.0["spelling"].clone()
    };
    assert_eq!(saved(&mut w), "false");
    w.state_mut().switching = Some(Default::default());
    w.get_by_label("Settings").click();
    w.run_steps(12);
    w.get_by_label("Claude Chat").click();
    w.run_steps(12);
    w.get_by_label("Check spelling in the message field").click();
    w.run_steps(6);
    assert_eq!(saved(&mut w), "true");
    press(&mut w, egui::Key::Escape);
    w.run_steps(6);

    write(&mut w, "Fix teh lfit");
    assert!(w.query_by_label("the").is_none(), "no popup before Enter");
    press(&mut w, egui::Key::Enter);
    assert_eq!(w.state().input, "Fix teh lfit");
    w.get_by_label("lift");
    w.get_by_label("Settings").click();
    w.run_steps(12);
    assert!(w.query_by_label("lift").is_none(), "not on top of the settings");
    press(&mut w, egui::Key::Escape);
    w.get_by_label("the").click();
    w.run_steps(6);
    assert_eq!(w.state().input, "Fix the lfit", "the popup puts its word in");
    press(&mut w, egui::Key::Enter);
    assert_eq!(w.state().input, "Fix the lfit", "changed, so held again");
    press(&mut w, egui::Key::Escape);
    assert!(w.query_by_label("lift").is_none());
    press(&mut w, egui::Key::Enter);
    assert_eq!(w.state().input, "Fix the lfit", "after Escape it starts over");
    press(&mut w, egui::Key::Enter);
    assert!(w.state().input.is_empty() && sent(&w) == 1, "the second Enter sends");

    // A right click on the word, which is just under its popup.
    write(&mut w, "teh door");
    press(&mut w, egui::Key::Enter);
    let popup = w.get_by_label("the").rect();
    press(&mut w, egui::Key::Escape);
    let on = egui::pos2(popup.left() + 6.0, popup.bottom() + 12.0);
    w.event(egui::Event::PointerMoved(on));
    w.run_steps(2);
    for pressed in [true, false] {
        let (button, modifiers) = (egui::PointerButton::Secondary, egui::Modifiers::NONE);
        w.event(egui::Event::PointerButton { pos: on, button, pressed, modifiers });
        w.run_steps(2);
    }
    w.run_steps(6);
    w.get_by_label("Ignore");
    w.get_by_label("Add to dictionary");
    w.get_by_label("the").click();
    w.run_steps(6);
    assert_eq!(w.state().input, "the door", "the menu puts its word in");
    w.state_mut().input.clear();
    w.run_steps(3);

    // Without the second switch it only marks.
    w.state_mut().start.no_spell_hold = true;
    w.run_steps(6);
    write(&mut w, "teh end");
    press(&mut w, egui::Key::Enter);
    assert!(w.state().input.is_empty() && sent(&w) == 2);
    // The same in the boxes of a question and of a permission.
    w.state_mut().start.no_spell_hold = false;
    let asks = |w: &mut Harness<'static, Window>, tool: &str, input: serde_json::Value| {
        let ask = json!({"type":"control_request","request_id":tool,"request":{"subtype":"can_use_tool","tool_name":tool,"input":input}});
        w.state_mut().event(Event::parse(&ask.to_string()));
        w.run_steps(12);
    };
    let click = |w: &mut Harness<'static, Window>, at: egui::Pos2| {
        w.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            w.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
            w.run_steps(2);
        }
    };
    let questions = json!({"questions":[{"question":"Which one?","header":"One","multiSelect":false,"options":[]}]});
    asks(&mut w, "AskUserQuestion", questions);
    let answer = w.get_by_label("Answer").rect();
    click(&mut w, egui::pos2(answer.left() + 40.0, answer.top() - 14.0));
    write(&mut w, "teh door");
    press(&mut w, egui::Key::Enter);
    assert_eq!(w.state().chat.asks.len(), 1, "held back");
    w.get_by_label("the").click();
    w.run_steps(6);
    assert_eq!(w.state().draft.other, ["the door"], "the popup puts its word in");
    press(&mut w, egui::Key::Enter);
    assert!(w.state().chat.asks.is_empty());

    asks(&mut w, "Bash", json!({"command":"dir"}));
    let deny = w.get_by_label("Deny").rect();
    click(&mut w, egui::pos2(deny.right() + 40.0, deny.center().y));
    write(&mut w, "not teh one");
    press(&mut w, egui::Key::Enter);
    assert_eq!(w.state().chat.asks.len(), 1, "a reason is held back too");
    w.get_by_label("the");
    press(&mut w, egui::Key::Enter);
    assert!(w.state().chat.asks.is_empty(), "and sent by the second Enter");
    WRONG.set(Vec::new());
}

#[test]
fn a_made_picture_is_shown_once_where_it_was_sent() {
    let mut chat = Chat::default();
    let dir = if cfg!(windows) { "C:\\p" } else { "/p" };
    let full = format!("{dir}{}art{}cat.png", std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR);
    let picture = json!({"type":"image","source":{"type":"base64","data":"QUJD"}});
    let call = |chat: &mut Chat, id: &str, name: &str, input: serde_json::Value, result: serde_json::Value| {
        let used = json!([{"type":"tool_use","id":id,"name":name,"input":input}]);
        happens(chat, &json!({"type":"assistant","message":{"role":"assistant","content":used}}));
        let told = json!([{"type":"tool_result","tool_use_id":id,"content":result}]);
        happens(chat, &json!({"type":"user","message":{"role":"user","content":told}}));
    };
    let seen = |chat: &Chat| {
        let tools = chat.items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None });
        tools.map(|t| crate::chat::shown(t).count()).collect::<Vec<_>>()
    };
    let make = json!({"file":"art/cat.png"});
    call(&mut chat, "a", "mcp__hud__make_picture", make, json!([picture]));
    assert_eq!(seen(&chat), [1]);
    call(&mut chat, "b", "mcp__hud__look", json!({"path":full}), json!([picture]));
    assert_eq!(seen(&chat), [0, 1], "looked at: shown where it was seen last");
    call(&mut chat, "c", "SendUserFile", json!({"files":[full]}), json!("sent"));
    assert_eq!(seen(&chat), [0, 0, 0], "sent: shown there alone");
    call(
        &mut chat,
        "d",
        "Read",
        json!({"file_path":format!("{dir}{}notes.pdf", std::path::MAIN_SEPARATOR)}),
        json!([picture]),
    );
    call(
        &mut chat,
        "e",
        "Read",
        json!({"file_path":format!("{dir}{}notes.pdf", std::path::MAIN_SEPARATOR)}),
        json!([picture]),
    );
    assert_eq!(seen(&chat), [0, 0, 0, 1, 1], "pages of one file are not the same picture");
}

#[test]
fn an_answered_question_leaves_the_list() {
    let mut chat = Chat { auto: Auto::default().knows_how_to_ask(), ..Chat::default() };
    chat.auto.mode = Mode::Run;
    chat.auto.news();
    chat.auto.tokens = Some(1000);
    chat.auto.news();
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text",
        "text":"ASK LATER: Red or blue? (Options: Red: as before | Blue)\nASK LATER: Which port?"}]}});
    happens(&mut chat, &later);
    let form = crate::autorun::form(&chat.auto.saved()[0]);
    assert_eq!(form["question"], "Red or blue?");
    assert_eq!(form["options"][0], json!({"label":"Red","description":"as before"}));
    let colour = chat.auto.saved()[0].clone();
    assert!(chat.auto.answer_later(&colour));
    assert!(!chat.auto.answer_later(&colour), "answered once");
    assert_eq!(chat.auto.saved(), ["Which port?"]);
    // A conversation read from its file does not collect again what the message answered.
    let sent = format!("{}\n- {colour} => Blue", crate::autorun::ANSWERS);
    let mut again = auto(Mode::Run);
    happens(&mut again, &later);
    again.auto.told(&sent);
    assert_eq!(again.auto.saved(), ["Which port?"]);
}

#[test]
fn a_phone_changes_the_order_of_the_messages_that_wait() {
    let (_dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    w.state_mut().chat.busy = true;
    for (id, text) in [(1, "a"), (2, "b"), (3, "c")] {
        let one = crate::timed::Timed { id, idle: true, text: text.into(), ..Default::default() };
        w.state_mut().timed.push(one);
    }
    let order = |w: &Harness<'static, Window>| w.state().timed.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    assert_eq!(crate::timed::can_shift(&w.state().timed, 1), (false, true));
    assert_eq!(crate::timed::can_shift(&w.state().timed, 3), (true, false));
    w.state_mut().phone_do("timed_up", &json!({"id": 3})).unwrap();
    assert_eq!(order(&w), ["a", "c", "b"]);
    w.state_mut().phone_do("timed_down", &json!({"id": 1})).unwrap();
    assert_eq!(order(&w), ["c", "a", "b"]);
    assert!(w.state_mut().phone_do("timed_up", &json!({"id": 99})).is_err());
}

#[test]
fn a_question_for_later_is_answered_on_its_card() {
    let (_dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    let later = json!({"type":"assistant","message":{"id":"m","content":[{"type":"text",
        "text":"ASK LATER: Red or blue? (Options: Red | Blue)\nASK LATER: Which port?"}]}});
    w.state_mut().chat.auto.mode = Mode::Run;
    w.state_mut().chat.apply(Event::parse(&later.to_string()));
    w.state_mut().chat.busy = true;
    // Written before the answers: they go in front of it all the same.
    let own = crate::timed::Timed { id: 99, idle: true, text: "my own".into(), ..Default::default() };
    w.state_mut().timed.push(own);
    w.run_steps(12);
    w.get_by_label("Ask me now").click();
    w.run_steps(12);
    w.get_by_label("Blue").click();
    w.run_steps(6);
    w.get_by_label("Answer").click();
    w.run_steps(12);
    let queued = |w: &Harness<'static, Window>| {
        let all = w.state().timed.iter();
        all.map(|m| (m.idle, m.text.clone())).collect::<Vec<_>>()
    };
    let one = format!("{}\n- Red or blue? (Options: Red | Blue) => Blue", crate::autorun::ANSWERS);
    assert_eq!(queued(&w), [(true, one.clone()), (true, "my own".into())]);
    // As a phone sends it: into the message that still waits.
    w.state_mut().phone_do("answer", &json!({"id":"later:Which port?", "value":"answers", "answers":["80"]})).unwrap();
    assert_eq!(queued(&w), [(true, format!("{one}\n- Which port? => 80")), (true, "my own".into())]);
    assert!(w.state().chat.auto.saved().is_empty());
}

#[test]
fn a_right_click_copies_a_picture_also_when_its_file_is_gone() {
    let (dir, mut w) = talk(&["Look."], crate::theme::Look::Terminal);
    let file = dir.path().join("made.png");
    let mut to = png::Encoder::new(std::fs::File::create(&file).unwrap(), 7, 5);
    to.set_color(png::ColorType::Rgb);
    to.write_header().unwrap().write_image_data(&[10, 20, 30].repeat(35)).unwrap();
    let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":[file.to_str().unwrap()]}}]);
    let result =
        json!([{"type":"tool_result","tool_use_id":"s","content":format!("  {} → file_uuid: x", file.display())}]);
    w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
    w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
    w.run_steps(30);
    std::fs::remove_file(&file).unwrap();
    w.get_all_by_label("Picture").last().unwrap().click_secondary();
    w.run_steps(6);
    w.get_by_label("Copy picture").click();
    w.step();
    let mut copied = None;
    for _ in 0..6 {
        let all = &w.output().platform_output.commands;
        copied = copied.or(all.iter().find_map(|c| match c {
            egui::OutputCommand::CopyImage(i) => Some((i.resolution(), i.pixels()[0])),
            _ => None,
        }));
        w.step();
    }
    assert_eq!(copied, Some(([7, 5], egui::Color32::from_rgb(10, 20, 30))));
}

#[test]
fn a_second_secure_chat_stands_in_a_list_at_the_left() {
    let mut w = window(Start { secure: Some(true), ..no_claude() });
    w.run_steps(12);
    w.state_mut().pane.secure = true;
    w.state_mut().secure.connected();
    w.state_mut().secure.who = "Their PC".into();
    w.run_steps(6);
    assert!(w.query_by_label("CHATS").is_none(), "one chat needs no list");
    w.state_mut().secure.draft = "for the PC".into();
    w.run_steps(3);
    w.get_by_label("New chat").click();
    w.run_steps(6);
    w.get_by_label("CHATS");
    w.get_by_label("Invite someone");
    w.state_mut().secure.connected();
    w.state_mut().secure.who = "Their laptop".into();
    w.run_steps(6);
    assert!(w.state().secure.draft.is_empty());
    // What was written in the other one can't be brought here.
    w.event(egui::Event::Text("x".into()));
    w.run_steps(3);
    for _ in 0..3 {
        w.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        w.run_steps(3);
    }
    assert!(!w.state().secure.draft.contains("PC"));
    w.state_mut().secure.hears(crate::secure::deal::Wire::Say { id: 5, text: "hi".into(), files: vec![] });
    w.run_steps(3);
    w.get_by_label("Their PC, connected").click();
    w.run_steps(6);
    assert_eq!((w.state().secure.who.as_str(), w.state().secure.draft.as_str()), ("Their PC", "for the PC"));
    w.get_by_label_contains("Their laptop, connected").click();
    w.run_steps(6);
    w.get_by_label("hi");
}

#[test]
fn a_video_that_claude_sent_plays_large() {
    let (dir, mut w) = talk(&["Look."], crate::theme::Look::Terminal);
    let file = dir.path().join("made.mp4");
    std::fs::write(&file, include_bytes!("../fixtures/red_blue.mp4")).unwrap();
    let call = json!([{"type":"tool_use","id":"s","name":"SendUserFile","input":{"files":[file.to_str().unwrap()]}}]);
    let result =
        json!([{"type":"tool_result","tool_use_id":"s","content":format!("  {} → file_uuid: x", file.display())}]);
    w.state_mut().event(Event::parse(&saved("a", None, "assistant", call)));
    w.state_mut().event(Event::parse(&saved("r", None, "user", result)));
    w.run_steps(30);
    w.get_all_by_label("Video").last().unwrap().click();
    // The player reads the file in its own time.
    let until = |w: &mut Harness<'static, Window>, label: &str| {
        for _ in 0..500 {
            w.step();
            if w.query_by_label(label).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no {label}");
    };
    until(&mut w, "Halt the video");
    w.get_by_label("Halt the video").click();
    until(&mut w, "Play the video");
    w.get_by_label("Place in the video");
    // A phone gets it in the list, with a small picture, and all of it in pieces.
    let all = w.state_mut().phone_do("assets", &json!({})).unwrap();
    assert_eq!(all[0]["video"], true);
    let item = all[0]["item"].clone();
    let more = |w: &mut Harness<'static, Window>, mut v: serde_json::Value| {
        v["what"] = "file".into();
        v["item"] = item.clone();
        w.state().phone_more(&v).unwrap()().unwrap()
    };
    assert!(more(&mut w, json!({"small": true}))["data"].as_str().is_some_and(|d| !d.is_empty()));
    let size = std::fs::metadata(&file).unwrap().len();
    let piece = more(&mut w, json!({"from": 4000}));
    assert_eq!(piece["size"], size);
    let bytes = include_bytes!("../fixtures/red_blue.mp4");
    assert_eq!(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, piece["data"].as_str().unwrap()).unwrap(),
        bytes[4000..]
    );
    w.get_by_label("Close the picture").click();
    w.run_steps(6);
    assert!(!w.state().cache.is_large());
}

#[test]
fn whats_new_stands_in_the_side_panel_until_it_is_dismissed() {
    let (dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    // The news can only be dismissed where that is kept.
    assert!(w.query_by_label("Dismiss").is_none());
    w.state_mut().start.store = crate::settings::Store(Some(dir.path().join("settings")));
    w.run_steps(12);
    w.get_by_label("Dismiss").click();
    w.run_steps(12);
    assert!(w.query_by_label("Dismiss").is_none());
    assert!(crate::whatsnew::seen(&w.state().start.store) > 0);
}

#[test]
fn a_phone_has_working_on_and_compact() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), work_list: true, ..no_claude() });
    w.run_steps(4);
    let app = w.state_mut();
    let state = app.phone_state();
    assert_eq!((&state["work_list"], &state["can_compact"]), (&json!(false), &json!(false)));
    assert!(app.phone_do("compact", &json!({})).is_err());
    app.chat.work.task("Add a panel");
    app.chat.work.answered("open: A panel");
    assert_eq!(app.phone_state()["work_list"], true);
    let list = app.phone_do("work", &json!({})).unwrap();
    assert_eq!((&list["tasks"], &list["now"]), (&json!([{"text": "A panel", "done": false}]), &json!(null)));
}

/// A phone has the tabs of a project's chats too, makes and closes them, and may pick AC-AutoPilot.
#[test]
fn a_phone_has_the_chat_tabs_and_autopilot() {
    let (_dir, mut w) = talk(&["Ready."], crate::theme::Look::Terminal);
    let chats = |w: &Harness<'static, Window>| w.state().phone_hub()["tabs"][0]["chats"].clone();
    assert!(chats(&w).is_null(), "one chat is the project's tab");
    let said = Item::User { text: "hello".into(), pictures: vec![], uuid: None };
    w.state_mut().chat.items.insert(0, said);
    w.state_mut().phone_do("new_tab", &json!({})).unwrap();
    w.run_steps(6);
    let two = chats(&w);
    assert_eq!((two.as_array().unwrap().len(), &two[0]["on"], &two[1]["on"]), (2, &json!(false), &json!(true)));
    let news = w.state().phone_hub()["news"].clone();
    assert!(news[0]["number"].as_u64().unwrap() >= 26 && news[0]["title"].is_string(), "{news}");

    assert!(w.state_mut().phone_do("end_chat", &json!({"at": 999})).is_err());
    w.state_mut().phone_do("end_chat", &json!({"at": two[1]["at"]})).unwrap();
    w.run_steps(6);
    assert!(chats(&w).is_null());

    w.state_mut().phone_do("auto", &json!({"value": "pilot"})).unwrap();
    w.run_steps(3);
    let state = w.state_mut().phone_state();
    assert_eq!(state["auto"], "pilot");
    assert!(state["autos"].as_array().unwrap().iter().any(|m| m["key"] == "pilot"));
}

/// The owner, 2026-12-31: a job that is meant to stay open no longer holds a "When idle" message, one Claude waits for does.
#[test]
fn a_job_left_open_does_not_hold_a_message() {
    for end in ["The server stays.\nSTAYS OPEN", "STAYS OPEN\nAUTO-RUN WAITING: you", "All done.\nAUTO-RUN DONE"] {
        let mut chat = auto(Mode::Run);
        runs(&mut chat, &["server"]);
        reply(&mut chat, 1000, false, "A test runs.");
        chat.busy = false;
        assert!(!chat.free_for_message(), "Claude waits for it");
        reply(&mut chat, 1000, false, end);
        chat.busy = false;
        assert!(chat.free_for_message() && !chat.stopped(), "{end}");
        // One that is new is waited for again.
        runs(&mut chat, &["server", "build"]);
        assert!(!chat.free_for_message(), "{end}");
        chat.auto = Auto::read(&chat.auto.written());
        runs(&mut chat, &["server"]);
        assert!(chat.free_for_message(), "{end}: kept");
    }
}

#[test]
fn the_list_above_the_chat_shows_the_tasks_and_what_claude_is_at() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window(Start { cwd: dir.path().into(), work_list: true, ..no_claude() });
    w.run_steps(4);
    assert!(w.query_by_label("Working on").is_none());
    w.state_mut().chat.said("Add a panel", Vec::new(), None);
    w.run_steps(4);
    assert!(w.query_by_label("No tasks yet").is_some(), "no folder of the app here: nothing is asked");
    let step = json!({"type": "assistant", "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls", "description": "Look at the files"}}]}});
    w.state_mut().chat.apply(Event::parse(&step.to_string()));
    w.state_mut().chat.work.answered("done: A button\nopen: A panel");
    w.run_steps(4);
    for shown in ["A button", "A panel", "Look at the files"] {
        assert!(w.query_by_label(shown).is_some(), "{shown}");
    }
    // The newest on top.
    assert!(w.get_by_label("A panel").rect().top() < w.get_by_label("A button").rect().top());
    w.get_by_label("Working on").click();
    w.run_steps(30);
    assert!(w.query_by_label("A panel").is_none());
    w.get_by_label("Working on").click();
    w.run_steps(30);
    assert!(w.query_by_label("A panel").is_some());
    w.get_by_label("Hide this list").click();
    w.run_steps(4);
    assert!(w.query_by_label("Working on").is_none() && w.state().start.no_list);
}

#[test]
fn the_words_of_a_stop_hook_are_not_shown_as_typed() {
    let mut chat = Chat::default();
    let said = "Stop hook feedback:\n[TODOs] Not tidied yet:\n- a";
    let line = json!({"type":"user","isSynthetic":true,"message":{"role":"user","content":said}}).to_string();
    chat.apply(Event::parse(&line));
    assert!(matches!(&chat.items[..], [Item::Note { text, error: false }] if text == said));
}
