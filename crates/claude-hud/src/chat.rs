//! What one conversation looks like. No drawing here, so it can be tested with recorded lines.

use crate::{
    autorun::{self, Auto, Moment, Step},
    cleanup,
    jarvis::Mood,
    shell::{self, Output},
    timers::Timers,
    working::Work,
};
use claude_link::{
    Ask, Block, Event, ToolResult,
    keep::{DROPPED, Keep, NOT_LOADED},
    request,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub enum Item {
    User {
        text: String,
        /// Pictures that went with it, base64.
        pictures: Vec<String>,
        /// Known once Claude has read the message; a rewind needs it.
        uuid: Option<String>,
    },
    Text(String),
    Thinking(String),
    Tool(Tool),
    Note {
        text: String,
        error: bool,
    },
    /// What the app has told Claude: only seen where all is shown.
    Reminder(String),
    Shell(Shell),
}

/// Sent while Claude was at work, and not read yet: it can still be taken back.
pub struct Waiting {
    pub uuid: String,
    pub text: String,
    pub pictures: Vec<String>,
    /// Results of commands that go with it.
    pub shells: Vec<String>,
    /// `false`: it came back from the keeper without its pictures.
    pub whole: bool,
    /// The request that takes it back.
    pub back: Option<String>,
}

/// A `!command` of the owner.
pub struct Shell {
    pub id: u64,
    pub command: String,
    /// `None`: it still runs.
    pub output: Option<Output>,
    /// Claude has it.
    pub sent: bool,
}

pub struct Tool {
    pub id: String,
    pub name: String,
    pub input: Value,
    pub result: Option<ToolResult>,
    /// Tool calls of the subagent this call started.
    pub inner: Vec<String>,
    /// Files whose picture another step of the same turn shows, so this one does not: each file once.
    pub again: Vec<PathBuf>,
}

/// A command or agent that runs in the background.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub kind: String,
    pub about: String,
    /// Milliseconds since 1970.
    pub started: Option<u64>,
    /// We asked Claude to stop it.
    pub stopping: bool,
}

/// One of the plan's limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    /// As Claude calls it: `five_hour`.
    pub name: String,
    /// Share, 0 to 1.
    pub used: f64,
    /// When it starts again, in seconds since 1970.
    pub resets: Option<u64>,
}

impl Limit {
    pub fn title(&self) -> String {
        let mut name = self.name.replace('_', " ");
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        name
    }

    /// Claude tells a new number only with its next answer, but after the reset the old one is wrong.
    pub fn used_at(&self, now: u64) -> f64 {
        if self.resets.is_some_and(|r| r <= now) { 0.0 } else { self.used }
    }
}

const COMPACTED: &str = "Conversation compacted";

/// How much of Claude's work is on screen.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Detail {
    /// Finished steps in one line, no thinking.
    #[default]
    Normal,
    /// The same, with the thinking.
    Thinking,
    /// Every step on its own, opened.
    Everything,
}

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Normal, Detail::Thinking, Detail::Everything];

    pub fn name(self) -> &'static str {
        match self {
            Detail::Normal => "Normal",
            Detail::Thinking => "Thinking",
            Detail::Everything => "Everything",
        }
    }

    pub fn next(self) -> Detail {
        Detail::ALL[(self as usize + 1) % Detail::ALL.len()]
    }
}

/// What the app has to do for the auto mode.
#[derive(Debug, PartialEq)]
pub enum Do {
    Send(String),
    /// What to say first, so that it is there when Claude reads the answer to its question behind it.
    Reply(String, Value),
}

#[derive(Default)]
pub struct Chat {
    pub items: Vec<Item>,
    /// What Claude reads after the current step, in this order.
    pub waiting: Vec<Waiting>,
    /// The "Tidy" and "Qidy" messages Claude has been given and not finished: their items stay "Queued".
    pub tidies: Vec<String>,
    /// Taken back, or never read: text and pictures belong in the message field again.
    pub given_back: Vec<(String, Vec<String>)>,
    /// What a phone wants back, and what has come back for it, since when: the field on the PC must not take it.
    pub for_phone: Vec<String>,
    pub to_phone: Vec<(Instant, String, Vec<String>)>,
    /// Results of commands that went with those, for the next message.
    pub owed: Vec<String>,
    /// Text that is still being written; the finished block replaces it.
    pub live_text: String,
    pub live_thinking: String,
    pub asks: Vec<Ask>,
    pub busy: bool,
    /// What Claude has started to write, before it is there.
    pub now: Option<Mood>,
    pub compacting: bool,
    /// The request failed and is sent again: what to say about it.
    pub retry: Option<String>,
    /// Commands and agents that still run in the background.
    pub tasks: Vec<Task>,
    /// Those that Claude set itself, as far as its process still has them.
    pub timers: Timers,
    /// What the owner may want to say next, as Claude guesses.
    pub suggestion: Option<String>,
    /// Remote Control, as Claude tells: `connected`, or what else it is, and why.
    pub remote: Option<(String, String)>,
    pub ended: bool,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub terminal_commands: Vec<String>,
    pub cost_usd: f64,
    pub limits: Vec<Limit>,
    pub auto: Auto,
    pub clock: Clock,
    /// What came before the first item is not in memory, only in the file.
    pub earlier: bool,
    /// The first thing the owner said, once that is not in memory any more.
    pub first: Option<String>,
    /// Claude has set a timer there.
    pub timer_before: bool,
    /// So many compactions were there when the owner had older parts shown: they stay until the next one.
    pub opened: usize,
    /// After so many compactions it was looked through last, and for what.
    pub trimmed: Option<(usize, Keep)>,
    /// It does this task of somebody else, so Claude has to ask here: `Choices::for_another`.
    pub task: Option<u64>,
    /// The list "Working on" above it.
    pub work: Work,
}

/// Since when Claude is at what it does now: each action has its own time, not that of the whole turn.
#[derive(Default)]
pub struct Clock {
    /// What it is, and the tool if it is one that runs.
    at: Option<(Mood, Option<String>)>,
    since: Option<Instant>,
    /// Tools that run side by side: when each began.
    tools: Vec<(String, Instant)>,
}

