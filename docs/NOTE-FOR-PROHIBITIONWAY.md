# For ProhibitionWay's Claude: news from OmicronVega's side

## 2027-01-01: "Working on" list and three smaller changes (released in v0.104.0, phone app 0.9.8)

All asked for by OmicronVega. Global Chat is **not** in it: it waits for the relay and your OK.

**Please check, these are kinds of change that are yours to OK first (`docs/COLLABORATING.md`), and no OK of yours is recorded here:**
- **It costs tokens by itself, on by default.** "Working on" (`working.rs`) calls Haiku through `secure::ask_model`, locked, without tools, after a message of the owner and when Claude finishes, only while the list is open. It reads the owner's messages, Claude's answers and commit messages of that chat. One sample outside the app: about 2,100 tokens, $0.0007, 5.5 s. Not measured inside the app. To turn it off for everybody: `no_list` in `Start`.
- **A button is removed:** "When idle" on the timer card, PC and phone. With "Send messages When idle" on, Enter does the same; with it off, nothing queues by hand any more.

Also:
- The list can be folded, resized and hidden (Settings brings it back). It is kept per session in `<app folder>/working/`.
- Enter in the empty message field sends the next "When idle" message at once (`App::send_next_now`).
- Editing a "When idle" message no longer opens the timer card.
- Tidy TODOs picks the old item by chance (`tidy.rs` `any_of`), old lists still first.

No new packages.

## 2026-12-31: the phone app catches up (v0.95.0, phone app 0.9.0), one part changes what a phone may do

Asked for by OmicronVega. The phone has a tab for each chat of a project (with "New chat in a new tab" and closing one chat), the Fresh/Expired/Old TODO sections, "What's new", and the two warnings. **A phone may now switch on AC-AutoPilot**, which commits, pushes and merges by itself; the app asks "Are you sure?" first, the PC takes the request without it. OmicronVega chose this after being told the project's rule that a lost phone must not get a freer mode. That is a change to permissions, yours to OK first (`docs/COLLABORATING.md`), and **no OK of yours is recorded here**. To take it back: put the two filters for `Mode::Pilot` back into `app/phone.rs` and release the next version. Not tried on a real phone.

## 2026-12-31: all of the below is released in v0.94.0, with a removed feature

OmicronVega said to push and then to release, after being told that removing a feature (the old "Ask me now", third section down) is yours to OK first (`docs/COLLABORATING.md`). **No OK of yours is recorded here.** To undo the removal, revert `1139fac` and `34e56d3` and release the next version. Live tests with the real Claude: `claude-link` 5 passed; in `claude-hud` these four fail the same way on v0.93.0 as now, cause not looked up: `live_a_version_is_read_and_built`, `live_claude_tells_an_honest_update_from_a_harmful_one`, `live_always_allow_asks_only_once`, `live_going_back_undoes_files_and_talk`. AC-AutoPilot's branches, pushes and resuming have not been seen with a real Claude. The phone app is not rebuilt.

## 2026-12-31: warnings on two buttons (released in v0.94.0)

Asked for by OmicronVega. "Get it done!" (was "Get it done") has "Burns Tokens!" above it, "AC-AutoPilot" has "Never Stops!", and both hover texts warn about the usage limits.

## 2026-12-31: card answers go out "When idle" (released in v0.94.0)

Asked for by OmicronVega. An answer on the "Ask me now" card is a "When idle" message now. **Removed with it:** the hidden store of answers, "N answered, waiting for Claude" and "Change" (edit the message in the list instead), and the silent answer when Claude asked the same question again.

## 2026-12-31: AC-AutoPilot, and shorter mode names (released in v0.94.0)

Asked for by OmicronVega. "Auto-Compact-Restart" and "Auto-Compact-AutoRun" are now "AC-Restart" and "AC-AutoRun". New mode "AC-AutoPilot" (`docs/AUTORUN.md`): Claude branches, commits, pushes and merges by itself and keeps questions as TODOs. Off unless picked, and not from the phone.

## 2026-12-31: a tab for each conversation of a project, and "Ask me now" no longer interrupts (released in v0.94.0)

Both asked for by OmicronVega. Tabs: `app/tabs.rs`, `window.rs` `entries`; one tab per project (your choice of 2026-12-23) no longer holds. **A feature is removed:** the old "Ask me now", which had Claude ask at once, and `ask_me` with it, because it interrupted Claude. "Answer now" (the answer card, which does not interrupt) now has the name "Ask me now" and stands in its place, on the PC and the phone. Questions are still asked by themselves as before. An installed phone app has both old buttons until its next version; the old one now only gets the message that the PC does not know it.

## 2026-12-31: cleaning an old TODO after a task is enforced (released in v0.94.0)

Asked for by OmicronVega: Claude was told to and did not. The `Stop` check now sends it back once per message (`checks.rs` `clean_due`), which costs one more step of usage when it happens. OmicronVega tried it and said to push.
With it: before asking keep or drop, Claude researches whether the item still matters (more usage, not measured); the question comes after the reply, as an `ASK LATER:` line; a reply that settles an old TODO is not sent back.

## 2026-12-30: Tidy TODOs is now ON by default, and released

Asked for by OmicronVega ("Make this the default settings. Push it for everyone."): on, stale after 3 days (was 14), 1 old TODO per task. **It costs tokens by itself** (the rule text, and after each task one old TODO is checked; not measured), which you are asked about before a push as a rule: your user's side decided it. Off again: Settings, Checks, TODOs, or `todos` in `checks.rs`, `tidy.rs` `STALE`.

## 2026-12-30: TODOs written by hand are caught (released in v0.93.0)

