# Checks of Claude's work

On in every project. Each can be switched off for one project (Project settings, CHECKS) or for all (Settings, defaults for projects).
A switch counts at once, also in a conversation at work.

| Check | What it does |
|---|---|
| Design check | Before Claude first changes code in an area, it writes a short file: what the design documents say (exact quotes), which code it builds on, which usual solution it avoids. The app compares the quotes with the files and refuses the change until they are right. Only in projects with design documents: `.md` or `.txt` with "design" or "gdd" as a word in the name or a folder, or those named in the settings. "Skip design check" in a message turns it off for that conversation. |
| Cause check | When Claude says why something happens, it has to name the line of code that decides it. The app looks whether that line stands there; if not, Claude is sent back to read. Also in questions to the owner. |
| Mistake rules | An error that comes up in 3 conversations of a project: Claude writes a rule against it. The app tries it on the calls of the last conversations, then lets it only watch for 5 more. No false alarm: it refuses such calls from then on and says what to do instead. One false alarm: it is off for good. The rules are on the settings page and can be removed there. |
| Large note files | Says in the chat when a file that is in every conversation (`CLAUDE.md`, rules without `paths:`) is over 10 KB. Once, then again after a week or when it has grown by a tenth. |
| Close test programs | Claude is told once in each conversation, and again after a compaction, to close a game, editor or server that it opened for a test once it no longer needs it. One that waits for the owner's own test stays open. Only told: the app ends no program itself, since it can't know whether one is still needed or whose it is. |

## How it works

- `initialize` gets `hooks` with callback ids; Claude then sends `control_request` / `hook_callback` before and after its steps
  (seen with 2.1.358). So nobody's settings or hooks are touched, and hooks of the owner run beside ours. A Claude that does not know
  this starts and works without checks.
- `claude-link/src/judge.rs` answers in a thread of its own, in the process that holds Claude: the keeper, or the app without one. The
  lines do not reach the app. `claude-hud/src/checks.rs` decides. A fault there lets Claude go on.
- **A running keeper keeps its old code:** after an update the checks come with the first keeper started new (`docs/KEEPER.md`).
- Nothing is held up for good: the cause check sends back at most 2 times and the design check 4 times after each message of the owner.
- Claude hands in its files with Write into its temporary folder, with the conversation's id in the name.
- What is kept: `%APPDATA%\claude-hud\checks\`: one file per project (mistakes, rules, sizes told), `sessions\` (what a design check
  covers), `log.txt` (every decision).

## What it costs

Measured in one game project where the same checks ran as scripts before: a design check about 7,000 to 15,000 tokens for each area
(mostly reading the documents), and about 1 in 3 cause checks was needless. The app itself uses no tokens.
