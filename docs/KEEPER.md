# Conversations that outlive the window

Asked for by OmicronVega69420 (2026-12-23): "I don't want to lose a terminal chat if Claude HUD closes. It only stops a terminal if I
close a tab." Branch `feature/chats-survive`, made on v0.23.0, in `main` since v0.26.0, its last tests since v0.27.1.

## Decided (OmicronVega69420, 2026-12-23)

- A small hidden helper program holds the conversations, "must be in Rust code". They outlive closing, a crash and an update of the app.
- Closing the app stops none of them, idle ones included. Closing a project tab (or the ✖ of one at work) does.
- While the app is closed they go on as when it is open: Auto-Run, compactions, going on after a reset of the usage limit.
- One that needs an answer meanwhile: phone notification (Claude's own tool). No Windows notification.
- Within a tab as before: an idle conversation that is left ends and is loaded again on a click.
- After a restart of the PC all tabs and conversations come back from their files and wait; Auto-Run ones show Continue.
- The command terminal at the bottom survives too, as a second step.

## Changed by the owner (2026-12-23, v0.27.0)

- **Setting "Keep Claude running when a window or the app closes"**, on by default (`Shared::stop_on_close` is its opposite, `keep_running`
  in the storage). On: also one of several windows lets go (`App::leave`), and its project finds its Claude again when it is opened
  (`Window::start` asks the keeper). Off: a window ends what is in it, the last one all the rest (`Host::end_rest`). `"ends"` in `about`
  tells the keeper, so it holds after a crash too. The cross of a tab always ends its project.
- **Icon by the clock** (`claude-link/src/tray.rs`), there while the app is open or something runs: the projects, what they do, open or
  closed (grey ring). Left click: the app; right click: the list. The keeper shows it, so it runs whenever the app is open: the app keeps
  a connection (`Host::here`), on which the clicks come back.
- **"Close Claude in the background"** (owner, 2026-12-24), the last entry of the icon's menu; with the app open "Close Claude HUD and end Claude".
  It asks if something is at work or a terminal is open. The keeper has the app close (`"quit"`, `Window::close_all`), ends what is left in both keepers
  (`end_all`) and then ends itself at once. The setting stays as it is.
- `--home FOLDER`: own settings and own keeper, for checks. `tools/close.ps1` closes the real app with the setting off and on.

## Projects with admin rights

Asked for by OmicronVega69420 (2026-12-23). Their choices: a tab in the same window, and after a restart it waits for a click.
The owner of the app (same day): no question at each opening, but a switch per project, off at first. Since v0.73.0 it is in the right click of the tab (asked for by OmicronVega).

- Windows gives rights to a program, not to a tab. So there is a second keeper with admin rights (`Host::admin`, the pipe's name ends in
  `-admin`), and only what runs in projects opened as admin is in it. The app itself never has them. If the app was started as admin,
  all projects are, and nothing is asked.
- The switch is "Admin" in the menu that a right click on the tab opens (`Window::switch_rights`), kept with the project's settings (`Choices::admin`).
  `Window::switch_now` ends what runs and goes on with the conversation in the other keeper; if something is at work it asks first.
- Opening such a project (`Window::open_by_hand`) or turning the switch on has Windows
  ask (`Host::raise`, verb `runas`); a second project needs no new question while that keeper runs. It ends 10 seconds after the last
  such tab is closed and nothing runs in it.
- **It never starts by itself**: `Host::connect` refuses for it. After a start of the app such a project comes back as "Admin, not open"
  (`Raise::Wait`) and Windows asks after a click on its tab or the button.
- **The price, which its author chose and the switch tells in its tooltip:** while that keeper runs, any program of the same Windows user can talk to its pipe and so
  get admin rights without a question from Windows. A window of its own with admin rights would not have this gap.
- `!command` runs in the app and so without the rights; the chat says so. Changes and rewinding are done by the app too.
- The icon by the clock has the picture of the app's look (owner, 2026-12-24): the app says it with `here` and, after a change, with
  `"do": "look"`. The keeper keeps it when the app closes. A keeper from before v0.51.0 shows the ring until it ends.
- One icon by the clock for both (owner, 2026-12-24): the keeper without rights asks the other one twice a second what it holds (`"do": "icon"`,
  `follow_admin`) and shows it as "name (admin)"; the other one hides its icon as long as the pipe of the first is there, also when that keeper
  is from before v0.49.2 and never asks (its icon does not list the admin projects then). Only alone it shows its own, "Projects with admin
  rights": a click there with the app closed starts the app through Explorer, so without the rights; `--home` is lost there.
- Real check, with a yes for Windows: `$env:HUD_ASK=1; cargo test really_admin -- --ignored`.

## How

- **Keeper:** the app's own exe with `--keep`, run from a copy (a running exe can't be replaced by an update or a build). It starts with the
  first conversation, has no window, and ends once it holds nothing and no app is connected.
