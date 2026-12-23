# Restart into a new version (asked for by the owner, 2026-12-23; designed, nothing built yet)

Goal: the app goes over into a newer exe by itself, and Claude goes on with what it was doing, also in the middle of a turn.
The keeper (`docs/KEEPER.md`) already holds the conversations while no window is there.

1. **Notice:** a thread in `Window` (only with a `Host`) looks at size and time of our own exe's path every few seconds. Changed and the same
   twice: try it with `exe --keep` (no pipe name: every version since the keeper ends at once with 0, without a window).
2. **When:** a "Restart" button in the strip at any time. By itself (a setting, on by default) only if nothing would be lost: no input for
   20 s, one window only, no picture attached, no `!command`, nothing loading or moving, no words on a new tab, and no
   full-screen program (`SHQueryUserNotificationState`).
3. **Let go:** as `leave`/`on_exit`, but always `let_go`. With "Keep Claude running" off: tell the keeper `ends: false` first (some frames
   before closing), and still save the setting as the owner has it.
4. **Start:** `main.rs`, after `run_native`: wait until the keeper shows none as `taken` (2 s at most), then start the exe with the same
   `--home` and a new `--again`: all tabs and conversations whatever "When the app starts" says, no intro, unsent text back from the storage.
5. **Focus:** if the app did not have it, the new window must not take it: `with_active(false)`, minimized if it was. winit 0.30.13 shows
   without activating only the first time (`window_state.rs`, `MARKER_ACTIVATE`), any later flag change activates: measure with
   `GetGUIThreadInfo` on a hidden desktop.
6. **`tools/update.ps1`:** build in `target/publish`, rename the running exe to `.old`, put the new one in its place.
7. **Test:** a run like `tools/close.ps1` (hidden desktop, own `--home`): replace the exe while Claude writes; same Claude process, no question.