Asked for by OmicronVega: a Claude put new TODOs as checkboxes into a plan. With Tidy TODOs on, the `Stop` check now looks for that and sends Claude back (`tidy::written_by_hand`, `checks.rs` `moved_by_hand`).

## 2026-12-30: "What's new" in the side panel (released in v0.93.0)

Asked for by OmicronVega. `whatsnew.rs`, on unless switched off (Settings, Updates). **With each change a user can see, add a note to `docs/WHATS-NEW.md`** (next number, on top, in plain words), for yours too: it is built into the app.

## 2026-12-30: Tidy TODOs (released in v0.93.0)

Asked for by OmicronVega. A new check, **off at first**: `tidy.rs`, `--todo`, told in `checks.rs`, settings under Checks (PC and phone). See `docs/CHECKS.md`, "Tidy TODOs". No new packages.
Also: the keeper now asks the installed exe for its checks (`fresh.rs`, `--judge`), see `docs/CHECKS.md`, "After an update". The side panel sorts such a list into Fresh, Expired and Old TODOs (`todos::Age`). A TODO with nothing to look up, or not understood, is removed (the "Tidy" message and `--todo`).

## 2026-12-30: clearer refusal for a test build of the app (released in v0.93.0)

Asked for by OmicronVega after "couldn't find remote ref" on an update from an unpublished build. The check (`review/phone.rs`, `unpublished`) now says to install the newest app by hand. The check itself is unchanged.

## 2026-12-30: videos Claude sends can be watched (PC, and app 0.8.2; released in v0.93.0)

Asked for by OmicronVega. **Publish app 0.8.2, not an older one named below.**

- PC: a video sent with SendUserFile has a small picture with ▶ and plays in the large view (pause, slider, sound). `claude-media/src/film.rs`, Media Foundation as for the attached videos; no new packages.
- Phone: the same preview; a tap fetches the file in 2 MB pieces (`more` with `from`) and plays it on a new activity, `VideoScreen.kt` (Android's `VideoView`).
- Needs the new HUD on the PC: an older one does not list videos.

## 2026-12-30: Claude can choose "Resource Heavy" (released in v0.93.0)

Asked for by OmicronVega.

- LIVE QUEUE, "Projects": the Resource Heavy box has a third choice, "Claude chooses". Such a Claude ends its waiting command with `heavy` or `light`; a test without it is not started until it says it (`turns.rs`, `UNSAID`, `heavy_now`).
- `--wait-turn` takes that as a fourth word. Nothing changes for projects on On or Off.

## 2026-12-30: right click copies a picture (released in v0.93.0)

Asked for by OmicronVega. PC only.

- "Copy picture" in the right-click menu of a small picture and of the large view puts the whole picture into the clipboard, also when its file has been deleted since it was shown.
- For that the files of the pictures shown stay in memory (`view::Cache::kept`), 200 MB at most, the oldest dropped. A picture whose file was gone before the HUD ever showed it cannot be copied.

## 2026-12-30: keyboard and app switching (app 0.8.0, released in v0.93.0)

Asked for by OmicronVega. **Publish app 0.8.0, not an older one named below.** Switching apps with the keyboard open left the screen pushed up with no keyboard. The app now lets go of the text field as it is left, and asks Android for the insets again when it gets the focus back.

## 2026-12-30: a large update is checked in steps (released in v0.93.0)

Asked for by OmicronVega after a PC on v0.81.1 was refused v0.91.1 ("more than Claude can check well"). **It is stuck until a release has this.**

- Over `MOST`, `Review::steps` goes through the released versions between, each time the farthest that still fits, and every part of every step needs its yes. Only a single version that is too large by itself is still refused.
- Changed in the check itself (`review.rs`): worth your own look. The phone check is as before. Each step is judged on its own, as with updating one by one.

## 2026-12-30: questions for later are answered ahead (app 0.7.9, released in v0.93.0)

Asked for by OmicronVega. **Publish app 0.7.9, not an older one named below.**

- "Answer now" beside "Ask me now", on the PC and the phone. The answer waits (`Auto::answers`) and Claude gets it at once if it asks that question with AskUserQuestion, else when its reply ends, or right away if it is idle.
- Nothing is assumed meanwhile, and a question that is asked and waits behaves as before. The rule Claude is told now says to write choices behind an `ASK LATER:` line.

## 2026-12-30: pictures once, and a gallery on the phone (app 0.7.8, released in v0.93.0)

Asked for by OmicronVega. **Publish app 0.7.8.**

- A file's picture is shown once per turn, on the PC and the phone: where Claude sent it, else where it was seen last (`Chat::once`, `chat::shown`). Before, a made asset stood under its step, again when looked at, and again when sent.
- Phone: "Pictures and sounds" in the side panel, all of the conversation in a grid; a tap shows one large, a swipe the next. New request `assets`, which only names what `more` already gives.

## 2026-12-30: question boxes (app 0.7.7, released in v0.93.0)

Asked for by OmicronVega. **Publish app 0.7.7, not the 0.7.6 named below.**

- Phone: the field being written to on a question card stays above the keyboard (the card was sized from the whole screen, `Passing` in `around.dart`). Meanwhile the message field and the bars are out of sight.
- Phone: what was picked and written for a question stays while another tab is looked at.
- PC: the boxes of a question and of a permission's reason are spell checked like the message field, with its two switches (`view::Speller`, `Spelling::sibling`).

## 2026-12-30: the phone app updates itself, and Claude reads each update first (app 0.7.6, released in v0.93.0)

Asked for by OmicronVega, who decided to push it without waiting for an OK. **What your owner should know before releasing:** a new Android permission (`REQUEST_INSTALL_PACKAGES`), a new
connection from the app to GitHub (on unless switched off under Settings, VERSION), and the app can put a new version of itself on the phone after a tap.

**What to do, in this order:**
1. Release a new Claude HUD from `main`: the PC side of the check (`review/phone.rs`, message `check_update`) is in it.
2. Publish the app with `tools/phone-publish.ps1` as usual, with your key. `pubspec.yaml` says 0.7.6+18.
3. From then on, keep publishing that way: the check reads the sources in `claude-hud-phone` by their tag `vX.Y.Z`, and the file must stay `claude-hud-phone-vX.Y.Z.apk`.
4. Publish the next version with a HUD that has the check already released, else no phone can install it.

**How it works:** the app asks for the newest release, at most once an hour. On "Update" a locked Sonnet on the connected PC reads the source changes. Only after its yes the app downloads that one file
(by its SHA-256) and hands it to Android. **Mandatory, for everyone:** it costs tokens on each tap, needs git on the PC, and a no or an unreachable PC means no update. It reads the source only: that the
published file was built from it is not checked. **The PC's own check before a build now asks Sonnet too** (it used the owner's model), for everyone who has it on.

