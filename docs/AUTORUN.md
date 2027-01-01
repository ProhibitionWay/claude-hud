# Auto modes

Asked for by OmicronVega69420 (2026-12-23): what their Auto-Run scripts do for the terminal, inside the app. Built in three steps, each on
its own branch. Code: `crates/claude-hud/src/autorun.rs` decides, `Chat::steer` asks it after every event, `App::event` and
`Parked::apply` send what it says.

## Decided (OmicronVega69420, 2026-12-23)

- New conversations start in **AC-SingleTask**, for everyone. The limit is 400k tokens unless the settings say
  otherwise (owner, 2026-12-23): the app's defaults, then the project. Since v0.22.0 the mode and "Get it done" too
  (`Choices::tune`), and nothing of it is per conversation. A project's mode and "Get it done" are buttons at the message field
  (`App::by_itself`), no longer on its settings page; the defaults for all projects stay in the settings. A model with less room lowers it to 80% of what it has.
- "Get it done" (many helper agents) is off at the start, on until switched off.
- Auto-Run works from the handoff notes, else it asks. It asks for help when the same test fails twice or something major blocks it;
  otherwise it keeps working. Signs: phone, taskbar, sound.
- After the 5-hour reset only Auto-Run and unfinished conversations start again. X asks first if something works. After a start of the
  app, Auto-Run conversations wait for a click on Continue.
- A tab is amber ("Needs you") only when nothing goes on without the owner: an open question, a last line AUTO-RUN WAITING or words like
  "say when" with nothing running in the background, or an error that stopped it for good (`Chat::needs_owner`, `needs_in_text`).

## Answers on the card (OmicronVega69420, 2026-12-31)

What is answered on the "Ask me now" card becomes a "When idle" message (`App::answer_later`, it starts with `ANSWERS`), the
first of those that wait (owner, 2026-12-31); more answers go into the one that still waits. So a chat that keeps working by itself gets them when it stops, not in between.

## All three modes (OmicronVega69420, 2026-12-31)

`MODE_RULES` in `autorun.rs`: a step that failed more than twice in the same way is put on hold and asked about; a reply that leaves
only jobs it does not wait for ends with STAYS OPEN. "When idle" messages do not wait for those, nor for what still runs after
AUTO-RUN DONE (`Chat::free_for_message`). With the modes off Claude is told none of this.

## AC-AutoPilot (OmicronVega69420, 2026-12-31)

`Mode::Pilot`, AC-AutoRun with rules of its own (`PILOT` in `autorun.rs`). Claude does the version control, not the app.

- Tasks: the chat's, the handoff notes', then the TODO list. It ends only when all are done or wait for the owner.
- Each task has its own branch (hg: a bookmark), started from the base: the branch that was checked out when it began. Finished and
  checked, Claude merges it into the base itself; no other branch is touched (owner, 2026-12-31).
- No question is shown: it becomes a TODO under "AC-AutoPilot Questions", added without asking. A task that can't go on is
  committed and pushed on its branch with the TODO's code, and Claude goes back to where it started. Answered in the chat, it resumes.
- Its TODO names the branch (`"branch"`), and the list writes under it how to finish there. "Do" at a TODO lets Claude
  ask with AC-AutoPilot on, until that turn ends (`Auto::asks`).
- A permission or a plan is refused and kept the same way, only while the owner is away. While there, it is shown.
- One per folder: the other chats of the project work as AC-AutoRun (`App::one_pilot`). It switches no branch over changes not its own.
- The old-TODO reminder at the end of a turn is off. Chosen at the PC only, not from the phone.
- Not seen with a real Claude: branches, the push and the resume rest on the told rules.

## "Off" is no choice any more (OmicronVega69420, 2027-01-01)

The owner picks one of the three AC modes (`Mode::CHOICES`). `Mode::Off` stays in the code for a conversation that does a task of somebody else
(`Choices::for_another`): "in every mode but Off" below means there. A project that had chosen Off gets the default.

## "AC-AutoRun" is called "AC-AutoTODOs" (OmicronVega69420, 2027-01-01)
The name on screen only: the mode is still `Mode::Run` with the key `run`, and older parts below use the old name.

## AC-AutoTODOs works through the TODOs (OmicronVega69420, 2027-01-01)
- Order: what the user asked for, the handoff notes, then every TODO that waits for nobody (stale ones too), one by one.
- One that needs an answer gets "waiting", so it is not taken again. `AUTO-RUN DONE` comes when nothing can go on without the user.
- The TODO command is filled in as for AC-AutoPilot. A conversation told the older rules hears the new ones with its next message.

## Steps

1. **Built, in `main` since v0.21.0:** the limit, AC-SingleTask, AC-AutoRun, "Get it done".
2. Auto-Run and Auto-Restart, in which a fresh conversation took over at the limit (v0.23.0 to v0.48.2). **Removed 2026-12-24**
   (OmicronVega69420): the modes that compact do the same without losing the thread. Settings that name them count as
   AC-AutoRun and AC-SingleTask (`Mode::read`). `Order::Restart` in `claude-link/src/keeper.rs` is left from it, unused.
