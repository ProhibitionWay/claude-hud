# Restart into a new version (asked for by the owner, 2026-12-23; built in v0.31.0)

The app goes over into a newer exe by itself, and Claude goes on with what it was doing, also in the middle of a turn: the keeper
(`docs/KEEPER.md`) holds the conversations while no window is there.

- **Bring a new version:** `pwsh -File tools/update.ps1` builds it and puts it where the owner's app was started from
  (`target/release/claude-hud.exe`; the running exe gets the name `.old`, and the new one deletes it, see "Old exes"). `tools/build.ps1` is the build, also for `release.ps1`.
- **"Let Claude check each new version, and build it on this PC"** (`review.rs`; Settings, Updates; off at first, kept in `updates.json`; OmicronVega, 2026-12-27): in place of the exe from
  the Releases page. In order: fetch the tag into a repository of its own (`%LOCALAPPDATA%\claude-hud\updates`), compare it with the commit of the version that runs (kept as a commit, so a tag that is
  moved changes nothing), let a locked Claude (`secure::ask`) read the whole diff, and build with `--locked` from the very files it read. The repository can hide nothing from it: no `.gitattributes`
  counts, invisible characters are shown, deleted code too. Never installed: finished programs and libraries, links, `.cargo`, `rust-toolchain`, packages that are not from crates.io, more than
  1.5 MB of changes, a version that is not that of its tag. New packages from crates.io need a press of the owner after they were told, since Claude does not see their code. A no is remembered
  for that commit. It can be wrong; who wants the version all the same switches it off. Try it: the two ignored tests in `review/tests.rs`.
- **"Get it now!"** in the menu of "v... is out" (`release.rs`, `download`; ProhibitionWay, 2026-12-25): the exe from the Releases page, only from our own repo,
  checked against GitHub's SHA-256 and tried (`renew::starts`), then it takes the place of ours, which stays as `.old` until the new one runs. By itself with "Get
  new versions of the app by itself", off at first. Asked every half hour and when the window is used. An exe that was built in its
  source has no button, but the setting counts there too (OmicronVega, 2026-12-25), if the release loses nothing (`holds`): its exe is there, no
  file of the source is changed, and no commit here is missing in it. The source itself is not pulled.
- **Old exes** (`release::clean_up`): Windows does not delete a program that runs, so an update only renames it: `claude-hud.old.exe`, or `claude-hud.old-<number>.exe` if that name is taken. The app
  deletes them all shortly after its start. One that still runs, as in another window, is tried again for some minutes and at each start.
- **New versions** (`release.rs`): the newest release is asked for every 2 minutes at first (`there`) and told at the top. Commits are not told any more (owner, 2026-12-26); Settings, "Look for new versions of the app", with "Check now". Only
  told, never pulled. No tokens.
- **Notice** (`claude-link/src/renew.rs`, `Watch`): every 3 s size and time of our own exe's path. Changed and the same twice: tried
  with `--keep` without a pipe name, which ends at once with 0 in every version since the keeper. Only with a keeper (`Start.own`).
- **When** (`Window::renew_by_itself`): setting "Restart by itself when a new version of the app is there" (on by default; `renew` in the
  storage). 10 s without input here, one window, no dialog, no full-screen program, and nothing `in_the_way`: a `!command` that runs, a
  conversation being opened, a picture or words on a new tab not sent. The "Restart" button at the top does it at once,
  and so does a press of the update button once the new exe is there (`News::at_once`, OmicronVega, 2026-12-27): no quiet moment, also with the settings open or several windows.
- **How** (`Window::renew`): closes without a question and lets go of everything, also with "Keep Claude running" off (the setting stays as
  the owner has it). `main.rs` waits until the keeper sees that, then starts the exe with `--again front|minimized|behind`.
- **A copy that never ends** (2026-12-31, Windows 11, Direct3D 12, Radeon: 3 updates in a row left the old process with one thread, which Windows could not end; cause not known). The
  ports (phone, Secure Chat) are therefore closed first in `on_exit`, and each step of quitting is written to `quit.log` in the app's folder: the last line of a hanging process shows how far it came.
  The first one caught (v0.99.1) had passed every step, to "ends now": it hangs while Windows ends it. Since v0.100.1 the app then ends itself with `TerminateProcess` (`end_at_once`), without
  the libraries cleaning up. Not yet seen whether that is enough.
- **After:** all tabs and conversations whatever "When the app starts" says, no animation, unsent text back (`drafts` in the storage).
  Without the focus before, the window does not take it (`with_active(false)`), goes behind the window in front or down to the taskbar.
- **Auto-Run goes on** (OmicronVega, 2026-12-26): what goes on with the keeper is decided by `Chat::begun`, not by the owner's words in memory;
  long conversations have none left there. One the keeper did not hold is read from its file and goes on without "Continue" (`went_over`), but only
  in Auto-Run, used in the last 2 hours (`LATELY`), and not after DONE, WAITING or a stop by the owner (`Chat::was_at_work`).
- The keeper stays the old one as long as it holds something, and so do the `look` and `window_` tools of a Claude that goes on.

Checked: `tools/close.ps1 again` (hidden desktop: another exe while Claude writes; same Claude, busy, window not active; minimized),
`a_new_version_takes_over`. Not checked: the place behind the window in front (a hidden desktop has none), over a real game.
