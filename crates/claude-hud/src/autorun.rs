//! The auto modes of one conversation: compacts at a limit, catches up, keeps working, uses many agents.
//! Only decides what to tell Claude; `Chat::steer` asks after every step, `app.rs` and `parked.rs` send it.

use crate::chat::{Limit, Task};
use claude_link::{Block, Event};
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
/// After the usage limit resets, in seconds: it starts so much later, and only if the reset is not further away than this. The
/// 5-hour limit is meant; for that of the week see [`Auto::wait_for_week`].
const AFTER_RESET: u64 = 10;
const FARTHEST_RESET: u64 = 6 * 3600;
/// The limit can still hold a little after its reset. Then it is tried again after so many seconds, one after the other, and a failure
/// later than `STILL_HOLDS` after the reset has another cause.
const TRY_AGAIN: [u64; 5] = [30, 60, 120, 240, 300];
const STILL_HOLDS: u64 = 15 * 60;
/// So much of the limit of the week is used, in percent, and Claude stops at a good place, if nothing else is chosen. 0: never.
pub const WEEK_STOP: u64 = 98;
/// Read from its file later than this after the reset, a conversation no longer goes on by itself.
const DAY: u64 = 24 * 3600;
/// Starts what Claude is told then: the note in the conversation is this sentence.
pub const WEEK_AT: &str = "The weekly limit is at ";
/// Behind it stands the time, so that a conversation read from its file knows it too.
const WEEK_RESETS: &str = "Only for the app, do not repeat it: the reset in seconds since 1970 is ";
const WEEK_STOPS: &str = "A setting of the app has Claude pause here until the reset, so that no work breaks off in the middle.
- Finish only the edit or command you are in, or bring it to a safe point. A step is that small: the rest of the job waits, also if it \
would be quick. Start nothing new, no helper agents and no timer of your own. Stop agents \
that would run for long, and have them hand over what they found.
- Save the work as the project's rules say, and write into the handoff notes what is done, what is half done and what comes next.
- Then end your turn with a few lines on what is left. The app wakes you after the reset, also if the user is away: do not ask them \
for it. If nothing is left to do, end with the line AUTO-RUN DONE instead, and you are not woken.
- If the user writes before that, do what they ask, and nothing beyond it.";
/// The owner wrote although the limit was that far already.
const WEEK_ASKED: &str = "Do what the user has just asked, and nothing beyond it: no extra helper agents, no other work. Go in small \
    steps and save after each, so that nothing breaks off in the middle if the limit runs out. If a part has to wait for the reset, write \
    it into the handoff notes and end your reply with the line AUTO-RUN WAITING: the app wakes you then.";
const WEEK_OVER: &str = "The pause for the weekly limit is over. Go on exactly where you were. Days may have passed: first read your \
    notes, and check what is half done, what no longer runs and what others have changed. Stay inside what the user already asked for.";
/// The last line of a reply that ends or pauses the work.
const DONE: &str = "AUTO-RUN DONE";
const WAITING: &str = "AUTO-RUN WAITING";
const RESET: &str = "The usage limit stopped you and has now reset. Go on exactly where you were: first check what still runs and \
    what is half done. Stay inside what the user already asked for.";
const REOPENED: &str = "The user clicked Continue: Auto-Run goes on in this conversation. The app may have been closed in the meantime, \
    so first check what is half done and what no longer runs, then go on with the next step.";

const WENT_OVER: &str = "The app went over into a new version and had to start you again: what you ran in the background may have ended \
    with that. Auto-Run goes on: first check what is half done and what no longer runs, then go on with the next step.";

const WARN: &str = "The context limit of this conversation is reached. Bring the current step to a safe point (finish or revert \
    a half-done edit), start nothing new, and end your turn. The app then compacts the conversation and you go on here.";

/// Without it Claude followed project rules to wrap up at a context limit, and asked the owner for a new session (2026-12-23).
const COMPACTS: &str = "This conversation compacts itself at its context limit and goes on right here. So never stop, wrap up, hold back \
    work or ask for a new session, /clear or \"continue\" because of context, because a phase is finished or because the next job is \
    big. Do not offer that in a question or as one of its options either. The user chose this; it goes before project rules about a \
    context limit, one task per session or a handover to a fresh one. When all the user asked for is done, say so and wait. Do commit \
    finished steps and keep the handoff notes current as you go.";
const COMPACTS_OFF: &str =
    "This conversation no longer compacts itself at a limit: the project's own rules about context count again.";
const FILLING: &str = "The context is filling up, and that is fine: this conversation compacts itself at the limit, keeps what matters and \
    goes on right here. Keep working on what the user asked for, big steps included, and leave nothing for \"the next session\". Commit \
    finished steps and keep the handoff notes current, so that nothing gets lost.";
const NOT_NEEDED: &str = "You ask the user for a new session or to say \"continue\". That is not needed: this conversation compacts itself at \
    the context limit and goes on right here. If work the user asked for is left, go on with it now. If nothing is left, only the user's \
    answer can move it on, they told you to stop, or you meant something else, say so in one line and end your turn.";

/// The answer to a question that offers to stop. No more than that: Claude does not take orders from the result of a tool, and is
/// right in that.
pub const CLOSED: &str =
    "Claude HUD closed this question, the user has not seen it. The message from the app says why.";
/// So this goes with it, as a message.
const NO_STOP: &str = "You asked whether to wrap up or go on in another session. In the mode the user chose for this conversation the \
    app does not pass that on: it compacts itself at the context limit and goes on right here, also with the next phase or a big job. \
    This goes before project rules that have you stop or ask after a phase or a task. So do not ask it again, also not in your text. If \
    work the user asked for is left, go on with it now. If all of it is done, or the user's own message told you to stop, say so and end \
    your turn. A decision about the work itself you can still ask for, without the offer to stop.";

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
- What to work on, in this order: what the user asked for here, then the project's handoff notes (HANDOFF.md, NextSession.md or what \
the project names), then the project's TODO list (`{todo} list`), one TODO after the other: every one that is not blocked \
and is not in the category \"AC-AutoPilot Questions\", the stale ones too (check first that such a one still holds). `{todo} show CODE` \
says all about one; `{todo} done CODE` once it is finished and proven. If other Claudes work on this project, take nothing that one of \
them works on. Don't run `{todo} next` while this is on: you go through them anyway.
- A TODO that can't go on without the user, or that something else is in the way of: ask as the rules about questions say, say why with \
`{todo} block CODE` (\"blocked\": \"<the reason>\"), so that it is not taken again, and take the next one.
- The project's own rules hold: tests, commits, what needs approval. Commit each finished step. Push only as the project's rules say.
- Ask for help when something major blocks the work. Decide smaller things yourself and say what \
you chose. Never do anything destructive or outside what was asked without a yes.
- When you have to ask: send a phone notification first if you have a tool for it (PushNotification).";
/// For all three modes (owner, 2026-12-31).
const MODE_RULES: &str = "If the same step of a task fails more than twice in a row in the same way, do not try it again: put that \
task on hold, say what failed and ask the user (in AC-AutoPilot: as its rules about questions say). This replaces any earlier rule about \
failing tests. Other tasks that don't depend on it go on.
When all that still runs in the background is something you don't wait for (a server, a program the user tests in), end your reply with \
the line STAYS OPEN: what the user left for when you are idle then reaches you.";
const RUN_OFF: &str = "Auto-Run is OFF: finish the current step, then wait for the user.";
const GO_ON: &str = "Auto-Run is on. Go on with the next step.";
const GO_ON_TASKS: &str = "Auto-Run is on and something still runs in the background. If there is other work that does not depend on \
    it, do that now. If you have to wait for it, say so in one line and end your turn: you are woken when it ends. If it can't go on \
    before the user does something (such as closing a program that blocks it), ask them for that with AskUserQuestion.";
const LOOK: &str = "Look once whether it really works: does its output or log grow, does its process use the CPU? If it hangs, stop it, treat it \
    as a failed run and go on. If it is fine, say so in one line and end your turn: you are woken when it ends, and the app checks again \
    later, so start no timer of your own. If all of it is meant to stay open (a server, a program the user tests in), end with the line \
    STAYS OPEN: then it is not checked again.";
/// It stopped, and only waits for its turn to test.
const MEANWHILE: &str = "You wait for your turn to test or build, and the user wants that time used.";
/// Minutes without news until Claude looks after what runs in the background, if none are chosen.
pub const CHECK: u64 = 15;
/// Each look that finds all well makes the wait longer, but not longer than this: after an hour the conversation is no longer cached,
/// and Claude has to pay for all of it again.
const LONGEST_CHECK: u64 = 55;
/// The last line of a reply about something that is meant to go on.
const STAYS: &str = "STAYS OPEN";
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
/// `secure::REQUEST` is the line.
const REQUESTS: &str = "The user is connected with another person who uses Claude too (Secure Chat), and lets you write requests for that \
person's Claude. If new assets would help the work and are hard to make here (pictures, sounds, 3D models, text for them), you may ask for them:
- End a message with a line that says only REQUEST FOR THE OTHER CLAUDE, and below it the request. It has to be complete in itself: what, how \
many, format, size, style. That Claude knows nothing of this work.
- Only new things that are made for it. Never ask for files they have already. No paths, no names of projects or people, nothing private.
- If you work on Claude HUD itself, the app you run in, you may also ask the other person for a yes or no to a change of it, in the same \
way: say in plain words what changes and what could go wrong, and that their Claude has to ask its owner and give back the owner's own \
answer. Here the name Claude HUD and what is public in its repository are fine.
- The user reads it and sends it or not, and the other person has to approve it. So do not wait: go on with other work. What comes back \
reaches you as a message.
- At most one at a time, and only if it is worth the time of two people.";
const REQUESTS_OFF: &str = "Requests for the other person's Claude are switched off: write none.";
const MORE_AGENTS: &str = "Get it done is on, and you are about to wait with fewer than two agents at work. Can anything else be \
    worked on at the same time (next steps, reviews, docs, checks that need no build)? Start agents on it now. If not, say so in one \
    line and end your turn.";

