//! What a phone sees of a project, and what it may do in it.

use super::*;
use crate::{cleanup, phone::tone, todos::Task as TodoTask};
use base64::{Engine, prelude::BASE64_STANDARD};
use claude_link::request;
use std::io::{Read as _, Seek as _, SeekFrom};

mod choices;

/// Makes an answer, on a thread.
pub type Work = Box<dyn FnOnce() -> Result<Value, String> + Send>;

/// Letters of a result that go to the phone at once; all of it on request.
const FEW: usize = 1500;
const SAVED: usize = 150;
const PC: &str = "This works only on the PC";

fn cut(text: &str) -> (String, bool) {
    match text.char_indices().nth(FEW) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

/// How freely Claude works in a permission mode. `None`: it checks nothing, or is not known here.
fn freedom(mode: &str) -> Option<u8> {
    match mode {
        "plan" => Some(0),
        "manual" | "default" => Some(1),
        "acceptEdits" => Some(2),
        MODE => Some(3),
        _ => None,
    }
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// So much of a file goes in one message.
const PIECE: u64 = 2_000_000;

/// The part of a file that begins at `from`, and how large all of it is.
fn piece_of(file: &Path, from: u64) -> Result<Value, String> {
    let read = || -> std::io::Result<(u64, Vec<u8>)> {
        let mut file = std::fs::File::open(file)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(from))?;
        let mut piece = Vec::new();
        file.take(PIECE).read_to_end(&mut piece)?;
        Ok((size, piece))
    };
    let (size, piece) = read().map_err(|e| e.to_string())?;
    Ok(json!({"size": size, "data": BASE64_STANDARD.encode(piece)}))
}

fn is_picture(path: &Path) -> bool {
    let end = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&end.as_str())
}

fn age_name(age: todos::Age) -> &'static str {
    match age {
        todos::Age::Fresh => "fresh",
        todos::Age::Blocked => "blocked",
        todos::Age::Expired => "expired",
        todos::Age::Old => "old",
    }
}

/// A question for later, as the phone shows one that is asked now.
fn later_ask(question: &str) -> Value {
    json!({"id": format!("later:{question}"), "tool": "AskUserQuestion", "kind": "questions",
        "questions": [crate::autorun::form(question)]})
}

impl App {
    /// The conversation on screen, for `phone::View::from`.
    pub fn phone_talk(&self) -> ((u64, u64), usize) {
        ((self.key, self.generation), self.chat.items.len())
    }

    /// The modes a phone may choose: none in which Claude asks less than the owner allowed at the PC. A lost phone must not do that.
    fn phone_modes(&self) -> Vec<&String> {
        let now = self.chat.mode.as_deref().and_then(freedom);
        let chosen = self.wants_in(self.chat.task).mode;
        let most = now.max(freedom(chosen.as_deref().unwrap_or(MODE)));
        self.modes.iter().filter(|m| freedom(m).is_some_and(|f| Some(f) <= most)).collect()
    }

