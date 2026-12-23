# Claude HUD: plan

Owner's request (2026-12-23): "an application for using you that has all the features of this terminal, but with a GUI
written in rust"; "update when claude updates and pull those updates without breaking the application".
Owner's choices: egui, all Rust. JARVIS HUD look with a short Marvel-inspired ASCII animation at startup.

## How it works

1. **Native chat (main view).** One child process per session, JSON lines both ways:
   `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages
   --permission-prompt-tool stdio` (+ `--resume <id>`, `--model`, `--permission-mode`, `--effort`, `--add-dir`).
2. **Terminal tab (guarantees "all features").** The real `claude` in a built-in terminal (ConPTY). Used for commands
   listed in `terminal_slash_commands`, for login, and for anything the native view doesn't know yet. To move a session:
   end the chat process when idle, open `claude --resume <id>` in the terminal; the reverse on the way back. Never have
   one session open in both.
3. **Data-driven.** Commands, models, effort levels, agents and modes come from Claude at start, never from a list in our
   code, so new ones appear by themselves.

## Proven on 2.1.357 (2026-12-23, `tools/protocol_probe.py`, exit 0)

- Send `{"type":"control_request","request_id":..,"request":{"subtype":"initialize"}}` first. The `control_response` holds
  commands, agents, models (with `supportedEffortLevels`), account, `claude_code_version`, `capabilities`.
- `system/init` holds session_id, tools, mcp_servers, slash_commands, `terminal_slash_commands`, skills, plugins.
- User message: `{"type":"user","message":{"role":"user","content":".."}}`. Text streams as `stream_event`; `result` ends the turn.
- Permission: Claude sends `control_request` / `can_use_tool` (tool_name, input, description, permission_suggestions).
  Reply: `{"type":"control_response","response":{"subtype":"success","request_id":..,"response":{"behavior":"allow","updatedInput":..}}}`.
  The file was written only after that reply.
- `rate_limit_event` arrives during a turn. Contents not looked at yet.
- Versions sit side by side in `~/.local/share/claude/versions/<version>` (an exe without extension); 3 were there.

**Not proven yet, test before building on it:** deny, interrupt, changing model/mode mid-session, AskUserQuestion and plan
approval through `can_use_tool`, images, background tasks, rewind, starting a `versions/` file directly, whether
`initialize` alone uses no tokens.

## Updates that can't break the app

- The app always starts an exact, checked version, not whatever `claude.exe` is today. Children get the auto-updater
  switched off; the app runs `claude update` itself (at start, then every few hours) and also notices a version another
  window installed.
- **Check a new version before using it:** start it, `initialize`, compare the fields we need, answer one permission
  request in a temp folder (small Haiku turn). Pass: new sessions use it, open sessions move over when idle (`--resume`).
  Fail: stay on the last good version, show which check failed, offer "open in terminal tab" and "try anyway".
- Keep our own copy of the last good version (~330 MB; Claude cleans up old ones).
- **Tolerant reader:** unknown message types, fields or tools never cause an error; they show as a plain card and go to the
  log. Tests feed it unknown and broken lines.
- Limit to tell the owner: new commands and models appear by themselves; a brand-new kind of screen works in the terminal
  tab at once and gets a native view only when we add one.

## Phases (each ends with a build the owner can try)

1. **Core:** protocol crate (no GUI) with recorded, cleaned test lines (no account data); process start/stop with no
   leftover children; test the "not proven" list. Done: tests pass, and a small CLI chats and answers a permission request.
2. **Usable chat:** window, streaming Markdown, tool cards, diffs, permission and question prompts, stop button, folder
   picker, resume list, model/mode/effort pickers, slash-command menu, HUD theme. Done: a real task done without the terminal.
3. **Terminal tab + updater:** as above. Done: a faked bad version is refused and the app keeps working.
4. **Full features:** checked one by one in `docs/PARITY.md` (native / terminal tab / missing): @files, image paste, tasks,
   agents, MCP, plugins, hooks, memory, plan mode, rewind, compact, usage bars, voice, Remote Control, shortcuts, several tabs.
5. **Finish:** startup animation (under 2 s, skippable, off switch, own artwork: a reactor ring powering up in ASCII),
   notifications, installer, app icon.

## Risks to settle early

- The owner's user-level hooks run in these sessions too. `~/.claude/autorun` closes and opens terminal *windows* and finds
  `claude.exe` by process: check what it does to our children before any long run.
- The status line doesn't draw in `-p` mode (assumed), so `autorun/limits.json` may go stale; take usage from `rate_limit_event`.
- egui: text selection across messages and long chats need care (draw only visible rows).
- Check current crate versions and docs before choosing (eframe, a ConPTY crate, a terminal-emulator crate, Markdown).