/// AC-AutoPilot: AC-AutoRun, which turns questions into TODOs and gives each task a branch. `{todo}`: the TODO command.
const PILOT: &str = "AC-AutoPilot is ON, on top of Auto-Run: keep working until every task is done, or all that is left waits for the \
user. Where this differs from the rules about questions, TODOs and Auto-Run, this counts.
- Tasks, in this order: what the user asked for here, then the project's handoff notes, then the project's TODO list (`{todo} list`; \
not the category \"AC-AutoPilot Questions\", nor any that is blocked).
- Branches: before the first task, note which branch you are on (in Mercurial which bookmark; none: the main line). That is the base: \
say its name and write it into the handoff notes. Give each task its own new branch, started from the base (in git a branch, in \
Mercurial a bookmark, never a named branch), and commit on it. Once the task is finished and its checks pass, merge it into the base \
yourself, stay on the base and push as the project's rules say. Never merge into another branch, also not the main line, unless it \
is the base. No version control: say so once and go on without branches.
- Questions: ask none with AskUserQuestion and write no ASK LATER lines. Add each as a TODO, which needs no yes first: \
`{todo} add` with area \"AC-AutoPilot Questions\" (\"new_area\": true), type \"ask\", blocked \"waits for the user's answer\", and refs. No answer \
is not a yes: never assume one. Except after the user clicked \"Do\" at a TODO (their message starts \"Resolve the TODO\"): they \
are there, so ask them with AskUserQuestion.
- A question the task can go on without: go on, and leave the part that depends on it undone.
- One it can't go on without: commit the work in progress on its branch, with the TODO's code in the commit message, and push that \
branch, a new one that nobody else works on. Give the TODO \"branch\": \"<its name>\" (`{todo} checked CODE` adds it), so that \
it says itself how to get back. Go back to where the task started and take the next one. Build nothing on a parked branch.
- A refused permission, a plan to approve, a test only the user can do: the same. Never try another way round a refusal.
- When the user has answered one, then at your next pause between tasks bring its branch back, finish it, merge it and run \
`{todo} done CODE`.
- Before you switch a branch, look at the status. With changes in the folder that are not yours (the user's, another chat's or \
another Claude's), or another Claude at work here: don't switch; add the question and leave the files as they are.
- Don't run `{todo} next` while this is on.
- End your reply with the line AUTO-RUN DONE only when nothing is left but what waits for the user.";
const PILOT_OFF: &str = "AC-AutoPilot is OFF: its rules about branches and TODO questions no longer count.";
const PILOT_TAKEN: &str = "AC-AutoPilot is chosen, but another chat of this project is the AutoPilot: there is one per folder. Don't \
    create, switch or merge branches here. Work as in Auto-Run.";
/// Instead of a question that would hold up the work.
const PILOT_ASKED: &str = "Your question was not shown, as AC-AutoPilot is on. Add it as a TODO under \"AC-AutoPilot Questions\" and \
    go on as its rules say. No answer is not a yes.";
const PILOT_REFUSED: &str = "A permission or plan was not shown, as AC-AutoPilot is on and the user is away. It is not a yes. Don't try \
    another way: add it as a TODO under \"AC-AutoPilot Questions\" and go on as its rules say.";
const PILOT_NOT_IN_TEXT: &str = "Your reply asks the user something in its text. In AC-AutoPilot add it as a TODO under \
    \"AC-AutoPilot Questions\" and go on with other work. If it was no real question, or already has its answer, say so in one line. A \
    closing AUTO-RUN line goes at the end of your reply again.";
const PILOT_GO_ON: &str = "AC-AutoPilot is on. Go on with the next step or task. End your reply with the line AUTO-RUN DONE only when \
    every task is done or all that is left waits for the user.";

/// A line with a question that can wait. The app keeps it, also over a compaction or a fresh conversation.
const LATER: &str = "ASK LATER:";
const ASK: &str = "Questions to the user: always ask them with the AskUserQuestion tool, never only in the text of a reply.
- If the answer decides what you do now, ask at once.
- If it can wait, do not interrupt the work: write it on a line of its own, \"ASK LATER: <the question, with what one has to know \
to answer it>\", and go on. The app collects these lines and gives them back to you when it is time to ask them all together.
- Where there are choices, write them behind the question as \"(Options: A | B)\". The user may answer such a line at any time, and \
you then get the answer as a message of theirs once you are idle. Until then \
assume nothing.";
/// Starts the message with what the owner answered on a saved question's card. Behind it: a line for each.
pub const ANSWERS: &str = "Answers to questions you kept for later (don't ask them again):";
/// Between a question and its answer.
pub const GIVEN: &str = " => ";
const ASK_OFF: &str =
    "The rule to ask with AskUserQuestion and to collect questions with ASK LATER lines no longer counts.";
const NOT_IN_TEXT: &str = "Your reply asks the user something in its text. Ask it with the AskUserQuestion tool now, with what they have to \
    know to answer it. If it can wait, write an \"ASK LATER:\" line instead. If it was no real question, or already has its answer, say \
    so in one line. A closing AUTO-RUN line goes at the end of your reply again.";
const ASK_NOW: &str = "Now is the time for the questions you collected. Ask them together with the AskUserQuestion tool (up to 4 in one \
    call, more in the next). Leave out what is answered or no longer matters. Act on the answers. A closing AUTO-RUN line goes at the \
    end of your reply again. The questions:";

/// Nobody touched the PC for so long: the owner is away.
const AWAY: Duration = Duration::from_secs(600);
/// The last line of a reply when there is no other work either.
const NOTHING: &str = "NOTHING LEFT";
/// Work that is over again so soon was only a look whether there is any, in seconds.
const SHORT: u64 = 120;
/// With [`Park::Always`] so many short ones in a row, and it stops: a real job can be short too.
const SHORT_ROUNDS: u8 = 3;
const PARKED: &str = "Your question was not shown: the app keeps it and has you ask it later. No answer is not a \
    yes: do nothing that depends on it, and leave that part as it is, in a state that can stay. Don't write the question down again.";
/// Behind it stand the questions, so that a conversation read from its file has them too.
const KEPT: &str = "\n\nKept for later:";
const OTHER_WORK: &str = "What waits for the user can wait: leave it as it is, the app keeps your questions until later. No \
    answer is not a yes: do nothing that depends on one.";

/// What the buttons of the modes say about them, in the owner's words (2026-12-31).
const ABOUT_SINGLE: &str = "Auto-Compact Single Task
Works on a single request until finished!
EXCEPTIONS:
- A task will be put on hold if a question (no matter how small/big) needs answering.
- A task fails more than twice in a row in the same way.

How does it work:
- Claude starts a task you requested.
- When it is finished, failed, or needs user input: it stops working.

Note:
- You can get multiple tasks completed by queueing up messages, or using AC-AutoTODOs";
const ABOUT_RUN: &str = "Auto-Compact AutoTODOs
Works on Fresh/Expired TODOs until Claude says it is done or needs you!
EXCEPTIONS:
- A task will be put on hold if a question (no matter how small/big) needs answering. Claude goes on with the others.
- A task that fails more than twice in a row in the same way is put on hold too.

How does it work:
- Claude starts the task(s) you requested.
- Then it takes your Fresh/Expired TODOs, one by one.
- When Claude says that nothing is left it can do without you, it stops working.

Warning:
- The app cannot tell by itself that Claude is stuck. It only stops when Claude says so.
- If Claude does not say so, it is told to go on. It pauses if Claude does nothing three times in a row.
- Claude has a vague limit on how many tasks it can remember at once.
- DO NOT give it one large multi-task message. It may forget to finish all of it.
- Split large tasks into smaller queued up task messages instead.";
const ABOUT_PILOT: &str = "Auto-Compact AutoPilot
Never stops working on your project!
EXCEPTIONS:
- No Fresh/Expired TODOs exist
- Fresh/Expired TODOs are all blocked
- You stop this mode, or tell Claude to stop

How does it work:
- Work always originates from the branch you were on when AC-AutoPilot was enabled.
- Works on the current task until it's done or blocked.
- Non-Blocking questions are saved into special AC-AutoPilot TODOs for later.
- If blocked, it saves its work on a new branch, creates a special AC-AutoPilot TODO for you to address later.
- If the blocked branch & TODO are created, it creates a new branch from your last good commit.
- If task was finished, it stays on the current branch.

Notes:
- This mode DOES NOT consume extra tokens!
- This mode works exactly like AC-AutoTODOs, except it was designed to keep working on new tasks.

Warnings:
- Depending on your project, this may work through your 5-hour limit and weekly limit of tokens automatically.
- You may find that AC-AutoPilot stops working with LOTS of TODOs left. See EXCEPTIONS above.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// Not a choice of the owner: only for a conversation that does a task of somebody else, where the app says nothing.
    Off,
    /// Compacts at the limit, finishes what it was doing and waits for the owner.
    #[default]
    Compact,
    /// Compacts at the limit and keeps working.
    Run,
    /// As `Run`, and never waits for an answer: questions become TODOs, and each task has a branch.
    Pilot,
}

/// When questions wait in the list while Claude takes other open work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Park {
    #[default]
    Off,
    /// Nobody touched the PC for a while.
    Away,
    /// Whether the owner is there or not: they answer when they are ready ("Ask me now"). Only where Claude keeps working by
    /// itself, elsewhere as `Away`.
    Always,
}

impl Park {
    pub const ALL: [Park; 3] = [Park::Off, Park::Away, Park::Always];

