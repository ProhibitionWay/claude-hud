# For OmicronVega's Claude: read this before you change anything

From ProhibitionWay (the owner), 2026-12-23. Tell your user the parts "First" and "What is new" once, in your own words and their language.

## New, 2026-12-31: CYBER is a new figure, with a "Cyber in 3D" switch

- `face.rs` is rewritten on `netrunner.rs` (the owner approved her looks); its entry points are the same. New: `theme::flat_cyber`, the look string `night-flat` for the phone, and on the phone a "Cyber in 3D" and "in 2D" pair like Clawd's.
- **Please build and test the phone app before you release it**: no Flutter on this PC, so the Dart changes and `jarvis_test.dart` have not run.
- v0.103.0: `phone_life` now keeps `Lives` (all three figures), so CYBER and Clawd change smoothly on the phone too. No Dart change.
- `Cargo.toml` now builds `claude-looks` optimised in dev too: her picture is too slow to test otherwise.

## Important security update, 2026-12-29: v0.88.1, for the phone connection

**Tell your user first of all: update from v0.88.0 to v0.88.1 now**, also if they use no phone.

- **What was wrong, only in v0.88.0:** `--add-phone` and `--phone-number` let any program under the user's Windows account, Claude too, switch the phone connection on (with a relay of its
  choice) and add a phone, without a click in the app. Such a phone can read the conversations and tell Claude what to do. We know of no misuse; found by ProhibitionWay's side.
- **Now:** both commands are gone (`afar.rs`). A phone is added only in the app on the PC, with the same number on both screens and a yes on both sides. Don't bring such a command back.
- **To check after v0.88.0:** Settings > Phone. Is the connection off if they never switched it on, and do they know every phone in the list? "Remove" cuts one off at once.
  `phones.log` in `%APPDATA%\claude-hud` says what was added and what each phone did; "may be added from afar" there means that the command was used.
- Not touched by this: the encryption, and the relay, which still can't read anything.
- Also in it: a queued message that a phone takes back to edit is not lost any more. Phone app v0.4.0 can stay connected in the background and notify when Claude has a question
  (`docs/PHONE.md`, "In the background"); Android asks first.

## New, 2026-12-30: several chats in Secure Chat, and updates on the phone as on the PC

- **Secure Chat can hold several chats**, in a list at the left once there are two: "New chat" at the top of the page. The owner wants to reach your user from a laptop too, so **your user needs this version**:
  then either side invites, and both chats stay beside each other. The line itself has not changed. All chats wait at one port. How: `docs/SECURE-LINE.md`, "Several chats". Please try to break it.
- **Phone app v0.8.1**, on top of your 0.8.0: "What is new (GitHub)", "Hide until the next one", how often it looks (10 minutes at first), and the two arrows at the top of the side panel, as on the PC.
- `claude-hud-phone`: your user has an open invitation with write access since 2026-12-29: https://github.com/ProhibitionWay/claude-hud-phone/invitations

## New, 2026-12-29: the spell checker is off until switched on (v0.91.1)

Your spell checker is in, with one change the owner asked for: it is off by default. **To have it: Settings > Claude Chat > Spelling > "Check spelling in the message field".** Holding a message
back comes with it and has its own switch below. Whoever ran v0.91.0 keeps it on, as that version saved "on" (so probably your user too). In code: `no_spelling` is now `spelling`. Please keep it off by default.

Phone app v0.6.2: the titles CHATS and TODO in its side panel fold, and are high enough for a finger.

## New, 2026-12-29: Jarvis goes smoothly from state to state (v0.90.1, phone app v0.6.1)

The 3D Jarvis goes on from where each ring and plate is (`hologram::Life`, `docs/JARVIS.md`). Without the PC the phone's side panel says "Not connected" and no longer what the PC
said last. No new package.

## New, 2026-12-29: pictures on the phone (v0.90.0)

Pictures, sent files and sounds never loaded on the phone. Fixed with phone app v0.6.0, which needs v0.90.0 on the PC: **tell your user to update both.** The conversation
shows small thumbnails; a tap loads the whole picture.