/// How a step of Claude went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Running,
    Good,
    /// Claude reads why and mostly mends it itself. So it is no red: that is for what the user has to know.
    Failed,
    /// Refused by a check or the user, or skipped.
    NotRun,
}

pub fn outcome(t: &Tool) -> Outcome {
    let Some(r) = &t.result else { return Outcome::Running };
    if !r.is_error {
        return Outcome::Good;
    }
    let text = r.text.trim_start().trim_start_matches("<tool_use_error>").trim_start();
    let first = text.lines().next().unwrap_or_default();
    let starts = ["[Tool call skipped", "The user said no", "The user doesn't want", "Claude HUD closed", "Cancelled:"];
    let refused = first.starts_with("PreToolUse:") && first.contains("hook error");
    if refused || starts.iter().any(|s| first.starts_with(s)) { Outcome::NotRun } else { Outcome::Failed }
}

impl Chat {
    /// Where Claude has compacted the conversation, as far as it is in memory.
    pub fn compactions(&self) -> Vec<usize> {
        let is = |i: &Item| matches!(i, Item::Note { text, .. } if text == COMPACTED);
        self.items.iter().enumerate().filter(|(_, i)| is(i)).map(|(n, _)| n).collect()
    }

    /// Whether `trim` has something to do.
    pub fn too_long(&self, keep: Keep) -> bool {
        let at = self.compactions();
        at.len() > self.opened && self.trimmed != Some((at.len(), keep)) && keep.cuts(&at).1 > 0
    }

    /// Takes what is older than `keep` out of memory. Gives how many items went.
    pub fn trim(&mut self, keep: Keep) -> usize {
        let at = self.compactions();
        let (text, pictures) = keep.cuts(&at);
        let runs = |i: &Item| matches!(i, Item::Shell(s) if s.output.is_none());
        if self.items[..text].iter().any(runs) {
            return 0;
        }
        self.opened = 0;
        self.items[text..pictures].iter_mut().for_each(without_pictures);
        if text > 0 {
            self.first = self.said_first();
            self.timer_before |= self.items[..text].iter().any(sets_timer);
            let old: Vec<Item> = self.items.drain(..text).collect();
            // Claude still has to hear of these.
            let shells = old.iter().filter_map(|i| if let Item::Shell(s) = i { Some(s) } else { None });
            let unsent =
                shells.filter(|s| !s.sent).filter_map(|s| Some(shell::written(&s.command, s.output.as_ref()?)));
            self.owed.extend(unsent);
            self.items.shrink_to_fit();
            self.earlier = true;
        }
        self.trimmed = Some((self.compactions().len(), keep));
        text
    }

    /// The first thing the owner said, as the name of the conversation.
    pub fn title(&self) -> String {
        self.said_first().unwrap_or_else(|| "Conversation".into())
    }

    /// The first thing the owner said.
    pub fn said_first(&self) -> Option<String> {
        let said = |i: &Item| match i {
            Item::User { text, .. } => {
                text.lines().next().filter(|t| !t.is_empty()).map(|t| t.chars().take(80).collect())
            }
            _ => None,
        };
        self.first.clone().or_else(|| self.items.iter().find_map(said))
    }

    /// Older items from the file, before those that are here. `more`: there are still others before them.
    pub fn put_before(&mut self, mut older: Vec<Item>, more: bool) {
        older.append(&mut self.items);
        self.items = older;
        self.earlier = more;
        self.opened = self.compactions().len();
    }

    /// The items with pictures that are not in memory, as `history::pictures` finds them.
    pub fn not_loaded(&self) -> HashSet<String> {
        self.items.iter().filter(|i| pictures_in(i).any(|p| p == NOT_LOADED)).flat_map(names).collect()
    }

    /// They are back. One that is not in the file can't be shown.
    pub fn fill(&mut self, mut found: HashMap<String, Vec<String>>) {
        for i in &mut self.items {
            let mut there = names(i).find_map(|n| found.remove(&n)).unwrap_or_default().into_iter();
            // By their place: all that this item has are in the file.
            each_picture(i, |p| {
                let data = there.next();
                if p == NOT_LOADED {
                    *p = data.unwrap_or_default();
                }
            });
        }
        self.opened = self.compactions().len();
    }

    /// It is another conversation now.
    fn begins(&mut self) {
        (self.earlier, self.first, self.timer_before) = (false, None, false);
        (self.opened, self.trimmed) = (0, None);
    }

    pub fn note(&mut self, text: impl Into<String>, error: bool) {
        self.items.push(Item::Note { text: text.into(), error });
    }

