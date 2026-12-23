# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 1 to 5 and hidden window control (3e) are built, settings per project (v0.19.0) and permission rules (v0.20.1, also from a question in the chat). Auto modes: compacting, Auto-Run, Auto-Restart, going on after a reset (v0.23.0). What is not native works in the `claude` tab: `docs/PARITY.md`.

## Next steps
1. **Work on the app itself** with the owner: what they saw while using it comes first (files: `view.rs`, `app.rs`, `window.rs`).
2. Movable panes (3d in the plan), more native screens (the "Tab" lines in `docs/PARITY.md`: MCP, memory).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the window: a tab per project, start page, settings, keys, updater, `--shot`, what opens at the start (`Kept`, `Restart`).
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `rules.rs` permission rules (in `Choices`), drawn on the same page; `give_rules`, `rules_answer` in `app.rs` send them and check what Claude took.
- `autorun.rs` compacting at a limit, Auto-Run, "Get it done"; `Chat::steer`, `Choices::tune` (settings). `App::act`, `take_over`; `saved.rs` asks git. `docs/AUTORUN.md`.
- `gauges.rs` the bars left of the message field (`App::below`, `Foot`).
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
- New chats start in `auto` mode (`settings::MODE`). GitHub has everything up to `v0.22.3`;
  v0.23.0 (`feature/auto-restart`, `fix/auto-compact-note` merged) waits for the owner's OK.

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--page` opens the project settings; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; several folders open several tabs; `--say /diff` shows the changes.
- Live: going back (files and talk, first message too), stopping a background task, `!command`, "always allow" (`setMode`), two
  conversations at once, two projects, a closed project brought back, `@file` with a picture, `look`, updater, `claude` tab and back.

## Not checked
- `live_command_panel...` failed once in 7 runs (`tab_busy` stayed on) with both live suites running.
- A real conversation at 400k, a long Auto-Run, a real usage reset, the phone notification from inside the app.
- By hand: dragging tabs with a real mouse, many tabs (they shrink, then scroll), a restart with "conversations" in the real app.
- More to try by hand: `docs/archive/2026-12-23.md`, "Not checked, v0.21.0".

## Known gaps
- Smaller gaps: `docs/archive/2026-12-23.md`, "Handoff, v0.19.0".
- The version check does not try `--resume`. A chat with a timer or background work stays on its old version until it ends.

## Open questions (for the owner)
- None. (Hooks taken out of `.claude/settings.json` on 2026-12-23, owner's wish; scripts are still in `.claude/hooks/`.)
