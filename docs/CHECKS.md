# Checks of Claude's work

On in every project, except "One test at a time", which is off until it is switched on. Each can be switched off for one project (Settings, "Project settings", Checks) or for all ("Global settings", Checks).
A switch counts at once, also in a conversation at work.

| Check | What it does |
|---|---|
| Design check | Before Claude first changes code in an area, it writes a short file: what the design documents say (exact quotes), which code it builds on, which usual solution it avoids. The app compares the quotes with the files and refuses the change until they are right. Only in projects with design documents: `.md` or `.txt` with "design" or "gdd" as a word in the name or a folder, or those named in the settings. "Skip design check" in a message turns it off for that conversation. |
| Cause check | When Claude says why something happens, it has to name the line of code that decides it. The app looks whether that line stands there; if not, Claude is sent back to read. Also in questions to the owner. |
| Mistake rules | An error that comes up in 3 conversations of a project: Claude writes a rule against it. The app tries it on the calls of the last conversations, then lets it only watch for 5 more. No false alarm: it refuses such calls from then on and says what to do instead. One false alarm: it is off for good. The rules are on the settings page and can be removed there. |
| Large note files | Says in the chat when a file that is in every conversation (`CLAUDE.md`, rules without `paths:`) is over 10 KB. Once, then again after a week or when it has grown by a tenth. Claude is told in each conversation, and again after a compaction, to move the less needed parts word for word into files read only when needed, after its task. Only told. |
| Close test programs | Claude is told once in each conversation, and again after a compaction, to close a game, editor or server that it opened for a test once it no longer needs it. One that waits for the owner's own test stays open. Only told: the app ends no program itself, since it can't know whether one is still needed or whose it is. |
| Tidy TODOs | Claude keeps the project's TODOs with one command instead of editing files, asks before it adds one, and cleans old ones a few at a time. |
| One test at a time | **Off at first.** Only one project at a time runs a test, a game opened for the owner to try, or a big build. A command that starts one while another project is at it is refused, and Claude lets the app wait in the background until it is its turn. |

## Tidy TODOs

Asked for by OmicronVega (2026-12-30): TODOs were added without asking, never looked at again and mostly outdated. `tidy.rs`.

- One file per project, `docs/TODO-ITEMS.md`, with contents at the top. Claude does not read it: `claude-hud --todo <settings folder> <project>`
  with `areas`, `list [area]`, `show CODE`, `add`, `checked CODE`, `block CODE`, `unblock CODE`, `done CODE`, `next`, `old-done KEY`.
- An item: a code (`SND-4`, never used twice), type, title, added, last checked, blocked (why), done when, why not done, references.
- **Written by hand:** when a reply ends, the app looks for TODOs that it put into notes files (unticked boxes, entries of the old
  lists, bullets below a to-do heading; not in `.claude` or `archive`). More than at the owner's message: Claude is sent back once per
  message to keep them with `add` and take them out. A to-do written as running text is not seen.
- **Cleaning is enforced:** when a reply ends whose task changed or ran something and `next` was not run often enough, Claude is sent
  back once for that message, with the next old TODO. A reply that settled an old TODO (`old-done`, `done`, `checked`) is the
  owner's answer about it and no task: nothing more is due.
- **The answer comes first:** the keep or drop question about an old TODO is an `ASK LATER:` line at the end of the reply, which the
  app asks after it.
- **Category:** the owner picks it; `add` refuses one that is not there unless it says `new_area` (told to set it only for one the owner chose).
- **Side panel:** the new items come straight from the file, without Haiku; the panel has four sections: Fresh TODOs, Blocked TODOs (each with its reason), Expired TODOs (not checked for the stale time) and Old TODOs (from older lists).
- **Stale:** not checked for 3 days (settings).
- **Blocked** (owner, 2027-01-02): when Claude can't finish an item, it runs `block CODE` with the reason; "Waiting on" of older files counts as this. A stale blocked item is checked by `next`: gone, `unblock`; else `checked`, without asking the owner. AC-AutoTODOs and AC-AutoPilot take none of them.
- **Cleaning:** after each finished task `next` gives the next bullet of an older list (`TODOs.md` and names
  like it, at the top, in `docs`, in `docs/TODOs`), and once those are empty an expired item picked by chance, 1 at first (settings, 0: only when asked). While there is neither, Claude is not told to clean at all, and fresh items are never picked. Done ones are removed; for one still open Claude first researches whether it still matters, then the user chooses, with that finding and a recommendation.
- **Nothing to look up, not kept:** `add` and `checked` refuse an item without a reference that is there (a file of the project, or `user: …`). The "Tidy" button, `next` and the rule tell Claude to remove such an item, or one it does not understand, and to say so.
- Only told: whether Claude understands an item; the app does not see whether Claude runs `next` or asks before `add`. The side panel's list is made as before, from the files.

- **Codes in copies of a project:** `add` counts past the highest number in every copy of the repository that the app has settings for, also
  before they are merged.