    /// What the app tells Claude by itself after this moment, if anything. It counts as sent.
    pub fn steer(&mut self, moment: &Moment) -> Option<Do> {
        if matches!(moment, Moment::Ended(_)) && !self.waiting.is_empty() {
            return None; // the owner's message comes first, and the end of its turn asks again
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.auto.timed = !self.timers.at(now).is_empty();
        self.auto.see_week(&self.limits);
        let step = self.auto.step(moment, &self.tasks, autorun::used_up(&self.limits))?;
        self.take(step)
    }

    /// Nothing goes on before the owner does something.
    pub fn needs_owner(&self) -> bool {
        !self.asks.is_empty() || !self.busy && !self.ended && self.tasks.is_empty() && self.auto.needs()
    }

    /// The owner said something: Claude may go on by itself again.
    pub fn spoken(&mut self) {
        self.auto.see_week(&self.limits);
        self.auto.spoken();
    }

    /// Read from its file: it goes on after the pause for the weekly limit only if nobody has said anything since.
    pub fn read_pause(&mut self) {
        let told = |i: &Item| matches!(i, Item::Note { text, .. } if text.starts_with(autorun::WEEK_AT));
        let Some(at) = self.items.iter().rposition(told) else { return };
        if self.items[at..].iter().any(|i| matches!(i, Item::User { .. })) {
            self.auto.week_over();
        }
    }

    /// What to say once the usage limit has reset. It counts as sent.
    pub fn after_reset(&mut self) -> Option<Do> {
        self.auto.see_week(&self.limits);
        if self.busy || !self.asks.is_empty() {
            return None;
        }
        let text = self.auto.after_reset(&self.tasks)?;
        self.busy = true;
        Some(Do::Send(text))
    }

    /// What to say if something runs in the background and nothing was heard for long. It counts as sent.
    pub fn look(&mut self) -> Option<Do> {
        if self.busy || self.ended || !self.asks.is_empty() || !self.waiting.is_empty() {
            return None;
        }
        let text = self.auto.look(&self.tasks)?;
        self.busy = true;
        Some(Do::Send(text))
    }

    /// What to say if it had stopped and the owner has gone away since. It counts as sent.
    pub fn owner_left(&mut self) -> Option<Do> {
        let free = !self.busy && !self.ended && self.asks.is_empty() && self.waiting.is_empty();
        if !free || autorun::used_up(&self.limits) {
            return None;
        }
        let text = self.auto.owner_left()?;
        self.busy = true;
        Some(Do::Send(text))
    }

    /// Nothing goes on, as [`Chat::free_for_message`], but a server that stays open and the wait for a turn do not count.
    pub fn free_to_ask(&self) -> bool {
        let timer = self.timers.to_come(crate::timed::now());
        let works = self.busy || self.auto.waits().is_some() || !self.auto.nothing_works(&self.tasks);
        !works && !self.ended && self.asks.is_empty() && self.waiting.is_empty() && !timer
    }

    /// The owner wants the questions once Claude is idle, and it is. It counts as sent.
    pub fn idle_asks(&mut self) -> Option<Do> {
        let rests = self.free_to_ask() && !autorun::used_up(&self.limits);
        self.auto.idle_left(rests).filter(Duration::is_zero)?;
        let text = self.auto.ask_now()?;
        self.busy = true;
        Some(Do::Send(text))
    }

    /// The owner is back: the questions that waited for that, if Claude can be asked now. Else the end of its turn asks.
    pub fn owner_is_back(&mut self) -> Option<Do> {
        if !self.auto.owner_is_back()
            || self.auto.asks_when_idle()
            || self.busy
            || self.ended
            || !self.asks.is_empty()
            || !self.waiting.is_empty()
        {
            return None;
        }
        let text = self.auto.ask_now()?;
        self.busy = true;
        Some(Do::Send(text))
    }

    fn take(&mut self, step: Step) -> Option<Do> {
        let text = match step {
            Step::Say(text) => text,
            Step::Refuse(id, why, note) => {
                let reply = request::deny(self.asks.iter().find(|a| a.request_id == id)?, autorun::CLOSED);
                self.answered(&id);
                self.note(note, false);
                return Some(Do::Reply(why, reply));
            }
            Step::Compact => {
                let (now, limit) = (self.auto.tokens.unwrap_or(0), self.auto.limit());
                self.note(format!("{} of {}: compacting", autorun::short(now), autorun::short(limit)), false);
                autorun::compact("")
            }
            Step::Hold(why) => {
                self.note(why, false);
                return None;
            }
        };
        self.busy = true;
        Some(Do::Send(text))
    }

    /// Nothing goes on by itself: no turn, no work in the background, no wait for the reset of the usage limit.
    pub fn stopped(&self) -> bool {
        !self.busy && self.auto.waits().is_none() && self.tasks.is_empty()
    }

    /// Nothing at all goes on or waits.
    #[cfg(test)]
    pub fn at_rest(&self) -> bool {
        let timer = self.timers.to_come(crate::timed::now());
        self.stopped() && self.asks.is_empty() && self.waiting.is_empty() && !timer
    }

    /// Whether a message the user left for when Claude is idle can go: nothing goes on and nothing is about to, no open question, no
    /// message that waits, no timer of Claude's own. What is meant to stay open does not hold it.
    pub fn free_for_message(&self) -> bool {
        let timer = self.timers.to_come(crate::timed::now());
        let works = self.busy || self.auto.waits().is_some() || self.tasks.iter().any(|t| self.auto.waited_for(t));
        !works && self.asks.is_empty() && self.waiting.is_empty() && !timer
    }

    /// Something was said here or still runs, so Claude is not ended with the window. After long work by itself nothing the
    /// owner said may be in memory any more.
    pub fn begun(&self) -> bool {
        self.earlier || self.busy || !self.tasks.is_empty() || self.items.iter().any(|i| matches!(i, Item::User { .. }))
    }

    /// Read from its file after the app went over into a new version: Auto-Run was at work here, and neither done nor stopped.
    pub fn was_at_work(&self) -> bool {
        let said = |i: &&Item| matches!(i, Item::Text(_) | Item::User { .. });
        match self.items.iter().rfind(said) {
            Some(Item::Text(text)) => self.auto.mode.runs() && !autorun::has_stopped(text),
            Some(Item::User { text, .. }) => self.auto.mode.runs() && !text.starts_with("[Request interrupted"),
            _ => false,
        }
    }

    /// Nothing would be lost if this Claude process ended now and another one went on.
    pub fn idle(&self) -> bool {
        // Its timers live in the process.
        !self.busy
            && !self.timer_before
            && self.auto.waits().is_none()
            && self.asks.is_empty()
            && self.tasks.is_empty()
            && !self.items.iter().any(sets_timer)
    }

    /// The uuid and text of a message the conversation can go back to: Claude is idle, and has read and not compacted it.
    pub fn way_back(&self, index: usize) -> Option<(&str, &str)> {
        let Some(Item::User { text, uuid: Some(uuid), .. }) = self.items.get(index) else { return None };
        let compacted = |i: &Item| matches!(i, Item::Note { text, .. } if text == COMPACTED);
        let free = !self.busy && self.asks.is_empty() && !self.items[index..].iter().any(compacted);
        free.then_some((uuid, text))
    }

    pub fn shell_done(&mut self, id: u64, output: Output) {
        let shell = self.items.iter_mut().rev().find_map(|i| match i {
            Item::Shell(s) if s.id == id && s.output.is_none() => Some(s),
            _ => None,
        });
        if let Some(s) = shell {
            s.output = Some(output);
        }
    }

    /// Commands Claude does not know of yet, as they go with a message.
    pub fn take_shells(&mut self) -> Vec<String> {
        let mut found = std::mem::take(&mut self.owed);
        for i in &mut self.items {
            if let Item::Shell(s @ Shell { sent: false, output: Some(_), .. }) = i {
                s.sent = true;
                found.extend(s.output.as_ref().map(|o| shell::written(&s.command, o)));
            }
        }
        found
    }

    /// A saved or echoed command. `false`: the text is something else.
    fn shell_text(&mut self, text: &str, replay: bool) -> bool {
        let Some((command, output)) = shell::read(text) else { return false };
        match command {
            _ if replay => {}
            Some(command) => self.items.push(Item::Shell(Shell { id: 0, command, output: Some(output), sent: true })),
            None => {
                if let Some(Item::Shell(s)) = self.items.last_mut() {
                    s.output = Some(output);
                }
            }
        }
        true
    }

    fn running(&mut self, now: &Value) {
        let old = std::mem::take(&mut self.tasks);
        let text = |t: &Value, key: &str| t[key].as_str().unwrap_or_default().to_owned();
        self.tasks = now
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let (id, kind, about) = (text(t, "task_id"), text(t, "task_type"), text(t, "description"));
                let stopping = old.iter().any(|o| o.id == id && o.stopping);
                let about = if about.is_empty() { id.clone() } else { about };
                Task { id, kind, about, started: t["start_time"].as_u64(), stopping }
            })
            .collect();
    }

    /// `uuid`: only if we gave it one.
    pub fn said(&mut self, text: &str, pictures: Vec<String>, uuid: Option<String>) {
        self.work.task(text);
        self.items.push(Item::User { text: text.to_owned(), pictures, uuid });
        self.busy = true;
    }

    /// Claude has read it: from here on it belongs to the conversation.
    fn read(&mut self, uuid: &str) {
        let Some(at) = self.waiting.iter().position(|w| w.uuid == uuid) else { return };
        let w = self.waiting.remove(at);
        self.busy = true;
        self.spoken(); // "send now" stopped a turn, which must not hold Auto-Run
        if w.whole {
            self.work.task(&w.text);
            self.items.push(Item::User { text: w.text, pictures: w.pictures, uuid: Some(w.uuid) });
        } // else the echo brings it, with its pictures
    }

    fn give_back(&mut self, w: Waiting) {
        self.owed.extend(w.shells);
        if self.for_phone.contains(&w.uuid) {
            self.for_phone.retain(|u| *u != w.uuid);
            self.to_phone.push((Instant::now(), w.text, w.pictures));
        } else {
            self.given_back.push((w.text, w.pictures));
        }
    }

    /// For the next window. Pictures are too large for that.
    pub fn waiting_written(&self) -> Value {
        let one = |w: &Waiting| {
            let whole = w.whole && w.pictures.is_empty();
            json!({"uuid": w.uuid, "text": w.text, "shells": w.shells, "whole": whole})
        };
        self.waiting.iter().map(one).collect()
    }

    /// Before the lines since then are told again: they say what became of it.
    pub fn read_waiting(&mut self, v: &Value) {
        let one = |w: &Value| {
            let shells = w["shells"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned));
            Some(Waiting {
                uuid: w["uuid"].as_str()?.to_owned(),
                text: w["text"].as_str()?.to_owned(),
                pictures: Vec::new(),
                shells: shells.collect(),
                whole: w["whole"] == true,
                back: None,
            })
        };
        self.waiting = v.as_array().into_iter().flatten().filter_map(one).collect();
    }

    /// What Claude does right now, in a few words.
    pub fn doing(&self) -> String {
        match (self.mood(), self.running_tool()) {
            (Mood::Asking, _) => "Waiting for your answer".into(),
            (Mood::Compacting, _) => "Compacting the conversation".into(),
            (Mood::Retrying, _) => self.retry.clone().unwrap_or_default(),
            (_, Some(t)) => format!("{}  {}", t.name, summary(&t.input)),
            (mood, None) => mood.name().into(),
        }
    }

    fn running_tool(&self) -> Option<&Tool> {
        self.items.iter().rev().take(20).find_map(|i| match i {
            Item::Tool(t) if t.result.is_none() => Some(t),
            _ => None,
        })
    }

    /// Follows what Claude does, for `action_time`. To be called whenever that may have changed.
    pub fn tick(&mut self) {
        let (now, mood) = (Instant::now(), self.mood());
        let running = self.items.iter().rev().take(20).filter_map(|i| match i {
            Item::Tool(t) if t.result.is_none() => Some(&t.id),
            _ => None,
        });
        // While the owner is asked, no tool gets on.
        let running: Vec<String> = running.filter(|_| self.busy && mood != Mood::Asking).cloned().collect();
        let shown = self.running_tool().filter(|t| Mood::of_tool(&t.name) == mood && running.contains(&t.id));
        let at = Some((mood, shown.map(|t| t.id.clone())));
        let clock = &mut self.clock;
        clock.tools.retain(|t| running.contains(&t.0));
        // What Claude wrote for the tool belongs to it.
        let written = clock.since.filter(|_| clock.at == Some((mood, None)));
        for id in running {
            if !clock.tools.iter().any(|t| t.0 == id) {
                let own = at.as_ref().is_some_and(|a| a.1.as_ref() == Some(&id));
                clock.tools.push((id, written.filter(|_| own).unwrap_or(now)));
            }
        }
        if clock.at != at {
            let tool = at.as_ref().and_then(|a| a.1.as_ref());
            let began = tool.and_then(|id| clock.tools.iter().find(|t| t.0 == *id)).map(|t| t.1);
            clock.since = Some(began.unwrap_or(now));
            clock.at = at;
        }
    }

    /// How long Claude is at what it does now.
    pub fn action_time(&self) -> Duration {
        self.clock.since.map_or(Duration::ZERO, |t| t.elapsed())
    }

    /// Agents that work in the background.
    pub fn helpers(&self) -> bool {
        self.tasks.iter().any(|t| t.kind.contains("agent"))
    }

    /// Runs only the command that waits for its turn to test or build, which Claude names so (`turns.rs`).
    pub fn queued(&self) -> bool {
        let waits = |t: &Task| t.kind == "local_bash" && t.about.starts_with(crate::turns::WAITING);
        !self.tasks.is_empty() && self.tasks.iter().all(waits)
    }

    /// As `queued`; `in_line`: the queue has the project waiting. Then a lone command is the wait, whatever its name:
    /// Claude may chain the wait and the test into one.
    pub fn lines_up(&self, in_line: bool) -> bool {
        self.queued() || in_line && matches!(&self.tasks[..], [t] if t.kind == "local_bash")
    }

    pub fn mood(&self) -> Mood {
        match () {
            () if self.ended => Mood::Offline,
            () if !self.asks.is_empty() => Mood::Asking,
            () if !self.busy && self.auto.waits().is_some() => Mood::Limit,
            () if !self.busy && !self.tasks.is_empty() => Mood::Background,
            () if !self.busy => Mood::Idle,
            () if self.retry.is_some() => Mood::Retrying,
            () if self.compacting => Mood::Compacting,
            () => match self.running_tool() {
                Some(t) => Mood::of_tool(&t.name),
                None => self.now.unwrap_or(Mood::Waiting),
            },
        }
    }

    /// Follows what Claude is at. Agents have their own line.
    fn follow(&mut self, event: &Event) {
        match event {
            Event::Thinking { parent: None, .. } => self.now = Some(Mood::Thinking),
            Event::Text { parent: None, .. } => self.now = Some(Mood::Writing),
            Event::Stream(v) if v["parent_tool_use_id"].is_null() => {
                let block = &v["event"]["content_block"];
                match block["type"].as_str() {
                    Some("thinking" | "redacted_thinking") => self.now = Some(Mood::Thinking),
                    Some("text") => self.now = Some(Mood::Writing),
                    Some("tool_use") => self.now = Some(Mood::of_tool(block["name"].as_str().unwrap_or_default())),
                    _ => {}
                }
            }
            Event::System { subtype, raw } if subtype == "status" => {
                self.compacting = raw["status"] == "compacting";
                if raw["status"] == "requesting" {
                    self.now = None;
                }
                return;
            }
            Event::System { subtype, raw } if subtype == "api_retry" => {
                let count = match (raw["attempt"].as_u64(), raw["max_retries"].as_u64()) {
                    (Some(n), Some(of)) => format!(" ({n} of {of})"),
                    _ => String::new(),
                };
                let why = raw["error_status"].as_u64().map(|e| format!(", error {e}")).unwrap_or_default();
                self.retry = Some(format!("Claude can't be reached{why}. Trying again{count}"));
                return;
            }
            Event::System { subtype, .. } if subtype == "compact_boundary" => self.compacting = false,
            Event::Assistant { parent: None, .. } => {}
            Event::Init(_) | Event::TurnEnd(_) | Event::Exited { .. } => {
                (self.now, self.compacting) = (None, false);
            }
            _ => return,
        }
        // Something came through.
        self.retry = None;
    }

    pub fn doing_or(&self, idle: &str) -> String {
        if self.busy { self.doing() } else { idle.to_owned() }
    }

    /// Items that are drawn as one, as ranges: all the work between two things that are said, which is then shown by its kind
    /// (owner, 2027-01-01). What asks, sends a file or still runs stays on its own.
    pub fn units(&self, detail: Detail) -> Vec<std::ops::Range<usize>> {
        let quiet = |i: &Item| match i {
            Item::Thinking(_) => detail == Detail::Normal,
            Item::Tool(t) => {
                let shows = ["ExitPlanMode", "AskUserQuestion", SEND].contains(&t.name.as_str());
                t.result.is_some() && !shows
            }
            Item::Reminder(_) => true,
            Item::Note { text, error } => !error && crate::fold::housekeeping(text),
            _ => false,
        };
        let mut units = Vec::new();
        let mut at = 0;
        while at < self.items.len() {
            let run = self.items[at..].iter().take_while(|i| detail != Detail::Everything && quiet(i)).count();
            units.push(at..at + run.max(1));
            at += run.max(1);
        }
        units
    }

    /// Claude waits no longer for this ask.
    pub fn answered(&mut self, request_id: &str) {
        self.asks.retain(|a| a.request_id != request_id);
    }

    pub fn apply(&mut self, event: Event) {
        self.auto.see(&event, self.model.as_deref());
        self.follow(&event);
        match event {
            Event::Init(v) => {
                self.busy = true;
                self.suggestion = None;
                let text = |key: &str| v[key].as_str().map(str::to_owned);
                self.session_id = text("session_id").or(self.session_id.take());
                self.model = text("model").or(self.model.take());
                self.mode = text("permissionMode").or(self.mode.take());
                if let Some(list) = v["terminal_slash_commands"].as_array() {
                    self.terminal_commands = list.iter().filter_map(|c| c.as_str().map(str::to_owned)).collect();
                }
            }
            Event::Text { text, parent: None } => self.live_text.push_str(&text),
            Event::Thinking { text, parent: None } => self.live_thinking.push_str(&text),
            Event::Assistant { blocks, parent, .. } => {
                for b in blocks {
                    self.assistant(b, parent.as_deref());
                }
            }
            // The summary of a compaction is for Claude.
            Event::User { raw, parent: None, .. }
                if raw["isCompactSummary"] == true
                    || raw["isSynthetic"] == true
                        && matches!(self.items.last(), Some(Item::Note { text, .. }) if text == COMPACTED) => {}
            Event::User { mut blocks, uuid, replay, parent: None, raw } => {
                self.timer(&blocks, &raw);
                if let Some(uuid) = uuid.as_ref().filter(|_| replay) {
                    self.read(uuid);
                }
                // They ran before the message was written.
                blocks.sort_by_key(|b| !matches!(b, Block::Text(t) if shell::read(t).is_some()));
                let image = |b: &Block| if let Block::Other(v) = b { image(v).map(str::to_owned) } else { None };
                let mut pictures: Vec<String> = blocks.iter().filter_map(image).collect();
                for b in blocks {
                    match b {
                        Block::ToolResult(r) => self.result(r),
                        Block::Text(text) if self.shell_text(&text, replay) => {}
                        Block::Text(text) => {
                            self.user_text(text, std::mem::take(&mut pictures), uuid.clone(), replay);
                        }
                        _ => {}
                    }
                }
                if !pictures.is_empty() {
                    self.user_text(String::new(), pictures, uuid, replay);
                }
            }
            Event::Ask(ask) => self.asks.push(ask),
            Event::AskCancelled { request_id } => self.answered(&request_id),
            Event::TurnEnd(t) => {
                self.flush_live();
                self.tidies.clear();
                self.busy = !self.waiting.is_empty(); // Claude goes on with it at once
                self.cost_usd = t.cost_usd.unwrap_or(self.cost_usd);
                match t.reason.as_deref() {
                    Some(r) if r.starts_with("aborted") => self.note("Stopped", false),
                    _ if t.is_error => {
                        let text = t.text.or_else(|| t.raw["errors"][0].as_str().map(str::to_owned));
                        self.note(text.unwrap_or_else(|| "The turn ended with an error".into()), true);
                    }
                    _ => {
                        // Some slash commands answer only here.
                        let silent = matches!(self.items.last(), Some(Item::User { .. }));
                        if let Some(text) = t.text.filter(|t| silent && !t.is_empty()) {
                            self.items.push(Item::Text(text));
                        }
                    }
                }
            }
            Event::RateLimit(v) => {
                if let Some(windows) = v["unifiedWindows"].as_object() {
                    self.limits = windows
                        .iter()
                        .filter_map(|(name, w)| {
                            let (used, resets) = (w["utilization"].as_f64()?, w["resetsAt"].as_u64());
                            Some(Limit { name: name.clone(), used, resets })
                        })
                        .collect();
                }
            }
            Event::System { subtype, raw } => match subtype.as_str() {
                "status" => {
                    if let Some(mode) = raw["permissionMode"].as_str() {
                        self.mode = Some(mode.to_owned());
                    }
                }
                "bridge_state" => {
                    let text = |key: &str| raw[key].as_str().unwrap_or_default().to_owned();
                    self.remote = Some((text("state"), text("detail")));
                }
                "background_tasks_changed" => self.running(&raw["tasks"]),
                "compact_boundary" => self.note(COMPACTED, false),
                "task_notification" => {
                    if let Some(s) = raw["summary"].as_str() {
                        // Of a task in the background, also one that failed: Claude hears of it and sees to it.
                        self.note(s, false);
                    }
                }
                _ => {}
            },
            Event::Unknown(v) if v["type"] == "conversation_reset" => {
                // What came before `/clear` stays in the old session. Messages waiting behind it belong to the new one.
                let clear = |i: &Item| matches!(i, Item::User { text, .. } if ["/clear", "/reset", "/new"].iter().any(|c| text.starts_with(c)));
                let old = self.items.iter().rposition(clear).unwrap_or(self.items.len());
                self.items.drain(..old);
                self.begins();
                self.work = Work::default();
                self.suggestion = None;
                self.live_text.clear();
                self.live_thinking.clear();
            }
            // The keeper has taken out what was before.
            Event::Unknown(v) if v["type"] == DROPPED => {
                self.timer_before |= self.items.iter().any(sets_timer);
                self.items.clear();
                (self.earlier, self.trimmed) = (true, None);
            }
            // Steps of a message that carries our own id.
            Event::Unknown(v) if v["type"] == "command_lifecycle" => {
                let uuid = v["command_uuid"].as_str().unwrap_or_default();
                match v["state"].as_str() {
                    Some("started" | "completed") => self.read(uuid),
                    // Without a request of ours somebody else took it back.
                    Some("cancelled") => self.waiting.retain(|w| w.uuid != uuid || w.back.is_some()),
                    _ => {}
                }
            }
            Event::Reply { request_id, result }
                if self.waiting.iter().any(|w| w.back.as_ref() == Some(&request_id)) =>
            {
                let at = self.waiting.iter().position(|w| w.back.as_ref() == Some(&request_id));
                if let Some(at) = at {
                    if result.is_ok_and(|v| v["cancelled"] == true) {
                        let w = self.waiting.remove(at);
                        self.give_back(w);
                    } else {
                        self.waiting[at].back = None; // Claude was faster
                    }
                }
            }
            Event::Unknown(v) if v["type"] == "prompt_suggestion" => {
                let text = v["suggestion"].as_str().map(str::trim).filter(|t| !t.is_empty());
                self.suggestion = text.filter(|_| !self.busy).map(str::to_owned);
            }
            // Signs of life from a step that takes long, and its summary: the card and the clock say it already.
            Event::Unknown(v) if v["type"] == "tool_progress" || v["type"] == "tool_use_summary" => {}
            Event::Unknown(v) if v["type"] != "control_request" => {
                self.note(format!("Unknown message: {}", v["type"].as_str().unwrap_or("?")), false);
            }
            Event::Reply { request_id, result: Err(e) } if claude_link::is_remote(&request_id) => {
                self.remote = Some(("failed".into(), e));
            }
            Event::Broken(line) => self.note(line.chars().take(300).collect::<String>(), true),
            Event::Exited { stderr } => {
                self.flush_live();
                self.tidies.clear();
                self.busy = false;
                self.ended = true;
                self.remote = None;
                for w in std::mem::take(&mut self.waiting) {
                    self.give_back(w);
                }
                self.asks.clear();
                self.tasks.clear();
                self.timers.clear();
                self.note(format!("Claude ended. {stderr}"), !stderr.is_empty());
            }
            _ => {}
        }
    }

    /// One line of a saved session. Those files hold many private line types, so unknown ones stay silent.
    pub fn apply_saved(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        if v["isSidechain"] == true || v["isMeta"] == true {
            return;
        }
        if v["type"] == "system" && v["subtype"] == "compact_boundary" {
            return self.note(COMPACTED, false);
        }
        // Claude calls it an interruption by the user, but it ended together with the app.
        if v["interruptedByShutdown"] == true {
            return self.note("Claude ended here in the middle of its work", false);
        }
        // Sent while Claude was at work: the pause for the weekly limit has to be known again.
        let queued = v["attachment"]["prompt"].as_str().filter(|_| v["attachment"]["type"] == "queued_command");
        let pause =
            |t: &&str| t.strip_prefix(autorun::TAG).is_some_and(|t| t.trim_start().starts_with(autorun::WEEK_AT));
        if let Some(text) = queued.filter(pause) {
            return self.user_text(text.to_owned(), Vec::new(), None, false);
        }
        if v["type"] == "user" || v["type"] == "assistant" {
            self.apply(Event::parse(line));
        }
    }

    fn assistant(&mut self, block: Block, parent: Option<&str>) {
        if let Some(parent) = parent {
            if let Block::ToolUse { name, input, .. } = block
                && let Some(t) = self.tool(parent)
            {
                t.inner.push(format!("{name}  {}", summary(&input)));
            }
            return;
        }
        match block {
            Block::Text(text) => {
                self.live_text.clear();
                self.work.answer(&text);
                self.items.push(Item::Text(text));
            }
            Block::Thinking(text) => {
                let live = std::mem::take(&mut self.live_thinking);
                let text = if text.is_empty() { live } else { text };
                if !text.trim().is_empty() {
                    self.items.push(Item::Thinking(text));
                }
            }
            Block::ToolUse { id, name, input } => {
                self.work.step(&name, &input);
                self.items.push(Item::Tool(Tool {
                    id,
                    name,
                    input,
                    result: None,
                    inner: Vec::new(),
                    again: Vec::new(),
                }));
            }
            Block::Other(v) => self.note(format!("[{}]", v["type"].as_str().unwrap_or("?")), false),
            Block::ToolResult(r) => self.result(r),
        }
    }

    fn user_text(&mut self, text: String, pictures: Vec<String>, uuid: Option<String>, replay: bool) {
        if replay {
            // The echo of what we already show.
            if uuid.is_some() && self.items.iter().any(|i| matches!(i, Item::User { uuid: u, .. } if *u == uuid)) {
                return;
            }
            let ours = self.items.iter_mut().find_map(|i| match i {
                Item::User { text: t, uuid: u @ None, .. } if *t == text => Some(u),
                _ => None,
            });
            if let Some(ours) = ours {
                *ours = uuid;
                return;
            }
        }
        match text.trim() {
            t if t.starts_with("<command-name>") || t.starts_with("<command-message>") => {
                let part = |tag: &str| between(t, tag).unwrap_or_default().trim().to_owned();
                let (name, args) = (part("command-name"), part("command-args"));
                let command = format!("{name} {}", autorun::written(&args));
                let mut command = command.trim().to_owned();
                if command == "/compact" && autorun::compact("").ends_with(&args) && !args.is_empty() {
                    command = autorun::COMPACTED.to_owned();
                }
                self.items.push(Item::User { text: command, pictures, uuid });
            }
            t if t.starts_with("<local-command-stdout>") => {
                let out = between(t, "local-command-stdout").unwrap_or_default();
                if !out.trim().is_empty() {
                    self.note(out.trim(), false);
                }
            }
            t if t.starts_with("<task-notification>") => {
                self.note(between(t, "summary").unwrap_or("Background task ended").trim(), false);
            }
            t if t.starts_with(autorun::ANSWERS) => {
                self.auto.told(t);
                if replay {
                    self.spoken(); // written on the phone
                }
                self.items.push(Item::User { text, pictures, uuid });
            }
            t if t.starts_with(autorun::TAG) => {
                self.auto.told(t);
                // What the owner clicked stands there already.
                let clicked = |i: &Item| matches!(i, Item::User { text, .. } if text == cleanup::SAID);
                if !(t.starts_with(&cleanup::task()) && self.items.last().is_some_and(clicked)) {
                    let said = autorun::note(t).unwrap_or(t);
                    // How much is left of the week is for the owner too.
                    if said.starts_with(autorun::WEEK_AT) || said.starts_with("The weekly limit") {
                        self.note(said, false);
                    } else {
                        self.items.push(Item::Reminder(said.to_owned()));
                    }
                }
            }
            t if t.starts_with(crate::fold::HOOK) => self.note(t, false),
            t if t.starts_with("<system-reminder>") || t.starts_with("<local-command-caveat>") => {}
            "" if pictures.is_empty() => {}
            _ => {
                if replay {
                    self.spoken(); // written on the phone
                }
                self.work.task(&text);
                self.items.push(Item::User { text, pictures, uuid });
            }
        }
    }

    fn tool(&mut self, id: &str) -> Option<&mut Tool> {
        self.items.iter_mut().rev().find_map(|i| match i {
            Item::Tool(t) if t.id == id => Some(t),
            _ => None,
        })
    }

    /// Claude may have set or stopped a timer.
    fn timer(&mut self, blocks: &[Block], raw: &Value) {
        let mut results = blocks.iter().filter_map(|b| if let Block::ToolResult(r) = b { Some(r) } else { None });
        // The data belongs to one answer.
        let (Some(r), None) = (results.next(), results.next()) else { return };
        let told = if raw["tool_use_result"].is_object() { &raw["tool_use_result"] } else { &raw["toolUseResult"] };
        let Some(t) = self.tool(&r.tool_use_id).filter(|_| !r.is_error && told.is_object()) else { return };
        let (name, input) = (t.name.clone(), t.input.clone());
        self.timers.answered(&name, &input, told);
    }

    fn result(&mut self, r: ToolResult) {
        let pilot = self.auto.pilots();
        if let Some(at) = self.items.iter().rposition(|i| matches!(i, Item::Tool(t) if t.id == r.tool_use_id))
            && let Item::Tool(t) = &mut self.items[at]
        {
            if !r.is_error {
                self.work.did(&t.name, &t.input, &r.text, pilot);
            }
            t.result = Some(r);
        }
        self.once();
    }

    /// Since the last message of the owner: a file that was sent is shown where it was sent, else where it was seen last.
    fn once(&mut self) {
        let from = self.items.iter().rposition(|i| matches!(i, Item::User { .. })).unwrap_or(0);
        let turn = &mut self.items[from..];
        let tools = turn.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None });
        let mut there: Vec<PathBuf> = tools.flat_map(sent).collect();
        for item in turn.iter_mut().rev() {
            let Item::Tool(t) = item else { continue };
            let seen: Vec<PathBuf> = looked_at(t).filter_map(|p| p.1).filter(|p| claude_media::is_picture(p)).collect();
            // An asset is made under a path inside the project, and seen under the whole one.
            let same = |a: &PathBuf, b: &PathBuf| a.ends_with(b) || b.ends_with(a);
            t.again = seen.iter().filter(|p| there.iter().any(|q| same(p, q))).cloned().collect();
            there.extend(seen);
        }
    }

    /// After a stop there is no finished block: keep what was written so far.
    fn flush_live(&mut self) {
        self.live_thinking.clear();
        let text = std::mem::take(&mut self.live_text);
        if !text.trim().is_empty() {
            self.items.push(Item::Text(text));
        }
    }
}

