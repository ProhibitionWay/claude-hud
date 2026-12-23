//! The auto modes of one conversation: compacts at a limit, catches up, keeps working, uses many agents.
//! Only decides what to tell Claude; `Chat::steer` asks after every step, `app.rs` and `parked.rs` send it.

use crate::chat::{Limit, Task};
use claude_link::{Block, Event};
use std::time::{Duration, Instant};

/// Starts everything the app tells Claude by itself. On screen it is a note, not a message of the owner.
pub const TAG: &str = "[Claude HUD]";
pub const LIMITS: std::ops::RangeInclusive<u64> = 100_000..=1_000_000;
/// If none is chosen, not in the settings either.
pub const LIMIT: u64 = 400_000;
/// At least so much is done between two compactions, in tokens.
const ROOM: u64 = 20_000;
/// Asked again at most this often whether more agents could work.
const NUDGE: Duration = Duration::from_secs(600);
/// So many replies in a row without any work, and it no longer goes on by itself.
const EMPTY_ROUNDS: u8 = 3;
/// The last line of a reply that ends or pauses the work.
const DONE: &str = "AUTO-RUN DONE";
const WAITING: &str = "AUTO-RUN WAITING";

const WARN: &str = "The context limit of this conversation is reached. Bring the current step to a safe point (finish or revert \
    a half-done edit), start nothing new, and end your turn. The app then compacts the conversation and you go on here.";

/// The start of what follows the owner's own words after `/compact`.
const SUMMARY: &str =
    "Write a good compact message, so that Claude can go on in this conversation without losing context.";
const POINTS: &str = "Keep all of this:
1. PROJECT: name, folder, repo and branch or revision, and what else is part of the work (servers, timers, other windows).
2. TASK: the goal and why, and its stage (idea, agreed, being built, being tested, live).
3. THE USER'S WORDS: quote word for word every request, choice, correction and \"don't\" that still counts, newest last. \
Mark which question of theirs is unanswered and which question to them is open.
4. DECISIONS: what was decided, by whom, and the reason.
5. RULED OUT: what was tried or suggested and dropped, and why.
6. FACTS: exact paths, file:line, names, ids, commands, settings, revisions and measured numbers, each with its source. Say \
\"guess\" where it was a guess and \"not checked\" where nobody checked. Never turn a guess into a fact.
7. STATE: what is done, half done, changed but not committed or pushed, still running in the background.
8. NEXT STEP: the exact point where the work stopped and the first thing to do now. If the user has to decide first, say so.
9. REOPEN: the docs and code files to read again before going on, each with the lines and what for.
Leave out finished side topics, tool output already used, and steps that led nowhere beyond point 5. Invent nothing.";

const CATCH_UP: &str = "This conversation was just compacted. Catch up now, without waiting for the user: check the state the \
    summary gives (what is changed but not committed, what still runs) and reopen the files its REOPEN part names, as far as the \
    next step needs them. Work from the real files, not from the summary's words.";
const THEN_WAIT: &str = "Then: if you were in the middle of something the user asked for, finish it. If not, or once it is done, \
    tell the user in a few lines where things stand, what comes next and what is still open, then end your turn and wait. Start no \
    new work on your own.";
const THEN_RUN: &str = "Then go on with the next step.";

const RUN: &str = "Auto-Run is ON: the user may be away, so keep working without waiting for them.
- What to work on: what the user asked for here, then the project's handoff notes (HANDOFF.md, NextSession.md or what the project \
names). If there is neither, ask the user what to do.
- The project's own rules hold: tests, commits, what needs approval. Commit each finished step. Push only as the project's rules say.
- Ask for help when the same test fails twice, or when something major blocks the work. Decide smaller things yourself and say what \
you chose. Never do anything destructive or outside what was asked without a yes.
- To ask: send a phone notification first if you have a tool for it (PushNotification), then use AskUserQuestion.";
const RUN_OFF: &str = "Auto-Run is OFF: finish the current step, then wait for the user.";
const GO_ON: &str = "Auto-Run is on. Go on with the next step.";
const GO_ON_TASKS: &str = "Auto-Run is on and something still runs in the background. If there is other work that does not depend on \
    it, do that now. If you have to wait for it, say so in one line and end your turn: you are woken when it ends.";
