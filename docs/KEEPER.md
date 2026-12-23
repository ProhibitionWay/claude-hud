# Conversations that outlive the window

Asked for by OmicronVega69420 (2026-12-23): "I don't want to lose a terminal chat if Claude HUD closes. It only stops a terminal if I
close a tab." Branch `feature/chats-survive`, from v0.23.0. The owner decides whether it goes into `main`.

## Decided (OmicronVega69420, 2026-12-23)

- A small hidden helper program holds the conversations, "must be in Rust code". They outlive closing, a crash and an update of the app.
- Closing the app stops none of them, idle ones included. Closing a project tab (or the ✖ of one at work) does.
- While the app is closed they go on as when it is open: Auto-Run, compactions, going on after a reset of the usage limit.
- One that needs an answer meanwhile: phone notification (Claude's own tool). No icon by the clock, no Windows notification.
- Within a tab as before: an idle conversation that is left ends and is loaded again on a click.
- After a restart of the PC all tabs and conversations come back from their files and wait; Auto-Run ones show Continue.
- The command terminal at the bottom survives too, as a second step.

## How

- **Keeper:** the app's own exe with `--keep`, run from a copy (a running exe can't be replaced by an update or a build). It starts with the
  first conversation, has no window, and ends once it holds nothing and no app is connected.
- **Link:** named pipes, one for each direction (one synchronous handle can't read and write at once), only for this Windows user, not
  over the network. Lines of JSON.
- **`Session` keeps its interface** in `claude-link`: it either owns the process (version check, settings) or talks to the keeper.
  Dropping one of the keeper's only lets go of it; `close` ends Claude.
- **Coming back:** the keeper remembers Claude's lines since the start (without the parts of unfinished text) and how long the saved file was
  then. The app loads the file up to there and replays the lines.
- **One brain at a time:** connected, the app decides (`Chat::steer`) and tells the keeper its `Auto` after each change. Alone, the
  keeper replays the lines into a `Chat` of its own and goes on with that `Auto`.
- One app at a time has a conversation; a second window sees it as open elsewhere.

## In the app (design for steps 1 to 3)

- `Start.host: Option<Host>` (`main.rs`: `Host::of_this_user()`; `None` in tests and with `--shot`: our own process as before).
  `main.rs` gets `--keep <pipe>`: `keeper::keep(pipe, alone::decide, 10 s)`, before anything of the window.
- `--look-server` in `Start.tools` has to name the keeper's copy (`Host.exe`), else a conversation that goes on locks the app's exe.
- `start_claude`: with a host `host.start(uuid, options, about)`. `about`: `{"auto": …, "shown": bool, "id": session, "bytes": size of the
  resumed file at the start, "resume_at": …}`; sent again with `Session::about` when it has changed (compared in `App::logic`).
- `App::new` gets the `Kept` ones of its folder. A thread per conversation loads the file up to `bytes` (`history::load` with an end and,
  after a rewind, the line it went back to) and calls `host.attach`; the one with `shown` goes on screen, the others to `parked`.
- Until `Event::CaughtUp` the lines only fill the `Chat`: no `steer`, no signs, no sound. Then `busy` and the saved `Auto` count.
- `Window::new` opens a tab for each folder the keeper has something of, whatever "When the app starts" says.
- `App::finish` (tab closed) ends the conversations; `Window::on_exit` only drops the sessions.
- `alone.rs`: `Alone` for the keeper: a `Chat` filled from the lines, `steer`, `after_reset`, `saved::uncommitted`.

## Steps

1. Built: pipes (`pipe.rs`), keeper (`keeper.rs`), `Session` over it (`link.rs`), tests with the fake Claude (`tests/keeper.rs`).
   Open: the app uses them, closing and coming back.
2. Open: the keeper decides alone while the app is closed.
3. Open: after a restart of the PC; what the cross of the app asks (only the command terminal still ends with it).
4. Open: the command terminal.