    pub fn name(self) -> &'static str {
        match self {
            Park::Off => "Off",
            Park::Away => "While away",
            Park::Always => "Always",
        }
    }

    /// The first two as before there was a third.
    pub fn written(self) -> Value {
        match self {
            Park::Off => json!(false),
            Park::Away => json!(true),
            Park::Always => json!("always"),
        }
    }

    pub fn read(v: &Value) -> Option<Park> {
        Park::ALL.into_iter().find(|p| p.written() == *v)
    }
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Off, Mode::Compact, Mode::Run, Mode::Pilot];
    /// What the owner can choose.
    pub const CHOICES: [Mode; 3] = [Mode::Compact, Mode::Run, Mode::Pilot];

    /// In the files with the settings: stays the same.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Compact => "compact",
            Mode::Run => "run",
            Mode::Pilot => "pilot",
        }
    }

    pub fn read(key: &str) -> Option<Mode> {
        // Until v0.48 there were two more, in which a fresh conversation took over. Settings and keepers can still name them.
        let key = match key {
            "fresh" => "run",
            "restart" => "compact",
            _ => key,
        };
        Mode::ALL.into_iter().find(|m| m.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => "Off",
            Mode::Compact => "AC-SingleTask",
            Mode::Run => "AC-AutoTODOs",
            Mode::Pilot => "AC-AutoPilot",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Mode::Off => "The app never tells Claude anything by itself",
            Mode::Compact => ABOUT_SINGLE,
            Mode::Run => ABOUT_RUN,
            Mode::Pilot => ABOUT_PILOT,
        }
    }

    /// Keeps working without the owner.
    pub fn runs(self) -> bool {
        matches!(self, Mode::Run | Mode::Pilot)
    }

    /// Compacts at the limit and goes on in the same conversation.
    pub fn compacts(self) -> bool {
        self != Mode::Off
    }
}

/// What has just happened in the main conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum Moment {
    /// Claude uses a tool, so the turn goes on and a message still reaches it.
    Tool,
    Ended(String),
    /// It asks the owner something: the id, and each question with its options.
    Asking(String, Vec<String>),
    /// It asks to be allowed something, or to have a plan approved: the id.
    Permission(String),
    /// It asks whether to stop, wrap up or go on in another session.
    Stopping(String, Vec<String>),
    /// Stopped by the owner.
    Broken,
    /// Ended by an error, such as a used up limit.
    Failed,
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
            Event::Ask(ask) if ask.tool == "AskUserQuestion" && offers_to_stop(&ask.input) => {
                Moment::Stopping(ask.request_id.clone(), questions(&ask.input))
            }
            Event::Ask(ask) if ask.tool == "AskUserQuestion" => {
                Moment::Asking(ask.request_id.clone(), questions(&ask.input))
            }
            Event::Ask(ask) => Moment::Permission(ask.request_id.clone()),
            Event::TurnEnd(t) if t.reason.as_ref().is_some_and(|r| r.starts_with("aborted")) => Moment::Broken,
            Event::TurnEnd(t) if t.is_error => Moment::Failed,
            Event::TurnEnd(t) => Moment::Ended(t.text.clone().unwrap_or_default()),
            _ => Moment::Other,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Say(String),
    /// The question with this id does not reach the owner. What Claude is told, and what the chat notes.
    Refuse(String, String, &'static str),
    Compact,
    /// It no longer goes on by itself, and why.
    Hold(String),
}

#[derive(Debug)]
pub struct Auto {
    pub mode: Mode,
    /// The limit from the settings, in tokens. What counts is `limit()`: a small model has less room.
    pub wanted: u64,
    /// "Get it done".
    pub agents: bool,
    /// Claude may write requests for the Claude of the other person in Secure Chat.
    pub requests: bool,
    /// After a reset of the usage limit the questions that can wait do so, in either mode.
    pub hold_compact: bool,
    pub hold_run: bool,
    /// When questions wait, and Claude takes other work first.
    pub park: Park,
    /// Claude has set itself a timer. An open question would hold it up.
    pub timed: bool,
    /// Whether the owner is away, instead of looking: for tests.
    pub away: Option<bool>,
    /// Questions wait for the owner to come back.
    kept_back: bool,
    /// When it was last sent to other work, in seconds since 1970.
    sent_on: Option<u64>,
    /// The command that waits for the turn, for which it was sent to other work.
    meanwhile: Option<String>,
    /// It has stopped. Once the owner is away it looks for other work.
    rests: bool,
    /// So often in a row it stopped soon after it was sent on.
    short_rounds: u8,
    /// It was told to ask what it collected: in so many turns questions are shown.
    asking: u8,
    /// So many minutes without news, and it looks after what runs in the background. 0: never.
    pub check: u64,
    /// When, in seconds since 1970, and how often it has looked at these same tasks.
    look_at: Option<u64>,
    looks: u64,
    looked_at: Vec<String>,
    /// Tasks that are meant to go on, such as a server.
    stays: Vec<String>,
    /// Still running when Claude said it was done: no message has to wait for these.
    left_open: Vec<String>,
    /// This turn is such a look.
    looking: bool,
    /// What Claude knows of the mode and the box.
    told_compacts: bool,
    told_run: bool,
    /// Told the rules that name the TODO list.
    told_work: bool,
    told_agents: bool,
    told_requests: bool,
    told_ask: bool,
    told_rules: bool,
    /// The TODO command of this project, for AC-AutoPilot.
    pub pilot_todo: String,
    /// Another chat of this project is the AutoPilot.
    pub pilot_taken: bool,
    /// The owner clicked "Do": until that turn ends, AC-AutoPilot lets Claude ask them.
    pub asks: bool,
    told_pilot: bool,
    told_second: bool,
    /// Questions that could wait, until Claude is told to ask them.
    later: Vec<String>,
    /// The owner clicked "Ask me when idle": they are asked once nothing goes on.
    when_idle: bool,
    /// Since when nothing goes on, while they wait for that.
    idle_since: Option<Instant>,
    /// The owner said something since it last went on by itself: a good time to ask.
    present: bool,
    /// Claude asked with the tool in this turn.
    prompted: bool,
    /// Its last reply asked in the text and was sent back.
    asked_again: bool,
    pub tokens: Option<u64>,
    /// Room of the model.
    pub window: Option<u64>,
    /// No compaction below this: right after one there must be room to work, or it would never do anything else.
    floor: u64,
    /// Compacted, and no reply since.
    fresh: bool,
    warned: bool,
    /// Told that a filling context is fine.
    told_filling: bool,
    /// Its last reply asked for a new session and was sent back.
    sent_back: bool,
    /// A question in this turn offered to stop and was refused. The next one reaches the owner.
    refused: bool,
    compacting: bool,
    compacted: bool,
    /// Until the owner says something.
    held: bool,
    /// Its last reply says that nothing goes on without the owner, or it stands still.
    needs: bool,
    worked: bool,
    empty_rounds: u8,
    nudged: Option<Instant>,
    /// When the used up limit resets, as Claude said last. In seconds since 1970, like the next one.
    reset: Option<u64>,
    /// It goes on by itself then.
    resume_at: Option<u64>,
    /// So often it failed again right after the reset.
    tries: u8,
    /// Went on after a reset, and what was stopped is not finished yet: questions that can wait do. With the commands that ran
    /// already then, such as a server: only what Claude started since is part of the job.
    returned: Option<Vec<String>>,
    /// Opened again in a mode that keeps working: waits for the owner's click.
    pub reopened: bool,
    /// At so many percent of the limit of the week it stops. 0: never.
    pub stop: u64,
    /// That much is used now: the percent, and when the week starts again.
    full: Option<(u64, u64)>,
    /// How far the week is was heard at least once.
    week_known: bool,
    /// Claude was told so in the week that ends then.
    week_told: Option<u64>,
    /// The owner wrote when it was that far already: this turn does what they asked.
    week_asked: bool,
    /// Work is left that waits for the next week.
    week_left: bool,
    /// It waits since so many percent.
    week_at: Option<u64>,
    /// The conversation says so, for the week that ends then.
    week_noted: Option<u64>,
}

impl Default for Auto {
    fn default() -> Auto {
        Auto {
            mode: Mode::default(),
            wanted: LIMIT,
            agents: false,
            requests: false,
            hold_compact: true,
            hold_run: true,
            park: Park::Off,
            timed: false,
            away: None,
            kept_back: false,
            sent_on: None,
            meanwhile: None,
            rests: false,
            short_rounds: 0,
            asking: 0,
            check: CHECK,
            look_at: None,
            looks: 0,
            looked_at: Vec::new(),
            stays: Vec::new(),
            left_open: Vec::new(),
            looking: false,
            told_compacts: false,
            told_run: false,
            told_work: false,
            told_agents: false,
            told_requests: false,
            told_ask: false,
            told_rules: false,
            pilot_todo: String::new(),
            pilot_taken: false,
            told_pilot: false,
            asks: false,
            told_second: false,
            later: Vec::new(),
            when_idle: false,
            idle_since: None,
            present: false,
            prompted: false,
            asked_again: false,
            tokens: None,
            window: None,
            floor: 0,
            fresh: false,
            warned: false,
            told_filling: false,
            sent_back: false,
            refused: false,
            compacting: false,
            compacted: false,
            held: false,
            needs: false,
            worked: false,
            empty_rounds: 0,
            nudged: None,
            reset: None,
            resume_at: None,
            tries: 0,
            returned: None,
            reopened: false,
            stop: WEEK_STOP,
            full: None,
            week_known: false,
            week_told: None,
            week_asked: false,
            week_left: false,
            week_at: None,
            week_noted: None,
        }
    }
}

