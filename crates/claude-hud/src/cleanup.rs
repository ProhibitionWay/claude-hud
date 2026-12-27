//! "Cleanup" under the message field: Claude looks for what the project no longer needs, the owner ticks what goes.
//! The owner, 2026-12-26: nothing goes without a tick, and what is ticked is deleted for good.

use crate::autorun::TAG;

pub const NAME: &str = "Cleanup";
pub const ABOUT: &str = "Claude looks for files this project no longer needs. Nothing is deleted before you tick it";
/// What the chat shows as the message of the owner. Claude gets `task` in its place.
pub const SAID: &str = "Clean up this project";

/// The first sentence is what the chat shows once the conversation is read from its file.
const TASK: &str = "The user clicked Cleanup. Find what this project no longer needs, let the user tick what goes, and delete only that, \
for good. If you are in the middle of a step, finish it first.

1. SEARCH. Change nothing yet.
- Look in this project's own folder only, for: unused images, sounds, videos, models and fonts, old versions of them, and whatever was \
decided against; temporary leftovers (test screenshots, logs, backup copies, scratch scripts, old exports); build output and caches \
that a build makes again; dead code and outdated docs.
- What was decided: this conversation, the handoff, plans, notes, docs and the git log. Planned for later or not used yet is not \
decided against.
- Prove for each file that nothing uses it. Search all of the project for its name with and without the ending, its path and its id, \
also in binary, scene, asset, config and build files. Then look for names put together in code, folders that are loaded or packed as a \
whole, and programs outside the project that use it. No hit alone is no proof: in an engine project (Unreal, Unity, Godot) ask the \
engine's own references if you can. What you can't prove is doubtful.

2. NEVER offer: secrets and keys, saves and user data, settings, licences and credits, `.git` and other copies of the repository, \
sources from which used assets are made, tracked files with changes that are not committed, what another person or a running program is \
working with, anything outside this folder, or what is reached through a link or junction. Leave out what the project's rules protect.

3. LET THE USER TICK. First write the whole list as text in your reply, for the user sees nothing of your search: path, size, why it can go, the proof, and whether git can bring it back \
(committed) or not (gone for good). Then ask with AskUserQuestion, `multiSelect` on: one question for each kind, each option a group of \
files that belong together, with number, size, reason and \"not in git\" where that is so. Doubtful files get an option of their own that \
says what is doubtful. The last option of each question is \"Keep all of these\", and it wins over the others. More groups than fit: \
ask again. What is not ticked stays. No answer is not a yes. If you found nothing, say so and don't ask.

4. DELETE what was ticked, and nothing else.
- Check each file again right before: still there, not changed since, still unused. Otherwise leave it and say so.
- Name each path. No wildcards, no `git clean`, no deleting of a folder with anything in it that was not in the list. Build output may go \
as a whole folder, if nothing that runs comes from it.
- Start with what is not code, then build and test. Then dead code in small steps, with a build and the tests after each. If something \
breaks, bring the last step back from git, and stop there if that does not mend it. Dead code that is not committed: leave it.
- Commit only if the project's rules have you do so, the cleanup on its own.

5. REPORT: what went, how much space that freed, what stayed and why, and how you checked that the project still works.";

/// What Claude gets when the owner said yes.
pub fn task() -> String {
    format!("{TAG} {TASK}")
}