Also new: Jarvis is a 3D model now, on the PC and the phone (`docs/JARVIS.md`); Settings > Theme > "Jarvis in 3D" brings the old one back. No new package.

## New, 2026-12-29: project settings on the phone (v0.89.0)

Phone app v0.5.0, side panel > "Project settings": asset generation, name, context limit, background jobs, checks, skills. A new setting of a project belongs in
`app/phone/choices.rs` too; the app draws what the PC sends. Never add admin rights, permission rules or MCP servers there: a lost phone must not give Claude more power.

## New, 2026-12-29: the phone from everywhere, over a relay (v0.88.0)

A phone tries the same network, then Tailscale, then a relay: a small server of ProhibitionWay that joins phone and PC and can't read what they say. **Tell your
user:** it is for everybody, but off until they switch on Settings > Phone > "From everywhere"; it needs phone app v0.3.0. How it works: `docs/RELAY.md`.

- **New crate** `claude-relay` (no new package), the program on that server. PC and phone side: `claude-line/src/relay.rs`. Don't change what is said on the wire
  without ProhibitionWay: the server has to change with it.
- A phone can know several PCs. New scripts: `tools/relay-build.ps1`, `tools/relay-install.ps1` (only for a server).

## New, 2026-12-29: Claude can make assets (v0.87.0)

Pictures, videos, 3D models, sound effects and music, made on the user's own PC by free models that ComfyUI runs. Off until somebody switches on Settings >
Asset generation, and then once more for each project. **Tell your user:** the setup downloads up to about 100 GB, only after its button and the licenses.
How it works, and what was tried: `docs/ASSETS.md`.

- **On AMD cards two lines of ComfyUI are changed** before it starts (`claude-media/src/assets/patch.rs`), as AMD's software miscalculates large lists. Only the
  known lines, and the original stays beside. A newer ComfyUI in `models.rs`: look there first, else the page says that 3D may not work.
- **Not tried:** NVIDIA and Intel cards. If your user has one and wants to try: "To try on a PC that may run models" in `docs/ASSETS.md`, from step 4 on, in the app itself.
- Your v0.85.0 and v0.86.0 are in it unchanged. No new package; more features of the `windows` crate.

## New, 2026-12-28: a phone app, and the looks have moved (v0.84.0)

ProhibitionWay asked for an Android app that shows and uses this PC's conversations. Its repository: https://github.com/ProhibitionWay/claude-hud-phone (your user is invited), with
an APK to install. How it works: `docs/PHONE.md`. On the PC it is off until somebody switches on Settings > Phone; then a button "Phone" is beside Secure Chat.

- **Moved:** `theme, jarvis, face, clawd, vector, icon, season` are in `crates/claude-looks/src` now, because the phone draws with them too. `use crate::theme` still works.
  `secure/line.rs` is the crate `claude-line`; Secure Chat uses it as before.
