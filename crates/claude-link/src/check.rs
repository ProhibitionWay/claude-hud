//! Tries out a Claude version before the app uses it: everything the app can't do without.

use crate::{Block, Event, Options, Session, session::CREATE_NO_WINDOW, versions::modes_in};
use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

/// Runs one small Haiku turn in the empty folder `dir`. The error says in plain words what is wrong; it can also be the
/// network or the plan's limit, so compare with a version that is known to work. `patience` is per answer.
pub fn check(exe: &Path, dir: &Path, patience: Duration) -> Result<(), String> {
    let help = Command::new(exe).arg("--help").creation_flags(CREATE_NO_WINDOW).output();
    let help = help.map_err(|e| format!("it does not start: {e}"))?;
    let help = String::from_utf8_lossy(&help.stdout);
    if modes_in(&help).is_empty() {
        return Err("it does not list its permission modes".into());
    }
    if !help.contains("--mcp-config") {
        return Err("it does not take the app's own tools".into());
    }
    // Without the owner's hooks and servers, and not in the session list. Only what this version knows.
    let mut extra_args = Vec::new();
    for args in [&["--no-session-persistence"][..], &["--strict-mcp-config"], &["--setting-sources", "project"]] {
        if help.contains(args[0]) {
            extra_args.extend(args.iter().map(|a| (*a).to_owned()));
        }
    }
    let options = Options {
        exe: exe.into(),
        cwd: dir.into(),
        model: Some("haiku".into()),
        permission_mode: Some("default".into()),
        extra_args,
        suggest: true, // as the app starts it
        ..Options::default()
    };
    let (session, events) = Session::start(&options).map_err(|e| format!("it does not start: {e}"))?;
    let run = Run { session, events, patience };
    run.start()?;
    run.turn(&dir.join("a.txt"))?;
    run.controls()?;
    match run.session.close(Duration::from_secs(15)) {
        Some(0) => Ok(()),
        Some(code) => Err(format!("it ended with code {code}")),
        None => Err("it does not end by itself".into()),
    }
}

struct Run {
    session: Session,
    events: Receiver<Event>,
    patience: Duration,
}

impl Run {
    /// Events until `each` returns something. `what` names what we wait for.
    fn until<T>(&self, what: &str, mut each: impl FnMut(Event) -> Option<Result<T, String>>) -> Result<T, String> {
        let end = Instant::now() + self.patience;
        loop {
            match self.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Exited { stderr }) => {
                    let last = stderr.lines().last().unwrap_or_default();
                    return Err(format!("it ended before {what}. {last}").trim_end().to_owned());
                }
                Ok(e) => {
                    if let Some(done) = each(e) {
                        return done;
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err(format!("no sign of {what}")),
                Err(RecvTimeoutError::Disconnected) => return Err(format!("it ended before {what}")),
            }
        }
    }

    fn reply(&self, id: &str, what: &str) -> Result<Value, String> {
        self.until(what, |e| match e {
            Event::Reply { request_id, result } if request_id == id => {
                Some(result.map_err(|e| format!("it refused {what}: {e}")))
            }
            _ => None,
        })
    }

    fn start(&self) -> Result<(), String> {
        let info = self.reply("hud-0", "the start reply")?;
        let all = |list: &str, keys: &[&str]| {
            let list = info[list].as_array();
            list.is_some_and(|l| !l.is_empty() && l.iter().all(|x| keys.iter().all(|k| x[k].is_string())))
        };
        if !all("models", &["value", "displayName"]) {
            return Err("its list of models can't be read".into());
        }
        if !all("commands", &["name", "description"]) {
            return Err("its list of commands can't be read".into());
        }
        Ok(())
    }

    /// Claude must ask before it writes, write after a yes, and report it all in lines we understand.
    fn turn(&self, file: &Path) -> Result<(), String> {
        self.session.say("Use the Write tool to create the file a.txt containing hi. Then reply with: done");
        let (mut init, mut asked, mut used, mut result, mut text) = (false, false, false, false, false);
        let end = self.until("the end of the answer", |e| {
            match e {
                Event::Init(v) => init = v["session_id"].is_string(),
                Event::Ask(a) => {
                    if file.exists() {
                        return Some(Err("it wrote a file before it asked".into()));
                    }
                    asked |= a.tool == "Write" && a.input.is_object();
                    self.session.allow(&a);
                }
                Event::Text { .. } => text = true,
                Event::Assistant { blocks, .. } => used |= blocks.iter().any(|b| matches!(b, Block::ToolUse { .. })),
                Event::User { blocks, .. } => result |= blocks.iter().any(|b| matches!(b, Block::ToolResult(_))),
                Event::TurnEnd(t) => return Some(Ok(t)),
                _ => {}
            }
            None
        })?;
        if end.is_error {
            return Err(format!("the answer failed: {}", end.text.or(end.reason).unwrap_or_default()));
        }
        for (ok, wrong) in [
            (init, "it does not tell its session"),
            (asked, "it did not ask before writing a file"),
            (file.exists(), "it did not write the file after a yes"),
            (used && result, "its tool messages can't be read"),
            (text, "it sends no live text"),
        ] {
            if !ok {
                return Err(wrong.into());
            }
        }
        Ok(())
    }

    fn controls(&self) -> Result<(), String> {
        let v = self.reply(&self.session.control("get_context_usage", json!({})), "the context size")?;
        if !v["percentage"].is_number() {
            return Err("its context size can't be read".into());
        }
        if self.reply(&self.session.set_permission_mode("plan"), "the change of mode")?["mode"] != "plan" {
            return Err("its permission mode can't be changed".into());
        }
        self.reply(&self.session.set_model("haiku"), "the change of model")?;
        Ok(())
    }
}
