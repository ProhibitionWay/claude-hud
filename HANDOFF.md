# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking.

**Phase:** 1 to 5 and 3e of the plan are built, v0.82.1; admin rights: `docs/KEEPER.md`. Chat without a project: `Window::chat`, `App::begin`; going over into a new version: `docs/RESTART.md`. Not native: `docs/PARITY.md`.

**The owner works on this app inside this app**: the session you are in may run in it. Never stop a `claude-hud.exe` or
keeper we did not start, nor replace its exe by hand: `tools/update.ps1 -Exe $env:USERPROFILE\Tools\claude-hud.exe` does it, `tools/reboot.ps1` (for the owner) restarts the app (else it does so itself, Claude goes on).

## Next steps
1. **Phone app** (go of the owner; `docs/PLAN.md` "As built"): `android/lib` has all pages in a first version, never run yet. Next: `tools/phone.ps1 -All -Apk`,
   emulator without a window against `claude-hud --home <empty>` with `CLAUDE_HUD_PHONE_TRY=<file>` (debug build: this PC only, writes the pairing code), Dart tests,
   key and `release.ps1`. Merge v0.83.0 of origin before a release (ask).
2. What the owner saw in the app. "Gaps found": `docs/PARITY.md`.

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `servers.rs` MCP servers, on or off by `deniedMcpServers` at the start of Claude (`Choices::start_settings`). Never use `mcp_toggle`: it writes to `~/.claude.json`.
- `rules.rs` permission rules: `docs/archive/2026-12-23.md`, "Map line, autorun". `form.rs`: questions of MCP servers.
- `checks.rs`: `docs/CHECKS.md`. `autorun.rs`: `docs/AUTORUN.md` and `docs/archive/2026-12-23.md`, "Map line, autorun".
- `alone.rs`, `claude-link/src/keeper.rs`, `link.rs`, `pipe.rs`, `console.rs`, `tray.rs`: the keeper (`--keep`) outlives the app: `docs/KEEPER.md`.
- `chat.rs` events to items (no drawing), `Chat::waiting`: sent but not read yet (`App::waiting` draws, `take_back`), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `crates/claude-looks` (also drawn by the phone): `theme.rs` the looks (`Look`, `Palette`; colours are functions, `wear` switches; icons: `icon.rs`, `Window::dress`); `plain.rs` draws "Claude terminal"; `App::narrow`: side panel collapsed; `App::assets`: pictures at the right.
- `timed.rs` messages sent at a set time (`App::keep_time`, `Window::wake_timed`; saved in `timed\`). `timers.rs`: Claude's own timers. `turns.rs`: one test at a time (`docs/CHECKS.md`).
- `cleanup.rs`: "Cleanup": what Claude is told; `App::ask_to_clean`. `overview.rs`, `find.rs` (search), `watch.rs`, `away.rs`. `setup.rs`: first start. `release.rs`: self-update, new commits (`docs/RESTART.md`). The rest: `docs/archive/2026-12-23.md`.
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP, `code/` the `code` tool,
  only in Unreal projects (names in the index of the engine change: raise `VERSION` in `engine.rs`),
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- News for the collaborator's Claude: `docs/NOTE-FOR-OMICRONVEGA.md`; from theirs: `docs/NOTE-FOR-PROHIBITIONWAY.md`.

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden:
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'`;
  `--page` opens the project settings, `--settings` those of the app; `--demo` shows all of Jarvis; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; `--say /diff` shows the changes.
- Closing the real app: `pwsh -File tools/close.ps1`; own `--home`.

## Not checked
- The "Admin" switch with a real yes to Windows: `docs/KEEPER.md`, "Real check".
- Older: archive 2026-12-25 and 28.

## Known gaps
- Terminal tests time out on a busy PC (a game): `cargo test -- --test-threads=4`. Leftovers: `docs/archive/2026-12-24.md`.
- Archive 2026-12-23.

## Open questions (for the owner)
- Which screens next: plugins, hooks, memory, export?
- A project with only a terminal in the keeper also starts a Claude (about 250 MB): change that?