## After an update
The keeper stays the old exe as long as it holds a conversation. Its checks therefore ask the installed app (`fresh.rs`, `--judge`, one helper
per conversation, started anew once the exe has changed), so new rules reach running conversations with their next message. The window's
own conversations ask it the same way. A conversation hears a rule once; it hears it again once its wording has changed, by an update or a
setting. "Do" and "Tidy" take their wording from the installed app while the window is still the older one. Without an
answer within 20 seconds its own checks answer. A new kind of hook (`claude-link/src/judge.rs`, `EVENTS`) still needs a new conversation,
and a keeper from before this has to end once.

## One test at a time

Asked for by OmicronVega (2026-12-25): five projects tested and built at once, with 3.3 of 63 GB of memory left. `turns.rs`.

- **Known by itself:** Unreal Engine: tests and games (`-game`, `-server`, `Automation RunTests`), builds (`UnrealBuildTool`, `Build.bat`,
  `RunUAT`), cooking, compiling all Blueprints. Also inside scripts, which are read up to three deep. Project files are free.
- **Other tools** are named in the settings, "Tests and builds": scripts, programs or the beginning of a command (`cargo build`,
  `run-tests.ps1`, `MyGame*`). With a minus before it: never counts. A program named in a project's own settings is that project's; one of a command that many have
  (`cargo test`) only if its command names the project's folder or it runs in it (`folder_of`); if that can't be read, if that project started something in the 10 minutes before. A batch file that runs a named program counts too, also behind another command (`python ask.py && Game.exe`).
- **A game nobody named** (`turns::opened`): a program whose file lies in the folder of a project counts if it was started since that project got the turn by waiting for a
  test or a game (`opened` in `turns.json`, 5 minutes, longer while it is at work). Not shells, tools such as Python, what a project brings along (`.venv`, `node_modules`) and build scripts; a minus
  before its name leaves it out. Opened without a turn it is not noticed: to have it held back it must be named, as above.
- **Also with `window_open`**, the tool for programs on the hidden desktop (`turns::given`): what it opens is looked at like a command. In conversations whose keeper is new.
- **Whose program it is:** by the folder in its command, then by who names it, then by the folder it runs in, then by who started something in the 10 minutes before.
  If nobody fits, all projects wait for it.
- **The turn:** first come, first served; one project at a time, or as many as the owner allows (below). A project keeps it while something of it runs. 15 seconds without a test end it (tests have gaps), or none if
  the project itself is waiting again; then it
  is kept 5 minutes for the next one. A game that has been open for 4 hours, with nobody at the PC for one, no longer counts.
- Claude waits with `claude-hud --wait-turn <settings folder> <project> play|test|package|compile` (the word decides the order, `Kind::word`), a background command, so no tokens. The look after quiet background jobs leaves it out.
- **Not covered:** play inside an open Unreal editor, programs that Windows does not let us read, a Claude outside this app without the hook below. A project
  with the check off does not wait, but the others wait for its programs.
- **On screen** (`queue.rs`): above the mascot, while something runs or waits and there is room for the conversations: who is at work and for
  how long, who waits in which order, the place of this project, and what each task usually takes. That is the middle one of its last 15 runs
  (`took` in `turns.json`), of this project or else of any; without one it says so. A run counts from its start until none of its programs
  has been seen for 30 seconds, and only if somebody looked all the time: the window every 5 seconds while it is drawn, a waiting project every 5.
- **Kinds:** each line says Auto-Test, Play-Test (a game opened for the owner to try), Package or Compile. By the name of the script, else by what is in
  it: one that builds and then tests is a test. Without runs of the same task, the estimate is that of
  the project's other tasks of its kind. A project that waits without having said for what waits as an Auto-Test and shows "Auto-Test?"; the text under the mouse names its last task.
- **The sign for a Play-Test** (`alert.rs`, `turns::plays`; Settings of the app, below the signs for a question): a notice on top of all windows, the taskbar and a
  sound, each with a switch; the sound has a choice of three and a volume of its own, 50% at first. For runs that the list calls Play-Test, once for each, looked for every 5 seconds, also
  while the window is minimized (`RequestPaintWhileHidden`: without it the notice would not be drawn). It takes no focus, not even when it is clicked (`place::on_top`). Not for one that began
  over a minute ago, a second start within 30 seconds, or a program of no project. A tool such as `cargo` that nobody announced is an Auto-Test.
- **The order** (`fresh.rs`, `queue.json`; Settings of the app, LIVE QUEUE): first come, first served, unless a project has a priority or Play-Tests
  go first. Waiting projects are moved with the arrows, by dragging or with a right click; that holds until the priorities are changed. A
  longest turn: after it, a project can't start its next task while others wait. Nothing that runs is stopped, except by the owner:
- **Queue order** (LIVE QUEUE, `live::Order`, `order` in `queue.json`): "Place in line" at first. Or by time, for the past 3 hours: "Longest wait
  first" (all waits of a project added up) or "Least hardware time first" (tests, Play-Tests and builds). A stopped one, Play-Tests that go first and priorities come before it; whoever asked
  first decides between equals. One moved by hand, and one that had its longest turn, keeps its place (`stays`), until the order or a priority is changed.
  The times are in `turns.json` under `spent`, noted at each look (`turns::spend`), in every order, so they are right 3 hours after the update. Sorted by `turns::line_up`. The list can show both ("Times"),
  and the text under the mouse always does.
- **Start now!** (right click on a waiting project; `turns::start_now`): ends the tests of the others at once, with all their programs and the script
  around them, up to but without their Claude (`claude_link::end`), and gives this project the turn. The stopped one is next, before everything else, and keeps that
  place until its Claude has noticed. That one is told with its next command, once in each conversation of the project (`turns::stopped`): stopped on
  purpose, no fault; first put right what the script would have put back at its end (it was ended by force); wait, then run the whole test again. Only for a project whose
  waiting command runs, and not while a program of no project runs. With several at once the menu names whom to stop ("Start now, instead of
  ..."); more than one is stopped only if one is not enough, as for a Resource Heavy project.
- **Tests at the same time** (LIVE QUEUE, 1 at first, up to 6): so many projects may be at it together (`Live::room`, `granted` in `turns.json`).
  The order stays strict: nobody passes one that waits, also not a Resource Heavy one that needs the PC empty, or it might never get its turn.
- **Resource Heavy** (LIVE QUEUE, "Projects", off at first): this project tests alone. It starts once nobody else is at it, and nobody starts beside it.
  *Claude chooses* (`Live::chooses`, asked for by OmicronVega) instead of On or Off: its Claude says `heavy` or `light` for each test, as the last word of the command that waits. A start without it is
  held back and not queued until it is said; while the project is at work, or was told to start, what it said holds, also for a further start. A `heavy` one waits for an empty PC, also beside a light test of its own.
  With one test at a time nothing is asked. A conversation whose keeper is older than this is not asked and runs as not heavy.
- **Run Play-Tests as Resource Heavy** (LIVE QUEUE, off at first; `Live::heavy_play`, asked for by OmicronVega): a Play-Test runs alone, as a packaged
  build does (`Live::alone`). The other tests of the same project are not Resource Heavy by it.
- **Longest test** (LIVE QUEUE, no limit at first; minutes, the same for all projects): Claude is told of it with a test it starts,
  every two hours at most, and when it has to wait. A test that usually takes longer is held back once, with the request to split it; the same
  command goes through after that. Nothing that runs is cut off. Not for Play-Tests and builds.
- **Close a Play-Test without you** (LIVE QUEUE, never at first; minutes; `Live::away`, `turns::presence`, `turns::put_off`): asked for by OmicronVega, since a game left open holds up
  all other projects. Nobody has touched the mouse or the keyboard for so long, and the Play-Test has been open for as long: the conversation that opened it is told to close it, put back what it
  changed for it, stop and wait. The app ends nothing itself. A question it has open to the owner is closed. A minute before, a notice asks "Still there?" (if notices are on): Windows does not count a controller.
  While nobody is there a Play-Test does not start, and one that waits keeps its place but holds up nobody. The same command a second time goes through as an Auto-Test: only Claude knows that a run needs nobody.
  Once the owner is back the conversation is told so. Two short messages, nothing in between. A conversation that can't be reached (its tab closed, its usage limit used up for over 10 minutes)
  leaves the game open. Refusing a start needs a conversation whose keeper is new; one outside the app waits with the usual command.
- **Work while waiting** (LIVE QUEUE, off at first): Claude is told to take other open work until its turn: nothing another Claude has taken in the
  notes they share, nothing the waiting test is to check, and in small steps so that it does not miss the turn. With Auto-Run it is sent on once
  for each wait if it stops (`Auto::ended`, known by the description of the waiting command, `turns::MEANWHILE`).
- **Builds** (LIVE QUEUE, "Builds"; `Live::free`, `Live::alone`). *Normal builds take a turn* (off at first): without it a Compile starts at once, holds nobody up and is
  not in the list; one that waits when it is chosen is let go at its next look. *Packaged builds take a turn* (on at first): a Package is the whole game made ready to hand
  out, `BuildCookRun` or a cook, also inside a script, or a script named like it (`PackageGame`). *Packaged builds are Resource Heavy* (on at first): that run is alone, as a
  Resource Heavy project is, but the tests of the same project are not; also a project that is at work already waits with it until the others are done. What is packaged and
  then tested is a Package. `RunUnreal` (Gauntlet) is a test. A command that builds and then tests counts as the test. A script that builds and then tests still takes its turn. Unreal has a lock of its own for each
  installed engine (`UnrealBuildTool.cs`, `SingleInstance`): a second build waits with `-WaitMutex`, without it it fails.
- **A Claude outside the app** can take part: `claude-hud --turn-hook <settings folder> [<project>]` as its `PreToolUse` hook for Bash and PowerShell.
- The queue is in `%APPDATA%\claude-hud\checks\turns.json`, each decision in `log.txt` there (`TURN`, `TURN waits`).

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
