//! A long block that the owner did not write stands in the chat as one line that says what it is; a click opens and shuts it (owner,
//! 2027-01-01). What the owner typed is never folded. The phone gets the same title (`app/phone.rs`).

use crate::{autorun, todos};

/// A note longer than this many lines, or signs, is folded.
const LINES: usize = 3;
const SIGNS: usize = 300;
const TITLE: usize = 70;
/// What Claude Code puts before the words of a Stop hook, which come as a message of the user.
pub const HOOK: &str = "Stop hook feedback:";

/// The title of a message of the chat that is folded: only those the app's TODO buttons write.
pub fn message(text: &str) -> Option<String> {
    todos::title(text)
}

/// The title of a grey note that is folded, if it is long.
pub fn note(text: &str) -> Option<String> {
    let text = text.trim();
    if text.lines().count() <= LINES && text.chars().count() <= SIGNS {
        return None;
    }
    if text.starts_with("Compacted ") {
        return Some("What the compaction was told".into());
    }
    let (said, lead) = match text.strip_prefix(HOOK) {
        Some(said) => (said, "Hook: "),
        None => (text.strip_prefix(autorun::TAG).unwrap_or(text), ""),
    };
    let line = said.trim().lines().next().unwrap_or_default();
    let line = line.find(". ").map_or(line, |at| &line[..=at]).trim_end_matches(':');
    Some(match line.char_indices().nth(TITLE) {
        Some((end, _)) => format!("{lead}{}…", line[..end].trim_end()),
        None => format!("{lead}{line}"),
    })
}

/// A grey note about the app's own housekeeping, which the chat leaves out unless all is shown (owner, 2027-01-01).
pub fn housekeeping(text: &str) -> bool {
    text.starts_with("Conversation compacted") || text.starts_with("Compacted ") || text.ends_with(": compacting")
}

/// A reply without its lines that prove a cause, and those lines. `None`: it has none.
pub fn proof(text: &str) -> Option<(String, String)> {
    let (mut body, mut proof, mut fenced) = (Vec::new(), Vec::new(), false);
    for line in text.lines() {
        let start = line.trim_start().trim_start_matches("- ");
        fenced ^= start.starts_with("```");
        if !fenced && (start.starts_with("Code: `") || start.starts_with("No code:")) {
            proof.push(line.trim());
        } else {
            body.push(line);
        }
    }
    (!proof.is_empty()).then(|| (body.join("\n"), proof.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_messages_of_the_app_get_a_title() {
        let one = "Bring this TODO up to date: SND-1 Hum\ndocs/TODO-ITEMS.md, about line 5\n\nDeal with it.";
        assert_eq!(message(one).unwrap(), "Tidy TODO: SND-1 Hum");
        let group = "Bring this group of TODOs up to date: Graphics (2 items), part 1 of 2\nX.md, about line:\n\nQuick Tidy: ask.";
        assert_eq!(message(group).unwrap(), "Quick Tidy TODOs: Graphics (2 items), part 1 of 2");
        assert_eq!(message("Resolve the TODO: Rain\nTODO.md").unwrap(), "Do TODO: Rain");
        assert_eq!(message("Resolve the TODO group: Bugs (3 items)\nTODO.md").unwrap(), "Do TODOs: Bugs (3 items)");
        // The owner's own words stay, however long.
        assert_eq!(message(&"Why does it rain?\n".repeat(40)), None);

        assert_eq!(note("Conversation compacted"), None);
        let hook = "Compacted PreCompact [command hook] completed successfully: THE OWN\n1. a\n2. b\n3. c";
        assert_eq!(note(hook).unwrap(), "What the compaction was told");
        assert_eq!(note("## Context Usage\n\nModel: x\n\nTokens: 2").unwrap(), "## Context Usage");
        assert_eq!(note(&"ü".repeat(400)).unwrap(), "ü".repeat(70) + "…");

        let stop = format!("{HOOK}\n[TODOs] Not tidied yet:\n- a\n- b\nDo it now.");
        assert_eq!(note(&stop).unwrap(), "Hook: [TODOs] Not tidied yet");

        assert!(housekeeping("298k of 250k: compacting") && housekeeping("Conversation compacted"));
        assert!(!housekeeping("Stopped"));
        let said = "It was the lock.\nCode: `a.rs:3` `lock()`\n\n```\nCode: `kept`\n```";
        let (body, proofs) = proof(said).unwrap();
        assert_eq!((body.as_str(), proofs.as_str()), ("It was the lock.\n\n```\nCode: `kept`\n```", "Code: `a.rs:3` `lock()`"));
        assert_eq!(proof("The code: fine."), None);
    }
}