- **Link:** named pipes, one for each direction (one synchronous handle can't read and write at once), only for this Windows user, not
  over the network. Lines of JSON.
- **`Session` keeps its interface** in `claude-link`: it either owns the process (version check, settings) or talks to the keeper.
  Dropping one of the keeper's only lets go of it; `close` ends Claude.
- **Coming back:** the keeper remembers Claude's lines since the start (without the parts of unfinished text) and how long the saved file was
  then. The app loads the file up to there and replays the lines.
- **Old lines go** (`keep.rs`, 2026-12-25): at each compaction the keeper drops the messages from before the last few ones and blanks older
  pictures, as many as `"keep"` in `about` says (`{"text", "pictures"}`, 0 = all; not told = nothing is dropped). Timer calls with their results,
  open questions and the last `init` stay. A line `{"type":"hud_dropped"}` marks the place: the `Chat` that replays it knows that more is in the file.
- **One brain at a time:** connected, the app decides (`Chat::steer`) and tells the keeper its `Auto` after each change. Alone, the
  keeper replays the lines into a `Chat` of its own and goes on with that `Auto`.
- One app at a time has a conversation; a second window sees it as open elsewhere.

## In the app

- `Start.host: Option<Host>` (`main.rs`: `Host::of_this_user()`). `None` in most tests and with `--shot`: our own processes as before.
- `--look-server` in `Start.tools` names the keeper's copy, else a conversation that goes on would lock the app's exe.
- `about` is what the next window needs: `{"auto", "shown", "id", "bytes", "resume_at", "keep", "title"}` for a conversation (the title, because its first message may be dropped), `{"kind": "shell", "open"}` or
  `{"kind": "claude", "session"}` for a terminal. `App::tell_keeper` sends it when it has changed.
- `App::come_back`: per conversation a thread loads the saved file up to `bytes` and calls `host.attach`. Until `Event::CaughtUp` the lines
  only fill the `Chat`: nothing is decided, no sign, no sound. The one with `shown` goes on screen, the others to `parked`.
- `App::finish` (tab closed) ends all, also what is still on its way back (`over`, `fetching`). `App::let_go` (app closed) only lets go;
  a chat in which nothing was said ends.
- `Window::new` opens a tab for each folder the keeper has something of, whatever "When the app starts" says.
- `alone.rs` decides in the keeper: a `Chat` filled from the lines, `steer`, `after_reset`, `saved::uncommitted`.
- **After a restart of the computer** nothing runs any more: `Kept.behind` (saved with the projects) also names the conversations at work
  behind the one on screen. They come back into "At work" as "stopped", without a process, and wait.
- "When the app starts" is now "The projects of last time and their conversations" unless chosen otherwise. "nothing" saved by an older
  version was the default and no choice, so it does not count; the key in the storage is `reopen` now.
- **Terminals** (`console.rs`, `terminal.rs`): with a keeper the pseudoconsole is there. It keeps the last 2 to 4 MB of output with the
  sizes the window had, and the window fills its `Term` with them. Answers to the program are off meanwhile.
- The keeper starts programs with the environment of the app that asks: its own may be from last week.

## Good to know

- An update of the app does not replace a running keeper: it ends 10 seconds after its last conversation and terminal. So a change to
  the pipe's JSON or pieces has to work with a keeper of the version before; add fields, don't change them.
- Each open conversation keeps its Claude, about 220 to 280 MB, also while the app is closed (measured 2026-12-23).
- New windows-sys features in `claude-link`: Authorization, FileSystem, IO, Pipes, Registry (a type `ShellExecuteExW` needs). No new crate.
- Not checked: a real keeper that drops lines at a real compaction (only `keep.rs` by its unit test, and the app's side).
- Not kept: notes of the app and results of `!command` that were only on screen. A `!command` that runs still ends with the app, so the
  cross asks then.
- A permission question while the app is closed waits until it is open again: Claude stands still and can't send a notification itself.
- Two windows of the app: what one has, the other does not get.

## Checked (2026-12-23, on v0.25.2)

- `claude-link/tests/keeper.rs` (fake Claude, `cmd`), `tests.rs`: `outlive`, `without_a_window`, live: `live_after_a_restart`,
  `live_auto_run_goes_on_and_hands_over_without_a_window` (Haiku; a fresh conversation takes over while no window is there).
- The real app on a hidden desktop: X while Claude wrote and a `ping` ran in the terminal: app gone after 0.18 s, both went on, the turn
  ended without a window, a new window had both with the same processes. The same after the app was killed.
- Not checked: Auto-Run over hours without a window, a real reset of the usage limit without one (a test plays it), a real
  restart of the computer (the test ends all processes instead), a phone notification.
