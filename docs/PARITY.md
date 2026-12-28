# Parity with the terminal version

One line per feature (Claude 2.1.357, 2026-12-23). **Native**: in our window. **Tab**: works in the `claude` tab, one click away, by the
command panel's "Screens in the terminal". **Missing**: nowhere in the app, or nobody looked yet.
Tested: T = automatic test, L = live test with the real Claude, - = not checked.

| Feature | Where | Tested | Notes |
|---|---|---|---|
| Chat, streaming, stop | Native | T L | Stop button itself by hand: open |
| Tool cards, diffs, folded steps | Native | T | |
| Permissions: allow, deny, always | Native | T L | "Always allow" keeps a rule for the project in the app; edits: for the conversation |
| Questions, plan mode | Native | T L | |
| Model, effort, permission mode | Native | T L | Settings, "Project settings" (Ctrl+,), the defaults for all projects under "Global settings"; Shift+Tab for one conversation |
| Skills on and off | Native | T L | per project, with advice from a small Claude (own and used skills always stay); `/skills` in the tab changes Claude's own files |
| Slash commands, skills | Native | T L | reported by Claude, new ones appear by themselves |
| `@files` and folders | Native | T L | menu from `git ls-files`, else the folder; Claude reads the file |
| `@agent-Name` | Native | T | in the `@` menu; Claude notes it as `agent_mention` (tried by hand over the protocol) |
| `@` for MCP resources | Missing | - | the protocol does not list them |
| Paste, drop, pick a picture | Native | T L | longest side 1568 px; a file copied in Explorer can't be pasted, drop it |
| Pictures in the chat | Native | T | the owner's and those in results; larger under the mouse, a click shows one large, where the mouse wheel zooms and dragging moves it |
| All pictures of a conversation in a list | Native | T | a panel at the right, collapsed at first; the newest at the bottom, click and menu as in the chat. Sounds that Claude sends (`SendUserFile`) stand among them as squares with a button to play, stop and replay; the mouse wheel over one changes the volume of all (`Cache::square`, `Cache::wheel`, `sound.rs`) |
| PDF | Native | - | mention it with `@` |
| `!command` | Native | T L | runs in PowerShell; Claude gets the result with the next message, not at once |
| Messages while Claude works | Native | T L | above the field, grey until Claude reads them; Up or Edit takes one back (`cancel_async_message`), Enter or Send now stops the step (`interrupt` with `send_now`) |
| Marks for the own messages beside the conversation | Native | T | on at first: "Show marks for your messages beside the conversation". A click brings that message to the top (`marks.rs`) |
| Copy by selecting, as in a terminal | Native | T | on at first: "Copy selected text by itself". It says "copied N chars to clipboard". Meanwhile the conversation stands still: "Hold the conversation still while you select text" (`select.rs`, `App::held`) |
| Messages at a set time | Native | T L | ours, not in the terminal: the clock button left of the microphone. The app waits, so no tokens; it has to be open with the project (`timed.rs`). "When idle" instead of a time: once nothing goes on in that conversation for 10 seconds (`Chat::at_rest`), one message at a time, the topmost first (arrows change the order, `timed::shift`); one that still waited when the app or project was closed is "Not sent" and waits for the owner |
| Old messages and pictures leave the memory | Native | T | ours: "Keep in memory of each conversation" in the settings, messages and pictures each since the last 2 compactions at first. The files stay; "Show earlier messages", "Show the picture" and the search bring them back |
| White window without a monitor (remote desktop) | Native | T L | ours, off at first: "Draw with Direct3D 12" in the settings (`drawing.json`). Measured 2026-12-25 on an RX 7900 XTX with no monitor connected: OpenGL 100% white, Direct3D 12 and Vulkan right; about 90 MB more memory |
| First start: install Claude, sign in | Native | T | ours: a page with two buttons (`setup.rs`), Anthropic's installer and `claude auth login` run in a terminal on it. The app only asks `claude auth status` whether somebody is signed in. The real installer on a PC without Claude is not checked |
| Parked questions, while the owner is away or always | Native | T L | ours, off at first: "Park questions" in the settings, `docs/AUTORUN.md` |
| One test or big build at a time over all projects | Native | T | ours, off at first: "One test at a time" under CHECKS in the settings, `docs/CHECKS.md`. The queue is shown above the mascot (`queue.rs`) |
| Timers that Claude sets itself | Native | T L | ours: a line above the message field with the next time. Read from the answers of `CronCreate`, `CronList`, `CronDelete` and `ScheduleWakeup`, so no tokens (`timers.rs`) |
| `#` | Native | - | no special key: Claude reads it as a message and saves the memory itself (tried over the protocol) |
| Conversations: list, resume, search, new | Native | T L | |
| `/clear`, `/compact`, `/context`, `/usage` | Native | T | |
| Usage limits, context share, cost, pace | Native | T L | bars left of the message field (`gauges.rs`), kept right by `get_usage` while nothing runs. A click on them: "Where does it go?" (`usage.rs`), what uses the limits and what fills the context |
| Compacting by itself at a limit, working by itself | Native | T L | app default and per project; `docs/AUTORUN.md` |
| Going on after the usage limit resets | Native | T | what the limit stopped; never seen with a real reset yet |
| Several conversations at work at once | Native | T L | one that works goes on when another is opened: "At work" |
| Several projects open | Native | T L | a tab each, with its own Claude, message and terminal; the tab shows asks, working, done |
| Going on while the app is closed | Native | T | conversations and terminals, a setting; icon by the clock: `docs/KEEPER.md` |
| Rewind | Native | T L | "Go back to here" on a message; not past a compaction. Text and pictures of that message come back to the field |
| Branch | Tab | - | |
| Background tasks | Native | T L | list with time and Stop; their output: Tab |
| Agents | Native | T | their steps are in their card; managing them: Tab |
| Permission rules | Native | T L | Settings, "Project settings" (`/permissions`), per project and as defaults; those in Claude's files are shown, changing them: Tab |
| MCP servers | Native | T L | on or off per project and as defaults, how each is doing, reconnect (`servers.rs`); adding, removing, sign-in: Tab |
| Plugins, hooks, memory, settings | Tab | - | hooks of the owner run in our sessions too |
| Review of all changes (`/diff`) | Native | T | since the last commit, from git; a click on a line writes about it. Changes per turn: missing |
| Copy an answer | Native | T | a button beside each reply |
| Export | Tab | - | |
| Voice | Native | T | microphone button; the dictation of Windows (`claude-media/src/voice.rs`), not Claude's own. Real speech: by hand, open |
| Remote Control | Native | T L | on for every conversation at work, also without the window; a setting per project and for all. Writing from a real phone: by hand, open |
| Teleport, desktop, mobile | Tab | - | |
| Login, logout, plan | Tab | - | the app never touches the login |
| Themes | Native | T | "Theme" in Settings: JARVIS, "Night City" (with Cyber: `face.rs`) or "Claude terminal" (with Clawd in place of the ring and of Jarvis: `clawd.rs`; the snow of Anthropic, while they have it on: `season.rs`); those of Claude itself only in the tab |
| Status line, vim keys, own key bindings | Tab | - | our own keys instead |
| Start options (`--add-dir`, `--chrome`, `--fallback-model`, `--agent`, others typed) | Native | T L | "Start options" in the command panel, per project; `claude-hud ... -- <options>` for all |
| `--worktree` | Native | T | in the same place; made once and opened as a project tab. Removing one: `git worktree remove` |
| Suggested next message | Native | T L | in the empty message field, Tab or Right takes it; a small request after each turn; off for all projects in the settings of the app |
| Questions from MCP servers (elicitation) | Native | T L | forms and web pages (`form.rs`); a keeper from before v0.32 still refuses them |
| To-do list | Not wanted (owner, 2026-12-23) | - | 2.1.357 does not give Claude those tools (`TaskCreate`...) unless `CLAUDE_CODE_ENABLE_TODO_TOOLS`/`_TASKS` is set. What is open in the project is another list: `docs/TODO-LIST.md` |
| Updates | Native | T L | checked before use |

