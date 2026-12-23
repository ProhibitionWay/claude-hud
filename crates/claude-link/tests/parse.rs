//! Reads recorded lines of a real session (ids, paths and account data removed), then unknown and broken ones.

use claude_link::{Block, Event, installed, parse_version, request};
use serde_json::{Value, json};

const RECORDED: &str = include_str!("fixtures/2.1.357.jsonl");

fn recorded() -> Vec<Event> {
    RECORDED.lines().map(Event::parse).collect()
}

#[test]
fn every_recorded_line_is_known() {
    for (n, e) in recorded().iter().enumerate() {
        assert!(!matches!(e, Event::Unknown(_) | Event::Broken(_)), "line {}: {e:?}", n + 1);
        if let Event::Assistant { blocks, .. } = e {
            assert!(!blocks.iter().any(|b| matches!(b, Block::Other(_))), "line {}", n + 1);
        }
    }
}

#[test]
fn recorded_session_has_the_expected_story() {
    let events = recorded();
    let asks: Vec<_> = events.iter().filter_map(|e| if let Event::Ask(a) = e { Some(a) } else { None }).collect();
    assert_eq!(
        asks.iter().map(|a| a.tool.as_str()).collect::<Vec<_>>(),
        ["Write", "Write", "AskUserQuestion", "ExitPlanMode", "Write"]
    );
    assert_eq!(asks[0].suggestions[0]["mode"], "acceptEdits");
    let ends: Vec<_> = events.iter().filter_map(|e| if let Event::TurnEnd(t) = e { Some(t) } else { None }).collect();
    let stopped: Vec<_> = ends.iter().filter(|t| t.is_error).map(|t| t.reason.as_deref()).collect();
    assert_eq!(stopped, [Some("aborted_streaming")]);
    assert_eq!(ends.last().unwrap().text.as_deref(), Some("ok"));
    let refused = events.iter().any(|e| {
        matches!(e, Event::User { blocks, .. }
            if matches!(&blocks[..], [Block::ToolResult(r)] if r.is_error && r.text == "The user said no."))
    });
    assert!(refused);
    assert!(events.iter().any(|e| matches!(e, Event::User { replay: true, uuid: Some(_), .. })));
    assert!(events.iter().any(|e| matches!(e, Event::Reply { result: Err(m), .. } if m.contains("no_such_thing"))));
    assert!(events.iter().any(|e| matches!(e, Event::RateLimit(v) if v["unifiedWindows"]["five_hour"].is_object())));
}

#[test]
fn unknown_and_broken_lines_are_kept() {
    assert_eq!(Event::parse("oops {"), Event::Broken("oops {".into()));
    for v in [json!({"type": "hologram", "x": 1}), json!([1, 2]), json!(null), json!("text"), json!({"type": 7})] {
        assert_eq!(Event::parse(&v.to_string()), Event::Unknown(v));
    }
    let new_block =
        json!({"type": "assistant", "message": {"content": [{"type": "smell", "data": 1}, {"type": "tool_use"}]}});
    let Event::Assistant { blocks, .. } = Event::parse(&new_block.to_string()) else { panic!() };
    assert!(blocks.iter().all(|b| matches!(b, Block::Other(_))) && blocks.len() == 2);
}

/// Takes every recorded message and removes or replaces each of its fields, at any depth: must never panic.
#[test]
fn damaged_lines_never_panic() {
    fn damage(v: &Value, path: String, all: &mut Vec<String>) {
        match v {
            Value::Object(o) => o
                .iter()
                .for_each(|(k, x)| damage(x, format!("{path}/{}", k.replace('~', "~0").replace('/', "~1")), all)),
            Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| damage(x, format!("{path}/{i}"), all)),
            _ => {}
        }
        all.push(path);
    }
    let check = |line: &str| {
        let whole: Value = serde_json::from_str(line).unwrap();
        let mut paths = Vec::new();
        damage(&whole, String::new(), &mut paths);
        for p in paths.iter().filter(|p| p.matches('/').count() <= 5) {
            for bad in [json!(null), json!(-1), json!("?"), json!([]), json!({})] {
                let mut v = whole.clone();
                *v.pointer_mut(p).unwrap() = bad;
                Event::parse(&v.to_string());
            }
        }
        let cut = line.char_indices().nth(line.chars().count() / 2).unwrap().0;
        assert!(matches!(Event::parse(&line[..cut]), Event::Broken(_)));
    };
    let lines: Vec<_> = RECORDED.lines().collect();
    std::thread::scope(|s| {
        for part in 0..4 {
            let (lines, check) = (&lines, &check);
            s.spawn(move || lines.iter().skip(part).step_by(4).for_each(|l| check(l)));
        }
    });
}

#[test]
fn answers_have_the_shape_claude_takes() {
    let ask = recorded()
        .into_iter()
        .find_map(|e| match e {
            Event::Ask(a) if a.tool == "AskUserQuestion" => Some(a),
            _ => None,
        })
        .unwrap();
    let question = ask.input["questions"][0]["question"].as_str().unwrap().to_owned();
    let a = request::answer_questions(&ask, &[(question.clone(), "Blue".into())]);
    assert_eq!(a["response"]["request_id"], json!(ask.request_id));
    assert_eq!(a["response"]["response"]["updatedInput"]["answers"][question], "Blue");
    let a = request::allow(&ask, &[json!({"type": "setMode"})]);
    assert_eq!(a["response"]["response"]["updatedPermissions"][0]["type"], "setMode");
    assert_eq!(
        request::control("a", "set_model", json!({"model": "m"}))["request"],
        json!({"subtype": "set_model", "model": "m"})
    );
}

#[test]
fn versions_sort_by_number_and_skip_junk() {
    assert_eq!(parse_version("2.1.357"), Some([2, 1, 357]));
    for junk in ["2.1", "2.1.3.4", "2.1.x", "", "2.1.357.tmp"] {
        assert_eq!(parse_version(junk), None);
    }
    let dir = tempfile::tempdir().unwrap();
    for name in ["2.1.99", "2.1.357", "2.1.358.tmp"] {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    std::fs::write(dir.path().join("2.1.400"), "").unwrap(); // download just started
    let found: Vec<_> = installed(dir.path()).iter().map(|i| i.version[2]).collect();
    assert_eq!(found, [99, 357]);
}
