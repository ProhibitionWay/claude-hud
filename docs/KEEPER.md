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

## Steps

1. Open: pipes, keeper, `Session` over it, closing and coming back.
2. Open: the keeper decides alone while the app is closed.
3. Open: after a restart of the PC; what the cross of the app asks (only the command terminal still ends with it).
4. Open: the command terminal.