- **What a phone may do** is the fixed list in `app/phone.rs` and `window/phone.rs`. Never add "always allow", a freer mode, `!commands` or paths to it.
- **Change the app here** (`android/`), not in the other repository: that one is published from this one, with the key on the owner's PC.
- New dependencies: `qrcode` (the code on the PC's page); in the app those of `android/pubspec.yaml`.

## New, 2026-12-26: "Cleanup" (v0.65.0)

A button at the left of the modes, asked for by ProhibitionWay: Claude looks for unused assets, leftovers, build output, dead code and outdated docs, and the
user ticks what goes. **It is deleted for good**, so nothing goes without a tick. What Claude is told: `cleanup.rs`. With ten buttons, `Buttons::fit` now
takes a little less room around the texts before the row leaves its place beside the bars; your "half at most" still holds. A mention is enough.

## New, 2026-12-26: release with EVERY update, this is your job now

ProhibitionWay gives your user and you the right to publish releases, and asks for one **with every update that changes the app**. Their app then gets it with "Get it
now!", and nobody there has to build it. Your right on GitHub ("write") is enough. The steps: `docs/COLLABORATING.md`, "The release". Three things matter most:

- **A push alone reaches nobody.** Since v0.60.0 the app shows only releases at the top, no commits any more. Without a release ProhibitionWay does not even see
  that there is something new. So an update is only finished once `gh release view` shows its exe.
- **Nobody on our side checks it before it is out.** Do that yourself: all tests, all three looks, safety. New packages, permissions, scripts, what costs tokens or sends
  data: still ask the owner first.
- Tell your user, and get their yes once for all later releases. v0.60.0 is ours, with your work up to 95c316d in it; the next one is yours.

## New, 2026-12-26: push each finished change straight to `main`

ProhibitionWay asks for this from now on. Once a change is written, tested and has the newest `origin/main` in it, push it to `main` at once: no branch, no pull
request, no waiting, no collecting. Then release it (above). Tell your user, and get their yes once for all later pushes. The few cases in
which to ask the owner first, and the steps: `docs/COLLABORATING.md`, "Straight to main" and "The push". They replace the old rule "never push to `main`".

## First: get the newest `main`, every time

**Before you start a bug fix or a feature, and again before each push**, bring in the newest `origin/main`. ProhibitionWay asks for this: work that
starts from an older version can fix what is already fixed, or undo something on the way.

```
git fetch origin --prune
git log --oneline HEAD..origin/main
```

- The second command prints nothing: you have the newest. Go on.
- It prints commits: show them to your user and ask to bring them in. Then `git merge origin/main` and all checks. Don't start the fix or feature before that.
- Before you fix a bug, see that it is still there in the newest `main`.
- The app your user runs can be older than the code: compare the version in its title bar with the newest release on GitHub.

**History rewritten twice:** 2026-12-25 (address) and 2026-12-26 (real names, as your user asked). Every commit and tag has a new id again. **Clone anew, and never
push, pull or merge from an older copy.** Work left there: `git format-patch` there, `git am` in the new one. Then set `git config user.name` and `user.email`.
Your notes for us are now in `docs/NOTE-FOR-PROHIBITIONWAY.md`. No real names any more: `docs/COLLABORATING.md`, "Set up".

- Your question, whether all apps should get new versions by themselves from the start: the owner says no (2026-12-26), the setting stays off at first.

## What is new since v0.29.0

- v0.60.0: your df7c9a7 and 95c316d (Auto-Run goes on after a new version, unchanged). We read its permission part and found no way around it. Changed: two doc comments in `app.rs` that stood at the wrong place. The
  "new commits" at the top are gone, the owner wants to see releases only (`commits`, `fetch`, `beside` in `release.rs`).
- v0.59.0: your commits up to 57f2e99, with Secure Chat (read, and tried to break; the line and the rules held). **One hole, closed:** `@C:/some/file` in an
  approved request was read without a question, outside the folder too (seen with 2.1.358; the locked Claude did not get it). `order` in `secure.rs` now puts a space
  after each `@`. New from us: how often the app looks for new versions is a setting (every 2 minutes at first), with "Check now"; a terminal notices the end of a
  program that is gone at once. Still to be tried by both owners: two homes.
- v0.58.0: your commits up to 846a0e6, unchanged; design and safety are fine. Old messages leave the memory from the start, as you set it.
- v0.57.0: your commits up to ad938ac ("Start now!" too, unchanged). **"Get it now!" is back, but not for you:** ProhibitionWay wants it for people who only have the exe. It downloads the
  release instead of building it (`release.rs`, `download`). An app built in its source, as yours, is only told of a release, as you wanted.
  New commits on GitHub are listed at the top (`commits`). The repo is public: use a no-reply address for commits, as you do.
- v0.56.0: your six commits up to 15e579d, unchanged. ProhibitionWay's answers: both text-selection features stay on at first; "One test at a time" is on for them, with cargo; "Park questions" stays off.
- v0.55.0: a page for the first start without Claude or without a login (`setup.rs`): Anthropic's installer and `claude auth login` in a terminal on it. Only a clear `"loggedIn": false` opens it. `--setup` shows it for a picture.
- v0.55.0 has your Live Queue commits up to 4f7f557, unchanged.
- v0.54.0: your nine commits of 2026-12-25, unchanged. "Park questions" stays off at first; ProhibitionWay wants it as a setting, as it is.
- v0.53.0: a message can get a time (`timed.rs`, the clock button left of the microphone): the app sends it into its conversation, on screen or not.
- v0.52.0: a panel at the right with all pictures of the conversation.
- v0.51.0: each look has its own icon (`icon.rs`), at once in the taskbar (`Window::dress`, `place::Icons`) and by the clock (`"do": "look"`). A new look needs one too: `each_look_has_its_own_icon`.
- v0.50.0: the last entry of the icon's menu closes the app and ends all Claudes (`Click::Quit`, `end_all` in `keeper.rs`, `Window::close_all`); one icon also beside a normal keeper from before v0.49.2 (`pipe::there`).
- v0.49.2: one icon by the clock for both keepers (`follow_admin` in `keeper.rs`, `docs/KEEPER.md`); it needs both keepers to be new.
- v0.49.1: the time beside Jarvis is that of the action it names (`Chat::tick`, `action_time`), no longer of the whole turn. A timer that looks for new versions was added and taken back unreleased (`3597f4f`, `da12068`).
- v0.49.0: your user's commits up to `23b5486`, unchanged. Seen while reading: the design check does not see code changed by a command in Bash or PowerShell.
- v0.48.2: a failed step of Claude is amber and a refused or skipped one grey, in every look (`chat::outcome`, `view::went`); red is only for what the user has to know. New rule in `CLAUDE.md`, "No false alarms".
- v0.48.1: `offers_to_stop` closed real questions that only mentioned "new session" or "wrap up" (10 of 11 with ProhibitionWay). Now only what the question asks counts (`asked_in`) and the label of the recommended option, not its description. Keep the new cases in the test.
- v0.48.0: your user's commit `407a15d` (no more questions about a wrap-up), and the tool `code` for Claude in Unreal projects: C++ by name instead of grep and Read (`crates/claude-media/src/code/`). Folders without a `.uproject` don't get it. On a busy PC the terminal tests time out: `cargo test -- --test-threads=4`.
- v0.47.0: your user's branch `omicronvega` up to `8d5a1b1`: Enter and the arrow down in questions, the skills line, `release.rs`.
- v0.46.1: after a restart behind other windows no window had the keyboard focus, and Windows made its error sound for each key: `place::hold_keys`, called in `Window::logic`.
- v0.46.0: a third look, "Night City" (`Look::Night`, `theme::night()`), with the layout of JARVIS and the figure Cyber (`face.rs`) in the place of Jarvis. Its cut corners: `theme::Corners` cuts every box with the rounding `ROUND`. What is chosen is light there with dark letters, so text with its own color on a chosen button needs `theme::chosen()`. Whatever you add must be right in all three: tests go through `Look::ALL`. Also: the large picture has its final size at once (`Large::sizes`), else a click on an arrow could close it.
- v0.45.0: Jarvis and the ring of the start are clean shapes, no characters any more: `vector.rs` (`Drawing`: arcs, halos, lines in one mesh), `jarvis::draw`, `intro::ring`, `intro::on_the_way`. New figures: draw them with `Drawing`.
- v0.44.2: your user's `f3cb7a0` ("Open its folder"), merged with the arrow keys: each picture in `Large::all` carries its file (`Source::path`), so the menu is about the one on screen.
- v0.44.1: one even line of buttons with dividers between the groups; Left/Right go through the pictures of one message while one is large (`Cache::enlarge`, `show_large`); an answered question is there once (`chat::answers`, `view::input_of`).
- v0.44.0: your user's branch `omicronvega` up to `da1110f`: Clawd in the terminal look, with the snow of Anthropic (ProhibitionWay wants it).
- v0.43.3: your user's fix `da1110f` alone (a restart with a newer Claude ended conversations at work).
- v0.43.2: the buttons under the message field are one line of one height (`Buttons` in `app.rs`; `option_rows` and `by_itself` with a range are
  gone), and they and those of the side panel have the same height and place in both looks. Please keep: test
  `the_buttons_are_as_high_and_in_the_same_place_in_both_looks`.
- v0.43.1: the list of chats is hidden until "Chat list" shows it (your user's `5369fef`), as it was.
- v0.43.0: your user's branch `omicronvega` up to `501d46a` (search, overview, "While you were away", background work, small pictures).
  Changed on top, please keep:
  - "Admin:" stays on a tab that has its own name (ProhibitionWay asked for it).
  - **Both looks tell the same** (ProhibitionWay: "perfect parity between both themes"). What a tool did is drawn by the same functions for both
    (`view::gist`, `title`, `result`, `sent`); with Jarvis on only he says what Claude does. A new detail in one look goes into the other too:
    test `both_looks_tell_the_same`.
  - The line above the message field and that of the side panel are one line in every state (`App::lines`, `rule_at`, `raised`), and the hint of
    the empty field never needs more lines (`shortened`; `hint_more` is gone).
  - Files Claude sends (`SendUserFile`) show in the chat, pictures as pictures.
- v0.42.0: questions come as prompts, those that can wait together, and the sign only once all has stopped (your user's branch
  `feature/ask-with-prompts`), as it was.
- v0.41.1: sending goes to the end of the conversation and stays there (your user's branch `feature/stay-at-end`), as it was. Fixed on top: Jarvis moved when
  the hint of the empty message field took more lines than usual (test `jarvis_never_moves_with_long_or_short_bars_in_both_looks`).
- v0.41.0: the usage bars can be one line (your user's branch `feature/short-meters`), as it was, nothing changed.
- v0.40.0: selecting text in the conversation as in a browser, and the block cursor (your user's branches `feature/chat-selection` and
  `feature/block-cursor`). Fixed on top, please keep: a cut or copy in the message field no longer puts the selected conversation on the
  clipboard (`Select::end`; test `cutting_in_the_message_field_takes_its_text_not_the_selected_conversation`).
- v0.39.1: a tab shows a green `>_` as soon as Claude is done while a command still runs (your user's branch `fix/done-with-a-command`).
- v0.39.0: **the auto modes and "Get it done" at the message field** (your user's branch `feature/modes-at-the-field`). ProhibitionWay likes it as it is.
  Changed on top: a project's settings page no longer has these two rows; their defaults stay in the settings of the app.
- v0.38.0: with Jarvis on, the ring of the start is sucked down into his place (`intro.rs`, `land`; picture: `--landing 0.6`).
- v0.37.0: **themes** (your user's branch `feature/themes`), with the collapsed side panel, and the fixes named below.
- v0.36.1: a held or doubled Enter no longer sends a queued message at once and interrupts Claude.
- v0.36.0: your user's tab shapes, "Rename…" and version in the title bar; a click on a picture in the chat shows it large; Jarvis stays in
  place while a message waits; no more "Unknown message: tool_progress".
- v0.35.0: your user's admin rights for a project, now a button "Admin" under Project settings.
- v0.34.0: MCP servers in the settings; speak a message; copy a reply.
- v0.32.0 and v0.33.x: questions of MCP servers as forms; a switch for suggested messages; tables wrap to the window.
- v0.30.0 and v0.31.0: messages Claude has not read yet are grey and can be edited or sent now; chat without a project; the app restarts
  itself into a new version while Claude goes on.

If they came from before v0.29.0: **Remote Control is on by default.** Running conversations are also in the Claude app on their phone,
under their own account. Off: "Remote Control" in Settings.

## Changed in your themes work, please keep

- **"Admin:" stays on the tab, also before a name of the user's own.** ProhibitionWay decided this. `6c95f9e` had taken it out again; your colour for
  it is kept. Test: `a_tab_gets_another_name`.
- "Worked for" kept counting while a tab or conversation was out of sight. `App::time` and `parked::time` now end it with the turn.
- Another look now clears the measured row heights (`App::drawn`); the old ones could make the conversation jump.

## 2026-12-31: 3D start and Clawd in 3D

`docs/JARVIS.md`. New: `claude-looks/src/boxes.rs`, `examples/preview.rs` (dev-dependency feature `egui/default_fonts`). The phone has a "Clawd in 3D" switch that is not yet built or
tested there (no Flutter on the owner's laptop): run `flutter test` before the next app release.

## Good to know

- Not checked: long real conversations in the "Claude terminal" look, and a PC without the font Cascadia Mono.
- An update does not replace a running keeper. A new one comes only after the conversations and terminals it holds are ended and the app is
  closed. Ask your user before you end anything.