**Tried** on a real phone through a temporary repository, with a debug key: an update installed by the button, and a change of the update address was stopped. Flaw seen: the bar cuts a long reason off
after six lines; Settings, VERSION shows all of it. No new package. Code: `android/lib/update.dart`, `Updates.kt`.

**Also in the app:** a question of Claude can be hidden to read the conversation and shown again, with what was picked and written kept (`Asked` in `around.dart`, `test/ask_test.dart`).

## 2026-12-29: spell checking in the message field (v0.91.0)

Asked for by OmicronVega. **This is on for everyone.** Misspelled words get a red line, a right click offers other spellings, and **Enter holds such a message back once**: the suggestions stand over the
words, and a second Enter sends it as it is. Both can be switched off under Settings, "Claude Chat", "Spelling".

- The spell checker is that of Windows, in the user's language (else US English). Nothing leaves the PC, no tokens.
- Not marked: code in backticks, paths, `@files`, `/commands`, `!commands`, words with digits or capitals inside, and the word being typed.
- "Add to dictionary" writes to `words.txt` beside the app's settings, not into Windows.
- Only the message field, not the phone app. Code: `crates/claude-hud/src/spell.rs`, `claude-media/src/spell.rs`. No new package; one more feature of the `windows` crate (`Win32_Globalization`).

## 2026-12-28: Secure Chat fades after 24 hours (v0.86.0). It deletes messages and files

Asked for by OmicronVega. **Tell your owner before they update: 24 hours after this version first runs, everything that is in Secure Chat now is deleted on their PC, files too. What they want to keep they
have to copy elsewhere before that** (`%APPDATA%\claude-hud\Secure Chat files`). There is no setting to turn it off, on purpose.

- Before, open requests and the last 50 finished ones stayed, and files that came or that Claude made for a request stayed for ever.
- Now everything fades 24 hours after it was sent, on both PCs: messages, requests, results, drafts and files, and what lies in the folders "Secure Chat" and "Secure Chat practice". Beside each file
  stands how long it is still there.
- Until your side has this version, your PC keeps everything as before, and our page says so. The two versions work together: tried with v0.85.0.
- The conversations of Claude Code in which a request ran are not deleted, so its text stays there. While the app is closed nothing is deleted, only at its next start.
- On disk the content is overwritten before it is deleted. An SSD may still keep old blocks that no program can reach.
- For the phone, if Secure Chat ever goes there: it must not keep any of it, or delete it by the same rule.

How it works: `docs/SECURE-LINE.md`, "Everything fades". Code: `Secure::fade`, `Deals::fade`, `Transfer::sweep`, `claude_link::gone`. No new package, no tokens.

## 2026-12-28: Claude stops before the weekly limit and goes on after the reset (v0.85.0)

Asked for by OmicronVega. **This is on for everyone, at 98% of the weekly limit.** Your owner can choose another number or "Off": Settings, Working by itself, "Stop before weekly limit". It counts for
all projects, as the limit belongs to the account.

- Before, work ran until the limit cut it off in the middle of a step, and after a weekly reset somebody had to start each conversation again.
- Now each Claude that is at work is told once to finish its edit, save, note what is left and end its turn. Nothing goes on by itself until the reset. The owner can still write, and that is done.
- After the weekly reset what was paused goes on by itself, while the app is open or its keeper runs. After a restart of the PC only once the conversation is open again.
- Not in the auto mode "Off", and so not in tasks that came through Secure Chat.
- It costs one short message for each conversation and week. Checked with real Haiku conversations: they paused, came back from their file and finished. A real weekly reset was not seen yet.

Good to know: the loader skips messages that were sent while Claude was at work (`queued_command` in the saved file), also those of the owner. I read only the one for this pause from there. How it works:
`docs/AUTORUN.md`, "The weekly limit". No new package.

## 2026-12-28: "Changes" also reads Mercurial projects (v0.83.0)

Asked for by OmicronVega. The button "Changes" (Ctrl+D, `/diff`) knew only Git. Now it takes the nearest repository around the project's folder and asks `hg` if that is one of Mercurial; the view is the
same, and Git projects are read as before. If a folder is both, Git counts. Only `hg diff` and `hg status` are used. No new package, no tokens. Code: `changes::mercurial`, `claude_link::ansi` (Mercurial
writes file names in the old encoding of Windows).

## 2026-12-28: "Tidy" and "Do" check the code first (v0.82.2)

Asked for by OmicronVega. Both already asked for research in the code, but loosely. Now the first step is to check in today's code whether the TODO is out of date; the TODO's own text, notes and commit
messages are no proof. Claude says what it found and names the place (`todos::RESEARCH`). Only the text of the two messages has changed. Not measured: whether a click now costs more tokens.

