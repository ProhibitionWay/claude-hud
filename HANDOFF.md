# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 1 to 5 and hidden window control (3e) are built (v0.18.0). What is not native works in the `claude` tab: `docs/PARITY.md`. The owner did real work in the app.

## Next steps
0. The owner works from a terminal now. First, with the app closed: `cargo build --release -p claude-hud`
   (the owner's app, still v0.17.0; brings the fix for the red "ScrollArea ID" boxes).
1. **Work on the app itself** with the owner: what they saw while using it comes first (files: `view.rs`, `app.rs`, `window.rs`).
2. Movable panes (3d in the plan), more native screens (the "Tab" lines in `docs/PARITY.md`: MCP, permissions, memory).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the window: a tab per project, start page, settings, keys, updater, `--shot`, what opens at the start (`Kept`, `Restart`).
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `chat.rs` events to items (no drawing), `units` folds quiet steps; `view.rs` draws items and asks, `Cache` keeps pictures.
- `parked.rs` conversations at work off screen: `App::park`, `unpark`. Each has its own `generation`, used once.
- `rewind.rs` "Go back to here" and the task list; `App::ask_rewind`, `rewind_talk`, `rewound`; `history.rs` `dropped`, `before`.
- `shell.rs` `!command`; `App::run`, `Chat::take_shells`. `changes.rs` all changes from git (Ctrl+D).
- `attach.rs` `@` menu and message content; `claude-media/src/attach.rs` makes pictures small.
- `commands.rs` command panel: tables for groups and terminal-only screens. `terminal.rs` terminal (alacritty_terminal, ConPTY).
- `Tab`, `open_tab`, `close_tab` in `app.rs`: the `claude` tab (the real one in a terminal, not a project tab). `history.rs` saved sessions, `theme.rs` look, `intro.rs`, `icon.rs`.
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `window.rs` `watch_versions`; `app.rs` `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP,
  `desk.rs` + `desk/` hidden programs (`window_open`, `_read`, `_do`, `_look`, `_close`; `--desk-helper`).

## Git
- `backup` (local) gets every commit. `origin` is the private GitHub repo `ProhibitionWay/claude-hud`, shared with a
  collaborator since 2026-12-23. At the start: fetch, show new commits, ask before pulling (rule in `CLAUDE.md`). Ask before pushing.
- Pushed up to `f877858` with the tags up to `v0.17.0` (2026-12-23, owner's OK). Not on GitHub yet: all after it (v0.18.0).

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; several folders open several tabs; `--say /diff` shows the changes.
- Live: going back (files and talk, first message too), stopping a background task, `!command`, "always allow" (`setMode`), two
  conversations at once, two projects, a closed project brought back, `@file` with a picture, `look`, updater, `claude` tab and back.

## Not checked
- By hand: dragging tabs with a real mouse, many tabs (they shrink, then scroll), a restart with "conversations" in the real app.
- By hand: Ctrl+V of a real screenshot, dropping files on the window, Add file and folder dialogs, model/effort/mode pickers, Stop.
- By hand: the flash in the real taskbar and the sound (the request for the flash is tested).
- By hand: how the startup animation looks in motion (its frames are tested), the Start menu entry.
- `look` with real videos: phone (turned), HEVC, MKV. HEIC and AVIF pictures are not supported.
- Updater: a real new version arriving while the app is open; "Open it in the terminal" with a refused version.
- Terminal by hand: mouse selection, clicks passed to programs, wheel, copy and paste, full-screen programs.
- `--add-dir`, "always allow" for one tool, going back after a compaction (not offered).

## Known gaps
- The version check does not try `--resume`. A chat with a timer or background work stays on its old version until it ends.
- One PowerShell and one `!command` at a time. Opening the `claude` tab forgets `!` results that were not sent yet.
- After going back, the old branch shows again if the app closes before something new is said (Claude resumes there too).
- If `claude` fails at once in its tab, the tab closes without showing why.

## Open questions (for the owner)
- None.