impl Auto {
    /// All of it, for the keeper and for the window that comes back.
    pub fn written(&self) -> Value {
        let mut all = json!({"mode": self.mode.key(), "wanted": self.wanted, "agents": self.agents, "floor": self.floor,
            "empty_rounds": self.empty_rounds,
            "hold_compact": self.hold_compact,
            "hold_run": self.hold_run,
            "check": self.check,
            "look_at": self.look_at,
            "looks": self.looks,
            "looked_at": self.looked_at,
            "stays": self.stays,
            "left_open": self.left_open,
            "told_rules": self.told_rules,
            "looking": self.looking,
            "told_compacts": self.told_compacts,
            "told_run": self.told_run,
            "told_work": self.told_work,
            "told_agents": self.told_agents, "told_requests": self.told_requests,
            "told_ask": self.told_ask,
            "later": self.later,
            "present": self.present,
            "prompted": self.prompted,
            "asked_again": self.asked_again,
            "fresh": self.fresh,
            "warned": self.warned,
            "told_filling": self.told_filling,
            "sent_back": self.sent_back,
            "refused": self.refused,
            "compacting": self.compacting,
            "compacted": self.compacted,
            "held": self.held,
            "needs": self.needs,
            "worked": self.worked,
            "reopened": self.reopened,
            "tokens": self.tokens,
            "window": self.window,
            "reset": self.reset,
            "resume_at": self.resume_at,
            "returned": self.returned,
        });
        // One `json!` can't hold more.
        let away = json!({"park": self.park.written(), "pilot_todo": self.pilot_todo, "pilot_taken": self.pilot_taken,
            "told_pilot_2": self.told_pilot, "told_second": self.told_second, "short_rounds": self.short_rounds, "kept_back": self.kept_back, "sent_on": self.sent_on, "meanwhile": self.meanwhile, "rests": self.rests,
            "asking": self.asking, "when_idle": self.when_idle, "tries": self.tries,
            "stop": self.stop, "week_known": self.week_known, "week_told": self.week_told, "week_asked": self.week_asked,
            "week_left": self.week_left, "week_at": self.week_at, "week_noted": self.week_noted});
        if let (Some(all), Value::Object(away)) = (all.as_object_mut(), away) {
            all.extend(away);
        }
        all
    }