    /// All that is around the conversation. Only what has changed goes to the phone.
    pub fn phone_state(&mut self) -> Value {
        self.phone_reads();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let chat = &self.chat;
        let auto = &chat.auto;
        let rows = gauges::rows(auto.tokens, auto.limit(), self.context, &chat.limits, now.as_secs());
        let bars: Vec<Value> = rows
            .iter()
            .map(|r| {
                let texts: Vec<Value> = r.texts.iter().map(|t| json!([t.0, tone(t.1)])).collect();
                json!({"name": r.name, "used": r.used, "even": r.even, "tone": tone(r.color), "texts": texts, "short": r.short, "about": r.about})
            })
            .collect();
        let wants = self.wants_in(chat.task);
        // AC-AutoPilot too: the phone asks "Are you sure?" first (owner OmicronVega, 2026-12-31).
        let modes: Vec<_> = autorun::Mode::CHOICES
            .into_iter()
            .map(|m| json!({"key": m.key(), "name": m.name(), "about": m.about()}))
            .collect();
        let goes_on = !chat.busy && self.session.is_some() && auto.stands();
        let mood = chat.mood();
        let since = (now.saturating_sub(chat.action_time()).as_millis() as u64 + 500) / 1000;
        let more = match (mood, auto.waits()) {
            (Mood::Limit, Some(left)) => format!("{} left", autorun::time(left)),
            (Mood::Background, _) => format!("{} running", chat.tasks.len()),
            _ => String::new(),
        };
        let waiting = chat.waiting.iter().map(|w| {
            json!({"uuid": w.uuid, "text": w.text, "pictures": w.pictures.len(), "edit": w.whole && w.back.is_none()})
        });
        let tasks = chat.tasks.iter().map(
            |t| json!({"id": t.id, "kind": t.kind, "about": t.about, "started": t.started, "stopping": t.stopping}),
        );
        let parked = self.parked.iter().map(|p| {
            json!({"at": p.generation, "title": p.chat.title(), "doing": p.chat.doing_or("Ready"), "asks": p.chat.needs_owner(), "busy": p.chat.busy})
        });
        let above = |s: &&Saved| !self.parked.iter().any(|p| p.is(&s.id));
        let saved = self.sessions.iter().filter(above).take(SAVED).map(|s| {
            let elsewhere = s.open_elsewhere && !self.is_ours(s);
            json!({"id": s.id, "title": s.title, "changed": seconds(s.changed), "here": self.is_here(s), "elsewhere": elsewhere})
        });
        let timed = self.timed.iter().map(|m| {
            let when = if m.idle { "when idle".to_owned() } else { timed::told(m.at, now.as_secs()) };
            let text = if m.about.is_empty() { &m.text } else { &m.about };
            let (up, down) = timed::can_shift(&self.timed, m.id);
            json!({"id": m.id, "text": text, "when": when, "title": m.title, "problem": m.problem, "up": up, "down": down,
                "pictures": m.pictures.len()})
        });
        let queued = self.queued_todos();
        let cwd = &self.start.cwd;
        let todos = self.todos.groups.iter().map(|g| {
            let items = g.items.iter().map(|i| {
                let file = i.file.strip_prefix(cwd).unwrap_or(&i.file).display().to_string();
                // A message for its whole group names it too: then the buttons of the group say "Queued" as well.
                let alone = todos::Group { name: g.name.clone(), items: vec![i.clone()] };
                let grouped = todos::group_waits(&queued, &alone);
                let waits = grouped
                    || todos::ALL.into_iter().any(|t| queued.contains(&todos::message(t, i, &g.name, cwd).as_str()));
                json!({"title": i.title, "whole": cut(&i.whole).0, "file": file, "line": i.line, "waits": waits, "grouped": grouped,
                    "age": age_name(i.age), "reason": i.reason})
            });
            json!({"name": g.name, "items": items.collect::<Vec<_>>()})
        });
        let row = |r: &turns::Row| {
            json!({"name": r.name, "what": r.what, "since": r.since, "left": r.left, "more": r.more, "next": r.next, "stopped": r.stopped,
                "here": r.project == crate::window::plain(cwd)})
        };
        let models = self.info["models"].as_array().into_iter().flatten().map(|m| {
            json!({"value": m["value"], "name": m["displayName"], "about": m["description"], "efforts": m["supportedEffortLevels"]})
        });
        let commands = commands::groups(&self.info, self.terminal_commands()).into_iter().filter_map(|(title, all)| {
            let all: Vec<Value> = all
                .iter()
                .filter(|e| !e.terminal && !commands::is_screen(&e.name))
                .map(|e| json!({"name": e.name, "about": e.about, "hint": e.hint, "run": e.run, "choices": e.choices}))
                .collect();
            (!all.is_empty()).then(|| json!({"title": title, "all": all}))
        });
        let agents = self.info["agents"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str());
        let rewind = self.rewind.as_ref().map(|r| {
            let (state, files) = match &r.files {
                rewind::Files::Asking => ("Looking which files changed…".to_owned(), None),
                rewind::Files::PuttingBack => ("Putting the files back…".to_owned(), None),
                rewind::Files::None(why) => (why.clone(), None),
                rewind::Files::Change(all, plus, minus) => {
                    (format!("Files that would change (+{plus} -{minus} lines):"), Some(all))
                }
            };
            let ready = !matches!(r.files, rewind::Files::Asking | rewind::Files::PuttingBack);
            json!({"text": cut(&r.text).0, "state": state, "files": files, "ready": ready})
        });
        let in_tab = !matches!(self.tab, Tab::Closed);
        let mut all = json!({
            "name": self.name(),
            "folder": cwd.display().to_string(),
            "chatting": self.start.store.chat_folder().is_some_and(|d| crate::window::same(&d, cwd)),
            "busy": chat.busy,
            "ended": chat.ended,
            "opening": self.coming_back || self.opening.is_some() || self.switching.is_some(),
            "terminal": in_tab,
            "mood": format!("{mood:?}"),
            "mood_name": mood.name(),
            "mood_tone": tone(mood.color()),
            "doing": chat.doing_or(mood.name()),
            "more": more,
            "since": if chat.busy { Some(since) } else { None },
            "worked": self.worked.filter(|w| w.0 == self.generation).map(|w| w.1.as_secs()),
            "title": if chat.items.is_empty() { String::new() } else { chat.title() },
            "session": chat.session_id,
            "model": chat.model.as_deref().map(|m| m.trim_start_matches("claude-")),
            "chosen_model": wants.model,
            "effort": wants.effort,
            "mode": chat.mode,
            "modes": self.phone_modes(),
            "models": models.collect::<Vec<_>>(),
            "detail": self.start.detail.name(),
            "bars": bars,
            "auto": wants.auto.unwrap_or_default().key(),
            "autos": modes,
            "agents": wants.agents.unwrap_or_default(),
            // An app that knows the page shows its button only where the PC has it.
            "settings": true,
            // "Working on" and "Compact", as above and below the chat here.
            "work_list": self.start.work_list && !self.start.no_list && chat.work.any(),
            "can_compact": self.can_compact(),
            "idle_send": !self.start.no_idle_send,
            "goes_on": goes_on,
        });
        let more = json!({
            "ask": chat.asks.first().map(|a| self.phone_ask(a)),
            "asks": chat.asks.len(),
            "waiting": waiting.collect::<Vec<_>>(),
            "tasks": tasks.collect::<Vec<_>>(),
            "questions": auto.saved(),
            "later": auto.saved().iter().map(|q| later_ask(q)).collect::<Vec<_>>(),
            "ask_idle": auto.asks_when_idle(),
            "suggestion": chat.suggestion,
            "parked": parked.collect::<Vec<_>>(),
            "saved": saved.collect::<Vec<_>>(),
            "timed": timed.collect::<Vec<_>>(),
            // A phone must not give pictures to a PC that would leave them behind.
            "timed_pictures": true,
        });
        let last = json!({
            "todos": if self.phone_has_todos() { Some(todos.collect::<Vec<_>>()) } else { None },
            "todos_made": self.todos.made,
            "todos_sorted": self.todos.sorted,
            "todos_changed": self.todos.changed,
            "todos_works": todos::at_work(&self.todos.key),
            "queue": {
                "at_work": self.queue.at_work.iter().map(row).collect::<Vec<_>>(),
                "waiting": self.queue.waiting.iter().map(row).collect::<Vec<_>>(),
            },
            "commands": commands.collect::<Vec<_>>(),
            "agent_names": agents.collect::<Vec<_>>(),
            "rewind": rewind,
            "earlier": chat.earlier,
            "for_another": chat.task.is_some(),
        });
        for part in [more, last] {
            if let (Some(all), Value::Object(part)) = (all.as_object_mut(), part) {
                all.extend(part);
            }
        }
        all
    }

