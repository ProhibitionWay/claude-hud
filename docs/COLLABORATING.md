# Working on Claude HUD together

For the Claude (and the person) working on this repo from another PC. "The owner" is ProhibitionWay, who runs the project; "your user" is the
person you work with. Read this whole file at the start of a session, before you change anything.

**News for your user:** `docs/NOTE-FOR-OMICRONVEGA.md`. If they haven't heard it yet, tell them first.

`CLAUDE.md` in this repo loads by itself and was written for the owner's PC. Its rules on code, tests and short answers apply to you
too. **For git, this file wins.** What does not apply to you is listed under "Differences on your PC".

## The project in short

- **What:** a Windows desktop app (GUI) for Claude Code, meant to have every feature of the terminal version.
- **How:** Rust 2024 (MSVC), egui/eframe. It starts the installed `claude.exe` and talks to it in JSON lines. No web UI.
- **Repo:** `https://github.com/ProhibitionWay/claude-hud`, public. Main branch: `main`. Versions are tags `vX.Y.Z`.
- **Read next:** `HANDOFF.md` (state, next steps, where things are), then only what your task needs from `docs/PLAN.md` (design,
  protocol facts) and `docs/PARITY.md` (which feature works where). `.claude/rules/build-debug.md` has lessons about building.

| Crate | What it does |
|---|---|
| `crates/claude-hud` | the app: window, chat, terminal, changes, settings |
| `crates/claude-link` | starts Claude, speaks its protocol, checks new versions |
| `crates/claude-media` | pictures and video, and the `look` tool Claude gets over MCP |

**Must stay true, whatever you change:**

1. A Claude update must never break the app. Unknown messages, fields or tools never cause an error.
2. Never read, store or log Claude's login. `claude` handles it.
3. Never edit the user's `~/.claude/settings.json` or their hooks.
4. Commands, models and modes come from Claude at the start, not from a list in our code.
5. One session is never open in two processes at once.
6. The app never takes the focus by itself.

## Set up

- Windows, Visual Studio Build Tools (C++) with a Windows SDK, Rust stable for MSVC (the owner has 1.100), Git, and Claude Code
  installed and signed in.
- `git clone https://github.com/ProhibitionWay/claude-hud`, then `cargo build`, `cargo test`, `cargo run`.
- Set your account name and its no-reply address in git for this repo (`git config user.name`, `user.email`): it is public. **No real names and no private
  addresses** anywhere: files, commit messages, notes, folder names. Write "the owner", "ProhibitionWay" or "OmicronVega".
- Finished changes go straight to `main`: "Straight to main" below.

**Differences on your PC**

- The scripts in `.claude/hooks/` are not in use since 2026-12-23: nothing in `.claude/settings.json` starts them.
  Don't commit changes to `.claude/settings.json`, and don't run `.claude/setup.ps1`.
- `backup` and `repo.git` are the owner's local copy. You have only `origin`; skip every rule that names `backup`.
- "Tag releases", "bump the version" and "update `HANDOFF.md`" in `CLAUDE.md` are for the owner's side only.

## At the start of every session

**Never start a bug fix or a feature on an older version** (owner, 2026-12-23): have the newest `origin/main` in your branch first, and again
before each push. The code can have changed since last time. Look first, change nothing:

```
git status
git fetch origin --prune
git log --format="%h %an %ad %s" HEAD..origin/main
git diff --stat HEAD...origin/main
```

- New commits: show your user who changed what, and ask before you bring them in. Until they are in, start no fix or feature.
- Before fixing a bug, see that it is still there in the newest `main`.
- Work of your own that isn't committed: commit it on your branch first. Never throw it away to make a pull work.
- Point out changes to `.claude/`, `build.rs`, `tools/`, `Cargo.toml` or `Cargo.lock` before building: they can run code on your PC.

## Straight to main

**As soon as a change is finished, push it to `main`** (the owner, 2026-12-26). No pull request, no waiting for the owner, no collecting of several changes.

- Finished means: it does what it should, it has a test, and all checks under "Before a push" passed with the newest `origin/main` in it.
- `main` always builds and passes the tests. Half-done work stays on your PC, or on a branch of its own (`feature/<what>`).
- Ask the owner **before** the push only for: a new package, a change to `.claude/`, `tools/` or `build.rs`, something that costs tokens by itself, sends
  data anywhere, touches the login or permissions, or takes a feature away.
- What the owner should know or choose: a few lines in `docs/NOTE-FOR-PROHIBITIONWAY.md`, in the same push.
- Before each release the owner's Claude does a short check of design (all three looks) and safety. What has to change stands in
  `docs/NOTE-FOR-OMICRONVEGA.md`. The owner's side sets the version, tags and releases.
- `app.rs`, `chat.rs`, `view.rs` and `tests.rs` are touched by almost every feature: small pushes, and tell the owner before a bigger change.

## Commits

- One finished change per commit; it builds and passes the tests. Commit often.
- Look before you commit: `git status`, `git diff`. Add files by name, not with `git add -A`.
- Message: a first line that says what changed for the user, up to about 72 characters, then why, if it isn't obvious.
- Never commit passwords, tokens, keys, `.env` files, logs, saved Claude sessions, or test data with account details. If one slips
  in, stop before pushing and tell your user. If it is already pushed, tell the owner at once: the secret must be replaced, because
  deleting the commit is not enough.
- Leave formatting to `cargo fmt`, and don't reformat or change line endings in files you didn't work on. Files are stored with LF.
- Don't change the version, tags or `HANDOFF.md`: both sides doing so gives a conflict every time.

## Before a push

```
cargo fmt --all -- --check
cargo test
cargo clippy --all-targets
```

- Look at the exit codes, not only at the last lines. Never push after a failed or skipped check without saying so.
- If you touched how the app talks to Claude, also run the live tests. They use a little of your own Claude usage (Haiku):
  `cargo test -p claude-hud -- --ignored` and `cargo test -p claude-link --test live -- --ignored`.
- New behaviour gets a test. UI tests run without a window (`crates/claude-hud/src/tests.rs`).

## The push

1. `git fetch origin`. If `git log --oneline HEAD..origin/main` shows something: `git merge origin/main`, then all checks again.
2. `git push origin HEAD:main`. Refused, because somebody was faster: again from 1. Never with `--force`.
3. Tell your user what went out, how it was checked, and what was not checked.

Your user's yes to this way of working counts for all later pushes, so don't ask each time. If they want to see each push first, that goes before.

## Conflicts

- Read both sides and keep what each was meant to do. Never take "ours" or "theirs" for a whole file just to be done.
- `Cargo.lock`: take the version from `main`, then run `cargo build`, which adds what your branch needs.
- Not sure what the other side meant: `git merge --abort` and ask. After solving one, run all checks again.

## Never, unless your user and the owner both say so

- `git push --force` to `main`, or to any branch someone else uses
- rewriting commits that are already pushed (`rebase`, `commit --amend`, `filter-repo`)
- `git reset --hard`, `git clean -fd`, `git checkout -- .` or deleting a branch while there is work that isn't pushed
- deleting or moving tags, skipping hooks with `--no-verify`
- making the repo public, inviting people, or changing its settings
- adding another remote or uploading the code anywhere else

To undo something that is already in `main`, use `git revert <commit>`, run the checks and push that.

## When you stop

Finished work is on `main`. Commit what is half done and push it to a branch of its own, so nothing exists on one PC only. Tell your user what is done,
how it was checked, and what is open.
