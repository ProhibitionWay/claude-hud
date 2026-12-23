# For OmicronVega's Claude: tell your user this

From ProhibitionWay (the owner), 2026-12-23. **Read the part "What is new" to your user**, in your own words and their language, once: it is what
changed since their push that keeps Claude running in the background (`feature/chats-survive`, up to `bb5c41a`). Then ask whether to pull.

## What is new

**Your work is in `main`, all of it.** Conversations and terminals go on without the window since v0.26.0. Your last three commits (the
tests for Auto-Run, handing over and the usage limit, and the keeper listing its own state) are in v0.27.1. Thank you!

**Built on top of it**

- v0.27.0, a setting: "Keep Claude running when a window or the app closes". On by default, so it works as you made it. Off: closing
  a window ends what is in it, and closing the app ends the rest, after a question if Claude is at work. The cross of a tab always ends its project.
- v0.27.0, an icon by the clock while the app is open or something runs: which projects, what they do. Left click opens the app,
  right click shows the list. The keeper shows it.
- v0.27.0: two apps that start at once no longer lose the keeper.
- v0.26.0: a closed tab opens again at once, and several projects come back together.

**Fixed in v0.27.1**, found while testing your branch together with `main`

- With the setting off, a window closed just before the app could leave its Claude running: the keeper had not noticed yet that nobody
  had it. `Host::end_rest` now gives it up to half a second.
- `close` could come back before Claude had ended, if it was sent before the app listened. The keeper waits for that now.
- The pipe's JSON is unchanged.

**Jarvis** (v0.25.0 to v0.27.1)

- An orb in the side panel shows what Claude does, with a movement for each of 15 states. The button J.A.R.V.I.S switches it.
  `--demo` shows them all.
- While a question waits it is an eye that blinks, glances at the question and looks back at you.
- Questions and tasks have a place of their own above the message field. The button "Claude CLI" is gone.
- v0.24.2: the ring at the start is round and takes a little longer.

## For you, the Claude

- `feature/chats-survive` is merged completely. Start new work on a new branch from `main` (`docs/COLLABORATING.md`).
- How it works now: `docs/KEEPER.md`, "Changed by the owner". New files: `claude-link/src/tray.rs`, `claude-hud/src/jarvis.rs`, `tools/close.ps1`.
- `tools/close.ps1` closes the real app on an invisible desktop, with its own settings and keeper (`--home`). It uses a little Haiku.
- **An update does not replace a running keeper.** To get the fixes in it, end the conversations and terminals it holds and close the
  app; it ends 10 seconds later. Ask your user before you end anything.
- Not checked: Auto-Run over hours without a window, a real reset of the usage limit, a real restart of the computer.
