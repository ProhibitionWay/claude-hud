# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking.

**Phase:** 1 to 5 and 3e of the plan are built, v0.48.1 (text: `select.rs`); admin rights: `docs/KEEPER.md`. Chat without a project: `Window::chat`, `App::begin`; going over into a new version: `docs/RESTART.md`. Not native: `docs/PARITY.md`.

**The owner works on this app inside this app** (since 2026-12-23): the session you are in may run in it. Never stop a `claude-hud.exe` or
keeper we did not start, nor replace the exe it runs from by hand: `tools/update.ps1` does it, `tools/reboot.ps1` (for the owner) also closes and opens the app (from v0.31.0 on the app restarts itself into it, Claude goes on).

## Next steps
0. Less red (owner, 2026-12-24): a failed step is amber, a refused one grey (`chat::outcome`, `view::went`): built, in no release yet. Still to do:
   the rule against false alarms in `~/.claude/CLAUDE.md` "Short output" and our copy in `CLAUDE.md`; note for OmicronVega; then release v0.48.2 and put it into the owner's app (yes given 2026-12-24): `tools/release.ps1`, then `tools/update.ps1 -Exe ~/Downloads/claude-hud.exe -From target/publish/release/claude-hud.exe`. No build beside the tests.
1. **What the owner saw** while using the app comes first; the rest of the phone test is under "Not checked".
2. "Gaps found" in `docs/PARITY.md`, if the owner names one. Nothing is to be moved around (owner).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `servers.rs` MCP servers, on or off by `deniedMcpServers` at the start of Claude (`Choices::start_settings`). Never use `mcp_toggle`: it writes to `~/.claude.json`.
- `rules.rs` permission rules: `docs/archive/2026-12-23.md`, "Map line, autorun". `form.rs`: questions of MCP servers.
- `autorun.rs`: `docs/AUTORUN.md` and `docs/archive/2026-12-23.md`, "Map line, autorun".
- `alone.rs`, `claude-link/src/keeper.rs`, `link.rs`, `pipe.rs`, `console.rs`, `tray.rs`: the keeper (`--keep`) outlives the app: `docs/KEEPER.md`.
- `chat.rs` events to items (no drawing), `Chat::waiting`: sent but not read yet (`App::waiting` draws, `take_back`), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `theme.rs` the looks (`Look`, `Palette`; colours are functions, `wear` switches); `plain.rs` draws "Claude terminal"; `App::narrow`: side panel collapsed.
- `overview.rs`, `find.rs` (search), `watch.rs`, `away.rs`.
- `face.rs` Cyber; `options.rs`, `jarvis.rs`: archive, "Map lines, v0.30.0".
- Smaller files: `docs/archive/2026-12-23.md`, "Smaller files".
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP, `code/` the `code` tool,
  only in Unreal projects (names in the index of the engine change: raise `VERSION` in `engine.rs`),
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- Rules in `CLAUDE.md`. News for the collaborator's Claude: `docs/NOTE-FOR-OMICRONVEGA.md`; they see it once `main` is pushed.

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden:
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--page` opens the project settings, `--settings` those of the app; `--demo` shows all of Jarvis; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; `--say /diff` shows the changes.
- Closing the real app (keeper, setting, icon): `pwsh -File tools/close.ps1`; its own `--home`, so the owner's chats are safe.

## Not checked
- `code` in real Unreal sessions: compare usage.
- The "Admin" switch with a real yes to Windows: `docs/KEEPER.md`, "Real check".
- Voice with real speech: Windows' "Online speech recognition" was still off on 2026-12-23.
- More by hand: the archive, "Handoff, v0.34.0" and "Not checked, v0.21.0"; end of `docs/KEEPER.md`.

## Known gaps
- Terminal tests time out on a busy PC (a game): `cargo test -- --test-threads=4`. Leftovers: `docs/archive/2026-12-24.md`.
- `docs/archive/2026-12-23.md`, "Handoff, v0.19.0" and "Handoff, v0.34.0".

## Open questions (for the owner)
- Which screens next: plugins, hooks, memory, export?
- A project with only a terminal in the keeper also starts a Claude (about 250 MB): change that?
