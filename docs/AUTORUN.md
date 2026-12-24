# Auto modes

Asked for by OmicronVega69420 (2026-12-23): what their Auto-Run scripts do for the terminal, inside the app. Built in three steps, each on
its own branch. Code: `crates/claude-hud/src/autorun.rs` decides, `Chat::steer` asks it after every event, `App::event` and
`Parked::apply` send what it says.

## Decided (OmicronVega69420, 2026-12-23)

- New conversations start in **Auto-Compact-Restart**, for everyone. The limit is 400k tokens unless the settings say
  otherwise (owner, 2026-12-23): the app's defaults, then the project. Since v0.22.0 the mode and "Get it done" too
  (`Choices::tune`), and nothing of it is per conversation. A project's mode and "Get it done" are buttons at the message field
  (`App::by_itself`), no longer on its settings page; the defaults for all projects stay in the settings. A model with less room lowers it to 80% of what it has.
- "Get it done" (many helper agents) is off at the start, on until switched off.
- Auto-Run works from the handoff notes, else it asks. It asks for help when the same test fails twice or something major blocks it;
  otherwise it keeps working. Signs: phone, taskbar, sound.
- A restart opens the new conversation in the same project tab, the old one stays in the list, and only once all is committed (git or
  Mercurial; Claude may give a reason). Pushing is Claude's own call under the project's rules.
- After the 5-hour reset only Auto-Run and unfinished conversations start again. X asks first if something works. After a start of the
  app, Auto-Run conversations wait for a click on Continue.
- A tab is amber ("Needs you") only when nothing goes on without the owner: an open question, a last line AUTO-RUN WAITING or words like
  "say when" with nothing running in the background, or an error that stopped it for good (`Chat::needs_owner`, `needs_in_text`).

## Steps

1. **Built, in `main` since v0.21.0:** the limit, Auto-Compact-Restart, Auto-Compact-AutoRun, "Get it done".
2. **Built, in `main` since v0.23.0:** Auto-Run and Auto-Restart. At the limit, and in Auto-Run after a
   finished phase, Claude wraps up and ends with `AUTO-RUN WRAPPED`. `saved.rs` then asks git or Mercurial. Changed files or work that
   still runs: Claude is told, up to three times, then the conversation stays and says so. A line `UNCOMMITTED-OK: <why>` lets changes
   through. All saved: a fresh conversation takes over in the same place, on screen or in the background; Auto-Run goes on from the
   handoff notes, Auto-Restart waits.
3. **Built, in `main` since v0.23.0:**
   - Mode, "Get it done" and the limit come from the settings of the project (owner, 2026-12-23), so `auto.json` was left out in the merge.
   - An Auto-Run conversation that is opened again, was stopped or paused shows **Continue** next to Send and does nothing before.
   - A conversation the usage limit stopped goes on one minute after the reset, in every mode but Off. Finished ones, and Auto-Run ones
     that wait for an answer, do not. A reset more than 6 hours away (the limit of the week) is left to the owner.
   - The tab: a yellow ring until the reset; its hover text names the mode, how full it is, or what it waits for.
   - The cross of the app: since `docs/KEEPER.md` the conversations go on without the window (a setting), so it asks only if a `!command` runs.

## Good to know

- Files git or Mercurial does not know yet do not count as unsaved: they stay on the disk. Only the repo the project folder lies in is
  looked at, not other repos inside it.
- Four Auto-Run conversations in a row that hand over within two minutes each: it pauses, or it would restart without end.
- The old process is ended at a takeover, so its timers and background work end too.

- The two modes that compact tell Claude so: from the first reply on, at 70% and after each compaction (`COMPACTS`, `FILLING`).
  Not with the first message: Haiku then forgot half of a question in two parts, and every reopened conversation showed the note.
  In the terminal version Claude did not know it, followed project rules to wrap up at a context limit, and asked for a new session at 376k
  to 392k of 400k. In Auto-Compact-Restart a reply that still asks for one goes back once per turn (`asks_for_new_session`, compared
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
  After a reset of the usage limit they wait longer (2026-12-24): there the owner counts as away, and Auto-Compact-Restart asks only once
  no command that Claude started since still runs (`Auto::returned`). Urgent questions always come at once.
- The sign for "done" comes only once nothing goes on by itself (`Chat::stopped`): no work in the background, no wait for the reset.

## Seen on 2.1.357

- A user message sent during a turn reaches Claude after the running tool, in the same turn. That is how it hears of the limit.
- `/compact <text>` works over the protocol: `compact_boundary`, the summary as a user message with `isSynthetic`, then a `result`.
- `compact_metadata.post_tokens` leaves out the system prompt and the tools (3k said, 11k in the next reply). Taking it as the size made
  the app compact without end. The size comes from `usage` of the replies, the room of the model from `modelUsage.*.contextWindow`.

## For the owner's Claude

- `app.rs` (step 2): `launch` is split, `start_claude` starts a process for any conversation; new are `act`, `take_over`, `Msg::Saved`.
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
  usage limit: the test uses what Claude Code 2.1.357 reported in a terminal when the limit was used up.
