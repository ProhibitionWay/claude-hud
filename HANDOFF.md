# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking.

**Phase:** 1 to 6 (phone, several PCs, relay) and 3e of the plan are built, v0.92.0; admin rights: `docs/KEEPER.md`. Chat without a project: `Window::chat`, `App::begin`; going over into a new version: `docs/RESTART.md`.

**The owner works on this app inside this app**: the session you are in may run in it. Never stop a `claude-hud.exe` or
keeper we did not start, nor replace its exe by hand: `tools/update.ps1 -Exe $env:USERPROFILE\Tools\claude-hud.exe` does it, `tools/reboot.ps1` restarts the app.

## Next steps
0. 2026-12-31: 3D start and Clawd in 3D are in `main`, on top of v0.98.0, not released. The phone switch is untested (no Flutter here).
1. **Phone and relay** (`docs/PHONE.md`, `docs/RELAY.md`): v0.92.0 (several secure chats) and app v0.8.1 are out (GitHub: `claude-hud-phone`; no wake lock: questions late after an hour of sleep?).. Key `%USERPROFILE%\Keys\claude-hud-phone` needs a backup.
2. **Making assets** (`docs/ASSETS.md`): released in v0.87.0, works on the owner's RX 9070 XT. Not tried: NVIDIA, Intel.
3. "Gaps found" (`docs/PARITY.md`): 1, 2, 4, 6, 7 open.

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `servers.rs` MCP servers, on or off by `deniedMcpServers` at the start of Claude (`Choices::start_settings`). Never use `mcp_toggle`: it writes to `~/.claude.json`.
- `checks.rs`: `docs/CHECKS.md`. `autorun.rs`: `docs/AUTORUN.md` and `docs/archive/2026-12-23.md`, "Map line, autorun".
- `alone.rs`, `claude-link/src/keeper.rs`, `link.rs`, `pipe.rs`, `console.rs`, `tray.rs`: the keeper (`--keep`) outlives the app: `docs/KEEPER.md`.
- `chat.rs` events to items (no drawing), `Chat::waiting`: sent but not read yet (`App::waiting` draws, `take_back`), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `crates/claude-looks` (also drawn by the phone): `theme.rs` the looks (`Look`, `Palette`; colours are functions, `wear` switches; 3D Jarvis: `docs/JARVIS.md`; icons: `icon.rs`, `Window::dress`); `plain.rs` draws "Claude terminal"; `App::narrow`: side panel collapsed; `App::assets`: pictures at the right.
- `rules.rs`, `timed.rs`, `timers.rs`, `turns.rs`: `docs/archive/2026-12-28.md`, "Map lines".
- `claude-media/src/assets/`, `claude-hud/src/assets*`: making assets: `docs/ASSETS.md`.
- `cleanup.rs`: "Cleanup": what Claude is told; `App::ask_to_clean`. `overview.rs`, `find.rs` (search), `watch.rs`, `away.rs`. `setup.rs`: first start. `release.rs`: self-update, new commits (`docs/RESTART.md`). The rest: `docs/archive/2026-12-23.md`.
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP, `code/` the `code` tool,
  only in Unreal projects (names in the index of the engine change: raise `VERSION` in `engine.rs`),
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- News for the collaborator: `docs/NOTE-FOR-OMICRONVEGA.md`; theirs: `docs/NOTE-FOR-PROHIBITIONWAY.md`.

## Checked
- `cargo test` (terminal tests time out: `-- --test-threads=4`); live with Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, hidden:
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'`;
  more: `--page`, `--settings`, `--demo`, `--terminal "command"`, `--file F`, `--say /diff` (`main.rs`).
- Closing the real app: `pwsh -File tools/close.ps1`; own `--home`.

## Not checked
- "Admin" with a real yes to Windows: `docs/KEEPER.md`. Older: archives.

## Known gaps
- `a_task_from_secure_chat_starts…` fails about 1 in 40 (its fake leaves an empty file): cause not known.
- `a_picture_shows…` (`desk.rs`) once failed in 2 of 4 full runs ("1 colours"), in 0 of 2 on 2026-12-29: cause not known.
- 2026-12-31, this laptop: `a_picture_shows…` and `a_program_is_read_and_used` (`desk.rs`) fail every time (window "Input Flyout", one-colour picture); `claude-media` was unchanged; cause not known.

## Open questions (for the owner)
- Which screens next: plugins, hooks, memory, export?
- A project with only a terminal also starts a Claude (250 MB): change that?