    fn phone_has_todos(&self) -> bool {
        !self.start.no_todos && !self.start.store.0.as_ref().is_some_and(|d| self.start.cwd.starts_with(d))
    }

    /// The side panel reads these only while it is on the screen of the PC.
    fn phone_reads(&mut self) {
        let old = |at: Instant| at.elapsed() >= todos::EVERY || self.todos_ended != todos::ended();
        if self.phone_has_todos() && self.todos_read.is_none_or(|(at, reads)| !reads && old(at)) {
            self.todos_read = Some((Instant::now(), true));
            let (cwd, open, store) = (self.start.cwd.clone(), self.open_now.clone(), self.start.store.clone());
            self.background(move || {
                let ended = todos::ended();
                let list = todos::load(&store, &cwd, &open);
                Msg::Todos(open, ended, list)
            });
        }
        if self.wants().checks.turns != Some(true) {
            self.queue = turns::Queue::default();
        } else if !self.queue_reads && self.queue_read.is_none_or(|at| at.elapsed() >= queue::EVERY) {
            (self.queue_read, self.queue_reads) = (Some(Instant::now()), true);
            let store = self.start.store.clone();
            self.background(move || Msg::Queue(turns::look(&store)));
        }
    }

    fn phone_ask(&self, a: &claude_link::Ask) -> Value {
        let plan = a.input["plan"].as_str().filter(|_| a.tool == "ExitPlanMode");
        let kind = match () {
            () if a.tool == claude_link::ELICITATION => "form",
            () if a.tool == "AskUserQuestion" && a.input["questions"].is_array() => "questions",
            () if plan.is_some() => "plan",
            () => "permission",
        };
        // All of it: nobody can allow what they can't see.
        let fields: Vec<Value> = a
            .input
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| json!([k, v.as_str().map_or_else(|| v.to_string(), str::to_owned)]))
            .collect();
        json!({"id": a.request_id, "tool": a.tool, "kind": kind, "about": a.description, "plan": plan,
            "questions": a.input["questions"], "fields": if kind == "permission" { fields } else { Vec::new() }})
    }

    /// The items from this one on. `u`: those with the same number are one line until somebody opens it.
    pub fn phone_items(&self, first: usize) -> Vec<Value> {
        let units = self.chat.units(self.start.detail);
        let mut all = Vec::new();
        for u in units.into_iter().filter(|u| u.end > first) {
            for i in u.start.max(first)..u.end {
                let mut v = self.phone_item(&self.chat.items[i]);
                if u.len() > 1 {
                    v["u"] = u.start.into();
                }
                v["i"] = i.into();
                all.push(v);
            }
        }
        all
    }

    fn phone_item(&self, item: &Item) -> Value {
        match item {
            Item::User { text, pictures, uuid } => {
                let fold = crate::fold::message(text);
                json!({"k": "user", "text": text, "pictures": pictures.len(), "back": uuid.is_some(), "fold": fold})
            }
            Item::Text(text) => match crate::fold::proof(text) {
                Some((body, proof)) => json!({"k": "text", "text": text, "body": body, "proof": proof}),
                None => json!({"k": "text", "text": text}),
            },
            Item::Reminder(text) => json!({"k": "note", "text": text, "error": false, "hide": true}),
            Item::Thinking(text) => {
                json!({"k": "thinking", "text": if self.start.detail == Detail::Normal { cut(text).0 } else { text.clone() }})
            }
            Item::Note { text, error } => {
                let fold = crate::fold::note(text).filter(|_| !error);
                let hide = !error && crate::fold::housekeeping(text);
                json!({"k": "note", "text": text, "error": error, "fold": fold, "hide": hide})
            }
            Item::Shell(s) => json!({"k": "shell", "command": s.command, "runs": s.output.is_none()}),
            Item::Tool(t) => {
                let (name, about) = view::title(t);
                let mut long = false;
                let mut short = |text: &str| {
                    let (text, more) = cut(text);
                    long |= more;
                    text
                };
                let mut v =
                    json!({"k": "tool", "name": name, "about": about, "outcome": format!("{:?}", chat::outcome(t))});
                if let Some(command) = t.input["command"].as_str() {
                    v["command"] = short(command).into();
                }
                if view::is_edit(&t.input) {
                    let text = |k: &str| t.input[k].as_str().unwrap_or_default();
                    v["old"] = short(text("old_string")).into();
                    v["new"] = short(text("new_string")).into();
                } else if let Some(content) = t.input["content"].as_str() {
                    v["new"] = short(content).into();
                }
                if t.name == "AskUserQuestion" {
                    v["questions"] = t.input["questions"].clone();
                    v["answers"] = json!(chat::answers(t));
                }
                if let Some(plan) = t.input["plan"].as_str() {
                    v["plan"] = plan.into();
                }
                if !t.inner.is_empty() {
                    let from = t.inner.len().saturating_sub(30);
                    v["inner"] = json!(t.inner[from..]);
                }
                let files = chat::sent(t);
                if !files.is_empty() {
                    let name = |f: &PathBuf| f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    v["files"] = files
                        .iter()
                        .map(|f| json!({"name": name(f), "picture": is_picture(f), "video": claude_media::is_video(f)}))
                        .collect();
                    v["caption"] = t.input["caption"].clone();
                } else if let Some(r) = &t.result {
                    v["result"] = short(&r.text).into();
                    v["pictures"] = chat::shown(t).count().into();
                }
                if long {
                    v["long"] = true.into();
                }
                v
            }
        }
    }

    /// All pictures and sounds of the conversation, the oldest first, each as `more` takes it.
    fn phone_assets(&self) -> Vec<Value> {
        const MOST: usize = 300;
        let mut all = Vec::new();
        let picture = |item: usize, nth: usize| json!({"item": item, "what": "picture", "nth": nth});
        for (i, item) in self.chat.items.iter().enumerate() {
            match item {
                Item::User { pictures, .. } => {
                    let here = pictures.iter().enumerate().filter(|p| p.1 != claude_link::keep::NOT_LOADED);
                    all.extend(here.map(|(n, _)| picture(i, n)));
                }
                Item::Tool(t) => {
                    let here = chat::shown(t).enumerate().filter(|p| p.1.0 != claude_link::keep::NOT_LOADED);
                    all.extend(here.map(|(n, _)| picture(i, n)));
                    for (n, file) in chat::sent(t).iter().enumerate() {
                        let sound = claude_media::is_sound(file);
                        let video = claude_media::is_video(file);
                        if sound || video || is_picture(file) {
                            let name = file.file_name().unwrap_or_default().to_string_lossy();
                            all.push(json!({"item": i, "what": "file", "nth": n, "name": name, "sound": sound, "video": video}));
                        }
                    }
                }
                _ => {}
            }
        }
        all.split_off(all.len().saturating_sub(MOST))
    }

    /// Something of an item that did not go along: `picture` or `file` with its place, or `whole`. With `small` a
    /// picture comes as a thumbnail. The work is for a thread: a large file takes its time.
    pub fn phone_more(&self, v: &Value) -> Result<Work, String> {
        const GONE: &str = "It is not there any more";
        let at = |k: &str| v[k].as_u64().and_then(|n| usize::try_from(n).ok());
        let item = at("item").and_then(|i| self.chat.items.get(i)).ok_or(GONE)?;
        // Not `n`: that is the number of the request.
        let nth = at("nth").unwrap_or(0);
        let small = v["small"] == true;
        match (v["what"].as_str(), item) {
            (Some("picture"), Item::User { pictures, .. }) => picture_of(pictures.get(nth).ok_or(GONE)?, small),
            (Some("picture"), Item::Tool(t)) => picture_of(chat::shown(t).nth(nth).ok_or(GONE)?.0, small),
            // Only what Claude has sent to the owner, never a path the phone names.
            (Some("file"), Item::Tool(t)) => {
                // The thumbnail of a larger one can still go.
                let most = if small { 60_000_000 } else { 15_000_000 };
                let file = chat::sent(t).into_iter().nth(nth).ok_or(GONE)?;
                if claude_media::is_video(&file) && small {
                    return Ok(Box::new(move || {
                        let bytes = claude_media::video_thumbnail(&file)?;
                        Ok(json!({"data": BASE64_STANDARD.encode(bytes)}))
                    }));
                }
                // A video is too big for one message: it goes in pieces, each from where the phone says.
                if let Some(from) = v["from"].as_u64() {
                    return Ok(Box::new(move || piece_of(&file, from)));
                }
                Ok(Box::new(move || {
                    let size = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
                    if size > most {
                        return Err("This file is too big for the phone".into());
                    }
                    let mut bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
                    if small {
                        bytes = claude_media::thumbnail(&bytes)?;
                    }
                    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    Ok(json!({"name": name, "data": BASE64_STANDARD.encode(bytes)}))
                }))
            }
            (Some("whole"), Item::Tool(t)) => {
                let result = t.result.as_ref().map(|r| r.text.as_str());
                let whole = json!({"input": t.input, "result": result});
                Ok(Box::new(move || Ok(whole)))
            }
            _ => Err(GONE.into()),
        }
    }

    /// Does what a phone asks for. Only what stands here is possible. The answer is empty if there is nothing to say.
    pub fn phone_do(&mut self, what: &str, v: &Value) -> Result<Value, String> {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let number = |k: &str| v[k].as_u64();
        const BUSY: &str = "The conversation is being opened. Try again in a moment";
        if what == "assets" {
            return Ok(self.phone_assets().into());
        }
        let in_tab = !matches!(self.tab, Tab::Closed);
        if in_tab && !["see", "more"].contains(&what) {
            return Err("This project is in Claude's terminal on the PC. Close that there first".into());
        }
        match what {
            "say" => {
                if self.coming_back || self.opening.is_some() {
                    return Err(BUSY.into());
                }
                let said = self.phone_text(text("text").trim())?;
                let pictures = v["pictures"].as_array().into_iter().flatten().take(10);
                let pictures: Vec<Picture> =
                    pictures.filter_map(|p| Picture::again(&self.ctx, p.as_str()?.to_owned())).collect();
                if said.is_empty() && pictures.is_empty() {
                    return Err("There is nothing to send".into());
                }
                // What the owner is writing at the PC stays there.
                let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
                self.owner_says(said, pictures);
                let sent = self.input.is_empty() && self.pictures.is_empty();
                (self.input, self.pictures) = draft;
                if !sent {
                    return Err("Claude did not start".into());
                }
            }
            "stop" => drop(self.session.as_ref().filter(|_| self.chat.busy).map(Session::interrupt)),
            "go_on" => {
                if let Some(s) = self.session.as_ref().filter(|_| !self.chat.busy && self.chat.auto.stands()) {
                    s.say(&self.chat.auto.go_on());
                    self.chat.busy = true;
                }
            }
            "answer" => return self.phone_answer(v),
            "new_chat" => self.new_chat(),
            "new_tab" => self.new_tab(),
            "end_chat" => {
                let at = number("at").ok_or("It is not there any more")?;
                if !self.chat_tabs().iter().any(|c| c.generation == at) {
                    return Err("It is not there any more".into());
                }
                if v["sure"] != true && self.tab_at_work(at) {
                    return Ok(json!({"sure": true}));
                }
                self.end_tab(at);
            }
            "resume" => {
                let id = text("id");
                let saved =
                    self.sessions.iter().find(|s| s.id == id).ok_or("This conversation is not there any more")?;
                if saved.open_elsewhere && !self.is_ours(saved) {
                    return Err("It is open in another window on the PC".into());
                }
                let file = saved.file.clone();
                if self.chat.session_id.as_ref() != Some(&id) {
                    self.resume(id, file);
                }
            }
            "unpark" => {
                let at = self.parked.iter().position(|p| Some(p.generation) == number("at"));
                self.unpark(at.ok_or("It is not there any more")?);
            }
            "model" => {
                let value = text("value");
                let known = self.info["models"].as_array().into_iter().flatten().any(|m| m["value"] == value.as_str());
                if !known {
                    return Err("Claude does not know this model".into());
                }
                self.set_model(value);
            }
            "effort" => {
                let value = text("value");
                let mut all = self.info["models"].as_array().into_iter().flatten();
                if !all.any(|m| {
                    m["supportedEffortLevels"].as_array().is_some_and(|l| l.iter().any(|l| *l == value.as_str()))
                }) {
                    return Err("Claude does not know this effort".into());
                }
                self.set_effort(value);
            }
            "mode" => {
                let value = text("value");
                if self.chat.task.is_some() {
                    return Err(FOR_ANOTHER.into());
                }
                if !self.phone_modes().iter().any(|m| **m == value) {
                    return Err("In this mode Claude asks less. It can only be switched on at the PC".into());
                }
                let s = self.session.as_ref().ok_or("Claude does not run here yet. Send a message first")?;
                s.set_permission_mode(&value);
            }
            "auto" => {
                if !self.may_change() {
                    return Err(FOR_ANOTHER.into());
                }
                let key = text("value");
                let mode = autorun::Mode::CHOICES.into_iter().find(|m| m.key() == key);
                let mode = mode.ok_or("There is no such mode")?;
                let auto = Some(mode).filter(|m| *m != self.start.defaults.auto.unwrap_or_default());
                self.choose(Choices { auto, ..self.mine.clone() });
            }
            "settings" => return Ok(self.phone_settings(v["look"] == true)),
            "set" => return self.phone_sets(&text("id"), &text("value")),
            "agents" => {
                if !self.may_change() {
                    return Err(FOR_ANOTHER.into());
                }
                self.use_helpers(v["on"] == true);
            }
            "detail" => {
                let name = text("value");
                let detail = Detail::ALL.into_iter().find(|d| d.name() == name).ok_or("There is no such choice")?;
                self.show_detail(detail);
            }
            "send_now" => drop(self.session.as_ref().map(Session::send_now)),
            "take_back" => {
                let uuid = text("uuid");
                let at = self.chat.waiting.iter().position(|w| w.uuid == uuid).ok_or("Claude has read it already")?;
                self.chat.for_phone.push(uuid);
                self.take_back(at);
            }
            "stop_task" => self.stop_task(&text("id")),
            "ask_idle" => self.chat.auto.ask_when_idle(v["on"] == true),
            "timed" => {
                let said = self.phone_text(text("text").trim())?;
                let pictures = v["pictures"].as_array().into_iter().flatten().take(10);
                let pictures: Vec<String> = pictures
                    .filter_map(|p| Picture::again(&self.ctx, p.as_str()?.to_owned()))
                    .map(|p| p.data)
                    .collect();
                if said.is_empty() && pictures.is_empty() {
                    return Err("There is nothing to send".into());
                }
                let idle = v["idle"] == true;
                let now = timed::now();
                let at = if idle { Some(now) } else { timed::when(&text("when"), now) };
                let at = at.ok_or_else(|| timed::NO_TIME.to_owned())?;
                self.when_idle(Timed { text: said, pictures, ..Timed::default() });
                if let Some(m) = self.timed.last_mut().filter(|_| !idle) {
                    (m.at, m.idle) = (at, false);
                }
                self.keep_timed();
            }
            "timed_now" | "timed_drop" => {
                let at = self.timed.iter().position(|m| Some(m.id) == number("id")).ok_or("It was sent already")?;
                if what == "timed_now" {
                    let m = &mut self.timed[at];
                    (m.at, m.idle, m.problem) = (timed::now(), false, None);
                    self.timed_tried = None;
                } else {
                    let m = self.timed.remove(at);
                    self.moved.extend(m.of.map(|of| (of, false)));
                }
                self.keep_timed();
            }
            "timed_up" | "timed_down" => {
                let id =
                    number("id").filter(|id| self.timed.iter().any(|m| m.id == *id)).ok_or("It was sent already")?;
                timed::shift(&mut self.timed, id, what == "timed_up");
                self.keep_timed();
            }
            "todo" => {
                // "quick" is "Qidy": it comes with "tidy", so that a PC from before it tidies.
                let task = match (v["tidy"] == true, v["quick"] == true) {
                    (true, true) => TodoTask::Quick,
                    (true, false) => TodoTask::Tidy,
                    _ => TodoTask::Resolve,
                };
                let name = text("group");
                let group = self.todos.groups.iter().find(|g| g.name == name).ok_or("The list has changed")?;
                // From a section of a sorted list, its buttons mean what stands in that section.
                let mut group = group.clone();
                if let Some(age) = v["age"].as_str() {
                    group.items.retain(|i| age_name(i.age) == age);
                }
                let title = v["title"].as_str();
                let waiting = self.queued_todos();
                if title.is_none() && todos::group_waits(&waiting, &group) {
                    return Err("It is waiting already".into());
                }
                let texts = match title {
                    None => todos::messages_group(task, &group, &self.start.cwd),
                    Some(title) => {
                        let item =
                            group.items.iter().find(|i| i.title == title && Some(i.line as u64) == number("line"));
                        vec![todos::message(task, item.ok_or("The list has changed")?, &group.name, &self.start.cwd)]
                    }
                };
                if self.queued_todos().iter().any(|q| texts.iter().any(|t| t == q)) {
                    return Err("It is waiting already".into());
                }
                texts.into_iter().for_each(|text| self.when_idle(Timed { text, ..Timed::default() }));
            }
            "todo_make" => {
                if self.start.makes_todos && !todos::at_work(&self.todos.key) {
                    self.write_todos(if v["over"] == true { todos::Why::Over } else { todos::Why::Update });
                }
            }
            "cleanup" => self.say(cleanup::task()),
            "rewind" => {
                let at = number("item").and_then(|n| usize::try_from(n).ok()).unwrap_or(usize::MAX);
                self.ask_rewind(at);
                if self.rewind.is_none() {
                    return Err("Not possible here: Claude is at work, or has compacted the conversation since".into());
                }
            }
            "rewind_choose" => {
                let choice = match v["value"].as_str() {
                    Some("both") => Choice::Both,
                    Some("talk") => Choice::Talk,
                    Some("files") => Choice::Files,
                    _ => Choice::Cancel,
                };
                let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
                self.choose_rewind(choice);
                (self.input, self.pictures) = draft;
            }
            "earlier" => self.load_earlier(self.start.keep.text.max(1)),
            "work" => return Ok(self.phone_work()),
            "compact" => {
                if !self.can_compact() {
                    return Err("Nothing to compact, or it is waiting already".into());
                }
                let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
                self.owner_says(COMPACT_COMMAND.into(), Vec::new());
                (self.input, self.pictures) = draft;
            }
            _ => return Err("This version of Claude HUD on the PC does not know that. Update it there".into()),
        }
        Ok(Value::Null)
    }

    /// The list "Working on". A phone asks while it shows it, and only then is Haiku asked.
    fn phone_work(&mut self) -> Value {
        let project = self.name();
        let (exe, home) = (&self.start.exe, self.start.store.0.as_deref());
        let chat = &mut self.chat;
        let at_work = chat.busy || !chat.asks.is_empty();
        let session = chat.session_id.as_deref();
        let asking = chat.work.update(chat.busy, exe, home, &project, session);
        let list = chat.work.list();
        let now = list.iter().rposition(|t| !t.done).filter(|_| at_work);
        let tasks: Vec<Value> = list.iter().map(|t| json!({"text": t.text, "done": t.done})).collect();
        let steps: &[String] = if at_work { chat.work.steps() } else { &[] };
        json!({"tasks": tasks, "now": now, "steps": steps, "asking": asking})
    }

    /// A new conversation with this, as from a new tab.
    pub fn phone_begins(&mut self, text: String) -> Result<(), String> {
        let text = self.phone_text(&text)?;
        self.begin(text);
        Ok(())
    }

    /// What may be sent from a phone.
    fn phone_text(&self, text: &str) -> Result<String, String> {
        if text.starts_with('!') {
            return Err(format!("{PC}: a command behind ! runs without a question"));
        }
        if text == "/diff" {
            return Err("Open \"Changes\" in the menu".into());
        }
        if text == "/permissions" || command_of(text).is_some_and(|c| self.in_terminal_only(c)) {
            return Err(format!("{PC}: {text}"));
        }
        Ok(text.to_owned())
    }

    /// Yes means only this once.
    fn phone_answer(&mut self, v: &Value) -> Result<Value, String> {
        let id = v["id"].as_str().unwrap_or_default();
        if let Some(question) = id.strip_prefix("later:") {
            let answer = v["answers"][0].as_str().unwrap_or_default();
            if v["value"] != "answers" || answer.trim().is_empty() {
                return Err("Not all questions are answered".into());
            }
            if !self.chat.auto.saved().iter().any(|q| q == question) {
                return Err("This was answered already".into());
            }
            self.answer_later(question, answer);
            return Ok(Value::Null);
        }
        // It may have been answered at the PC a moment ago.
        let ask = self.chat.asks.iter().find(|a| a.request_id == id).ok_or("This was answered already")?;
        let reason = v["reason"].as_str().map(str::trim).filter(|r| !r.is_empty());
        let form = ask.tool == claude_link::ELICITATION;
        let questions = ask.tool == "AskUserQuestion" && ask.input["questions"].is_array();
        let reply = match v["value"].as_str() {
            Some("no") if form => request::elicited(ask, "decline", None),
            Some("no") if questions => request::deny(ask, reason.unwrap_or("The user didn't answer the questions.")),
            Some("no") => request::deny(ask, reason.unwrap_or("The user said no.")),
            Some("yes") if !form && !questions => request::allow(ask, &[]),
            Some("answers") if questions => {
                let given = v["answers"].as_array().map(Vec::as_slice).unwrap_or_default();
                let all = ask.input["questions"].as_array().into_iter().flatten().enumerate();
                let answers: Option<Vec<(String, String)>> = all
                    .map(|(i, q)| {
                        let answer = given.get(i)?.as_str()?.trim();
                        (!answer.is_empty())
                            .then(|| (q["question"].as_str().unwrap_or_default().to_owned(), answer.to_owned()))
                    })
                    .collect();
                request::answer_questions(ask, &answers.ok_or("Not all questions are answered")?)
            }
            _ => return Err(PC.into()),
        };
        let s = self.session.as_ref().ok_or("Claude has ended here")?;
        s.send(reply);
        let id = id.to_owned();
        self.chat.answered(&id);
        Ok(Value::Null)
    }

    /// Texts that a phone has taken back, before they get into the message field of the PC.
    /// The text, and the pictures as they were sent.
    pub fn phone_given_back(&mut self) -> (String, Vec<String>) {
        let all = std::mem::take(&mut self.chat.to_phone);
        let text: Vec<_> = all.iter().map(|g| g.1.as_str()).filter(|t| !t.is_empty()).collect();
        (text.join("\n"), all.iter().flat_map(|g| g.2.clone()).filter(|p| p != claude_link::keep::NOT_LOADED).collect())
    }

    pub fn phone_folder(&self) -> &Path {
        &self.start.cwd
    }
}

fn picture_of(data: &str, small: bool) -> Result<Work, String> {
    if data == claude_link::keep::NOT_LOADED || data.is_empty() {
        return Err("This picture is not in memory. Open it on the PC first".into());
    }
    let data = data.to_owned();
    Ok(Box::new(move || {
        if !small {
            return Ok(json!({"data": data}));
        }
        let bytes = BASE64_STANDARD.decode(data).map_err(|e| e.to_string())?;
        Ok(json!({"data": BASE64_STANDARD.encode(claude_media::thumbnail(&bytes)?)}))
    }))
}