## Gaps found on 2026-12-23 (second look, 2.1.357; from our code, `--help` and the changelog, not tried live)

1. **"Tab" needs an idle Claude.** `open_tab` refuses while Claude works or asks, so `/btw`, `/background`, `/export`, `/memory` and `/status`
   can't be used mid-turn as in the terminal. `side_question` is in Claude's `capabilities`, so `/btw` could be native.
2. **The tab ends what runs in the background.** It closes Claude first and checks `busy` and questions, but not `chat.tasks`.
3. Built 2026-12-28 (`chat.rs`, `notice`): steps blocked without asking, notices of Claude Code and of hooks, another model that took over. Seen for real:
   only `permission_denied`; the others are built from the types of the Agent SDK. Still ignored: `memory_recall`, `task_progress`, `hook_*`.
4. **No trust question.** With `-p` Claude skips it, and settings files with mistakes are ignored without a word (`--help`). We show neither.
5. Built 2026-12-23 (`watch.rs`): a click on background work shows its output, or the steps of the agent.
6. **Recall (Up)** knows this conversation only; the terminal has a search through earlier prompts (Ctrl+R). Search in the text (Ctrl+F: this chat,
   the project, all) is built (`find.rs`).
7. **Smaller:** `/diff` per turn and for several repositories; a session of another account (`--allow-account-switch`); background sessions
   (`claude agents`, `attach`); plugins' own panes (mods).

## Next, in this order

1. Phase 5 in the plan. The rest of the list above works in the tab.