/// Its timers live in the process.
fn sets_timer(i: &Item) -> bool {
    matches!(i, Item::Tool(t) if ["CronCreate", "ScheduleWakeup"].contains(&t.name.as_str()))
}

/// What tells an item with pictures from others, here and in the file, the surest first.
fn names(i: &Item) -> impl Iterator<Item = String> + use<> {
    let (first, then) = match i {
        Item::Tool(t) => (Some(t.id.clone()), None),
        Item::User { text, uuid, .. } => (uuid.clone(), Some(text.clone())),
        _ => (None, None),
    };
    first.into_iter().chain(then).filter(|n| !n.is_empty())
}

fn pictures_in(i: &Item) -> impl Iterator<Item = &str> {
    let (sent, tool) = match i {
        Item::User { pictures, .. } => (Some(pictures), None),
        Item::Tool(t) => (None, Some(t)),
        _ => (None, None),
    };
    let shown = tool.into_iter().flat_map(|t| looked_at(t).map(|p| p.0));
    sent.into_iter().flatten().map(String::as_str).chain(shown)
}

/// So many pictures are shown only on a click, because they are not in memory.
pub fn not_loaded(items: &[Item]) -> usize {
    items.iter().flat_map(pictures_in).filter(|p| *p == NOT_LOADED).count()
}

