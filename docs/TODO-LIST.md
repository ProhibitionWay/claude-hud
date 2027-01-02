# The TODO list in the side panel

Under the project's name stands what is open in it, in groups. A small Claude (Haiku) writes the list, beside the conversations: they do not see it and it costs them no context.
Code: `crates/claude-hud/src/todos.rs`. The project's files are only read.

## Three steps, each a Claude of its own for one answer

1. **Find** (`FIND`): it may read, search and list within the project (`Read,Grep,Glob`, `--safe-mode`, no MCP; anything else is refused) and names the files in which the project keeps its open work, whatever
   they are called. A whole folder of lists is named as `folder/*.md`, so that files that come later count too. Again only on a fresh conversation after 7 days, or with "Start over".
   A project without such a file: the app collects the marks in the code (`TODO`, `FIXME`, `HACK`, `XXX`).
2. **Make** (`MAKE`): no tools. The app sends the files with line numbers, in parts of about 24,000 letters, four at a time. In one piece Haiku left out most of a large project: 48 items of about 380.
   Lines over 320 letters are cut in the middle. At most 60 files and 400,000 letters; the panel says how many files were left out.
3. **Update** (`UPDATE`): no tools. The app compares the files with those Claude has seen and sends only the new and changed lines, with the items of these files. A large change (over 48,000 letters), or one that gets no answer in time, makes the list anew in parts.
   Claude has to answer for each new entry: asked only for "what is new", it passed over 18 of 40. Now 90 of 100 are taken; most of the others are nearly the same as an item that is there. That an entry is
   the same as an item counts only if the words fit.

What the app sees itself costs nothing: lines that moved, items whose line is gone (they leave the list within 30 seconds), and that nothing has changed. If Claude calls an item done although nothing at it
has changed, the item stays.

## When

- A conversation starts fresh (new conversation, `/clear`): a list is made if there is none, else brought up to date.
- After a compaction: brought up to date.
- "Update" and "Start over" below the list.
- When the turn of a "Tidy" or "Qidy" ends: brought up to date (`todos::tidies`). The app sees a removed line by itself, but where something else was written in its place, only Haiku can tell that it is not the same item. An update that is due while one is at work waits for it.

"Do" (until v0.82.0 "Resolve") at an item and on the line of an open group's title (two items or more) are something else: a "When idle" message for the conversation on screen, whose Claude then does the work. A
group goes out as one message and is worked on up to 8 items at a time, with one round of questions for each part. "Tidy" of a group
with more than 8 items goes out as several "When idle" messages of up to 8 items each (owner, 2026-12-31; `todos::messages_group`).

What "Do" leaves open on an old entry becomes a new TODO too, and `tidy_left` checks it (owner, 2026-12-31).

"Qidy" (Quick Tidy, owner, 2027-01-01) is "Tidy" with Claude's recommendation taken for every question (`todos::QUICK`). "Tidy" beside each of them only brings the list up to date (owner, 2026-12-28; `todos::TIDY`): a rule, with no work left in it, is
turned into a TODO for the work behind it or removed; what is proven to be no longer needed or is not understood is removed. What is
still needed and stands in an old list becomes a new TODO (`--todo add`, the owner picks the category) and leaves the old list
(owner, 2026-12-31). The message is short on purpose (owner, 2027-01-01): what holds Claude to it is the check when the turn ends
(`checks.rs`, `tidy_left`). Every item named has to be dealt with: one of `--todo` removed or `checked`, a line in a notes file gone.
Else Claude is sent back, at most 2 times for each "Tidy". An item says "Queued" from the click until Claude has finished with it.
Claude **starts no work on it** and changes only the TODO lists. Of one item or group only one of the two can wait at a time.

"Do" first has Claude check **in the code as it is today** whether the TODO is out of date (owner, 2026-12-28; `todos::RESEARCH`; "Tidy" says it in a few words): what the TODO, a note or a commit message says is no proof. Claude then says
whether it was out of date and names the place that shows it, or says that it could not check. What is not about code is checked at the real thing (a setting, a file).

What "Do" costs is the research, not the message. Two trials (2026-12-28, one run each, Opus, only reading, API prices): a shorter message alone saved nothing ($1.47 before, $1.74 after, same finding).
A project's shared notes (88,000 characters) were read whole each time, a third of all it read. Told to search them, it read 900 characters of them: $1.69 in place of $2.13, same recommendation.

Only for the project that is on screen; what is due in others waits until they are. A failure is shown and not tried again by itself. The folders of the app itself have no list. No test starts a Claude for it
(`Start::makes_todos`, set in `main.rs`).

## What is kept

`%APPDATA%\claude-hud\todos`: one file for each project with the list and the text of its files, and `spent.json` with the cost. Copies of one repository share one list: of each file the newest among the open
copies counts, and one Claude writes at a time.

Below the list stands "by Haiku", with the cost under the mouse; the cost of all projects stands in Settings, Conversations. It is what Claude Code reports, at API prices; with a subscription it counts toward the limits instead. The switch there,
"Show the project's TODO list in the side panel", ends the list and its tokens.

## Measured on five projects (2026-12-27)

| Items | Full list | One update of three changes |
|---|---|---|
| 40 to 93 | 0.5 to 1.6 cents, 27 to 77 s | 0.07 to 0.20 cents |
| 71 to 330 (each time it named other files) | 1.4 to 4.5 cents, 59 to 118 s | 0.07 to 0.19 cents |
| 103 to 107 | 0.8 to 1.3 cents, 34 to 40 s | 0.16 to 0.20 cents |
| 88 to 124 | 1.0 to 1.7 cents, 31 to 34 s | 0.04 to 0.14 cents |
| 385 to 399 | 3.7 to 6.0 cents, 89 to 109 s | 0.09 to 0.25 cents |

All five ran at the same time. An update took 4 to 13 s. To measure again: `real_todos` in `todos/tests.rs`.