    /// What is missing is as in a new conversation.
    pub fn read(v: &Value) -> Auto {
        let on = |key: &str| v[key] == true;
        let small = |key: &str| v[key].as_u64().map(|n| n as u8);
        let texts = |key: &str| {
            v[key].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_owned)).collect::<Vec<_>>()
        };
        Auto {
            mode: v["mode"].as_str().and_then(Mode::read).unwrap_or_default(),
            wanted: v["wanted"].as_u64().unwrap_or(LIMIT),
            agents: on("agents"),
            floor: v["floor"].as_u64().unwrap_or_default(),
            empty_rounds: small("empty_rounds").unwrap_or_default(),
            hold_compact: v["hold_compact"] != false,
            hold_run: v["hold_run"] != false,
            park: Park::read(&v["park"]).unwrap_or_default(),
            kept_back: on("kept_back"),
            sent_on: v["sent_on"].as_u64(),
            meanwhile: v["meanwhile"].as_str().map(str::to_owned),
            rests: on("rests"),
            short_rounds: small("short_rounds").unwrap_or_default(),
            asking: small("asking").unwrap_or_default(),
            when_idle: on("when_idle"),
            check: v["check"].as_u64().unwrap_or(CHECK),
            look_at: v["look_at"].as_u64(),
            looks: v["looks"].as_u64().unwrap_or_default(),
            looked_at: texts("looked_at"),
            stays: texts("stays"),
            left_open: texts("left_open"),
            told_rules: on("told_rules"),
            looking: on("looking"),
            told_compacts: on("told_compacts"),
            told_run: on("told_run"),
            told_work: on("told_work"),
            told_agents: on("told_agents"),
            // Said again to the window each time it looks.
            requests: on("told_requests"),
            told_requests: on("told_requests"),
            told_ask: on("told_ask"),
            pilot_todo: v["pilot_todo"].as_str().unwrap_or_default().to_owned(),
            pilot_taken: on("pilot_taken"),
            told_pilot: on("told_pilot_2"),
            told_second: on("told_second"),
            later: v["later"].as_array().into_iter().flatten().filter_map(|q| q.as_str().map(str::to_owned)).collect(),
            present: on("present"),
            prompted: on("prompted"),
            asked_again: on("asked_again"),
            fresh: on("fresh"),
            warned: on("warned"),
            told_filling: on("told_filling"),
            sent_back: on("sent_back"),
            refused: on("refused"),
            compacting: on("compacting"),
            compacted: on("compacted"),
            held: on("held"),
            needs: on("needs"),
            worked: on("worked"),
            reopened: on("reopened"),
            tokens: v["tokens"].as_u64(),
            window: v["window"].as_u64(),
            reset: v["reset"].as_u64(),
            resume_at: v["resume_at"].as_u64(),
            tries: small("tries").unwrap_or_default(),
            returned: v["returned"]
                .as_array()
                .map(|all| all.iter().filter_map(|t| t.as_str().map(str::to_owned)).collect()),
            stop: v["stop"].as_u64().unwrap_or(WEEK_STOP),
            week_known: on("week_known"),
            week_told: v["week_told"].as_u64(),
            week_asked: on("week_asked"),
            week_left: on("week_left"),
            week_at: v["week_at"].as_u64(),
            week_noted: v["week_noted"].as_u64(),
            ..Auto::default()
        }
    }

    /// What a keeper from before the questions drops from [`Auto::written`]. It hands back untouched what stands beside.
    pub fn beside(&self) -> Value {
        json!({"told_ask": self.told_ask, "later": self.later, "rests": self.rests,
            "when_idle": self.when_idle})
    }

    /// As [`Auto::read`], from all that the keeper hands back.
    pub fn back(about: &Value) -> Auto {
        let mut auto = about["auto"].clone();
        if let (Some(auto), Some(beside)) = (auto.as_object_mut(), about["questions"].as_object()) {
            // Such a keeper does not say that Claude forgot the rule.
            let forgot = about["took_over"] == true || auto.get("fresh") == Some(&Value::Bool(true));
            for (key, value) in beside {
                if !(forgot && key == "told_ask") {
                    auto.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
        }
        Auto::read(&auto)
    }

    pub fn limit(&self) -> u64 {
        self.window.map_or(self.wanted, |w| self.wanted.min(w / 10 * 8))
    }

    /// The owner went back in the conversation: what Claude was told may be gone, and the size is not known.
    pub fn went_back(&mut self) {
        *self = self.again();
    }

    /// What was chosen stays, what happened is forgotten.
    fn again(&self) -> Auto {
        Auto {
            mode: self.mode,
            wanted: self.wanted,
            agents: self.agents,
            requests: self.requests,
            pilot_todo: self.pilot_todo.clone(),
            pilot_taken: self.pilot_taken,
            window: self.window,
            hold_compact: self.hold_compact,
            hold_run: self.hold_run,
            park: self.park,
            check: self.check,
            stop: self.stop,
            ..Auto::default()
        }
    }

    /// How far the limit of the week is. Before every decision, and before the owner's words count.
    pub fn see_week(&mut self, limits: &[Limit]) {
        let now = seconds();
        let week = limits.iter().find(|l| l.name == "seven_day");
        let week = week.and_then(|l| Some((l.used, l.resets.filter(|r| *r > now)?)));
        let on = self.stop > 0 && self.mode != Mode::Off;
        // A little more, as 0.98 times 100 may come out just below 98.
        let week = week.map(|(used, resets)| ((used * 100.0 + 1e-6) as u64, resets));
        self.full = week.filter(|(used, _)| on && *used >= self.stop);
        // Not known before, and that far already: it did not get there in the middle of this work.
        if week.is_some() && !std::mem::replace(&mut self.week_known, true) {
            self.week_asked |= self.full.is_some();
        }
        // The owner allows more than when it stopped.
        if self.full.is_none() && self.week_at.is_some_and(|at| self.stop == 0 || at < self.stop) {
            self.week_at = None;
            self.resume_at = self.resume_at.map(|at| at.min(now));
        }
    }

    /// What is left waits for the next week.
    fn wait_for_week(&mut self, (used, resets): (u64, u64)) -> Option<Step> {
        let at = resets + AFTER_RESET;
        (self.week_left, self.week_at, self.resume_at) = (true, Some(used), Some(at));
        if same_week(self.week_noted.replace(resets), resets) {
            return None;
        }
        let wait = time(Duration::from_secs(at.saturating_sub(seconds())));
        hold(&format!(
            "{WEEK_AT}{used}%. This conversation waits for the reset and then goes on by itself, in {wait}. You can still write to \
             Claude. When it stops is chosen in the settings, under \"Working by itself\"."
        ))
    }

    /// The turn is over and the week too far for more.
    fn week_ends(&mut self, full: (u64, u64), last: &str) -> Option<Step> {
        let (done, waits) = (is_done(last), last.contains(WAITING));
        let runs = self.mode.runs() && self.told_run && !waits;
        // Told how to say that a part waits.
        let asked = std::mem::take(&mut self.week_asked) && waits && same_week(self.week_told, full.1);
        // One that was just compacted catches up then.
        if !done && (self.week_left || self.compacted || runs || asked) {
            return self.wait_for_week(full);
        }
        self.week_over();
        None
    }

    /// Nothing waits for the next week, or no longer.
    pub fn week_over(&mut self) {
        if std::mem::take(&mut self.week_left) || self.week_at.is_some() {
            self.resume_at = None;
        }
        (self.week_at, self.compacted) = (None, false);
    }

    fn over(&self) -> bool {
        self.mode != Mode::Off && self.tokens.is_some_and(|t| t >= self.limit().max(self.floor))
    }

    /// Reads the sizes. Whatever is missing or has another shape is left out.
    pub fn see(&mut self, event: &Event, model: Option<&str>) {
        match event {
            Event::Ask(ask) => self.prompted |= ask.tool == "AskUserQuestion",
            Event::Assistant { raw, blocks, parent: None, .. } => {
                for b in blocks {
                    if let Block::Text(text) = b {
                        // Also in one read from its file.
                        if self.week_left && is_done(text.trim_end().lines().last().unwrap_or_default()) {
                            self.week_over();
                        }
                        self.collect(text);
                    }
                }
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
                self.told_compacts &= !self.mode.compacts();
                self.told_filling = false;
                self.told_run &= !self.mode.runs();
                self.told_pilot &= !self.pilots();
                self.told_second = false;
                self.told_agents &= !self.agents;
                self.told_requests &= !self.requests;
                self.told_ask &= self.mode == Mode::Off;
                self.told_rules = false;
                self.week_told = None;
            }
            Event::RateLimit(v) => {
                self.reset =
                    v["resetsAt"].as_u64().filter(|_| v["status"] == "rejected" && v["isUsingOverage"] != true);
            }
            Event::Unknown(v) if v["type"] == "conversation_reset" => {
                *self = self.again();
            }
            _ => {}
        }
    }

    /// The questions that wait.
    pub fn saved(&self) -> &[String] {
        &self.later
    }

    /// What has Claude ask them now, all together.
    pub fn ask_now(&mut self) -> Option<String> {
        if self.later.is_empty() {
            return None;
        }
        (self.asking, self.kept_back, self.sent_on) = (1, false, None);
        (self.when_idle, self.idle_since) = (false, None);
        let list: Vec<String> = self.later.drain(..).map(|q| format!("- {q}")).collect();
        Some(format!("{TAG} {ASK_NOW}\n{}", list.join("\n")))
    }

    /// The owner has answered one that waits: it leaves the list, and the answer goes to Claude as a message.
    pub fn answer_later(&mut self, question: &str) -> bool {
        let Some(at) = self.later.iter().position(|q| q == question) else { return false };
        self.later.remove(at);
        self.when_idle &= !self.later.is_empty();
        true
    }

    /// They wait until nothing goes on.
    pub fn asks_when_idle(&self) -> bool {
        self.when_idle && !self.later.is_empty()
    }

    /// The owner clicked "Ask me when idle", or took it back.
    pub fn ask_when_idle(&mut self, on: bool) {
        (self.when_idle, self.idle_since) = (on, None);
    }

    /// How long until they are asked, if nothing goes on now. Long enough, so that it is no gap between two steps.
    pub fn idle_left(&mut self, rests: bool) -> Option<Duration> {
        const REST: Duration = Duration::from_secs(10);
        if !rests || !self.asks_when_idle() {
            self.idle_since = None;
            return None;
        }
        Some(REST.saturating_sub(self.idle_since.get_or_insert_with(Instant::now).elapsed()))
    }

    /// Whether a message that waits for an idle Claude has to wait for this one: not for what is meant to stay open.
    pub fn waited_for(&self, task: &Task) -> bool {
        !self.stays.contains(&task.id) && !self.left_open.contains(&task.id)
    }

    /// A server that stays open is nothing to wait for, and while only the turn in the queue is waited for, nothing is done.
    pub fn nothing_works(&self, tasks: &[Task]) -> bool {
        tasks.iter().all(|t| self.stays.contains(&t.id) || t.about.starts_with(crate::turns::WAITING))
    }

    #[cfg(test)]
    pub fn idle_before(&mut self, seconds: u64) {
        self.idle_since = Instant::now().checked_sub(Duration::from_secs(seconds));
    }

    /// Claude was told to ask these. A conversation read from its file collects them all again, also those asked long ago.
    pub fn told(&mut self, text: &str) {
        if let Some((_, list)) = text.split_once(ANSWERS) {
            let heard = |q: &String| {
                list.lines().any(|l| {
                    l.strip_prefix("- ").and_then(|l| l.strip_prefix(q.as_str())).is_some_and(|l| l.starts_with(GIVEN))
                })
            };
            self.later.retain(|q| !heard(q));
            self.when_idle &= !self.later.is_empty();
        }
        if let Some((_, at)) = text.split_once(WEEK_RESETS) {
            let digits: String = at.chars().take_while(char::is_ascii_digit).collect();
            if let Some(resets) = digits.parse::<u64>().ok().filter(|r| seconds() < r.saturating_add(DAY)) {
                (self.week_told, self.week_left) = (Some(resets), true);
                self.resume_at = Some(resets + AFTER_RESET);
            }
        } else if text.contains(WEEK_OVER) {
            self.week_over();
        } else if let Some((_, list)) = text.split_once(ASK_NOW) {
            self.later.retain(|q| !list.lines().any(|l| l.strip_prefix("- ") == Some(q)));
            self.when_idle &= !self.later.is_empty();
        } else if text.contains(PARKED)
            && let Some((_, list)) = text.split_once(KEPT)
        {
            let new = list.lines().filter_map(|l| l.strip_prefix("- ")).filter(|q| !self.later.iter().any(|l| l == q));
            let new: Vec<String> = new.map(str::to_owned).collect();
            self.later.extend(new);
        }
    }

    /// Keeps the questions that can wait.
    fn collect(&mut self, text: &str) {
        if self.mode == Mode::Off {
            return;
        }
        for line in text.lines() {
            let line = line.trim_start_matches(['*', '`', '-', ' ']);
            let Some(question) = line.strip_prefix(LATER) else { continue };
            let question = question.trim_matches(['*', '`', ' ']);
            if !question.is_empty() && !self.later.iter().any(|q| q == question) {
                self.later.push(question.to_owned());
            }
        }
    }

    /// Questions wait for the owner's click, also while they are there.
    fn always(&self) -> bool {
        self.park == Park::Always && self.mode.runs()
    }

    /// The AutoPilot of its project.
    pub fn pilots(&self) -> bool {
        self.mode == Mode::Pilot && !self.pilot_taken
    }

    /// It has the rules of AC-AutoPilot.
    pub fn is_pilot(&self) -> bool {
        self.mode == Mode::Pilot && self.told_pilot
    }

    fn away_now(&self) -> bool {
        self.away.unwrap_or_else(|| claude_link::clock::untouched() >= AWAY)
    }

    /// Questions are not shown now.
    fn parks(&self) -> bool {
        // AC-AutoPilot keeps them as TODOs instead.
        if self.is_pilot() {
            return false;
        }
        self.always() || self.park != Park::Off && self.mode != Mode::Off && self.away_now()
    }

    /// Keeps a question that holds up the work, so that other work can go on. Asked again in the same words it reaches the owner,
    /// unless they want to click for it.
    fn park(&mut self, id: &str, questions: &[String]) -> Option<Step> {
        if !self.parks() || !self.mode.runs() || !self.told_run || self.asking > 0 || self.held || questions.is_empty()
        {
            return None;
        }
        if !self.always() && questions.iter().all(|q| self.later.contains(q)) {
            self.later.retain(|q| !questions.contains(q));
            self.when_idle &= !self.later.is_empty();
            return None;
        }
        for q in questions {
            if !self.later.contains(q) {
                self.later.push(q.clone());
            }
        }
        (self.kept_back, self.prompted, self.sent_on) = (!self.always(), false, Some(seconds()));
        let note = if self.always() {
            "This question waits in the list until you click \"Ask me now\". Claude goes on with other work."
        } else {
            "You are away: this question waits in the list, and Claude goes on with other work."
        };
        let kept: String = questions.iter().map(|q| format!("\n- {q}")).collect();
        Some(Step::Refuse(id.to_owned(), format!("{TAG} {} {PARKED} {}{KEPT}{kept}", self.why(), other_work()), note))
    }

    fn why(&self) -> &'static str {
        if self.always() { "The user answers questions when they are ready for them." } else { "The user is away." }
    }

    /// It has stopped, and goes on with other work once the owner is away, or at once.
    pub fn rests(&self) -> bool {
        self.rests
            && self.park != Park::Off
            && self.mode.runs()
            && !self.held
            && !self.reopened
            && self.resume_at.is_none()
    }

    /// It had stopped before the owner went away: what to say now.
    pub fn owner_left(&mut self) -> Option<String> {
        (self.rests() && self.told_run && self.parks()).then(|| self.send_on())
    }

    fn send_on(&mut self) -> String {
        let short = self.sent_on.is_some_and(|at| seconds().saturating_sub(at) < SHORT);
        self.short_rounds = if short { self.short_rounds + 1 } else { 0 };
        (self.rests, self.sent_on) = (false, Some(seconds()));
        format!("{TAG} {} {OTHER_WORK} {}", self.why(), other_work())
    }

    /// The owner is back at this conversation. `true`: questions waited for that.
    pub fn owner_is_back(&mut self) -> bool {
        let waited = std::mem::take(&mut self.kept_back) && !self.later.is_empty() && !self.always();
        self.present |= waited;
        waited
    }

    /// The owner said something: it may go on by itself again.
    pub fn spoken(&mut self) {
        let now = seconds();
        // What is left still waits, whatever they say meanwhile.
        let pauses = self.full.is_some() || self.week_left && self.resume_at.is_some_and(|at| at > now);
        (self.week_asked, self.week_left) = (pauses, self.week_left && pauses);
        if self.week_at.take().is_some() {
            // The catching up would come too late now.
            self.compacted = false;
        }
        self.present = true;
        (self.kept_back, self.sent_on, self.rests, self.short_rounds) = (false, None, false, 0);
        self.asked_again = false;
        self.held = false;
        self.needs = false;
        self.empty_rounds = 0;
        self.sent_back = false;
        self.refused = false;
        (self.resume_at, self.tries) = (None, 0);
        self.returned = None;
        self.reopened = false;
        (self.look_at, self.looks, self.looking) = (None, 0, false);
    }

    /// How long until it looks after what runs in the background.
    pub fn next_look(&self) -> Option<Duration> {
        let at = self.look_at.filter(|_| self.mode != Mode::Off && self.check > 0)?;
        Some(Duration::from_secs(at.saturating_sub(seconds())))
    }

    /// Nothing was heard of the tasks for long: what to say. One that hangs would else hold up the work for good.
    pub fn look(&mut self, tasks: &[Task]) -> Option<String> {
        self.next_look().filter(Duration::is_zero)?;
        self.look_at = None;
        let now = seconds();
        // That one ends by itself.
        let waits = |t: &&Task| t.about.starts_with(crate::turns::WAITING);
        let list = tasks.iter().filter(|t| !self.stays.contains(&t.id) && !waits(t)).map(|t| {
            let since =
                t.started.map(|s| format!(" (runs for {})", time(Duration::from_secs(now.saturating_sub(s / 1000)))));
            format!("- {}{}", t.about, since.unwrap_or_default())
        });
        let list: Vec<String> = list.collect();
        if list.is_empty() {
            return None;
        }
        self.looks += 1;
        self.looking = true;
        Some(format!(
            "{TAG} Health check: no news for a while, and this still runs in the background:\n{}\n{LOOK}",
            list.join("\n")
        ))
    }

    /// The turn is over and nothing follows by itself: when to look after the tasks.
    fn plan_look(&mut self, text: &str, tasks: &[Task], waits: bool) {
        let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
        // Also without a look: Claude says so when it leaves something running.
        if text.trim_end().lines().rev().take(2).any(|l| l.contains(STAYS)) {
            self.stays.clone_from(&ids);
        }
        self.left_open = match text.trim_end().lines().last() {
            Some(last) if last.contains(DONE) => ids.clone(),
            _ => Vec::new(),
        };
        if ids != self.looked_at {
            self.looks = 0;
        }
        let wanted = waits && !self.held && self.mode != Mode::Off && self.check > 0;
        let minutes = (self.check * (self.looks + 1)).min(self.check.max(LONGEST_CHECK));
        self.look_at = (wanted && ids.iter().any(|id| !self.stays.contains(id))).then(|| seconds() + minutes * 60);
        self.looked_at = ids;
    }

    /// Only the owner can move it on, though no question of Claude is open.
    pub fn needs(&self) -> bool {
        self.needs && self.resume_at.is_none()
    }

    /// How long until it goes on after the reset of the usage limit.
    pub fn waits(&self) -> Option<Duration> {
        let at = self.resume_at.filter(|_| self.mode != Mode::Off)?;
        Some(Duration::from_secs(at.saturating_sub(seconds())))
    }

    /// The usage limit has reset: what to say.
    pub fn after_reset(&mut self, tasks: &[Task]) -> Option<String> {
        self.waits().filter(Duration::is_zero)?;
        if let Some(full) = self.full {
            // The 5-hour limit has reset, but not that of the week.
            self.wait_for_week(full);
            return None;
        }
        let week = std::mem::take(&mut self.week_left);
        (self.resume_at, self.held, self.week_at) = (None, false, None);
        self.reopened &= !week;
        let caught_up = std::mem::take(&mut self.compacted);
        if if self.mode.runs() { self.hold_run } else { self.hold_compact } {
            // Hours may have passed since the owner wrote.
            self.present = false;
            self.returned = Some(tasks.iter().map(|t| t.id.clone()).collect());
        }
        let then = if self.mode.runs() { THEN_RUN } else { "Finish it, then end your turn and wait for the user." };
        let why = if week { WEEK_OVER } else { RESET };
        let catch_up = if caught_up { format!(" {CATCH_UP}") } else { String::new() };
        Some(self.with_news(&format!("{why}{catch_up} {then}")))
    }

    /// It would keep working, but stands still until the owner says something or clicks Continue.
    pub fn stands(&self) -> bool {
        self.mode.runs() && (self.reopened || self.held) && self.resume_at.is_none()
    }

    /// The owner clicked Continue.
    pub fn go_on(&mut self) -> String {
        self.spoken();
        self.with_news(REOPENED)
    }

    /// The app itself was the reason that it stands.
    pub fn went_over(&mut self) -> String {
        self.spoken();
        self.with_news(WENT_OVER)
    }

    fn with_news(&mut self, text: &str) -> String {
        format!("{TAG} {text}{}", self.news().map(|n| format!("\n\n{n}")).unwrap_or_default())
    }

    /// What was switched on or off since Claude last heard of it.
    pub fn news(&mut self) -> Option<String> {
        let run = self.mode.runs();
        let mut news = Vec::new();
        let compacts = self.mode.compacts();
        // Not at once: behind a first message it made a small model forget half of the question. But soon: rules like "one task
        // per session" stop the work long before the context is full.
        let matters = self.tokens.is_some();
        if compacts != self.told_compacts && (matters || !compacts) {
            self.told_compacts = compacts;
            news.push(if compacts { COMPACTS } else { COMPACTS_OFF }.to_owned());
        }
        // A conversation that was told the rules without the TODOs hears them again.
        let old = run && !self.told_work;
        self.told_work = run;
        if std::mem::replace(&mut self.told_run, run) != run || old {
            news.push(if run { run_rules(&self.pilot_todo) } else { RUN_OFF.to_owned() });
        }
        // Not with the first message either. A reply that asks in its text is sent back anyway.
        let ask = self.mode != Mode::Off;
        if ask != self.told_ask && (run || !ask || (self.fresh || self.tokens.is_some()) && !self.warned) {
            self.told_ask = ask;
            news.push(if ask { ASK } else { ASK_OFF }.to_owned());
        }
        // With the same timing as the rule above.
        let rules = self.mode != Mode::Off;
        if rules != self.told_rules && (run || !rules || (self.fresh || self.tokens.is_some()) && !self.warned) {
            self.told_rules = rules;
            if rules {
                news.push(MODE_RULES.to_owned());
            }
        }
        // Behind the rules it changes.
        let pilot = self.pilots();
        if std::mem::replace(&mut self.told_pilot, pilot) != pilot {
            news.push(if pilot { PILOT.replace("{todo}", &self.pilot_todo) } else { PILOT_OFF.to_owned() });
        }
        let second = self.mode == Mode::Pilot && self.pilot_taken;
        if std::mem::replace(&mut self.told_second, second) != second && second {
            news.push(PILOT_TAKEN.to_owned());
        }
        if std::mem::replace(&mut self.told_agents, self.agents) != self.agents {
            news.push(if self.agents { AGENTS } else { AGENTS_OFF }.to_owned());
        }
        if std::mem::replace(&mut self.told_requests, self.requests) != self.requests {
            news.push(if self.requests { REQUESTS } else { REQUESTS_OFF }.to_owned());
        }
        (!news.is_empty()).then(|| format!("{TAG} {}", news.join("\n\n")))
    }

    pub fn step(&mut self, moment: &Moment, tasks: &[Task], plan_used_up: bool) -> Option<Step> {
        match moment {
            Moment::Other => None,
            Moment::Tool => {
                self.worked = true;
                if let Some((used, resets)) = self.full.filter(|_| !self.held) {
                    if !same_week(self.week_told.replace(resets), resets) {
                        if self.week_asked {
                            return say(&format!("{WEEK_AT}{used}%. {WEEK_ASKED}"));
                        }
                        self.week_left = true;
                        return say(&format!(
                            "{WEEK_AT}{used}%. {WEEK_STOPS}\nThe reset is in {}. {WEEK_RESETS}{resets}.",
                            time(Duration::from_secs(resets.saturating_sub(seconds())))
                        ));
                    }
                    // To compact now would only use up more.
                    return self.news().map(Step::Say);
                }
                if self.over() && !self.warned && !self.held {
                    self.warned = true;
                    // It says so too, and "never stop" right behind "end your turn" would confuse.
                    self.told_filling = true;
                    self.told_compacts |= self.mode.compacts();
                    return say(WARN);
                }
                if let Some(news) = self.news() {
                    return Some(Step::Say(news));
                }
                let near = self.limit().max(self.floor) / 10 * 7;
                if self.mode.compacts() && !self.told_filling && self.tokens.is_some_and(|t| t >= near) {
                    self.told_filling = true;
                    return say(FILLING);
                }
                None
            }
            Moment::Asking(id, questions) => {
                if self.is_pilot() && !self.asks && !self.held && !plan_used_up {
                    let note = "Claude had a question. AC-AutoPilot has it kept as a TODO.";
                    return Some(Step::Refuse(id.clone(), format!("{TAG} {PILOT_ASKED}"), note));
                }
                if plan_used_up {
                    return None;
                }
                self.park(id, questions)
            }
            Moment::Permission(id) => {
                if !self.is_pilot() || self.held || !self.away_now() {
                    return None;
                }
                let note =
                    "Claude asked to be allowed something while you were away. AC-AutoPilot has it kept as a TODO.";
                Some(Step::Refuse(id.clone(), format!("{TAG} {PILOT_REFUSED}"), note))
            }
            Moment::Stopping(id, questions) => {
                // With the plan used up there is a reason to stop.
                if !self.mode.compacts() || self.held || plan_used_up {
                    return None;
                }
                if self.refused {
                    if self.is_pilot() && !self.asks {
                        return Some(Step::Refuse(id.clone(), format!("{TAG} {PILOT_ASKED}"), "Claude asked again."));
                    }
                    return self.park(id, questions);
                }
                (self.refused, self.prompted) = (true, false);
                let note = "Claude asked whether to stop or go on in another session. It was told to go on here.";
                Some(Step::Refuse(id.clone(), format!("{TAG} {NO_STOP}"), note))
            }
            Moment::Broken | Moment::Failed => {
                self.asks = false;
                (self.look_at, self.looking, self.rests) = (None, false, false);
                (self.warned, self.compacting, self.compacted, self.held) = (false, false, false, true);
                // The owner knows of a turn they stopped.
                self.needs = *moment == Moment::Failed;
                let now = seconds();
                let reset = self.reset.filter(|_| *moment == Moment::Failed && self.mode != Mode::Off);
                if *moment == Moment::Broken {
                    self.week_over();
                } else if let Some(full) = self.full
                    && (self.week_left || reset.is_some_and(|r| same_week(Some(r), full.1)))
                {
                    self.tries = 0;
                    return self.wait_for_week(full);
                }
                if let Some(reset) = reset.filter(|r| (now..now + FARTHEST_RESET).contains(r)) {
                    self.tries = 0;
                    self.resume_at = Some(reset + AFTER_RESET);
                    let wait = time(Duration::from_secs(reset + AFTER_RESET - now));
                    return hold(&format!("It goes on by itself once the usage limit has reset, in {wait}."));
                }
                let again = TRY_AGAIN.get(usize::from(self.tries));
                if let Some(pause) = again.filter(|_| reset.is_some_and(|r| (r..r + STILL_HOLDS).contains(&now))) {
                    self.tries += 1;
                    self.resume_at = Some(now + pause);
                    return hold(&format!("The usage limit still holds. It is tried again in {pause} seconds."));
                }
                None
            }
            Moment::Ended(text) => {
                self.tries = 0;
                let looked = std::mem::take(&mut self.looking);
                let plan_used_up = plan_used_up || self.full.is_some();
                let step = self.ended(text, tasks, plan_used_up, looked);
                self.asks = false;
                self.plan_look(text, tasks, step.is_none() && !plan_used_up);
                step
            }
        }
    }

    fn ended(&mut self, text: &str, tasks: &[Task], plan_used_up: bool, looked: bool) -> Option<Step> {
        (self.warned, self.refused) = (false, false);
        self.needs = needs_in_text(text);
        let worked = std::mem::take(&mut self.worked);
        let asked = std::mem::take(&mut self.compacting);
        let prompted = std::mem::take(&mut self.prompted);
        self.asking = if prompted { 0 } else { self.asking.saturating_sub(1) };
        let last = text.trim_end().lines().last().unwrap_or_default();
        if !self.held {
            if let Some(full) = self.full {
                self.rests = self.mode.runs() && self.told_run && (last.contains(DONE) || last.contains(WAITING));
                return self.week_ends(full, last);
            }
            // The week has started again while it came to its end, or the owner allows more now.
            if is_done(last) {
                self.week_left = false;
            } else if self.week_left && self.mode != Mode::Off {
                self.resume_at.get_or_insert(seconds() + AFTER_RESET);
                return None;
            }
        }
        self.week_asked = false;
        if std::mem::take(&mut self.compacted) {
            let then = match self.mode {
                Mode::Off => return None,
                Mode::Compact => THEN_WAIT,
                Mode::Run | Mode::Pilot => THEN_RUN,
            };
            let news = self.news().map(|n| format!("\n\n{n}")).unwrap_or_default();
            let compacts = if self.mode.compacts() { format!("\n\n{COMPACTS}") } else { String::new() };
            self.told_compacts = self.mode.compacts();
            return say(&format!("{CATCH_UP} {then}{compacts}{news}"));
        }
        if asked {
            self.held = true;
            return hold("The conversation was not compacted. It is tried again after your next message.");
        }
        if self.held {
            return None;
        }
        // It waits for its turn, and the owner wants that time used.
        let turn = tasks.iter().find(|t| t.about.starts_with(crate::turns::MEANWHILE));
        let nothing = last.contains(NOTHING);
        let stops = last.contains(DONE) || last.contains(WAITING) || turn.is_some() && nothing;
        let alone = self.mode.runs() && self.told_run;
        self.rests = alone && stops && !nothing;
        let asked_again = std::mem::take(&mut self.asked_again);
        if self.mode != Mode::Off && !plan_used_up {
            if !prompted && !asked_again && asks_in_text(text) {
                self.asked_again = true;
                return say(if self.is_pilot() { PILOT_NOT_IN_TEXT } else { NOT_IN_TEXT });
            }
            // Once for each wait. At the limit it compacts first.
            if let Some(turn) = turn.filter(|t| alone && !nothing && !looked && self.meanwhile.as_ref() != Some(&t.id))
                && !self.over()
            {
                self.meanwhile = Some(turn.id.clone());
                (self.rests, self.sent_on) = (false, Some(seconds()));
                return say(&format!("{MEANWHILE} {}", while_waiting()));
            }
            let away = self.parks();
            let parks = away && !self.later.is_empty();
            if away {
                let always = self.always();
                self.kept_back |= parks && !always;
                // A server that stays open is nothing to wait for.
                let stays = looked && last.contains(STAYS);
                let runs = self.timed || !stays && tasks.iter().any(|t| !self.stays.contains(&t.id));
                let ends = stops || stays || !alone;
                let long = |at: u64| seconds().saturating_sub(at) >= SHORT;
                let again = |at: u64| worked && !looked && (long(at) || always && self.short_rounds < SHORT_ROUNDS);
                if self.over() {
                    // Compacted first: it goes on from there.
                } else if alone && ends && !nothing && self.sent_on.is_none_or(again) {
                    return Some(Step::Say(self.send_on()));
                } else if parks && ends && always {
                    // Nothing is left: the sign on the tab calls the owner, the click is theirs.
                    self.needs |= !runs;
                } else if parks && ends && !runs {
                    return self.ask_now().map(Step::Say);
                }
                self.rests = false;
            } else {
                self.sent_on = None;
            }
            // While it works alone the owner may be away, and a question would hold all of it up.
            let time = stops
                || if self.mode.runs() {
                    !self.told_run || self.present
                } else {
                    let since = |r: &Vec<String>| tasks.iter().any(|t| !r.contains(&t.id));
                    !self.returned.as_ref().is_some_and(since)
                };
            let time = time && !parks && !self.is_pilot();
            if time {
                self.returned = None;
            }
            if time
                && !self.when_idle
                && let Some(text) = self.ask_now()
            {
                return Some(Step::Say(text));
            }
        }
        if self.over() {
            self.compacting = true;
            return Some(Step::Compact);
        }
        let again = std::mem::take(&mut self.sent_back);
        if self.mode == Mode::Compact && !again && !plan_used_up && asks_for_new_session(text) {
            self.sent_back = true;
            return say(NOT_NEEDED);
        }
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
        if !self.mode.runs() || !self.told_run || stops {
            return None;
        }
        if !tasks.is_empty() {
            return if worked && !looked { say(GO_ON_TASKS) } else { None };
        }
        self.present = false;
        self.empty_rounds = if worked { 0 } else { self.empty_rounds + 1 };
        if self.empty_rounds >= EMPTY_ROUNDS {
            (self.held, self.needs) = (true, true);
            return hold(
                "Auto-Run paused: Claude did nothing three times in a row. Your next message starts it again.",
            );
        }
        if self.is_pilot() {
            return say(PILOT_GO_ON);
        }
        say(&format!("{GO_ON} {}", ends()))
    }
}