3. **Built, in `main` since v0.23.0:**
   - Mode, "Get it done" and the limit come from the settings of the project (owner, 2026-12-23), so `auto.json` was left out in the merge.
   - An Auto-Run conversation that is opened again, was stopped or paused shows **Continue** next to Send and does nothing before.
   - A conversation the usage limit stopped goes on 10 seconds after the reset (a minute until v0.72.0), in every mode but Off. If the limit
     still holds then, it is tried again after 30 s, 1, 2, 4 and 5 min (`TRY_AGAIN`). Finished ones, and Auto-Run ones that wait for an answer, do not go on. A reset more than 6 hours away is left to the owner, but for that of the week see "The weekly limit" below.
   - The tab: a yellow ring until the reset; its hover text names the mode, how full it is, or what it waits for.
   - The cross of the app: since `docs/KEEPER.md` the conversations go on without the window (a setting), so it asks only if a `!command` runs.

## Good to know



- The two modes that compact tell Claude so: from the first reply on, at 70% and after each compaction (`COMPACTS`, `FILLING`).
  Not with the first message: Haiku then forgot half of a question in two parts, and every reopened conversation showed the note.
  In the terminal version Claude did not know it, followed project rules to wrap up at a context limit, and asked for a new session at 376k
  to 392k of 400k. In AC-SingleTask a reply that still asks for one goes back once per turn (`asks_for_new_session`, compared
  with the terminal's pattern on 6,400 real replies: 56 of its 57 hits, none more).

- The same offer as a question (OmicronVega69420, 2026-12-23: it stops ProhibitionWay's work too): "Phase 2 is done. What next? Wrap up
  (Recommended)". In the two modes that compact the app answers the first one of a turn itself (`offers_to_stop`, `NO_STOP`,
  `Step::Refuse`) and leaves a note in the chat; asked again it reaches the owner, so no real question is lost. Not with the plan used up
  (95%). In the question only the sentences with a question mark count, without quotes and no descriptions of options (v0.48.1: 10 of the 11 closed of the owner's 241 were about the work). Project rules such as "one task per session, suggest `/clear`" cause it: `COMPACTS` names them.
  English only; in other languages just the told rule helps. The answer to the question only says that it was closed (`CLOSED`); why comes
  as a message with it: Claude took no orders from the result of a tool (Haiku, 2 of 8 runs still stopped; as a message 0 of 12).

- Questions (OmicronVega69420, 2026-12-23), in every mode but Off: Claude is told to ask with `AskUserQuestion` (`ASK`), and a reply that
  asks in its text goes back once (`asks_in_text`). A question that can wait is a line `ASK LATER: <question>`. The app keeps these
  lines (`Auto::later`), also over a compaction and a takeover, and has them asked together (`ASK_NOW`): at the end of the turn; in the modes
  that keep working at the end of the work, when it waits, or after the owner has said something.
  After a reset of the usage limit they wait longer (2026-12-24): there the owner counts as away, and AC-SingleTask asks only once
  no command that Claude started since still runs (`Auto::returned`). Each can be switched off in the settings, under WORKING BY ITSELF. Urgent questions always come at once, unless parked (below).
  A conversation read from its file (opened again, also as admin) collects its old lines anew: those in an `ASK_NOW` message were asked and
  are dropped (`Auto::told`).
- Parked questions (OmicronVega69420, 2026-12-25: four conversations stood still at a question for up to 7 hours one night). A setting,
  **off at first**: "Park questions": Off, While away, Always. Away: nobody touched the PC for 10 minutes (`clock::untouched`).
  - Always (OmicronVega69420, same day: "I'll click the button to answer questions when I'm ready"): in AC-AutoRun all of this also
    with the owner there, and no question opens by itself (`Auto::always`), not even the same one again or with nothing left:
    then the tab is amber. Stops within 2 minutes are sent on 3 times in a row. In the other modes as While away.
  - Claude is told to read a notes file first that several Claudes share, and to take nothing another one works on (`other_work`).
  - AC-AutoRun: a question that would hold up the work is closed (`Auto::park`), kept with its options, and Claude is told that no
    answer is not a yes and to take other open work. When it stops, it is sent to other work again (`OTHER_WORK`), until it says
    `NOTHING LEFT` or stops within 2 minutes. Then the questions are shown and it waits. The same question again is shown.
  - The same without any question, after AUTO-RUN WAITING and AUTO-RUN DONE (OmicronVega69420, same day), also if it had stopped before the
    owner went away (`Auto::owner_left`, from `App::after_reset` and the keeper). Not again after `NOTHING LEFT`, until the owner writes.
  - A yellow hand with a number on the tab counts the questions that wait in the project (`App::questions`).
  - In every mode but Off, collected questions wait while something runs or a timer of Claude's own is set: an open question keeps that from Claude.
  - They are asked too when the owner uses that conversation's window again (`Auto::owner_is_back`).
  - "Ask me when idle" above the message field (OmicronVega69420, 2026-12-26) stays pressed, and they are asked by themselves once nothing goes on for 10 seconds
    (`Chat::idle_asks`; a server that stays open does not count, nor does a command that only waits for the turn in the queue). Until then neither the end of a turn nor the owner's return asks them.
    A second click takes it back; if Claude is idle already they come at once. Only while the app is open.
  - Permission questions and plans are not parked. Who answers from the phone should leave it off.
- Health check (OmicronVega69420, 2026-12-24): when a turn has ended, something still runs in the background and nothing was heard for 15 minutes,
  the app has Claude look once whether it hangs (`Auto::look`), in every mode but Off, also without a window. A look that finds all well
  makes the next wait longer (15, 30, 45, then 55 minutes: later the cache is gone and the look dear). `STAYS OPEN` as the last line: a server,
  not checked again until other tasks run. The time is a setting, also per project ("Check background jobs"). In the terminal Claude set
  itself a timer every 5 minutes: on 2026-12-23 about 90 wake-ups only looked, 2 to 3% of that day's use.
- The weekly limit (OmicronVega69420, 2026-12-28: "Stop at 98% by default. Global setting."; after the reset "Go on by themselves"). A setting for all
  projects, not per project: the limit belongs to the account. **On for everyone at 98%**, "Off" is there (`Choices::week`, `Auto::see_week`). Not in the mode Off.
  - Reached in the middle of a turn: Claude is told once a week to finish its step, save, note what is left and end its turn (`WEEK_STOPS`). Then it waits (`Auto::wait_for_week`),
    and goes on 10 seconds after the reset (`WEEK_OVER`), also in a keeper. AUTO-RUN DONE as the last line: nothing is left, nothing goes on.
  - Until then nothing goes on by itself: no next step, no compaction, no helpers, no health check. What the owner writes is done (`WEEK_ASKED`); what waited before still waits.
  - It goes on earlier if the owner sets a higher number or Off. It does not if they stopped it.
  - After a restart of the PC the pause is read from the conversation's file, as the message has the time of the reset in it (`Auto::told`), up to a day after the reset, and only if
    nobody wrote since. An Auto-Run one that had ended its step by itself was never told: that one shows Continue.
  - Only the limit `seven_day`. Claude's own timers and messages the owner has set for a time still come through.
- The sign for "done" comes only once nothing goes on by itself (`Chat::stopped`): no work in the background, no wait for the reset.

## Seen on 2.1.357

- A user message sent during a turn reaches Claude after the running tool, in the same turn. That is how it hears of the limit.
- `/compact <text>` works over the protocol: `compact_boundary`, the summary as a user message with `isSynthetic`, then a `result`.
- `compact_metadata.post_tokens` leaves out the system prompt and the tools (3k said, 11k in the next reply). Taking it as the size made
  the app compact without end. The size comes from `usage` of the replies, the room of the model from `modelUsage.*.contextWindow`.

## For the owner's Claude

- `app.rs` (step 1): only `event`, `receive` (the parked part), `tell`, the new `auto` and one line in `bottom`. The "context 25%" text moved from `state` into
  the hover of the limit button.
- The summary after a compaction is no longer shown as a message of the user (`chat.rs`, `Event::User`).
- A typed `/compact` also gets the nine points for a good summary; the owner's own words come first.
- What the app tells Claude starts with `[Claude HUD]` and shows as a note.
- Fail on this PC on `main` v0.20.1 as well, none of it from the auto modes:
  - `always_allow`, `looks_at_a_picture`, `going_back`: only because %TEMP% has a short name here (`SHORTN~1`) and Claude asks before it
    writes there. With a long name in TEMP and TMP they pass. `canonicalize` in the tests would do the same (see `haiku` in `tests.rs`).
  - `command_panel`, `moves_to_the_terminal`: the terminal asked whether to trust this folder. Trusted on this PC since 2026-12-23: they pass.
  - `a_rule_from_the_question`: Haiku took the "first" in `git init first` for "do this first". With `demo` it passes.
  - `desk.rs` `a_picture_shows_the_window_or_one_control`: 26 instead of 25 pixels at 150 % display scaling, a rounding fault in `shot.rs`. Fixed.
- `window.rs`: `leave`, `ask_to_leave` (the question at the cross) and `Sign::Limit`. `on_exit` hides the windows first
  (`claude_link::hide_windows`): it waits up to 5 seconds for Claude, and the window hung there that long. Measured on the real app: gone
  after 0.01 s. Hooks that wait in the background are one reason why Claude ends slowly.
- Not checked: the phone notification from inside the app, a real long Auto-Run, a real conversation at 400k, and a real reset of the
  weekly limit. Resets of the 5-hour limit are seen (`docs/PARITY.md`); the test uses what Claude Code 2.1.357 reported in a terminal when it was used up.