const AGENTS: &str = "Get it done is ON: until the user unticks it, use as many helper agents as the work allows.
- Split each piece of work first. What can be done independently goes to agents at the same time: searching, reading, looking into \
causes, reviewing a change, checking results, separate small jobs.
- You keep the hard fixes, the design decisions and the final check. Check what agents report before you build on it.
- Give each agent lots of context, it knows only what you write: the goal and why, the user's words, what is known and ruled out, \
exact paths, which rules to read, what not to touch, and what proof to report.
- While a build or test runs, have agents prepare the next independent steps. Builds and tests need memory: check it before a second.
- Two agents never edit the same file, or build or test in the same folder at once. A small step you do yourself.
- The project's own rules still hold, for the agents too.";
const AGENTS_OFF: &str = "Get it done is OFF: agents already running may finish; from now on only the project's own rules decide \
    about agents.";
const MORE_AGENTS: &str = "Get it done is on, and you are about to wait with fewer than two agents at work. Can anything else be \
    worked on at the same time (next steps, reviews, docs, checks that need no build)? Start agents on it now. If not, say so in one \
    line and end your turn.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// Compacts at the limit, finishes what it was doing and waits for the owner.
    #[default]
    Compact,
    /// Compacts at the limit and keeps working.
    Run,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Off, Mode::Compact, Mode::Run];

    /// In the files with the settings: stays the same.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Compact => "compact",
            Mode::Run => "run",
        }
    }

    pub fn read(key: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => "Off",
            Mode::Compact => "Auto-Compact-Restart",
            Mode::Run => "Auto-Compact-AutoRun",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Mode::Off => "The app never tells Claude anything by itself",
            Mode::Compact => "At the limit Claude compacts, catches up, finishes the job and waits for you",
            Mode::Run => "Claude keeps working by itself, and compacts at the limit. Starts with your next message",
        }
    }
}

/// What has just happened in the main conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum Moment {
    /// Claude uses a tool, so the turn goes on and a message still reaches it.
    Tool,
    Ended(String),
    /// Stopped by the owner, or by an error.
    Broken,
    Other,
}