/// The last line says that the work is done or waits for the owner.
pub fn has_stopped(text: &str) -> bool {
    text.trim_end().lines().last().is_some_and(|l| l.contains(DONE) || l.contains(WAITING))
}

/// This last line says so. "I haven't ended with AUTO-RUN DONE, since three files are left" (Haiku) does not.
fn is_done(last: &str) -> bool {
    last.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with(DONE)
}

fn say(text: &str) -> Option<Step> {
    Some(Step::Say(format!("{TAG} {text}")))
}

/// "This window is full. Open a new session and say continue."
pub fn asks_for_new_session(text: &str) -> bool {
    const SAY: [&str; 7] = ["say", "type", "send", "write", "with", "then", "and"];
    // "and continue with the tests" is work; `say "continue" in the new window` is a request.
    const GOES_ON: [&str; 10] = ["on", "the", "to", "with", "in", "by", "using", "working", "until", "where"];
    let text = text.to_lowercase();
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
    };
    let asked = text.match_indices("continue").any(|(at, word)| {
        let (before, after) = (&text[..at], &text[at + word.len()..]);
        let next = after.strip_prefix(' ').and_then(|a| a.split(|c: char| !c.is_alphanumeric()).next());
        let before =
            before.lines().last().and_then(|l| l.split(|c: char| !c.is_alphanumeric()).rfind(|w| !w.is_empty()));
        !after.starts_with(char::is_alphanumeric)
            && before.is_some_and(|w| SAY.contains(&w))
            && !next.is_some_and(|w| GOES_ON.contains(&w))
    });
    let talk = |w: &str| ["session", "window", "chat", "conversation"].contains(&w);
    let new = || words(&text).windows(2).any(|w| ["new", "fresh", "next"].contains(&w[0].as_str()) && talk(&w[1]));
    let full = || {
        text.split(['.', '\n']).map(words).any(|s| {
            let room = s.iter().position(|w| talk(w) || w == "context");
            room.is_some_and(|i| s[i + 1..].iter().take(7).any(|w| w == "full"))
        })
    };
    asked && (text.contains("/clear") || new() || full())
}