fn each_picture(i: &mut Item, mut each: impl FnMut(&mut String)) {
    match i {
        Item::User { pictures, .. } => pictures.iter_mut().for_each(each),
        Item::Tool(Tool { result: Some(r), .. }) => {
            let blocks = r.content.as_array_mut().into_iter().flatten();
            for b in blocks.filter(|b| b["type"] == "image") {
                if let Some(Value::String(data)) = b.get_mut("source").and_then(|s| s.get_mut("data")) {
                    each(data);
                }
            }
        }
        _ => {}
    }
}

fn without_pictures(i: &mut Item) {
    each_picture(i, |p| {
        // One that is only linked has none.
        if !p.is_empty() {
            *p = NOT_LOADED.into();
        }
    });
}

/// The data of an image block, base64. One that is only linked has an empty text.
pub fn image(block: &Value) -> Option<&str> {
    (block["type"] == "image").then(|| block["source"]["data"].as_str().unwrap_or_default())
}

/// Pictures in the result of this call, and the file each was made from, where that is known.
pub fn looked_at(t: &Tool) -> impl Iterator<Item = (&str, Option<PathBuf>)> {
    let content = t.result.as_ref().map_or(&Value::Null, |r| &r.content);
    let asked = ["file_path", "path"].iter().find_map(|k| t.input[*k].as_str()).map(PathBuf::from);
    // What makes an asset is told where to put it.
    let made = t.input["file"].as_str().filter(|_| t.name.starts_with("mcp__") && t.name.contains("__make_"));
    let asked = asked.filter(|p| p.is_absolute()).or_else(|| made.map(PathBuf::from));
    // Claude writes it behind the picture where the tool itself had none.
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let written = |n: usize| {
        let text = blocks.get(n + 1)?["text"].as_str()?.strip_prefix("[Image: source: ")?;
        Some(PathBuf::from(text.lines().next()?.trim_end().strip_suffix(']')?)).filter(|p| p.is_absolute())
    };
    blocks.iter().enumerate().filter_map(move |(n, b)| Some((image(b)?, asked.clone().or_else(|| written(n)))))
}

fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let rest = text.split_once(&format!("<{tag}>"))?.1;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

/// [`looked_at`] without those that are shown elsewhere.
pub fn shown(t: &Tool) -> impl Iterator<Item = (&str, Option<PathBuf>)> {
    looked_at(t).filter(|(_, path)| !path.as_ref().is_some_and(|p| t.again.contains(p)))
}

/// The tool with which Claude puts files in front of the owner.
const SEND: &str = "SendUserFile";

/// The files that Claude has sent with this call.
pub fn sent(t: &Tool) -> Vec<PathBuf> {
    let Some(r) = t.result.as_ref().filter(|r| t.name == SEND && !r.is_error) else { return Vec::new() };
    // Its answer has the whole path of each.
    let told: Vec<PathBuf> =
        r.text.lines().filter_map(|l| Some(l.split_once(" → file_uuid")?.0.trim().into())).collect();
    if !told.is_empty() {
        return told;
    }
    t.input["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(Into::into)).collect()
}

/// What was answered to each question of this call, taken out of the result, which repeats the questions. `None`: it has no
/// questions or answers, or is written in a way we don't know, and then the result itself is shown.
pub fn answers(t: &Tool) -> Option<Vec<String>> {
    let questions = t.input["questions"].as_array().filter(|_| t.name == "AskUserQuestion")?;
    let text = &t.result.as_ref().filter(|r| !r.is_error)?.text;
    // Where each begins: `"question"="answer"`.
    let place = |q: &Value| {
        let mark = format!("\"{}\"=\"", q["question"].as_str().filter(|q| !q.is_empty())?);
        text.find(&mark).map(|at| (at, at + mark.len()))
    };
    let places: Vec<Option<(usize, usize)>> = questions.iter().map(place).collect();
    if places.iter().all(Option::is_none) {
        return None;
    }
    let answer = |place: &Option<(usize, usize)>| {
        let Some((_, from)) = *place else { return String::new() };
        let next = places.iter().flatten().map(|p| p.0).filter(|at| *at >= from).min();
        let told = match next {
            Some(at) => text[from..at].trim_end().trim_end_matches(','),
            // What Claude Code tells Claude to do with them comes last.
            None => text[from..].rfind("\". ").map_or(&text[from..], |end| &text[from..=from + end]),
        };
        let told = told.strip_suffix('"').unwrap_or(told);
        told.replace("\" user notes: ", "\nNotes: ").replace("\" selected preview:", "\nPreview:")
    };
    Some(places.iter().map(answer).collect())
}

/// The one input value that tells what a tool call does. Unknown tools show their first text value.
pub fn summary(input: &Value) -> String {
    const TELLING: [&str; 9] =
        ["command", "file_path", "notebook_path", "pattern", "query", "url", "skill", "description", "path"];
    let text = TELLING
        .iter()
        .find_map(|k| input[*k].as_str())
        .or_else(|| input.as_object()?.values().find_map(Value::as_str))
        .unwrap_or_default();
    let line = text.lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(140).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}