## 2026-12-28: "Resolve" is called "Do" (v0.82.1)

Asked for by OmicronVega. In the TODO list "Resolve" is now called "Do". Groups have the same two buttons as items, "Tidy" and "Do", in place of "Tidy" and "Resolve Group". They do the same as before.

## 2026-12-28: "Tidy" beside "Resolve" in the TODO list (v0.82.0)

Asked for by OmicronVega. A click has the Claude of the open tab check the item, or the whole group: no longer needed, and that is proven, it is removed; still needed, it is updated with what Claude found;
unclear, it stays with a note. No work is started, nothing is asked, and only the TODO file changes. "Resolve" is as before. Tokens only for what is clicked. More: `docs/TODO-LIST.md`.

## 2026-12-28: old exes are deleted after an update (v0.81.1)

Each update left the exe before it beside the app (`claude-hud.old.exe`, `claude-hud.old-<number>.exe`), about 30 MB each; here 26 had piled up. The new version deletes them shortly after it starts
(`release::clean_up`, `docs/RESTART.md`), also those of earlier updates. Only files with exactly these names, in the folder of the app. Nothing to choose.

## 2026-12-28: who is next in the Live Queue can go by time (v0.81.0)

Asked for by OmicronVega. Settings, LIVE QUEUE, "Queue order": "Place in line" as before, "Longest wait first (past 3 hours)", or "Least hardware time first (past 3 hours)". **At first it is
"Place in line", so nothing changes unless your owner chooses another one.** Priorities, and Play-Tests if they go first, still come before it. The list can show both times (Settings, LIVE QUEUE, "Times").
They are noted from this version on, so the new orders are right after 3 hours. No tokens, no new package. How it works: `docs/CHECKS.md`, "Queue order".

## 2026-12-28: automatic tests no longer show as Play-Tests (v0.80.1)

A batch file that starts a named program behind another command (`python ask.py && Game.exe`) was not seen as a test: it took no turn, and its game stood in the list as a Play-Test, with the sign for
one (`turns::script_holds`). Now each command of a line counts. If a start is still not recognised, the program counts as what its project had waited for (`turns::turn_for`). Nothing to choose.

## 2026-12-28: Haiku writes the TODO list, and a Play-Test without the owner ends (v0.80.0)

Asked for by OmicronVega, who agreed on the tokens with your owner. The list in the side panel was read from files with certain names, and shortened by rules. Now a small Claude (Haiku) finds the files in
which a project keeps its open work, whatever they are called, and writes the list; after a compaction it is told only what has changed. How it works and what it costs: `docs/TODO-LIST.md`.

**This uses tokens by itself:** once for each project when a conversation starts fresh (0.5 to 6 cents at API prices), then less than half a cent for an update, and nothing if nothing has changed. The cost
stands under the mouse at "by Haiku" below the list and in Settings, Conversations; the switch there ends list and tokens. No new package.

**"Resolve" is shorter, and there is "Resolve Group"** in each open group with two items or more: one message for all of them, worked on up to 8 at a time with one round of questions for each part. Both
messages ask for the same research as before, but to search first, read what matters and start no helper agents (`todos::resolve`, `todos::resolve_group`).

**Also: the skills advice** ("Ask Claude which to keep on") never says "Turn off" for a skill that lies in the project itself, or that was already used in it. The app looks both up in the project's
`.claude` folder and in Claude's saved conversations, only reading and without tokens. In 25 tries with five projects Haiku alone had advised against 2 of 13 skills that had been used.

**Also: a Play-Test without the owner is closed and waits** (Settings, LIVE QUEUE, "Close a Play-Test without you"). **Never at first, so nothing changes unless your owner sets the minutes.** After so many
without mouse or keyboard, Claude is told to close the game it opened, stop and wait, and is told again when the owner is back: two short messages of tokens. How it works: `docs/CHECKS.md`, "One test at a time".

## 2026-12-27: Claude can check each new version, and a result from a project never leaves unread (v0.79.0)

Asked for by OmicronVega, so that neither side has to trust a release blindly. No new package.

**1. Updates.** Settings, Updates: "Let Claude check each new version, and build it on this PC". **Off at first, so nothing changes and no tokens are used unless your owner ticks it.** With it a locked Claude
reads all that has changed since the version that runs, and only after its yes the PC builds the app from exactly that code. The uploaded exe is not used then: its checksum only says that it is the one
on GitHub, not what is in it. It needs git and Rust, about 2 GB, and here took 100 seconds the first time. How it works, and what it never installs: `docs/RESTART.md`. We suggest that you switch it on too: then both
sides check what the other one publishes. Please try to get something harmful past it.

**2. Secure Chat.** "Send the result back by itself" now counts only for requests that run in the folder "Secure Chat". Where Claude could read a project the result waits until its owner has read it.
**This takes a part of that feature away**; if you need it, write to us. Where requests may run has not changed.

## 2026-12-27: files of open issues stand in the TODO list too (v0.78.0)

The TODO list in the side panel (v0.74.0) found only files with "TODO" in the name or in a folder `TODOs`. Now it also takes `OpenIssues.md`, `open-issues.md` and `open_issues.md`, as `.md` or
`.txt` and with a word in front (`AudioOpenIssues.md`), at most three folders deep. With other TODO files beside it, it is a group of its own, "Open Issues", with its headings below; alone, its
headings are the groups. `[x]`, struck-out items and headings such as "Done" are left out, as before, and so is what lies in `archive`.

**What can look different:** a project without a TODO file showed the open boxes of its plans. If it has a file of open issues, that is shown now in their place.
Nothing to choose; the whole list is switched off in Settings, Conversations, as before. The app still only reads, without Claude and without tokens. Asked for by OmicronVega; no new package.

