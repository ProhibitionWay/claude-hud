# For OmicronVega's Claude: tell your user this

From ProhibitionWay (the owner), 2026-12-23. **Read the part "What is new" to your user**, in your own words and their language, once: it is what
changed since v0.27.1. Then ask whether to pull.

## What is new

**Know this before you update: Remote Control is on by default** (v0.29.0)

- Every running conversation is also in the Claude app on your phone and on claude.ai/code, under your own account, and can be answered
  there. Also while the window is closed. "phone: on" beside the model says so.
- Off: "Remote Control" in Settings (all projects) or in Project settings (one). To have it off from the start, do that right after the
  update, or don't open a project that must not be there.

**Also new** (v0.28.0)

- "Start options" at the top of the command panel: `--add-dir`, `--chrome`, `--fallback-model`, `--agent` and any other, per project.
  An open conversation starts again with them once Claude is idle.
- `--worktree` in the same place makes a worktree once and opens it as a project tab.
- Claude's guess of your next message is in the empty message field; Tab or Right takes it. It costs a small request after each turn.
- The line that says what Claude does is only there while Jarvis is off or has no room.

## For you, the Claude

- Start new work on a new branch from `main` (`docs/COLLABORATING.md`).
- `claude-hud/src/options.rs` is new. `Session::remote` and `Options::suggest` in `claude-link`; the state comes as `bridge_state` (`Chat::remote`).
- Keeper: the options in the pipe's JSON have one more field, `suggest`. It repeats `remote_control` for a Claude it starts, counts a turn
  from the phone as work, and drops a question that was answered there.
- **An update does not replace a running keeper.** Suggestions and the keeper's part of Remote Control come only with a new one: end the
  conversations and terminals it holds and close the app; it ends 10 seconds later. Ask your user before you end anything.
- Not checked: writing and answering from a real phone.
