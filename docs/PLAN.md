# Claude HUD: plan

Owner's request (2026-12-23): "an application for using you that has all the features of this terminal, but with a GUI
written in rust"; "update when claude updates and pull those updates without breaking the application".
Owner's choices: egui, all Rust. JARVIS HUD look with a short Marvel-inspired animation at startup (clean shapes since 2026-12-23, `vector.rs`).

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

**Also proven (2026-12-23, `tools/protocol_probe2.py` and `crates/claude-link/tests/live.rs`):**

- Starting a `versions/<version>` file directly works. `initialize` alone starts no turn.
- Deny: `{"behavior":"deny","message":..}`. Interrupt: `result` has `terminal_reason: aborted_streaming`; the session goes on.
- `AskUserQuestion` and `ExitPlanMode` come as `can_use_tool` with `requires_user_interaction`. Question: allow with
  `updatedInput.answers = {question text: label}`. Plan: allow; the mode then goes back by itself (`system/status`, `permissionMode`).
- Control requests: `set_model`, `set_permission_mode`, `apply_flag_settings` (`{settings:{effortLevel}}`), `get_settings`,
  `get_context_usage`, `get_usage`, `mcp_status`, `rewind_files` (`user_message_id`, `dry_run`). An unknown one gives a clean error.
- Rewind needs `CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=1`; the message uuid comes from `--replay-user-messages`.
- Background task: `background_tasks_changed`, `task_started`, `task_updated`, `task_notification`; when it ends, Claude
  starts a turn by itself (a `result` without a message from us).
- `rate_limit_event.rate_limit_info.unifiedWindows`: `five_hour`, `seven_day` with `utilization` 0 to 1 and `resetsAt`.

**Rewind and tasks, tried on 2.1.357 (2026-12-23, real Haiku sessions):**

- Rewind the conversation: end the process, start with `--resume <id> --resume-session-at <uuid>`, where uuid is the `parentUuid` of the
  user message to drop (read it from the saved file; an `attachment` line works too). Claude forgot what came after it, the session id stays,
  and the same file gets a second branch. Not tried: the first message (it has no parent; start a new chat instead).
- A `rewind_conversation` request exists (`target_message_uuid`, answers `rewound`, `prefillText`), but refused every older message with
  `stale_target`. Not used.
- `rewind_files` with `dry_run` answers `canRewind`, `filesChanged` (full paths), `insertions`, `deletions`; also works after a resume.
- `stop_task` with `task_id` stops a background task (answer `{}`). `background_tasks_changed` lists `task_id`, `task_type`, `description`,
  `start_time` (ms); `task_notification` has `output_file`.
- Saved files: each line has `uuid` and `parentUuid`. The live branch is the chain back from the last user or assistant line, but in 146
  real files 1201 results of parallel tool calls sat beside it, so only what follows a user message off the chain is dropped. A
  `compact_boundary` has no parent; `logicalParentUuid` can name a line that isn't there.

**Commands and mentions, tried on 2.1.357 (2026-12-23):** `!x` in a message is plain text for the model, so the app runs it and sends
`<bash-input>`, `<bash-stdout>`, `<bash-stderr>` as the terminal does. A message with these tags is not echoed, unless we give it our own
`uuid` (next to `message`); then the echo and `command_lifecycle` lines come, and a rewind works with that id. `@agent-Name` works as text.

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
   **Added by the owner (2026-12-23), both required:**
   - **Terminal section:** a panel in the app to type commands by hand (PowerShell, ConPTY) and see the output. Same terminal
     code as the `claude` tab, so it comes first in phase 3. **Built 2026-12-23 (v0.3.0).**
   - **Photo and video tool for Claude** (owner, 2026-12-23: no viewer window for the owner, only a tool Claude uses while it works
     on a project). Its own phase, 3b.
3. **Terminal tab + updater:** as above. The tab (v0.4.0) and the updater (v0.5.0) are built, 2026-12-23. Done: a faked bad version is refused and the app keeps working.
3b. **`look` for Claude:** built (v0.6.0, 2026-12-23). MCP server inside `claude-hud.exe` (`--look-server`), given to the app's own
   sessions; video through Media Foundation. Measured on Opus, 2560x1440 picture: Read 4877 tokens, `look` 570, a zoomed region 278;
   having the tool costs about 440 per session. Ideas for more tools, not chosen by the owner yet: picture compare, OCR (built into Windows), short build/test output, code lookup.
3c. **Command panel** (owner, 2026-12-23): all commands and options clickable, grouped, with short tooltips. Done: every
   command Claude reports is in it, and a made-up new one appears under "Other".
   Built (v0.7.0, 2026-12-23). Start options of `claude` (`--worktree`, `--add-dir`, ...) are not in it.
