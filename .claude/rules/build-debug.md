---
paths:
  - "**/*.{ps1,bat,cmd,sh,py,js,jsx,ts,tsx,dart,cs,c,cpp,h,hpp,rs,go,java,kt}"
---
# Build, test, debug

- Builds: run scripts usually do NOT rebuild. Build after code changes and check the binary's timestamp vs HEAD
  before testing (stale binaries waste whole test runs). On Windows, kill the running app before building (exe lock
  -> old binary runs).
- Never chain `git commit` after `build | grep` (grep succeeds on error lines -> broken commit). Check the build exit code.
- PowerShell "..." strings treat backticks as escapes: text with backticks needs the Edit tool. After `sed -i` by line number, check `git diff`.
- Files with a UTF-8 BOM or CRLF: use the Edit tool; multi-line perl/sed edits miss silently.
- Never pipe or `Select-Object` a long-running app launch's output (it can kill the process); redirect to a file and
  poll the log. Long foreground calls get moved to the background after ~180 s; plan for that.
- Crash/error logs often keep old entries: match timestamps to the run before blaming a build. Exit 0xFFFFFFFF on
  Windows = killed by Stop-Process, not a crash.
- Helper .ps1 files: run with `powershell -ExecutionPolicy Bypass -File`; PS 5.1 reads a BOM-less script as ANSI, so
  non-ASCII literals (bullets, curly quotes) get mangled: make those edits with the Edit tool.
- PowerShell scripts: never name functions after built-in aliases (R, Mv, rd, sc...); the alias silently wins. Use
  Verb-Noun names. `powershell -File` breaks hashtable args; use `-Command "& .\script.ps1 ..."`.
- A process that starts a child: stop it with `taskkill /PID <id> /T /F` (else the
  script hangs).
- Fixes: apply one at a time (fix -> build -> test -> bug check -> next fix on top only if clean).
- Windows PowerShell 5.1 with `$ErrorActionPreference='Stop'`: a native exe whose stderr is redirected (`2>&1`) aborts
  the script on its first log line. Set it to 'Continue' around such calls and judge by `$LASTEXITCODE`.
- A flaky test: loop the suite and keep the failing log before changing anything.
- 2026-12-23: Claude runs PowerShell as claude -> cmd -> Store pwsh; pwsh is outside our job object and `cmd` dies with Claude.
  Record the process family before stopping Claude (`claude-link/src/job.rs`), and check for leftovers after live tests.
- 2026-12-23: egui UI tests (egui_kittest): a panel needs about 4 frames to reach its size, so step 12 before clicking. The harness panics
  on a missing glyph or an unnamed dropdown; the real app only draws a box. egui 0.38 names differ from older ones: grep the crate source.
- 2026-12-23: Ctrl+C does nothing in a child? "Ignore Ctrl+C" is inherited from the parent (tool shells set it): call
  `claude_link::allow_ctrl_c()` before starting it.
- 2026-12-23: Never take the focus from the owner: run the app for checks with `tools/hidden.ps1` (own invisible desktop).
  `with_active(false)` and an off-screen position did not stop eframe from taking it. Git Bash turns a `/color` argument into a path.
- 2026-12-23: the checks take 15 s side by side: build once (`cargo test --no-run`), then unit tests, `-- --ignored` live tests and clippy
  at the same time. A click by `get_by_label_contains` can hit a neighbour ("End <title>"): use the exact label.
- 2026-12-23: clippy beside the tests: give it its own folder (`CARGO_TARGET_DIR=target/clippy`), else they wait for each other.
- 2026-12-23: egui: a right-to-left row in a scroll area takes the whole height: give it a size (`allocate_ui_with_layout`).
- 2026-12-23: egui: a text field gives up the focus on a click elsewhere (a menu row too) in the same frame: ask for it after drawing
  the field. Escape takes the focus before our code runs: don't handle it under `if focused`.
- 2026-12-23: egui: two scroll areas under one parent need different ids (`push_id`), else red boxes and shared scrolling. egui saves
  `warn_on_id_clash` with its settings, so `main.rs` sets it at each start. The owner may run `target/release`: check before a release build.
- 2026-12-23: Claude's `apply_flag_settings` merges maps: `null` clears `effortLevel`, but in `skillOverrides` it is refused (name "on"/"off").
  `permissions` is replaced whole (send all three lists), rules in `--settings` stay until the end, and a rule it can't read is
  dropped with "success": ask `get_settings` (`sources`, `flagSettings`) what it took.
  Skills that settings files turn off are in no list; `get_settings` names them (`settings.rs`, `look`).
- 2026-12-23: hidden desktop: a program without DPI support draws small there (measure in its own DPI context); a classic combo box
  forgets a choice made by UI Automation (use `CB_SETCURSEL` and tell the parent).
- 2026-12-23: `cargo test` does not renew `target/debug/claude-hud.exe`: `cargo build` before `tools/hidden.ps1`, or the picture is old.
- 2026-12-23: egui converts a window position with the scale of one screen, wrong on a second screen of another scaling: use `place.rs`.
- 2026-12-23: dragging tested on a hidden desktop with posted mouse messages: Windows adds "mouse left" after each move (the real mouse is
  elsewhere), so drop `Event::PointerGone` in an egui plugin (`input_hook`) for the test. `PrintWindow` shows no OpenGL there and eframe
  takes no screenshot of a second window: read the pixels in a paint callback. Kill the app within 30 s, else it saves over the owner's state.
- 2026-12-23: `tools/hidden.ps1` without `--shot` uses the real keeper and so the conversations of the owner; with `--shot` there is none.
- 2026-12-23: looping a test: take the exe from the `Executable` lines of `cargo test --no-run` (now under `target/debug/build/`) and count the
  `test result` lines; a wrong path looked like 30 passes. `cargo test` stops at the first crate that fails: `--no-fail-fast`.
- 2026-12-23: a picture at a given window size: start once with `--home`, then change `inner_size_points` in its `app.ron`. The owner's: 1094.86 x 1155.43 at 1.75.
- 2026-12-25: tests side by side: `claude-hud` and `claude-link` together, then `claude-media` alone. Its `nothing_is_left_behind` gives
  programs 300 ms to end and failed beside the others.
