# Parity with the terminal version

One line per feature (Claude 2.1.357, 2026-12-23). **Native**: in our window. **Tab**: works in the `claude` tab, one click away, by the
command panel's "Screens in the terminal". **Missing**: nowhere in the app, or nobody looked yet.
Tested: T = automatic test, L = live test with the real Claude, - = not checked.

| Feature | Where | Tested | Notes |
|---|---|---|---|
| Chat, streaming, stop | Native | T L | Stop button itself by hand: open |
| Tool cards, diffs, folded steps | Native | T | |
| Permissions: allow, deny | Native | T L | "always allow" replies: open |
| Questions, plan mode | Native | T L | |
| Model, effort, permission mode | Native | L | Shift+Tab for the everyday modes |
| Slash commands, skills | Native | T L | reported by Claude, new ones appear by themselves |
| `@files` and folders | Native | T L | menu from `git ls-files`, else the folder; Claude reads the file |
| `@` for agents and MCP resources | Missing | - | the menu lists files only; typed by hand: not checked |
| Paste, drop, pick a picture | Native | T L | longest side 1568 px; a file copied in Explorer can't be pasted, drop it |
| Pictures in the chat | Native | T | as a count, not drawn |
| PDF | Native | - | mention it with `@` |
| `!command` and `#` | Missing | - | the terminal section runs commands, but Claude does not see them |
| Conversations: list, resume, search, new | Native | T L | |
| `/clear`, `/compact`, `/context`, `/usage` | Native | T | |
| Usage limits, context share, cost | Native | T | |
| Several conversations at work at once | Missing | - | 3d in the plan |
| Rewind, branch | Tab | - | the protocol has `rewind_files` (L); no native view |
| Background tasks | Tab | T | natively only a count and a note at the end |
| Agents | Native | T | their steps are in their card; managing them: Tab |
| MCP, plugins, hooks, memory, permissions, settings | Tab | - | hooks of the owner run in our sessions too |
| Review of all changes (`/diff`) | Tab | - | single diffs are native |
| Export, copy the last answer | Tab | - | |
| Voice | Tab | - | |
| Remote Control, teleport, desktop, mobile | Tab | - | |
| Login, logout, plan | Tab | - | the app never touches the login |
| Status line, themes, vim keys, own key bindings | Tab | - | our own look and keys instead |
| Start options (`--worktree`, `--add-dir`, ...) | Missing | - | `claude-hud ... -- <options>` passes them on |
| Updates | Native | T L | checked before use |

## Next, in this order

1. Rewind and background tasks as native views (how: "Rewind and tasks" in `PLAN.md`).
2. `!command`, `@agent`: first find out what the protocol does with them.
3. Pictures drawn in the chat, "always allow".
