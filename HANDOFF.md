# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking.

**Phase:** 1 to 5 and 3e of the plan are built, v0.29.0 (Remote Control); before: `docs/archive/2026-12-23.md`, "Phase line, v0.28.0". What is not native works in the `claude` tab: `docs/PARITY.md`.

**The owner works on this app inside this app** (since 2026-12-23): the session you are in may run in it. Never stop a `claude-hud.exe` or
keeper we did not start, nor replace the exe it runs from; a change shows for the owner only after they update and restart the app.

## Next steps
1. **Work on the app itself** with the owner: what they saw while using it comes first.
2. Questions from MCP servers: the app refuses them now (`docs/PARITY.md`, "Missing").
3. Movable panes (3d in the plan), more native screens ("Tab" in `docs/PARITY.md`).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `rules.rs` permission rules (in `Choices`), drawn on the same page; `give_rules`, `rules_answer` in `app.rs` send them and check what Claude took.
- `autorun.rs` compacting at a limit, Auto-Run, "Get it done"; `Chat::steer`, `Choices::tune` (settings). `App::act`, `take_over`; `saved.rs` asks git. `docs/AUTORUN.md`.
- `options.rs` start options in the command panel (`Choices::options`; a change restarts Claude when idle, by `outdated`), worktrees.
- `jarvis.rs` the orb in the side panel: `Mood` from `Chat::mood` (`follow` reads the signals), `cell` draws; per window (`Pane::jarvis`). `App::passing`: what comes and goes, above the field.
- `alone.rs`, `claude-link/src/keeper.rs`, `link.rs`, `pipe.rs`, `console.rs`, `tray.rs`: the keeper (`--keep`) outlives the app: `docs/KEEPER.md`.
- `chat.rs` events to items (no drawing), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `parked.rs` conversations at work off screen: `App::park`, `unpark`. Each has its own `generation`, used once.
- `shell.rs` `!command`; `App::run`, `Chat::take_shells`. `changes.rs` all changes from git (Ctrl+D).
- Smaller files (`gauges`, `rewind`, `attach`, `commands`, `terminal`, `Tab`): `docs/archive/2026-12-23.md`, "Handoff, v0.26.0".
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP,
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- `backup` (local) gets every commit. `origin` is the private GitHub repo `ProhibitionWay/claude-hud`, shared with a
  collaborator since 2026-12-23. At the start: fetch, show new commits, ask before pulling (rule in `CLAUDE.md`). Ask before pushing.
- New chats start in `auto` mode (`settings::MODE`). GitHub has everything up to `v0.27.1`; `v0.28.0` and `v0.29.0` are only in `backup` (ask before pushing). Tell the collaborator that Remote Control is on by default.
- News for the collaborator's Claude: `docs/NOTE-FOR-OMICRONVEGA.md` (up to v0.27.1); write it anew when there is more to tell.

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--page` opens the project settings, `--settings` those of the app; `--demo` shows all of Jarvis; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; `--say /diff` shows the changes.

- Closing the real app (keeper, setting, icon): `pwsh -File tools/close.ps1`; its own `--home`, so the owner's chats are safe.

## Not checked
- Remote Control from a real phone: writing, answering a permission, the same after closing the window (`Session::remote`, `Chat::remote`).
- More to try by hand: `docs/archive/2026-12-23.md`, "Not checked, v0.21.0"; the keeper: end of `docs/KEEPER.md`.

## Known gaps
- After a restart all projects are tabs of the main window again.
- Smaller gaps: `docs/archive/2026-12-23.md`, "Handoff, v0.19.0".

## Open questions (for the owner)
- A project with only a terminal in the keeper also starts a Claude (about 250 MB): change that?