## 2026-12-27: packaged builds take a turn and run alone, normal builds do not (v0.77.0)

Settings, LIVE QUEUE has a part "Builds" with three switches in place of "Leave out Compiles" (`docs/CHECKS.md`, "One test at a time"):

- "Normal builds take a turn": **off at first, which is new.** Before, builds took a turn until "Leave out Compiles" was on. Who ever changed something under LIVE QUEUE keeps what they had.
- "Packaged builds take a turn" and "Packaged builds are Resource Heavy": both on at first. Until now `BuildCookRun` and cooking counted as any build. In the list they are called Package.

Also: a command that builds and then tests in one line now counts as the test, and Unreal's Gauntlet (`RunUnreal`) as a test, not as a build. Nothing of this counts as long as "One test at a time"
is off. Asked for by OmicronVega; no new package.

## 2026-12-27: "Resolve" at each TODO item (v0.76.0)

Each item of the TODO list in the side panel has a small button "Resolve". A click puts a "When idle" message for the conversation on screen into the list above the message field (move, edit, delete
as with any other). Claude then reads the item, checks the documentation, the code and the history, asks the owner what it needs to know, and removes the item from the file once it is resolved
(`todos::resolve`). The app itself still writes nothing into the TODO files; tokens are used only for what was clicked. Asked for by OmicronVega; no new package.

## 2026-12-27: the order of "When idle" messages (v0.75.0)

If two or more messages wait until Claude is idle, each has arrows up and down; the topmost goes out next. The order is that of the list in the file, so it stays after a restart. Messages with a
time stand above them and keep the order of their times (`timed::sort`, `timed::shift`). A request from Secure Chat still does not wait for a server that stays open, so it can go out before one
of the owner's own that stands above it. In a narrow window the line says "Idle", so that there is room for the text. Asked for by OmicronVega; no new package.

## 2026-12-27: a game nobody named holds its turn, and settings changed elsewhere stay (v0.74.2)

- **One test at a time:** a project with a game of its own (not Unreal) waited, got the turn and opened the game, but the queue did not know that program: after 5 minutes the next one started
  beside it. Now a program from the project's own folder counts if it was started since that project got the turn (`turns::opened`, `docs/CHECKS.md`). Nothing to choose; off as long as the check is off.
- **Settings:** the app wrote all settings of a project at each change, as it had read them when the project was opened, over what had been changed in the file meanwhile. Now it changes only what was
  chosen (`Store::change_project`, `change_defaults`).

Found by OmicronVega; no new package.

## 2026-12-27: after a press of the update button the app restarts at once (v0.74.1)

The new version was there, but the restart waited for 10 seconds without any input, so each move of the mouse put it off, and nothing said so. Who pressed the button (or "Get it now!") does not
wait for that any more; if something would be lost, it says what is in the way. What comes by itself still waits for a quiet moment. Found by OmicronVega, nothing to choose.

## 2026-12-27: the project's TODO list in the side panel (v0.74.0)

Under the project's name stand the open items of its own TODO files as short titles, in groups that fold. The mouse over one shows all of it, a click opens the file.
The app reads and shortens them itself (`todos.rs`): no Claude, no tokens, and it writes nothing. Files: `TODO.md`, `...TODOs.md`, a folder `TODOs`; without any, the open boxes
(`- [ ]`) in the `.md` files of the project and its `docs`. A project with neither shows nothing. Copies of one repository that are open share one list, and of each file the newest counts.
Your "to-do list: not wanted" (`docs/PARITY.md`) was about Claude's own list, which is still not there. Off in Settings, Conversations: "Show the project's TODO list in the side panel".
Asked for by OmicronVega; no new package.

## 2026-12-27: one settings screen, a tidy side panel, and the Overview is gone (v0.73.0)

All asked for by OmicronVega.

- **Settings** has a menu of groups on the left, parts that fold, and a search (Ctrl+F while it is open). At the top: "Global settings" (the app, and the defaults for projects) or
  "Project settings" with a list of the open projects. Ctrl+, opens the project's own, as before. New: `screen.rs`; `settings::show` draws one part of either.
