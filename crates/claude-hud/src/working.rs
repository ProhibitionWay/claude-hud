//! The list "Working on" above a conversation: what the owner asked for, and what Claude does for the last of it.
//! Taken from what passes through the app, so it costs no tokens. Kept as it comes, because old messages leave memory.

use serde_json::Value;

/// Without a merge the list keeps so many.
const KEPT: usize = 8;
/// Steps under the current one.
const STEPS: usize = 3;

#[derive(Default, Debug)]
pub struct Work {
    asked: Vec<String>,
    /// What Claude said of its last commands, for the last of `asked`.
    steps: Vec<String>,
    /// The work was merged: the next task starts a new list.
    merged: bool,
    /// Claude has switched to a branch of its own, so a merge there only brings it up to date.
    off_base: bool,
}

impl Work {
    pub fn asked(&self) -> &[String] {
        &self.asked
    }

    pub fn steps(&self) -> &[String] {
        &self.steps
    }

    /// A message of the owner.
    pub fn task(&mut self, text: &str) {
        let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("(picture)");
        // Commands of Claude and what it writes of an interruption are no tasks.
        if line.starts_with('/') || line.starts_with("[Request interrupted") {
            return;
        }
        if std::mem::take(&mut self.merged) {
            self.asked.clear();
        }
        self.asked.push(line.chars().take(120).collect());
        self.asked.drain(..self.asked.len().saturating_sub(KEPT));
        self.steps.clear();
    }

    /// Claude starts a step.
    pub fn step(&mut self, name: &str, input: &Value) {
        if !is_command(name) {
            return;
        }
        let Some(about) = input["description"].as_str().map(str::trim).filter(|a| !a.is_empty()) else { return };
        if self.steps.last().is_some_and(|last| last == about) {
            return;
        }
        self.steps.push(about.to_owned());
        self.steps.drain(..self.steps.len().saturating_sub(STEPS));
    }

    /// A step went well. `pilot`: AC-AutoPilot takes its tasks from the TODO list, without a message of the owner.
    pub fn did(&mut self, name: &str, input: &Value, told: &str, pilot: bool) {
        if !is_command(name) {
            return;
        }
        let command = input["command"].as_str().unwrap_or_default();
        if pilot && command.contains("--todo") && command.contains(" show ") {
            let head = told.lines().find_map(|l| l.strip_prefix("### "));
            if let Some(head) = head {
                let mut parts = head.splitn(3, " · ");
                let (code, title) = (parts.next().unwrap_or_default(), parts.nth(1).unwrap_or_default());
                self.task(&format!("{code} {title}"));
            }
        }
        for part in command.split(['\n', ';', '&', '|']) {
            self.follow(part);
        }
    }

    /// One command of git, Mercurial or `gh`.
    fn follow(&mut self, command: &str) {
        let mut words = command.split_whitespace();
        let Some(tool) = words.next().filter(|t| ["git", "hg", "gh"].contains(t)) else { return };
        // Options before the word that says what to do, some with a value of their own.
        let sub = loop {
            match words.next() {
                Some("-C" | "-c" | "-R" | "--repository" | "--cwd") => _ = words.next(),
                Some(w) if w.starts_with('-') => {}
                w => break w.unwrap_or_default(),
            }
        };
        let rest: Vec<&str> = words.collect();
        let named = rest.iter().copied().find(|w| !w.starts_with('-'));
        let has = |options: &[&str]| rest.iter().any(|w| options.contains(w));
        match (tool, sub) {
            ("gh", "pr") => self.merged |= named == Some("merge"),
            ("git", "checkout" | "switch") if has(&["-b", "-B", "-c", "-C"]) => self.off_base = true,
            // `git checkout file.rs` and `git checkout -- file` put files back.
            ("git", "checkout" | "switch") if !has(&["--"]) => {
                if let Some(to) = named.filter(|n| !n.contains('.')) {
                    self.off_base = !is_base(to);
                }
            }
            ("hg", "update" | "up" | "checkout" | "co") => {
                if let Some(to) = named {
                    self.off_base = !is_base(to);
                }
            }
            ("hg", "bookmark" | "book") if !has(&["-d", "--delete"]) => {
                if let Some(to) = named {
                    self.off_base = !is_base(to);
                }
            }
            ("git" | "hg", "merge") if !has(&["--abort"]) => {
                // The main line merged into a branch is no end of a task.
                self.merged |= !self.off_base && !named.is_some_and(is_base);
            }
            _ => {}
        }
    }
}

fn is_command(name: &str) -> bool {
    matches!(name, "Bash" | "PowerShell")
}

fn is_base(branch: &str) -> bool {
    ["main", "master", "default"].contains(&branch.trim_start_matches("origin/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(work: &mut Work, command: &str) {
        work.did("Bash", &json!({ "command": command }), "", false);
    }

    #[test]
    fn a_merge_into_the_base_starts_a_new_list_at_the_next_task() {
        let mut work = Work::default();
        work.task("Add a panel\nwith more words");
        run(&mut work, "git switch -c panel");
        // Brings the branch up to date only.
        run(&mut work, "git fetch && git merge origin/main");
        work.task("and a button");
        assert_eq!(work.asked(), ["Add a panel", "and a button"]);
        run(&mut work, "git checkout main && git merge --no-ff panel -m \"done\"");
        // Not before a new task.
        assert_eq!(work.asked().len(), 2);
        work.task("Next thing");
        assert_eq!(work.asked(), ["Next thing"]);
        run(&mut work, "hg update default && hg merge panel");
        work.task("Another");
        assert_eq!(work.asked(), ["Another"]);
    }

    #[test]
    fn what_is_no_merge_keeps_the_list() {
        let mut work = Work::default();
        work.task("One");
        for command in ["git merge-base a b", "git merge --abort", "echo git merge x", "git checkout app.rs"] {
            run(&mut work, command);
        }
        work.task("/clear");
        work.task("[Request interrupted by user]");
        work.task("Two");
        assert_eq!(work.asked(), ["One", "Two"]);
    }

    #[test]
    fn only_the_last_tasks_and_steps_are_kept() {
        let mut work = Work::default();
        for n in 0..12 {
            work.task(&format!("task {n}"));
        }
        assert_eq!((work.asked().len(), work.asked()[0].as_str()), (KEPT, "task 4"));
        for about in ["a", "b", "b", "c", "d"] {
            work.step("Bash", &json!({ "description": about }));
        }
        work.step("Read", &json!({ "description": "not a command" }));
        assert_eq!(work.steps(), ["b", "c", "d"]);
        work.task("new");
        assert!(work.steps().is_empty());
    }

    #[test]
    fn autopilot_takes_a_task_from_the_todo_list() {
        let (mut work, mut plain) = (Work::default(), Work::default());
        let input = json!({"command": "\"C:/claude-hud.exe\" --todo a b show SOU-1"});
        let told = "### SOU-1 · bug · The sound stops\n- why: x\n";
        work.did("Bash", &input, told, true);
        plain.did("Bash", &input, told, false);
        assert_eq!(work.asked(), ["SOU-1 The sound stops"]);
        assert!(plain.asked().is_empty());
    }
}
