# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 3: terminal section (v0.3.0) and `claude` tab (v0.4.0) are in, 2026-12-23; the updater is left. Phase 2 (usable chat) is built; the owner still has to
do a real task in it. Phase 1 (core) done.

## In progress
- Nothing.

## Next steps
1. The **updater**, last part of phase 3: "Updates that can't break the app" in `docs/PLAN.md`. Start in
   `crates/claude-link/src/versions.rs` (finds installed versions) and `main.rs` (picks `newest()`, unchecked today).
   Done when a faked bad version is refused and the app keeps working.
2. Phase 3b: **photo and video viewer** for the owner and Claude, made to save tokens (also asked for by the owner).
3. **Command panel** (asked for by the owner, 2026-12-23): every command (`/clear` and all the others) and every other option
   reachable by a click in the app, neatly grouped for quick access, each with a short tooltip saying what it does. Today
   they only show while typing `/`. Fill it from Claude's own list (`App::info["commands"]`: name, description,
   argumentHint) plus `terminal_slash_commands`; a command we have no group for goes under "Other", so new ones still appear.

## Where things are (`crates/claude-hud/src`)
- `app.rs` `Tab`, `open_tab`, `close_tab`: the `claude` tab; `history::running(pid)` tells its session id and if it is busy.
- `chat.rs` events to items (no drawing), `view.rs` draws items and asks, `app.rs` window, pickers, input, sessions,
  `terminal.rs` terminal (alacritty_terminal: ConPTY and screen; we draw it and turn keys into bytes),
  `history.rs` saved sessions, `theme.rs` look, `tests.rs` UI tests without a real window (egui_kittest).

## Checked
- `cargo test`. Live (a little Haiku): `cargo test -p claude-hud -- --ignored`, `cargo test --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--terminal "command"` opens the terminal section and runs it.
- Terminal: typing, Ctrl+C, hide/show, End, `exit`, colours, wide characters; nothing left after End or a hard kill of the app.
- `claude` tab: a conversation moves there and back with the same id, `/color` opens it, `/exit` returns, never open twice.
- Allow, questions, plan, resume, command menu, keyboard, owner's hooks on, no process left. Biggest saved session loads in 0.2 s.

## Not checked
- By hand: folder dialog, model/effort/mode pickers, Stop button (the requests behind them passed in phase 1).
- Terminal by hand: mouse selection, clicks passed to programs (new, no test), wheel, copy and paste, dragging its border, full-screen programs.
- `--add-dir`, "always allow" replies, images from Rust.

## Known gaps
- One PowerShell at a time. On a first run, terminal-only commands (`/color`...) are known only after the first message.
- If `claude` fails at once in its tab, the tab closes without showing why. Images in a chat show as a note until phase 3b.
- After a rewind, a resumed session also shows the dropped branch (the file is read in order).

## Open questions (for the owner)
- None. The owner will comment on usability later: keep building.