impl Moment {
    pub fn of(event: &Event) -> Moment {
        match event {
            Event::Assistant { blocks, parent: None, .. }
                if blocks.iter().any(|b| matches!(b, Block::ToolUse { .. })) =>
            {
                Moment::Tool
            }
            Event::TurnEnd(t) if t.is_error || t.reason.as_ref().is_some_and(|r| r.starts_with("aborted")) => {
                Moment::Broken
            }
            Event::TurnEnd(t) => Moment::Ended(t.text.clone().unwrap_or_default()),
            _ => Moment::Other,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Say(String),
    Compact,
    /// It no longer goes on by itself, and why.
    Hold(&'static str),
}

#[derive(Debug)]
pub struct Auto {
    pub mode: Mode,
    /// The limit from the settings, in tokens. What counts is `limit()`: a small model has less room.
    pub wanted: u64,
    /// "Get it done".
    pub agents: bool,
    /// What Claude knows of the two.
    told_run: bool,
    told_agents: bool,
    pub tokens: Option<u64>,
    /// Room of the model.
    window: Option<u64>,
    /// No compaction below this: right after one there must be room to work, or it would never do anything else.
    floor: u64,
    /// Compacted, and no reply since.
    fresh: bool,
    warned: bool,
    compacting: bool,
    compacted: bool,
    /// Until the owner says something.
    held: bool,
    worked: bool,
    empty_rounds: u8,
    nudged: Option<Instant>,
}

impl Default for Auto {
    fn default() -> Auto {
        Auto {
            mode: Mode::default(),
            wanted: LIMIT,
            agents: false,
            told_run: false,
            told_agents: false,
            tokens: None,
            window: None,
            floor: 0,
            fresh: false,
            warned: false,
            compacting: false,
            compacted: false,
            held: false,
            worked: false,
            empty_rounds: 0,
            nudged: None,
        }
    }
}

impl Auto {
    pub fn limit(&self) -> u64 {
        self.window.map_or(self.wanted, |w| self.wanted.min(w / 10 * 8))
    }

    /// The owner went back in the conversation: what Claude was told may be gone, and the size is not known.
    pub fn went_back(&mut self) {
        *self = self.again();
    }

    /// What was chosen stays, what happened is forgotten.
    fn again(&self) -> Auto {
        Auto { mode: self.mode, wanted: self.wanted, agents: self.agents, window: self.window, ..Auto::default() }
    }

    fn over(&self) -> bool {
        self.mode != Mode::Off && self.tokens.is_some_and(|t| t >= self.limit().max(self.floor))
    }

    /// Reads the sizes. Whatever is missing or has another shape is left out.
    pub fn see(&mut self, event: &Event, model: Option<&str>) {
        match event {
            Event::Assistant { raw, parent: None, .. } => {
                let usage = &raw["message"]["usage"];
                let parts = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"];
                let sum: u64 = parts.iter().filter_map(|p| usage[*p].as_u64()).sum();
                if sum > 0 {
                    if std::mem::take(&mut self.fresh) {
                        self.floor = sum + (self.limit() / 4).max(ROOM);
                    }
                    self.tokens = Some(sum);
                }
            }
            Event::TurnEnd(t) => {
                let all = t.raw["modelUsage"].as_object();
                let ours = all.and_then(|all| {
                    let named =
                        model.and_then(|m| all.iter().find(|(name, _)| name.starts_with(m) || m.starts_with(*name)));
                    named.or_else(|| all.iter().next().filter(|_| all.len() == 1))
                });
                if let Some(window) = ours.and_then(|(_, v)| v["contextWindow"].as_u64()).filter(|w| *w > 0) {
                    self.window = Some(window);
                }
            }
            Event::System { subtype, raw } if subtype == "compact_boundary" => {
                let about = &raw["compact_metadata"];
                // Its `post_tokens` leaves out the system prompt and the tools: only the next reply tells the size.
                self.tokens = None;
                self.fresh = true;
                // One that Claude did by itself in the middle of a turn goes on by itself too.
                self.compacted = about["trigger"] != "auto";
                // The summary may have dropped them. What was switched off is still to be said.
                self.told_run &= self.mode != Mode::Run;
                self.told_agents &= !self.agents;
            }
            Event::Unknown(v) if v["type"] == "conversation_reset" => {
                *self = self.again();
            }
            _ => {}
        }
    }

    /// The owner said something: it may go on by itself again.
    pub fn spoken(&mut self) {
        self.held = false;
        self.empty_rounds = 0;
    }

    /// What was switched on or off since Claude last heard of it.
    pub fn news(&mut self) -> Option<String> {
        let run = self.mode == Mode::Run;
        let mut news = Vec::new();
        if std::mem::replace(&mut self.told_run, run) != run {
            news.push(if run { run_rules() } else { RUN_OFF.to_owned() });
        }
        if std::mem::replace(&mut self.told_agents, self.agents) != self.agents {
            news.push(if self.agents { AGENTS } else { AGENTS_OFF }.to_owned());
        }
        (!news.is_empty()).then(|| format!("{TAG} {}", news.join("\n\n")))
    }

    pub fn step(&mut self, moment: &Moment, tasks: &[Task], plan_used_up: bool) -> Option<Step> {
        match moment {
            Moment::Other => None,
            Moment::Tool => {
                self.worked = true;
                if self.over() && !self.warned && !self.held {
                    self.warned = true;
                    return say(WARN);
                }
                self.news().map(Step::Say)
            }
            Moment::Broken => {
                (self.warned, self.compacting, self.compacted, self.held) = (false, false, false, true);
                None
            }
            Moment::Ended(text) => self.ended(text, tasks, plan_used_up),
        }
    }

    fn ended(&mut self, text: &str, tasks: &[Task], plan_used_up: bool) -> Option<Step> {
        self.warned = false;
        let worked = std::mem::take(&mut self.worked);
        let asked = std::mem::take(&mut self.compacting);
        if std::mem::take(&mut self.compacted) {
            let then = match self.mode {
                Mode::Off => return None,
                Mode::Compact => THEN_WAIT,
                Mode::Run => THEN_RUN,
            };
            let news = self.news().map(|n| format!("\n\n{n}")).unwrap_or_default();
            return say(&format!("{CATCH_UP} {then}{news}"));
        }
        if asked {
            self.held = true;
            return Some(Step::Hold("The conversation was not compacted. It is tried again after your next message."));
        }
        if self.held {
            return None;
        }
        if self.over() {
            self.compacting = true;
            return Some(Step::Compact);
        }
        let last = text.trim_end().lines().last().unwrap_or_default();
        let stops = last.contains(DONE) || last.contains(WAITING);
        let helpers = tasks.iter().filter(|t| t.kind.contains("agent")).count();
        if self.agents
            && !stops
            && !plan_used_up
            && !tasks.is_empty()
            && helpers < 2
            && self.nudged.is_none_or(|t| t.elapsed() >= NUDGE)
        {
            self.nudged = Some(Instant::now());
            return say(MORE_AGENTS);
        }
        // Not told yet means that it was switched on just now: it starts with the owner's next message.
        if self.mode != Mode::Run || !self.told_run || stops {
            return None;
        }
        if !tasks.is_empty() {
            return if worked { say(GO_ON_TASKS) } else { None };
        }
        self.empty_rounds = if worked { 0 } else { self.empty_rounds + 1 };
        if self.empty_rounds >= EMPTY_ROUNDS {
            self.held = true;
            return Some(Step::Hold(
                "Auto-Run paused: Claude did nothing three times in a row. Your next message starts it again.",
            ));
        }
        say(&format!("{GO_ON} {}", ends()))
    }
}

fn say(text: &str) -> Option<Step> {
    Some(Step::Say(format!("{TAG} {text}")))
}

fn ends() -> String {
    format!(
        "If all the work is done, end your reply with the line {DONE}. If nothing can go on without the user, ask them, or end \
        your reply with the line {WAITING}."
    )
}

fn run_rules() -> String {
    format!("{RUN}\n- {}", ends())
}

/// `/compact` with what the owner wrote behind it, and what makes a good summary.
pub fn compact(own: &str) -> String {
    let own = own.trim();
    if own.is_empty() {
        return format!("/compact {SUMMARY} {POINTS}");
    }
    format!(
        "/compact THE USER'S OWN INSTRUCTIONS (they come first, the points below only fill the gaps): {own}\n\n{SUMMARY} {POINTS}"
    )
}

/// The command as the owner wrote it, from what `compact` made of it.
pub fn written(command: &str) -> &str {
    let own = command.split(SUMMARY).next().unwrap_or(command);
    own.split_once("fill the gaps): ").map_or(own, |o| o.1).trim()
}

/// 212k
pub fn short(tokens: u64) -> String {
    format!("{}k", (tokens + 500) / 1000)
}

/// A share of a plan limit that leaves no room for extra agents.
pub fn used_up(limits: &[Limit]) -> bool {
    limits.iter().any(|l| l.used >= 0.95)
}

/// The text of a note about something the app told Claude: its first sentence.
pub fn note(text: &str) -> Option<&str> {
    let line = text.trim().strip_prefix(TAG)?.trim().lines().next()?;
    Some(line.find(". ").map_or(line, |at| &line[..=at]))
}

#[cfg(test)]
impl Auto {
    pub fn at(mode: Mode, tokens: u64) -> Auto {
        Auto { mode, tokens: Some(tokens), ..Auto::default() }
    }

    pub fn room(&mut self, usage: serde_json::Value) {
        self.see(&Event::parse(&serde_json::json!({"type": "result", "modelUsage": usage}).to_string()), Some("m"));
    }
}
