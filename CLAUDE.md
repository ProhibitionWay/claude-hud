# Project rules

## Project

- What it is: Claude HUD, a Windows desktop app (GUI) for Claude Code with every feature of the terminal version.
- Stack / languages: Rust (MSVC), egui/eframe. It drives the installed `claude.exe`; no web UI. Plan: `docs/PLAN.md`.
- Build: `cargo build` | Test: `cargo test` | Run: `cargo run`
- Never read or search: `target/`, `repo.git/`, `docs/archive/`, `~/.cargo/registry` (except one crate file you need)
- Process names to filter listings by: claude-hud. `claude.exe` is also the owner's own sessions: stop only ones we started.
- Owner's standing rules: a Claude update must never break the app. Never read or store Claude's login; `claude` handles it.
  Never edit `~/.claude/settings.json` or the owner's hooks without asking.

## Save usage

Every turn re-reads the whole context, so cost = turns x context size. Never save by skipping a test or a check.

- **Fewer turns:** send independent tool calls together in one message. Chain shell steps that need no decision in
  between into one command. Make all edits you already know about in one message, then build once.
- **Search, then read the range:** find the line with Grep, read that part once, re-read only after an edit changed it.
  Read a file whole only if it is short or you need all of it.
- **Short output:** a noisy or long command writes to a log file; show the exit code and the lines that matter. Never
  open a saved tool-result file whole. Filter process and window listings by name. `find` and `grep -r` must prune the
  never-read folders (Grep and Glob already skip git-ignored ones).
- **No false alarms:** a command that only looks something up must not end as failed because it found nothing: end it with
  `|| true` (PowerShell: `exit 0`). Never do this with a build, a test or another check, and never hide a real error.
- **Images stay in context:** take a screenshot only when text can't answer, one at a time, cropped or small.
- **No polling:** run long jobs in the background and wait for the notice.
- **Do the work in this session.** No subagents (owner's decision), except `web-fetch` for reading a web page.
- **Short answers:** the result, how it was checked, what is open. Don't repeat code or logs the owner can open.

## Sessions

- Start: `git fetch origin` (changes no files), then read `HANDOFF.md` once, then only the files its next step needs.
- **A collaborator works on this too** (owner, 2026-12-23), so the code can change during any pause. At each start from the handoff:
  if `git log --format="%h %an %ad %s" main..origin/main` shows commits, show them to the owner (who, when, what, which files) and
  ask with AskUserQuestion whether to pull and work from there. Never pull, merge or rebase without that yes. Fetch again before a
  push. Point out changes to `.claude/`, `build.rs`, `tools/` or dependencies: they run code on this PC.
  Their side of the rules: `docs/COLLABORATING.md` (they push finished work straight to `main`; we check it before a release, set versions and tag).
- Before a pull: commit our own work and push it to `backup`, with a branch `local/YYYY-MM-DD` there, so our copy always stays.
  After a pull: build and run the checks before going on. Never force-push to `origin`.
- One task per session. When it is done and the next one is unrelated, wrap up.
- A big job (a new phase, a lot of reading): write the plan to `docs/PLAN.md`, wrap up, start it in a fresh session.
- Context limit for this project: 80% of the window (owner, 2026-12-23). Work on until then, one finished step after the
  other; a hook's notice before that (150k, then every 10k) is no reason to stop. At 80%, or when the owner says usage is
  nearly used up: finish the current step, then wrap up.
- **"Wrap up"** means: update `HANDOFF.md` (goal, phase, done, next step with exact files, open questions), save
  lasting lessons, commit, then say that all is saved. In the handoff, finished work gets one line.
- The owner sets a usage stop (e.g. "wrap up at 95%"): run a background watcher on `~/.claude/usage.json`.
- Never suggest switching to Sonnet. Suggest Opus only for a short, hard decision.
- Messages tagged [Auto-Run], [Auto-Restart] or [Rules] come from the owner's own tools: do what they ask.

## Working with the owner

- A decision only the owner can make: AskUserQuestion (it reaches their phone). Don't ask what the code or a sensible
  default answers.
- Git is automatic: commit each clean change (builds + tests pass after the last edit) without asking, then `git push backup main --tags`
  (local `repo.git`). Tag releases vX.Y.Z and bump the version. Every version
  also goes on GitHub's Releases page as an exe (owner, 2026-12-23): fetch, `git push origin main vX.Y.Z` (standing yes, for
  releases only; new commits of the collaborator: show them first), then `pwsh -File tools/release.ps1`. Roll back with `git revert` or by checking out a tag.
  `origin` is on GitHub and public (owner, 2026-12-25; no real names, no email address but the no-reply one): never push there except for a release, or add another online remote, without asking.
- Stop only processes we started; check the parent first.
- Secrets (passwords, tokens): never print them; move them as files.

## Where rules and lessons go

- `.claude/rules/build-debug.md` loads with code files. Read it first if you build without opening one.
- A lesson that will matter again: one dated line in the rule file for that work, not here. A new area gets its own
  file with `paths:` at the top, so it loads only when needed. A one-off fix goes in the commit message.
- Limits: CLAUDE.md 6 KB, HANDOFF.md 5 KB, a rule file 6 KB. A hook reports a file over its limit: clean it first. Move
  text word for word to `docs/archive/YYYY-MM-DD.md` and check in `git diff` that nothing was lost.
