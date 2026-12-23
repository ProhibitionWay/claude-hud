# HANDOFF

**Goal:** Claude HUD, a Rust/egui desktop app with every feature of the Claude Code terminal, that follows Claude's updates
without breaking. For the owner's own use.

**Phase:** 1 (core) done 2026-12-23, v0.1.0. Next is phase 2 (usable chat).

## In progress
- Nothing.

## Next steps
1. Phase 2 in `docs/PLAN.md`: new crate `crates/claude-hud` (eframe). Check current eframe and Markdown crate versions first.
   Start with a window that streams one chat; `crates/claude-link/src/bin/chat.rs` shows how to use the crate.

## Checked
- Offline: `cargo test`. Live (real Claude, a little Haiku, about 15 s): `cargo test --test live -- --ignored`.
- Try it: `cargo run --bin chat -- <folder> --model haiku`.
- All passed on Claude 2.1.357: deny, allow, rewind, resume, interrupt, settings, no process left behind.

## Not checked
- With the owner's hooks on (live tests use `--setting-sources project`). `--add-dir`, "always allow" replies, images from Rust.

## Open questions (for the owner)
- None.
