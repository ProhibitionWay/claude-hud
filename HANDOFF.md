# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 1 to 5 and hidden window control (3e) are built, settings per project (v0.19.0) and permission rules (v0.20.1, also from a question in the chat). Auto modes: compacting, Auto-Run, Auto-Restart, going on after a reset (v0.23.0). Tabs can be dragged into windows of their own (v0.24.0). Jarvis shows what Claude does (v0.25.0). What is not native works in the `claude` tab: `docs/PARITY.md`.

## Next steps
1. **Work on the app itself** with the owner: what they saw while using it comes first (files: `view.rs`, `app.rs`, `window.rs`).
2. Movable panes (3d in the plan), more native screens (the "Tab" lines in `docs/PARITY.md`: MCP, memory).

## Where things are (`crates/claude-hud/src`)
- `window.rs` the windows: a `Pane` each (tabs, search, dialogs); `Window::pane` is the one being drawn, `within` swaps in one of
  `others` (egui immediate viewports, same process). `Carry`, `over`, `dropped`: a tab on its way; `claude-link/src/place.rs` puts windows, in pixels. Settings, updater, `--shot`, `Kept`.
  `Shared` (in `app.rs`) goes to all projects in `sync`. A project not opened yet has `app: None`.
- `app.rs` one project: pickers, input, sessions. `launch` starts Claude, `receive` and `event` take what it says, `tell` sends.
- `settings.rs` choices per project (`Store`: `%APPDATA%\claude-hud\projects\*.json`, `defaults.json`), skills (`look`, `advise`), the page;
  `App::choose`, `apply`, `show_page`; defaults and "New project" in `window.rs`. Given to Claude by `--settings`, never written to its files.
- `rules.rs` permission rules (in `Choices`), drawn on the same page; `give_rules`, `rules_answer` in `app.rs` send them and check what Claude took.
- `autorun.rs` compacting at a limit, Auto-Run, "Get it done"; `Chat::steer`, `Choices::tune` (settings). `App::act`, `take_over`; `saved.rs` asks git. `docs/AUTORUN.md`.
- `jarvis.rs` the orb in the side panel: `Mood` from `Chat::mood` (`follow` reads the signals), `cell` draws; per window (`Pane::jarvis`). `App::passing`: what comes and goes, above the field.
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
- New chats start in `auto` mode (`settings::MODE`). GitHub has everything up to `v0.24.1`; v0.24.2 to v0.25.2 (animation, Jarvis) wait for the owner's test (2026-12-23, owner's OK).

## Checked
- `cargo test`; live with a little Haiku: `cargo test -p claude-hud -- --ignored`, `cargo test -p claude-link --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--page` opens the project settings, `--settings` those of the app; `--demo` shows all of Jarvis; `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message; several folders open several tabs; `--say /diff` shows the changes.

## Not checked
- More to try by hand: `docs/archive/2026-12-23.md`, "Not checked, v0.21.0".

## Known gaps
- After a restart all projects are tabs of the main window again.
- Smaller gaps: `docs/archive/2026-12-23.md`, "Handoff, v0.19.0".

## Open questions (for the owner)
- None. (Hooks taken out of `.claude/settings.json` on 2026-12-23, owner's wish; scripts are still in `.claude/hooks/`.)
