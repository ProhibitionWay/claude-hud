# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 3 (terminal, `claude` tab, updater), 3b (`look`), 3c (command panel) and a UX round are built. Phase 2 (usable chat) is built; the owner
still has to do a real task in it. Phase 1 (core) done. Phase 4 has begun (v0.9.0): `docs/PARITY.md`, `@files`, pictures.

## In progress
- Uncommitted: line breaks only (`cargo fmt`) in `claude-link` (`update.rs`, `fake_claude.rs`) and `claude-media` (`server.rs`, `look.rs`). Undoing them was
  blocked; the owner says commit or undo. Use `cargo fmt -p claude-hud` until then.

## Next steps
1. If the owner picks one: more tools for Claude (list under 3b in `docs/PLAN.md`), next to `look` in `crates/claude-media/src/server.rs`.
2. Phase 4: the list at the end of `docs/PARITY.md`. First rewind (`Session::rewind_files`, `Item::User.uuid`) and background tasks
   (`Chat.tasks`, now only a count) as native views in `view.rs`.
3. UX left over (3d in the plan): inline code sits too high in text, wide tables are cut, a list of all changed files.

## Where things are (`crates/claude-hud/src`)
- `app.rs` `Tab`, `open_tab`, `close_tab`: the `claude` tab; `history::running(pid)` tells its session id and if it is busy.
- Versions: `claude-link/src/check.rs` tries one out, `update.rs` picks (our copies: `%LOCALAPPDATA%\claude-hud\good`, refused ones in
  `failed.json`); `app.rs` `watch_versions`, `update`, `move_over`. Fake Claude for tests: `tests/fixtures/fake_claude.rs`.
- `crates/claude-media`: `look.rs` small image from a picture or video, `video.rs` frames, `server.rs` MCP. `Start::tools` passes it on.
- `attach.rs` `@` menu (`mention`, `matching`, `files`) and message content; `claude-media/src/attach.rs` makes pictures small;
  `app.rs` `menu`, `add`, `take_given`, `attached`, `tell`.
- `commands.rs` the command panel: tables for groups and terminal-only screens. `app.rs` `shortcuts`, `key_list`, `welcome`, `status`.
- `chat.rs` events to items (no drawing), `units` folds quiet steps, `view.rs` draws items and asks, `app.rs` window, pickers, input, sessions,
  `terminal.rs` terminal (alacritty_terminal: ConPTY and screen; we draw it and turn keys into bytes),
  `history.rs` saved sessions, `theme.rs` look, `tests.rs` UI tests without a real window (egui_kittest).

## Checked
- `cargo test`. Live (a little Haiku): `cargo test -p claude-hud -- --ignored`, `cargo test --test live -- --ignored`.
- Picture of the window, always hidden (the owner may be in a game; never open the app unasked):
  `pwsh -File tools/hidden.ps1 '"<folder>" --model haiku --say "..." --shot "out.png"'` (quits by itself);
  `--terminal "command"` opens the terminal section and runs it; `--file F` puts a file in the message.
- Terminal: typing, Ctrl+C, hide/show, End, `exit`, colours; nothing left after End or a hard kill of the app.
- `claude` tab: a conversation moves there and back with the same id, `/color` opens it, `/exit` returns, never open twice.
- Allow, questions, plan, resume, command menu, keyboard, owner's hooks on, no process left.

- Updater: faked bad versions are refused and the good one stays; the real 2.1.357 passes (12 s), an open conversation moves to our copy.

- `@file` with a pasted picture, live: Claude saw both; the conversation stays in the list. Clicking a menu entry keeps the focus.
- `look`: test video with known colours and times; live, Claude picks it by itself for a picture and the app asks first.

## Not checked
- By hand: Ctrl+V of a real screenshot, dropping files on the window, the Add file dialog.
- By hand: Shift+Tab (mode), Ctrl+Tab (conversations), Latest button, choices of `/effort` and `/output-style` in the panel, skills of your own in it.
- `look` with real videos: phone (turned), HEVC, MKV. HEIC and AVIF pictures are not supported.
- Updater: a real new version arriving while the app is open; "Open it in the terminal" with a refused version.
- By hand: folder dialog, model/effort/mode pickers, Stop button (the requests behind them passed in phase 1).
- Terminal by hand: mouse selection, clicks passed to programs (new, no test), wheel, copy and paste, dragging its border, full-screen programs.
- `--add-dir`, "always allow" replies, images from Rust.

## Known gaps
- The version check does not try `--resume`. A chat with a timer or background work stays on its old version until it ends.
- One PowerShell at a time. On a first run, terminal-only commands (`/color`...) are known only after the first message.
- If `claude` fails at once in its tab, the tab closes without showing why. Pictures in a chat show as a count.
- After a rewind, a resumed session also shows the dropped branch (the file is read in order).

## Open questions (for the owner)
- Make `look` available in plain terminal sessions too? It needs one entry in the owner's Claude config (`claude mcp add`), so ask first.
- Which tool for Claude comes next (see 3b in the plan)?
- The owner will comment on usability later: keep building.
