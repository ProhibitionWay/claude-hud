//! Checks of Claude's steps: Claude asks before and after them (hooks given with `initialize`), and a judge of the app answers.
//! This runs in the process that holds Claude, so it needs no window. `docs/CHECKS.md`.

use serde_json::{Value, json};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        OnceLock,
        mpsc::{Sender, channel},
    },
    thread,
};

/// Gets what Claude gives a hook and returns the answer of the hook. `{}`: go on.
pub type Judge = Box<dyn FnMut(&Value) -> Value>;

static MAKE: OnceLock<fn(&Value) -> Judge> = OnceLock::new();

/// Who judges. Each Claude gets a judge of its own, made from [`crate::Options::checks`]. Only the first call counts.
pub fn judge_with(make: fn(&Value) -> Judge) {
    let _ = MAKE.set(make);
}

const EVENTS: [(&str, &str); 6] = [
    ("UserPromptSubmit", ""),
    ("PreToolUse", "Edit|Write|MultiEdit|NotebookEdit|AskUserQuestion|Bash|PowerShell|mcp__hud__window_open"),
    ("PostToolUse", "Edit|Write|Bash|PowerShell"),
    ("PostToolUseFailure", ""),
    ("Stop", ""),
    ("PreCompact", ""),
];

/// For `initialize`. After the timeout, in seconds, Claude goes on without an answer.
pub(crate) fn hooks() -> Value {
    let all = EVENTS.into_iter().map(|(event, matcher)| {
        let mut one = json!({"hookCallbackIds": ["checks"], "timeout": 60});
        if !matcher.is_empty() {
            one["matcher"] = matcher.into();
        }
        (event.to_owned(), json!([one]))
    });
    Value::Object(all.collect())
}

/// The `hook_event_name` of a message on its way to Claude, with its `content`. Our own: the hook of Claude Code shows only the
/// last block of a message (2.1.358). It has no answer.
pub const SAID: &str = "Said";

/// The way to a judge at work.
#[derive(Clone)]
pub(crate) struct Desk(Sender<(Option<String>, Value)>);

impl Desk {
    /// Whether this line was a question to the judge. It is answered later, in the judge's own thread.
    pub fn takes(&self, line: &str) -> bool {
        if !line.contains("hook_callback") {
            return false;
        }
        let Ok(mut v) = serde_json::from_str::<Value>(line) else { return false };
        if v["type"] != "control_request" || v["request"]["subtype"] != "hook_callback" {
            return false;
        }
        let Some(id) = v["request_id"].as_str().map(str::to_owned) else { return false };
        self.0.send((Some(id), v["request"]["input"].take())).is_ok()
    }

    /// Shows it a line for Claude, before Claude gets it.
    pub fn sees(&self, line: &Value) {
        if line["type"] == "user" {
            let said = json!({"hook_event_name": SAID, "content": line["message"]["content"]});
            let _ = self.0.send((None, said));
        }
    }
}

/// `None`: nobody judges.
pub(crate) fn start(about: &Value, answer: impl Fn(Value) + Send + 'static) -> Option<Desk> {
    let make = *MAKE.get().filter(|_| !about.is_null())?;
    let (tx, questions) = channel::<(Option<String>, Value)>();
    let about = about.clone();
    thread::spawn(move || {
        let mut judge = make(&about);
        for (id, input) in questions {
            // A fault in a check must not hold up Claude.
            let verdict = catch_unwind(AssertUnwindSafe(|| judge(&input))).unwrap_or_else(|_| json!({}));
            let Some(id) = id else { continue };
            answer(json!({"type": "control_response",
                "response": {"subtype": "success", "request_id": id, "response": verdict}}));
        }
    });
    Some(Desk(tx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_judge_answers_and_a_fault_lets_claude_go_on() {
        judge_with(|about| {
            let word = about["word"].clone();
            Box::new(move |input| {
                assert!(input["bad"].is_null());
                json!({"word": word, "tool": input["tool_name"]})
            })
        });
        let (tx, rx) = channel();
        assert!(start(&Value::Null, |_| ()).is_none());
        let desk = start(&json!({"word": "yes"}), move |v| drop(tx.send(v))).unwrap();
        let ask = |id: &str, input: Value| {
            json!({"type": "control_request", "request_id": id, "request": {"subtype": "hook_callback", "callback_id": "checks",
                "input": input}})
            .to_string()
        };
        assert!(!desk.takes(r#"{"type":"control_request","request_id":"1","request":{"subtype":"can_use_tool","input":"hook_callback"}}"#));
        assert!(!desk.takes("hook_callback"));
        assert!(desk.takes(&ask("a", json!({"bad": true}))));
        desk.sees(&json!({"type": "user", "message": {"content": "hi"}}));
        assert!(desk.takes(&ask("b", json!({"tool_name": "Write"}))));
        let first = rx.recv().unwrap();
        assert_eq!((&first["response"]["request_id"], &first["response"]["response"]), (&json!("a"), &json!({})));
        assert_eq!(rx.recv().unwrap()["response"]["response"], json!({"word": "yes", "tool": "Write"}));
    }

    #[test]
    fn the_keeper_gets_what_the_judge_has_to_know() {
        let o = crate::Options { checks: json!({"project": "C:\\x"}), ..Default::default() };
        let there = crate::keeper::read_options(&crate::keeper::write_options(&o));
        assert_eq!(there.checks, o.checks);
        assert!(crate::keeper::read_options(&json!({})).checks.is_null(), "an app from before the checks");
    }
}
