# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 3 started: the terminal section is in (v0.3.0, 2026-12-23). Phase 2 (usable chat) is built; the owner still has to
do a real task in it. Phase 1 (core) done.

## In progress
- Nothing.

## Next steps
1. Phase 3 in `docs/PLAN.md`: the **`claude` tab** with `Terminal::start` (`terminal.rs`; takes exe, arguments, folder): end the
   idle chat process, open `claude --resume <id>` there, and the reverse on the way back (`App::show`, `App::launch` in
   `app.rs`). `App::say` then sends terminal-only commands there instead of showing a note. After that the updater.
2. Phase 3b: **photo and video viewer** for the owner and Claude, made to save tokens (also asked for by the owner).
3. **Command panel** (asked for by the owner, 2026-12-23): every command (`/clear` and all the others) and every other option
   reachable by a click in the app, neatly grouped for quick access, each with a short tooltip saying what it does. Today
   they only show while typing `/`. Fill it from Claude's own list (`App::info["commands"]`: name, description,
   argumentHint) plus `terminal_slash_commands`; a command we have no group for goes under "Other", so new ones still appear.

## Where things are (`crates/claude-hud/src`)
- `chat.rs` events to items (no drawing), `view.rs` draws items and asks, `app.rs` window, pickers, input, sessions,
  `terminal.rs` terminal (alacritty_terminal: ConPTY and screen; we draw it and turn keys into bytes),
  `history.rs` saved sessions, `theme.rs` look, `tests.rs` UI tests without a real window (egui_kittest).

## Checked
- `cargo test`. Live (a little Haiku): `cargo test -p claude-hud -- --ignored`, `cargo test --test live -- --ignored`.
- Picture of the window: `target/debug/claude-hud.exe <folder> --model haiku --say "..." --shot out.png` (quits by itself);
  `--terminal "command"` opens the terminal section and runs it.
- Terminal: typing, Ctrl+C, hide/show, End, `exit`, colours, wide characters; nothing left after End or a hard kill of the app.
- Allow, questions, plan, resume, command menu, keyboard, owner's hooks on, no process left. Biggest saved session loads in 0.2 s.

## Not checked
- By hand: folder dialog, model/effort/mode pickers, Stop button (the requests behind them passed in phase 1).
- Terminal by hand: mouse selection, wheel, copy and paste, dragging its border, full-screen programs.
- `--add-dir`, "always allow" replies, images from Rust.

## Known gaps
- Terminal: mouse clicks are not passed to programs (the wheel is); one terminal at a time.
- Commands that need the terminal only show a note until the `claude` tab is there. Images in a chat show as a note until phase 3b.
- After a rewind, a resumed session also shows the dropped branch (the file is read in order).

## Open questions (for the owner)
- None.