3d. **Ergonomics** (owner, 2026-12-23: research the best UI/UX and use it). Built (v0.8.0): reading column, folded steps with three
   levels of detail, status line, start page, key list and shortcuts, ages and search in the conversation list. Review of
   all changed files with a click on a line: v0.13.0. Several
   conversations at work at once: v0.14.0 (`parked.rs`). Project tabs (owner, 2026-12-23: one tab per project, below the
   normal title bar, what opens at the start is a setting, by default nothing): v0.17.0 (`window.rs`). Movable panes: not wanted (owner, 2026-12-23: every element stays where it is). Since 2026-12-31 (owner: multiple
   tabs of the same project) each conversation of a project that is open has its own tab in its window (`app/tabs.rs`); the project
   itself is there once, so its tabs move to another window together.
3e. **Hidden window control for Claude** (owner's choice, 2026-12-23): Claude starts a program on an invisible desktop, reads, presses,
   types and looks, while the owner keeps the focus. **Built (v0.18.0, 2026-12-23):** `claude-media/src/desk.rs` (desktop, job) and
   `desk/` (`helper.rs` reads and does, `input.rs` keys and mouse, `shot.rs` pictures). Tried on charmap, Edge with a web page and our own
   app; Haiku used charmap with it. The list of all tools is 3 KB of JSON, about 750 tokens (estimate, not measured).
   Typing works, by posted keys. Left: a picture of OpenGL windows (ours): the answer says that there is none. Refused, because their window
   would open at the owner's desktop: Store apps, explorer, a browser without its own profile. A program that starts one of these
   itself is not caught. What follows is the state before it was built.
   **Tried 2026-12-23** (PowerShell probes; UI Automation from a process that itself runs on the hidden desktop):
   - Reading all controls by name and pressing them (`InvokePattern`) works in our own app and in Edge, web page included.
   - `PrintWindow` with flag 2 gives a right picture of a classic program (charmap); of Edge it had content (136 colours, not looked at).
     **Our own app comes out white** (OpenGL): Windows does not compose there. Say so in the answer instead of sending a white picture.
   - Not tried: typing. Posted clicks and `WM_CHAR` were sent to our app, but the white picture showed nothing. `SendInput` works only on
     the desktop in use, so don't plan on it.
   **Design:** text first (cheap), a picture only when asked.
   - One helper process per hidden desktop, `claude-hud.exe --desk-helper`, started with `lpDesktop` (as `tools/hidden.ps1` does). The
     `--look-server` process starts it when first needed and talks to it in JSON lines. All of it in a job object, so nothing stays behind.
   - Tools next to `look` in `server.rs`: `window_open` (program, arguments, folder), `window_read` (controls as short numbered lines,
     with a filter and a limit), `window_do` (press, set text, choose, scroll, key, by number; a click at a place as the way out),
     `window_look` (small picture through `look.rs`, with `region`), `window_close`. Fewer tools if the descriptions cost too much:
     measure it (`look` costs 440 tokens per session).
   - They are not read-only: Claude's normal permission question must come. Only programs it started itself, never the owner's windows.
   - Our own app: see whether a picture can come another way (its `--shot` works there, so drawing does).
   **Order:** 1. helper, desktop and job with a test that nothing is left; 2. read and press; 3. text and keys; 4. picture;
   5. the tools and a live test in which Haiku uses a small program. Done: Claude tests a real program while the owner's focus never moves.
4. **Full features:** checked one by one in `docs/PARITY.md` (native / terminal tab / missing): @files, image paste, tasks,
   agents, MCP, plugins, hooks, memory, plan mode, rewind, compact, usage bars, voice, Remote Control, shortcuts, several tabs.
5. **Finish:** startup animation (under 2 s, skippable, off switch, own artwork: a reactor ring powering up in ASCII),
   notifications, installer, app icon. Built (v0.15.0): animation (`intro.rs`, off switch under Settings; with Jarvis on, its ring is then sucked into his place: `land`, picture with `--landing 0.6`), icon (`icon.rs`, drawn by
   code, also in the exe), the state in the window title ("Asks you", "Working"), `tools/install.ps1`. Notifications
   (v0.16.0, `notify.rs`, owner's choice 2026-12-23): when Claude asks or is done and the window is not in use, the taskbar button
   flashes; sound is off; all of it under Settings. A Windows pop-up is not built (it needs the app registered with Windows).

## Phase 6: Android companion app (go of the owner, 2026-12-28; first version built)

**Goal:** the owner reads, writes and answers the conversations of this PC from an Android phone, with an app installed from our GitHub Releases
page. The PC has to be on. No port of the desktop app: `claude.exe`, the projects and the builds stay on the PC, Claude's login too.
Remote Control (Claude's own app) does part of this already; ours is for what that lacks: Live Queue, TODO list, Auto-Run, usage bars, our look.

**What the owner wants (2026-12-28):** as close to all of Claude HUD as a phone allows, and **nothing in the app that Claude HUD does not have**. So no ideas
of our own for the phone. Only what a phone app can't do without is added: pairing, the state of the connection, the lock at the start. And talking to
Claude directly, not only following the conversations of the PC.

**In stages, each one usable:**
- **A, first version:** pair, conversations with their state, read one live, write, answer questions and permission requests, stop a turn.
- **B, talking directly:** "Chat" without a project as in Claude HUD (`Window::chat`: its own folder on the PC), new conversations in a project, the list,
  search and rename, model, effort and permission mode (not to one that asks less, see Security), pictures and files from the phone, slash commands, `@files`, rewind, voice (the phone's dictation).
- **C, the rest of the HUD:** usage bars, Auto-Run modes, Live Queue, TODO list ("Do", "Tidy"), timed messages, parked questions,
  background work, changes (`/diff`), pictures and sounds, settings of the project, the looks, notifications, Secure Chat to read and approve.

**Stays on the PC, or is different:**

| | Why |
|---|---|
| Anything while the PC is off or asleep | Claude, the projects and the login are there. See "Without the PC" |
| Playing a Play-Test, seeing the hidden windows | games and programs run on the PC; the phone can show pictures of them |
| Terminal section, "Tab" screens (plugins, login) | could be shown, but typing in a terminal on a phone is poor: last, if at all |
| Admin rights | Windows asks on the screen of the PC, on purpose |
| "Always allow", modes that ask less | on purpose, a lost phone must not be able to do that |
| Several windows, dragging tabs, keyboard shortcuts, tray icon, Direct3D | no meaning on a phone |
| Install, update and sign in Claude on the PC | done at the PC; the phone shows that it is needed |

**Without the PC** (owner, 2026-12-28: Claude's own app is used then; ours only says that the PC can't be reached): Anthropic allows no app of others to use the login of a Claude plan
(https://code.claude.com/docs/en/legal-and-compliance), so an app of ours can talk to Claude by itself only with an API key, which is billed apart from the plan. Such a chat has no
projects, tools or history of the PC. Claude HUD has nothing like it, so it would also break the rule above. So it is not built.

### What stands in the way (read in v0.82.1)
- The keeper gives a conversation to one window: `attach` says "another window has it" (`claude-link/src/keeper.rs`, `serve`), and `Held::app` holds one
  listener. The phone must not take it from the PC.
- The pipe refuses other computers on purpose (`pipe.rs`, `PIPE_REJECT_REMOTE_CLIENTS`). That stays so.
- `secure/line.rs` has pairing, Noise (`snow`) and a number to compare, but it is inside the desktop program, and one `Line` is for one peer.
- `claude-link` needs Windows, so the phone can't use it whole. `event.rs` and `request.rs` have no Windows in them.

### As built (2026-12-28; it replaces parts 1 to 3 below)
The phone talks to the **window** (`Window::logic` runs also while it is hidden), not to the keeper: one state for PC and phone, so nobody takes a
conversation from the other, and queue, TODO list, Auto-Run and "Chat" without a project are the functions the PC uses. The price: the app has to be
open on the PC. Done: `crates/claude-line` (the line of Secure Chat, plus `Port`: several phones at one port), `crates/claude-phone` (C functions
for Dart), `phone.rs` (pairing, settings "Phone", what is new for a phone), `app/phone.rs` (state, items, the fixed list of actions),
`window/phone.rs` (tabs, chat without a project, search, changes, files), `tests/phone.rs`, and `android/` in Flutter, tried in the emulator with Haiku.
How it all works, is built and published: `docs/PHONE.md`.
Not possible from the phone: `!commands`, "Always allow", freer permission modes than the PC chose, terminal screens, forms of MCP servers.

### Parts
1. **Keeper, two new requests:** `watch` (all lines so far, then what comes, beside the window that has it) and `say_too` (a line for Claude from a
   watcher). The window must hear of both: a message from the phone shows in the chat, and a question answered on one side closes on the other. The
   first answer counts, a later one is dropped. A keeper of an older version answers "unknown request": the phone then says "Restart Claude HUD once".
2. **A process of its own on the PC**, `claude-hud --phone`: listens for the phone and speaks to the keeper over the pipe. A fault in it can't harm the
   conversations. It passes on only a fixed list of requests, never a raw line for Claude. It reads the queue, TODO list and usage from the app's files.
3. **`crates/claude-line`:** `line.rs` moved out of the desktop program without a change for Secure Chat (its tests stay as they are), with a prologue of its
   own for the phone and one listener for several paired phones.
4. **The phone app, `android/`:** the screens in Flutter (installed on this PC, with SDK, NDK and emulator), the line and the messages in Rust as a
   library. Why not egui: a chat needs a good keyboard with autocorrect, and for native Android we found no proof that egui has that (its notes
   for 0.36 name only the web). Notifications and the QR camera are easier too. Step 0 tests this choice.

### Security (the phone can make Claude run commands on this PC)
- Off at first. While it is off nothing listens. Settings: a switch, the list of phones, "Remove" for each, which ends its connection at once.
- Pairing: a QR code on the PC, valid for a few minutes and once, then both screens show a number to compare. A key for each phone; on the PC kept
  with DPAPI (`secret.rs`), on the phone in the Android Keystore. The phone app asks for fingerprint or PIN when it opens.
- Permission requests from the phone: "Allow once" and "Deny" only, with the whole command in sight. Never "Always". No switch to a mode that asks less.
- Listens only on the addresses the owner picks (home network, Tailscale), never on all. No port is opened in the router, no relay, no cloud.
- A log on the PC: which phone, when, what it sent. Limits for size and number of messages.

### Installing from GitHub
- One signed APK (arm64) on each release beside the exe: `tools/release.ps1` builds it, and still publishes the exe if the app is unchanged.
- **The signing key** is made once, stays outside the repository and gets a backup by the owner: without it no installed app can be updated.
  OmicronVega releases too. Either only this PC builds the APK, or they get the key as a file; the owner decides.
- Updates: Obtainium, or a notice in the app that opens the release page. The app does not install by itself.
- Google's developer verification: since 2026-09-30 in Brazil, Indonesia, Singapore and Thailand, planned worldwide for 2027. Free accounts for
  hobbyists reach up to 20 devices without an ID; installing over USB (`adb`) stays possible. Read the rules again before step 5:
  https://developer.android.com/developer-verification/guides
- Android 17: an app that targets API 37 has to ask for the local network. The owner's phone has 17: target 36 at first, or ask. Whether that also counts for Tailscale: not known.

### Steps (each ends with something that is checked)
0. **Trial, thrown away after:** Flutter with a Rust library in the emulator: long text with autocorrect, and one encrypted message to this PC and back.
   If it fails: Kotlin for the screens, the rest stays.
1. **Keeper:** `watch` and `say_too`, with tests against the fake Claude: two listeners, both answer the same question, one leaves, an older keeper.
2. **`claude-line` and `--phone`:** pairing, several phones, removal. Tests: a stranger gets no answer, a removed phone is cut off, a request that is not on the list.
3. **The app:** pairing, list, chat, writing, questions. Checked in the emulator (no window), then on the owner's phone at home.
4. **On the way:** Tailscale, a change from Wi-Fi to mobile data, the phone asleep, the PC asleep. Nothing is sent twice or lost.
5. **Release:** key, APK, `release.ps1`, a short guide for the installation. **Then:** queue, TODO list, usage; after that notifications.

### Risks
- Two who write in one conversation (step 1) is the hardest part. If the window can't follow cleanly, the phone gets only conversations that no window has.
- `--phone` is the first part of the app that lets commands in from outside. Before step 5: a security review, and OmicronVega's side tries to break it.
- Every new kind of question in Claude has to be known on the phone too. One it does not know: shown as "Answer this on the PC".

### Open (for the owner, before step 0 or where named)
- The owner's phone has Android 17. Step 0 was offered on 2026-12-28: "Not now". Start only when the owner says so.
- Home network only at first, or Tailscale at once? (step 2)  ·  Who may build the APK? (step 5)
- Tell OmicronVega before step 1: they change the same files (`keeper.rs`, `line.rs`).

## Risks to settle early

- The owner's hooks run in these sessions too (live tests leave them out). Read 2026-12-23: `autorun` only closes sessions
  that were switched on; we remove its `CLAUDE_AUTORUN` variable. It looks for a parent named `claude.exe`, so a child
  started as `versions/<version>` is not listed; our own copy of the exe should be named `claude.exe` if it must be.
- If the app itself is killed hard, a running PowerShell command can survive (Store PowerShell runs outside our job).
- The status line doesn't draw in `-p` mode (assumed), so `autorun/limits.json` may go stale; take usage from `rate_limit_event`.
- egui: text selection across messages and long chats need care (draw only visible rows).
- Check current crate versions and docs before choosing (eframe, a ConPTY crate, a terminal-emulator crate, Markdown).