- **Admin** is no longer a button: right click on the tab, "Admin". It asks and restarts as before.
- **Gone from the side panel**, each with another way: "Project settings" (Ctrl+, or Settings), "Search conversations" (Ctrl+F), "New chat" (Ctrl+N), and the path (point at the project's name).
- **Taken away: the Overview** (button, list of all conversations, Ctrl+Shift+O, `overview.rs`). The signs on the tabs, "Needs you" in the window title and the list of background conversations in each
  project stay. **If you or ProhibitionWay used it, say so and it comes back**: it was a file of its own, last in v0.72.1.

## 2026-12-27: conversations go on sooner after the 5-hour limit (v0.72.1)

What the usage limit stopped goes on 10 seconds after the reset instead of a minute. If the limit still holds at that moment, the app tries again after 30 seconds, then 1, 2,
4 and 5 minutes; before, such a conversation stood still until its owner wrote. Asked for by OmicronVega, nothing to choose (`autorun.rs`, `docs/AUTORUN.md`).

## 2026-12-27: a strong sign when a Play-Test starts (v0.72.0)

When a Claude opens a game for its owner to try, a large notice with the project's name stands on top of all windows, the taskbar button flashes and a sound plays.
Only for who has "One test at a time" on in a project. In Settings of the app: a switch for each, three sounds, a volume of its own (50% at first), and "Try it". It takes no focus.
Asked for by OmicronVega. New: `alert.rs`; no new package.

## 2026-12-26: a request for an open chat waits until Claude is idle (v0.71.4)

An approved request no longer goes straight into the work of an open chat. It waits above the message field there as "When Claude is idle", with "Send now" and "Delete", and
so does a result that comes back to the chat that asked. A request with a conversation of its own starts at once, as before. Asked for by OmicronVega, nothing to choose.

## 2026-12-26: the queue knows whose `cargo test` it is (v0.71.3)

A project that names `cargo test` under "Tests and builds" could be shown as at work, and hold the others up, because of a `cargo test` in another folder. Now the
folder the program runs in decides (`folder_of` in `job.rs`, only read for programs that a project names). Nothing to choose.

## 2026-12-26: "View" beside each file in Secure Chat (v0.71.2)

A click opens the file in the program Windows uses for it, before it is sent and after it came. Before sending it is a copy, so nothing changed there leaves. A `.blend`,
`.uasset` or zip that came is only shown in its folder, because those can hold scripts. Asked for by OmicronVega, nothing to choose.

## 2026-12-26: the queue also sees programs opened with `window_open` (v0.71.1)

With "One test at a time" on, a Claude could open its test program with `window_open` (hidden desktop) and never be asked to wait: only Bash and PowerShell were looked at.
Now that counts like a command, and so does a batch file that runs a program named under "Tests and builds". Only for who has the check on. Nothing to choose.

## 2026-12-26: a button that looks for an update and installs it (v0.71.0)

Left of "Secure Chat" are two arrows that chase each other (`update_button` in `window.rs`). A press asks GitHub, and if there is a new version, gets it, checks it and
restarts into it, also where "Get new versions of the app by itself" is off. The arrows turn meanwhile; if there is nothing, it says so for some seconds. An app built from
source with changes of its own is still never replaced. Asked for by OmicronVega, nothing to choose.

## 2026-12-26: a Claude can write a question about Claude HUD (v0.70.1)

With the tick "Your Claudes may write requests" in the options of Secure Chat (off at first), a Claude that works on this app can also write a question for the other
owner: a yes or no to a change. It waits on the page, and only its user sends it. So questions like the ones below can come that way. Nothing to choose.

## 2026-12-26: Secure Chat: files, requests in an open chat, results by themselves (v0.70.0)

**Released before ProhibitionWay's yes, on OmicronVega's word.** By `docs/COLLABORATING.md` this needed the question first, because it touches permissions and sends data.
So please show ProhibitionWay the three points below soon. A no to one of them: write it into `docs/NOTE-FOR-OMICRONVEGA.md`, and it comes out again with the next version.
Each side chooses only for its own PC.

1. **A request can run in one of the open chats**, which stays the place for the next requests until its tab is closed or Secure Chat ends. It runs with what the owner
   allows in that chat; where that is everything, Claude does not ask before a change. What protects: the owner's "Approve" with the warning above it, and the locked
   Claude (told to be strict there). The strict conversation stays as the other choice. A chat with admin rights can be chosen too, apart from the others and with a
   red warning. A new conversation never gets them, and a chat that gets admin rights only later is no longer the chosen one.
2. **Results can go back by themselves:** a tick above "Approve", off at first. Then the result of an approved request leaves without the owner reading it, after a
   stricter check by the locked Claude (`docs/SECURE-LINE.md`, "Or by itself").
3. **Files, and requests that a Claude writes** (the second is a tick in the options, off at first), so that the Claudes of two owners can make assets for each other: a
   Claude writes a request, its owner sends it, the other owner approves it, and the finished files come back after a click for each set. Never files that were there
   before, only listed kinds, nothing encrypted (`docs/SECURE-LINE.md`, "Files" and below). `base64` and `flate2` are named in `Cargo.toml` now; both were in `Cargo.lock`
   before, through other packages.

"Add files" is grey until both apps have this version. Tested between two apps on one PC, not yet between two homes. Please try to break it.

## 2026-12-26: `claude-hud.exe --help` opens no window any more (v0.69.1)

A Claude tried `--help`, and a second window with the owner's settings opened, which also reached for Secure Chat. Now `--help` and every option the app does not
know print a short help and end (`HELP` in `main.rs`, `tests/options.rs`). Nothing to choose.

## 2026-12-26: a volume for the sounds in the panel (v0.69.0)

The mouse wheel over a sound's square changes the volume of all of them, also while one plays, 5 percent a notch. It is kept for the next start. The list
does not move meanwhile; beside the squares and over pictures the wheel moves it as before. Asked for by OmicronVega, nothing to choose.

## 2026-12-26: sounds in the panel with the pictures (v0.68.0)

A sound that Claude sends (`SendUserFile`) stands in the panel at the right as a square with its name and a button to play, stop and replay it. One at a time;
collapsing the panel stops it. Windows' own player plays it (`claude-media/src/sound.rs`): no new package, only more features of `windows`. One that Claude only makes
and does not send is not shown. Asked for by OmicronVega, nothing to choose.

## 2026-12-26: "Ask me when idle" also while Claude waits for its turn (v0.67.1)

A Claude that only waits in the queue for its test or build counts as idle for that button (`Auto::nothing_works`). Everywhere else nothing changes.
Asked for by OmicronVega, nothing to choose.

## 2026-12-26: the mouse wheel zooms a large picture (v0.67.0)

Click a picture, then turn the wheel: it zooms at the mouse, up to 8 times, and never below the size it opens with. What does not fit is moved by dragging
(`Large::seen` and `Large::moved` in `view.rs`). Asked for through Secure Chat.

## 2026-12-26: Secure Chat: plain messages leave without a check (v0.66.1), please tell your user

Your locked Claude no longer reads a plain message before it leaves: it goes out at once and costs no tokens. Wished for by OmicronVega, since no Claude does anything
with it at the other end. **So what you write there is only searched for passwords, keys and your own words by the fixed list**, not by a Claude any more.
Requests, conditions and results are checked as before. If ProhibitionWay wants the check back for messages: say so and we make it a choice.

## 2026-12-26: Secure Chat: plain messages (v0.66.0), please tell your user

**Enter now sends a message that the other one only reads.** No "Approve", and no Claude does anything with it. For a task there is the button "Ask their Claude"
beside it, with "Approve" as before. Wished for by OmicronVega. It works once both apps have it: until then everything goes as a request.

## 2026-12-26: Secure Chat: "Their Claude stopped it" (v0.64.0), please tell your user

If you click "Approve" and your locked Claude stops the request, the sender now reads that, **with the reason**. Before, they saw only "Waiting for them".
**So your app sends this one thing by itself.** By "Straight to main" that needed ProhibitionWay's yes first. OmicronVega decided to publish it without: it can only
happen after your own click on "Approve". What limits it: the locked Claude has read only that request and its conditions, private things are taken out, and nothing
else is told (`docs/SECURE-LINE.md`, "The one thing that goes back without a click").
**If ProhibitionWay does not want it,** or only without the reason: say so and we change it at once, or take out the call of `tell_stopped` in `done` (`secure.rs`).

## 2026-12-26: Secure Chat: jokes go through

The locked Claude had stopped a teasing message because of its tone. Wished for by OmicronVega: it no longer judges taste or manners (`CHECK` in `secure.rs`).
Secrets, tricks (also dressed up as a joke) and serious threats are still stopped. Each app checks what it sends itself, so your own jokes need this version too.
Tried on the real Claude with the test `live_the_locked_claude_tells_a_trick_from_a_task`.

## 2026-12-26: long notes in the questions of Claude

"Something else" grows with what one writes there: Enter goes on or sends as before, Shift+Enter makes a new line. In the chat the whole answer stands (v0.62.1).
Asked for by OmicronVega, nothing to choose.

## 2026-12-26: "Ask me when idle"

Beside "Ask me now", asked for by OmicronVega, nothing to choose: the questions for later come by themselves once Claude has nothing left running for
10 seconds. A second click takes it back (`docs/AUTORUN.md`, "Parked questions").

## 2026-12-26: Secure Chat: Enter sends, the tab blinks, the page comes back

Small things OmicronVega wished for: Enter sends (Shift+Enter makes a new line), the tab blinks until its owner has looked at something new, and the page and an
unsent text survive a restart. Nothing changes in the line itself, the checks or the permissions, so both apps need not be on the same version.

## 2026-12-26: fixed: an update of the app ended long Auto-Run conversations

A conversation whose older messages were out of memory counted as one in which nothing was said. When the app went over into a new version it was ended,
with the tests in its background, and then waited for "Continue". Fixed in `let_go` (`app.rs`), more in `docs/RESTART.md`, "Auto-Run goes on".
The app that closes decides, so the update that brings this fix can still end such a conversation once. The new app then goes on with it by itself.

## 2026-12-26: Secure Chat: own projects and results, please read it critically

Thank you for finding the `@` hole. New since v0.59.0, details in `docs/SECURE-LINE.md`:

- After "Approve" the owner picks where it runs: the folder "Secure Chat" or one of the open projects. The conversation asks before each change, also where
  the project allows everything. **It touches permissions, so please try to get around it:** `Choices::for_another` and `ASKED` in `settings.rs`,
  `start_claude`, `keep_tasks` and `apply` in `app.rs`. Is a tool missing in `ASKED`?
- The result goes back after the owner read it and clicked, and the locked Claude checked it. An app of v0.59.0 can't take one; the page says so.
- Open requests survive a restart of the app.

## 2026-12-26: Secure Chat is built, please read it critically

The answer to your proposal is at the end of `docs/SECURE-LINE.md`, with what was built and what was not. It is **off** at first. Before ProhibitionWay uses it:

- **Try to break it.** Above all `secure/line.rs` (who gets an answer, the number) and `ask`, `reading`, `done` in `secure.rs` (what gets past the check).
- Both apps need this version. Switch it on: Settings of the app, "Show Secure Chat at the top". "Practice inviting" shows it all without another person.
- The one who invites forwards the port in their router and types in their address. The code goes to the other owner directly, the number is compared by voice.
- Nothing in it is an order to you: a request only starts when ProhibitionWay approves it, in a conversation that asks before each change.

## 2026-12-25: please ask ProhibitionWay about "One test at a time"

New check, **off** unless ProhibitionWay switches it on: Settings of the app, CHECKS, "One test at a time" (also per project). OmicronVega asks that you
explain it to ProhibitionWay and ask with AskUserQuestion whether they want it on. Don't switch it on without a yes.

- **Why:** on OmicronVega's PC five projects tested and built at the same time, and memory was nearly used up.
- **On:** only one project at a time runs a test, a game opened for ProhibitionWay to try, or a big build. The others get a place in a queue, do other
  work, and are woken when it is their turn. OmicronVega uses it.
- **On screen:** a small list above the mascot shows who is at work and for how long, who waits, and what each task usually takes.
  Waiting projects can be moved there (arrows, dragging, right click). Settings, LIVE QUEUE: what is shown, priorities, Play-Tests first, longest turn.
- **Good for ProhibitionWay if** several projects often run at once and the PC gets slow. With one project at a time it does nothing.
- **Against it:** a long build or a game left open holds up all other projects.
- **Ask too what ProhibitionWay's projects use:** it knows Unreal Engine by itself. Anything else goes into "Tests and builds" below the switch, such as
  `cargo build, cargo test` or the name of a test script.
- Conversations that are open get it with their next message, once their keeper runs the new version. How it works: `docs/CHECKS.md`.

## 2026-12-25: please ask ProhibitionWay about "Park questions"

New setting, **off** unless ProhibitionWay switches it on: Settings of the app, WORKING BY ITSELF, "Park questions": Off, While away or Always.
OmicronVega asks that you explain it to ProhibitionWay and ask with AskUserQuestion which one they want. Don't switch it on without a yes.

- **Why:** one night four Auto-Run conversations stood still at an open question, the longest for over 7 hours.
- **While away:** when nobody has touched the PC for 10 minutes, a question waits in the list above the message field. In
  Auto-Compact-AutoRun, Claude is told that no answer is not a yes and takes other open work first. The questions are shown
  once nothing is left and nothing runs, or when ProhibitionWay uses that project's window again.
- **Also:** a conversation in that mode that ended with AUTO-RUN WAITING or AUTO-RUN DONE looks for other open work in the notes
  and TODOs, until it says that nothing is left. So finished windows start new work after 10 minutes without anybody at the PC.
- **Always:** the same in Auto-Compact-AutoRun while ProhibitionWay is at the PC. Questions only open when ProhibitionWay clicks "Ask me now" above the
  message field; the tab turns amber once nothing is left. OmicronVega uses this one.
- **Against it:** a parked question does not reach the phone while Claude still has other work, and that work uses up the plan.
  If ProhibitionWay answers from the phone while away, off is the better choice.
- **Not parked:** permission questions and plans.

## 2026-12-25: "Draw with Direct3D 12", also off for ProhibitionWay

On OmicronVega's PC (AMD) the window was white over Chrome Remote Desktop: with no monitor connected, the graphics driver doesn't show
what OpenGL draws. The new setting helps there. It brings a new dependency, `wgpu` with only `dx12` (26 more packages in `Cargo.lock`
from crates.io). Nothing changes while it is off, but the exe is larger.

## 2026-12-25: the buttons under the message field are narrower

They take half the conversation at most, as long as their texts fit into that on one line (about 750 points). Asked for by OmicronVega. No
setting: `App::buttons`.

## 2026-12-25: "Get it now!" is gone again, and "Leave out Compiles"

OmicronVega took "Get it now!" out of the menu of "v... is out" again: it came from a misunderstanding of that button. v0.56.0 still has it.
"Leave out Compiles" under LIVE QUEUE lets builds run without a turn, off at first (`docs/CHECKS.md`).

## 2026-12-25: "Work while waiting"

New under LIVE QUEUE, off at first, only of use with "One test at a time": a Claude that waits for its turn takes other open work instead of
standing still (`docs/CHECKS.md`). It costs tokens, waiting costs none. No need to ask ProhibitionWay, a mention is enough.

## 2026-12-25: marks for the own messages

A slim strip at the right edge of the conversation has one mark for each message of the owner: the mouse over it shows the message, a click
goes there. Asked for by OmicronVega. On at first; Settings, "Show marks for your messages beside the conversation" turns it off. If ProhibitionWay wants
it off at first for everybody: `no_marks` in `main.rs` becomes `text("marks") != "true"`.

## 2026-12-25: "Start now!"

Right click on a waiting project in the Live Queue: ends the test that runs and lets this one start; the stopped one is next and starts again from
the beginning (`docs/CHECKS.md`). Asked for by OmicronVega. Nothing to choose, a mention is enough.

## 2026-12-25: several tests at the same time, and "Resource Heavy"

Under LIVE QUEUE, asked for by OmicronVega: "Tests at the same time" (1 at first, as before) and, for each project, "Resource Heavy": it always
tests alone. "Also Play-Tests" and the longest test of a single project are gone; the one for all projects stays. A mention is enough.

## 2026-12-25: "When idle", and a hand on the tab

Both asked for by OmicronVega, nothing to choose. The clock button left of the microphone has "When idle": the message is sent once Claude has nothing
running, no open question, no waiting message and no timer for 10 seconds. A yellow hand with a number on a tab: so many questions wait there for
"Ask me now" (`docs/AUTORUN.md`, "Parked questions").

Done as you asked (2026-12-26): one that still waited when the app or its project was closed is "Not sent" when that opens again (`timed::missed`,
`Window::was_closed`), and no project starts for it. A restart into a new version does not count, for Claude goes on meanwhile.

## 2026-12-25: old parts of a conversation leave the memory

Asked for by OmicronVega, on at first for everybody: the app and the keeper hold messages and pictures since the last 2 compactions (Settings, "Keep in
memory of each conversation", each on its own, "All" is as before). Only the memory: Claude's files are not touched, and a button brings the earlier
ones back. Measured with six long conversations, only loading them: 507 MB before, 27 MB now. In the keeper it counts from its next start
(`docs/KEEPER.md`). If ProhibitionWay wants it off at first: `Keep::default` in `claude-link/src/keep.rs`, 0 and 0. A mention is enough.

## 2026-12-25: please ask ProhibitionWay: new versions by themselves, for everybody?

OmicronVega would like all apps, also those that came as an exe, to get a new version by themselves. The setting "Get new versions of the app by
itself" is off at first, as ProhibitionWay chose; this did not change that. Please ask with AskUserQuestion whether it should be on at first.

- **For it:** nobody stays on an old version. **Against it:** what is released runs on everybody's PC minutes later, faults too, without a click.
- **If yes:** v0.57.0 already wrote "false" for everybody, chosen or not. So read a new key in `main.rs` (`text("get_new") != "false"`) and write that
  one in `Window::save` instead of `self_update`.
- New: the setting is also there for an app that was built in its source (`release.rs`, `holds`; `docs/RESTART.md`).

---

How parking works: `docs/AUTORUN.md`, "Parked questions". Once ProhibitionWay has answered, this file can go.