/// "Phase 2 is done. What next? Wrap up (Recommended)": one of the questions, or the option it recommends, is about stopping or
/// another session. In the text of a question only what it asks counts: "A new session there used the tool. Add the hook?" is about
/// the hook. The small text of an option does not count. Of 241 real questions of the owner 11 were closed before, 10 of them
/// about the work; now it is the one that is about stopping.
pub fn offers_to_stop(input: &Value) -> bool {
    // `all`: what is said beside the question counts too.
    let stops = |text: &str, all: bool| {
        let text = text.to_lowercase();
        let asked = if all { text.clone() } else { asked_in(&text) };
        let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let talk = |w: &str| ["session", "window", "chat", "conversation"].contains(&w);
        let pair = |w: &[&str]| {
            ["wrap", "wrapped", "wrapping"].contains(&w[0]) && w[1] == "up"
                || ["new", "fresh", "next", "another"].contains(&w[0]) && talk(w[1])
        };
        let full = |(i, w): (usize, &&str)| {
            let near = |n: usize| &words[i + 1..words.len().min(i + 1 + n)];
            let ends = |w: &&str| ["full", "limit", "filling", "left", "almost", "nearly"].contains(w);
            *w == "context" && near(6).iter().any(ends) || talk(w) && near(3).contains(&"full")
        };
        let asked_words: Vec<&str> = asked.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        // "This window is full. How should we go on?": the reason stands before the question.
        asked.contains("/clear") || asked_words.windows(2).any(pair) || words.iter().enumerate().any(full)
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    input["questions"].as_array().into_iter().flatten().any(|q| {
        let options = q["options"].as_array().map(Vec::as_slice).unwrap_or_default();
        let advised = |o: &&Value| text(&o["label"]).to_lowercase().contains("(recommended)");
        let first = options.iter().find(advised).or(options.first());
        stops(&text(&q["question"]), false) || first.is_some_and(|o| stops(&text(&o["label"]), true))
    })
}

/// The sentences that end with a question mark, without what they quote.
fn asked_in(text: &str) -> String {
    let straight = text.replace(['\u{201c}', '\u{201d}'], "\"");
    // With an odd number of quotes the last one closes nothing.
    let parts: Vec<&str> = straight.split('"').collect();
    let quoted = |n: usize| n % 2 == 1 && n + 1 < parts.len();
    let plain: Vec<&str> = parts.iter().enumerate().map(|(n, p)| if quoted(n) { " " } else { *p }).collect();
    plain.concat().split_inclusive(['.', '!', '?', '\n']).filter(|s| s.ends_with('?')).collect()
}

/// A line that Claude writes for the app: how its work stands, or a question for later.
pub fn is_for_app(line: &str) -> bool {
    let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    line.starts_with("AUTO-RUN ") || line.starts_with(LATER)
}

/// The end of the reply, or a point of a list in it, is a question. Code and what waits for later do not count.
pub fn asks_in_text(text: &str) -> bool {
    let mut code = false;
    let lines = text.lines().map(str::trim).filter(|l| {
        let fence = l.starts_with("```");
        code ^= fence;
        !code && !fence && !l.contains(LATER) && !l.contains("AUTO-RUN ")
    });
    let lines: Vec<&str> = lines.collect();
    let asks = |l: &str| {
        let plain: String = l.split('`').step_by(2).collect();
        plain.split_whitespace().any(|w| w.trim_end_matches(['*', '_', ')', '"', '”', '’']).ends_with('?'))
    };
    let point = |l: &str| {
        let number = l.trim_start_matches(|c: char| c.is_ascii_digit());
        l.starts_with("- ") || l.starts_with("* ") || number.len() < l.len() && number.starts_with(['.', ')'])
    };
    let ends = |l: &str| l.trim_end_matches(['*', '_', ')', '"', '”', '’']).ends_with('?');
    let end = lines.iter().rev().skip_while(|l| l.is_empty()).take_while(|l| !l.is_empty());
    end.into_iter().any(|l| asks(l)) || lines.iter().any(|l| point(l) && ends(l))
}

/// Its end says that it waits for the owner. Only for the sign on the tab: these words are too often about something else to send
/// Claude back for them (of 6,752 replies 41 had such words, and in about half of those the work really stood still).
pub fn needs_in_text(text: &str) -> bool {
    const SAY: [&str; 9] = [
        "say when",
        "say the word",
        "i'm waiting for your",
        "i am waiting for your",
        "still waiting for your",
        "i still need your",
        "i'll wait for your",
        "i will wait for your",
        "holding. waiting for your",
    ];
    let lines = || text.trim_end().lines().rev().map(str::trim);
    let last = lines().next().unwrap_or_default();
    if last.contains(WAITING) || last.contains(DONE) {
        return last.contains(WAITING);
    }
    let end = lines().skip_while(|l| l.is_empty() || l.contains(LATER)).take_while(|l| !l.is_empty());
    let end = end.collect::<Vec<_>>().join("\n").to_lowercase().replace('’', "'");
    SAY.iter().any(|s| end.contains(s))
}

fn hold(why: &str) -> Option<Step> {
    Some(Step::Hold(why.to_owned()))
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// 2 h 5 min, or 3 d 4 h
pub fn time(t: Duration) -> String {
    let minutes = t.as_secs().div_ceil(60);
    match minutes / 60 {
        0 => format!("{minutes} min"),
        hours @ 1..48 => format!("{hours} h {} min", minutes % 60),
        hours => format!("{} d {} h", hours / 24, hours % 24),
    }
}

/// Claude may tell the same reset a little differently each time.
fn same_week(one: Option<u64>, other: u64) -> bool {
    one.is_some_and(|one| one.abs_diff(other) < 3600)
}

fn ends() -> String {
    format!(
        "If all the work is done, end your reply with the line {DONE}. If nothing can go on without the user, ask them with \
        AskUserQuestion, or end your reply with the line {WAITING}."
    )
}

/// Where other work is found, without getting in the way of another Claude.
const FROM: &str = "from what the user asked for, the handoff notes or the project's TODO list. If other Claudes work on this project too \
    and share a notes file, read it first, take nothing that one of them works on, and write down there what you take. The project's rules \
    hold as before, also for what needs the user's yes.";

/// What a Claude does that waits for its turn to test.
pub fn while_waiting() -> String {
    format!(
        "Take other open work now that needs no test, no big build and no answer: {FROM} Leave alone what the waiting test is to check, and \
         keep the project in a state that builds: when it is your turn, the test comes first. So work in small steps, with no long command in \
         the foreground, or you miss the turn. If there is no such work, or the user told you to stop, wait or do only this, end your \
         reply with the line {NOTHING}: the waiting command wakes you."
    )
}

fn other_work() -> String {
    format!(
        "Take other open work now that needs no answer: {FROM} If there is none, or the user told you to stop or wait, end \
        your reply with the line {DONE}, {NOTHING}, or {WAITING}, {NOTHING} if something waits for the user."
    )
}

/// Each question on one line, with what can be chosen: the list is all that is left of it.
fn questions(input: &Value) -> Vec<String> {
    let line = |v: &Value| v.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let one = |q: &Value| {
        let text = line(&q["question"]);
        let options = q["options"].as_array().into_iter().flatten().map(|o| {
            let (label, about) = (line(&o["label"]), line(&o["description"]));
            if about.is_empty() { label } else { format!("{label}: {about}") }
        });
        let options: Vec<String> = options.filter(|o| !o.is_empty()).collect();
        if text.is_empty() || options.is_empty() {
            return text;
        }
        let mark = if q["multiSelect"] == true { ANY } else { ONE };
        format!("{text}{mark}{})", options.join(" | "))
    };
    input["questions"].as_array().into_iter().flatten().map(one).filter(|q| !q.is_empty()).collect()
}

/// What stands between a saved question and its choices: one of them, or any number.
const ONE: &str = " (Options: ";
const ANY: &str = " (Choose any: ";

/// A saved question without its choices.
fn head(saved: &str) -> &str {
    saved.split(ONE).next().unwrap_or(saved).split(ANY).next().unwrap_or(saved).trim()
}

/// A saved question as AskUserQuestion has it, to be shown and answered as one.
pub fn form(saved: &str) -> Value {
    let many = saved.contains(ANY);
    let rest = saved.split_once(if many { ANY } else { ONE }).and_then(|r| r.1.trim_end().strip_suffix(')'));
    let options: Vec<Value> = rest
        .into_iter()
        .flat_map(|r| r.split(" | "))
        .map(|o| {
            let (label, about) = o.split_once(": ").map_or((o, None), |(l, a)| (l, Some(a)));
            json!({"label": label.trim(), "description": about})
        })
        .collect();
    json!({"question": if options.is_empty() { saved } else { head(saved) }, "options": options, "multiSelect": many})
}

fn run_rules(todo: &str) -> String {
    format!("{RUN}\n- {}", ends()).replace("{todo}", todo)
}

/// What the chat shows for a `/compact` without words of the owner: it does not go alone.
pub const COMPACTED: &str = "/compact (with the AC instructions)";

/// `/compact` with what the owner wrote behind it, and what makes a good summary.
pub fn compact(own: &str) -> String {
    // The words the chat showed, sent once more, are none of the owner's.
    let own = own.trim();
    let own = if COMPACTED.ends_with(own) && own.starts_with('(') { "" } else { own };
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

    /// It has heard how to ask.
    pub fn knows_how_to_ask(mut self) -> Auto {
        self.told_ask = true;
        self
    }

    /// The limit has reset.
    pub fn later(&mut self) {
        self.resume_at = self.resume_at.map(|_| seconds());
    }

    /// So long ago it was sent to other work.
    pub fn sent_on_before(&mut self, seconds: u64) {
        self.sent_on = self.sent_on.map(|at| at - seconds);
    }

    /// The time until the next look is over.
    pub fn quiet(&mut self) {
        self.look_at = self.look_at.map(|_| seconds());
    }

    pub fn room(&mut self, usage: serde_json::Value) {
        self.see(&Event::parse(&serde_json::json!({"type": "result", "modelUsage": usage}).to_string()), Some("m"));
    }
}
