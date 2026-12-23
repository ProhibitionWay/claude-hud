# Auto modes

Asked for by OmicronVega69420 (2026-12-23): what their Auto-Run scripts do for the terminal, inside the app. Built in three steps, each on
its own branch. Code: `crates/claude-hud/src/autorun.rs` decides, `Chat::steer` asks it after every event, `App::event` and
`Parked::apply` send what it says.

## Decided (OmicronVega69420, 2026-12-23)

- New conversations start in **Auto-Compact-Restart**, for everyone. The limit is 400k tokens unless the settings say
  otherwise (owner, 2026-12-23): the app's defaults, then the project (`Choices::limit`), then the conversation; a click on
  "212k of 400k" changes it for that one (`Auto::own`). A model with less room lowers it to 80% of what it has.
- "Get it done" (many helper agents) is a box per conversation, off at the start, on until unticked.
- Auto-Run works from the handoff notes, else it asks. It asks for help when the same test fails twice or something major blocks it;
  otherwise it keeps working. Signs: phone, taskbar, sound.
- A restart opens the new conversation in the same project tab, the old one stays in the list, and only once all is committed (git or
  Mercurial; Claude may give a reason). Pushing is Claude's own call under the project's rules.
- After the 5-hour reset only Auto-Run and unfinished conversations start again. X asks first if something works. After a start of the
  app, Auto-Run conversations wait for a click on Continue.

## Steps

1. **Built, in `main` since v0.21.0:** the limit, Auto-Compact-Restart, Auto-Compact-AutoRun, "Get it done".
2. Open: Auto-Run and Auto-Restart (a fresh conversation takes over), with the check for work that is not committed.
3. Open: starting again after the reset, the state on the tabs, the question at X, Continue. Until then the mode and a limit of
   its own are forgotten when a conversation is closed and opened again.

## Seen on 2.1.357

- A user message sent during a turn reaches Claude after the running tool, in the same turn. That is how it hears of the limit.
- `/compact <text>` works over the protocol: `compact_boundary`, the summary as a user message with `isSynthetic`, then a `result`.
- `compact_metadata.post_tokens` leaves out the system prompt and the tools (3k said, 11k in the next reply). Taking it as the size made
  the app compact without end. The size comes from `usage` of the replies, the room of the model from `modelUsage.*.contextWindow`.

## For the owner's Claude

- `app.rs`: only `event`, `receive` (the parked part), `tell`, the new `auto` and one line in `bottom`. The "context 25%" text moved from `state` into
  the hover of the limit button.
- The summary after a compaction is no longer shown as a message of the user (`chat.rs`, `Event::User`).
- A typed `/compact` also gets the nine points for a good summary; the owner's own words come first.
- What the app tells Claude starts with `[Claude HUD]` and shows as a note.
- Fail on this PC on `main` as well (seen on v0.18.0), not looked into: `desk.rs` `a_picture_shows_the_window_or_one_control` (26 instead of 25
  pixels) and the live tests `always_allow`, `looks_at_a_picture`, `hidden_program`, `command_panel`, `going_back`, `moves_to_the_terminal`.
  A guess for some of them: the temp folder has a short name here, and Claude asks before it writes there.
- Seen, not changed: closing the window freezes it for up to 5 seconds when Claude is slow to end (`on_exit` waits).
- Not checked: the phone notification from inside the app, a real long Auto-Run, a real conversation at 400k.
