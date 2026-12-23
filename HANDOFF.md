# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking.

**Phase:** 1 to 5 and 3e of the plan are built, v0.33.1: tables (`table.rs`) and diffs wrap too; v0.33.0: suggestions can be turned off; v0.32.0: questions of MCP servers (`form.rs`); v0.31.0: chat without a project on a new tab (`Window::chat`, `App::begin`), going over into a new version (`docs/RESTART.md`). What is not native works in the `claude` tab: `docs/PARITY.md`.

**The owner works on this app inside this app** (since 2026-12-23): the session you are in may run in it. Never stop a `claude-hud.exe` or
keeper we did not start, nor replace the exe it runs from by hand: `tools/update.ps1` does it, `tools/reboot.ps1` (for the owner) also closes and opens the app (from v0.31.0 on the app restarts itself into it, Claude goes on).

## Next steps
1. **What the owner saw** while using the app comes first; the rest of the phone test is under "Not checked".
2. More native screens ("Tab" in `docs/PARITY.md`), if the owner names one. Nothing is to be moved around (owner).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `rules.rs` permission rules: same archive, "Map line, autorun".
- `autorun.rs`: `docs/AUTORUN.md` and `docs/archive/2026-12-23.md`, "Map line, autorun".
- `alone.rs`, `claude-link/src/keeper.rs`, `link.rs`, `pipe.rs`, `console.rs`, `tray.rs`: the keeper (`--keep`) outlives the app: `docs/KEEPER.md`.
- `chat.rs` events to items (no drawing), `Chat::waiting`: sent but not read yet (`App::waiting` draws, `take_back`), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `options.rs`, `jarvis.rs`: `docs/archive/2026-12-23.md`, "Map lines, v0.30.0".
- Smaller files (`parked`, `shell`, `changes`, `gauges`, `rewind`, `attach`, `commands`, `terminal`): `docs/archive/2026-12-23.md`, "Smaller files".
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP,
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- `backup` (local) gets every commit. `origin` is the private GitHub repo `ProhibitionWay/claude-hud`, shared with a
  collaborator since 2026-12-23. At the start: fetch, show new commits, ask before pulling (rule in `CLAUDE.md`). Pushing: only for a release.
- New chats start in `auto` mode (`settings::MODE`). GitHub has everything up to the newest release; `v0.30.1` is the first with an exe.
- News for the collaborator's Claude: `docs/NOTE-FOR-OMICRONVEGA.md` (up to v0.29.0); write it anew when there is more to tell.

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--page` opens the project settings, `--settings` those of the app; `--demo` shows all of Jarvis; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; `--say /diff` shows the changes.

- Closing the real app (keeper, setting, icon): `pwsh -File tools/close.ps1`; its own `--home`, so the owner's chats are safe.

## Not checked
- Remote Control (the owner tried it on the phone, 2026-12-23: "works perfectly"): only the phone after closing the window is open.
- Waiting messages: with a picture, and after closing the window while one waits (unit tests only).
- More to try by hand: `docs/archive/2026-12-23.md`, "Not checked, v0.21.0"; the keeper: end of `docs/KEEPER.md`.

## Known gaps
- A program that starts in the very moment its terminal is closed can go on running (seen once: `ping` in `terminal_runs_commands_and_leaves_nothing`).
- After a restart all projects are tabs of the main window again.
- Smaller gaps: `docs/archive/2026-12-23.md`, "Handoff, v0.19.0".

## Open questions (for the owner)
- Which screens next: MCP, plugins, hooks, memory?
- A project with only a terminal in the keeper also starts a Claude (about 250 MB): change that?
