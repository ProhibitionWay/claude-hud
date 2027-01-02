use super::*;
use std::fs::{create_dir_all, write};

/// A project with code and a design document, and a place for the app's files.
struct Place {
    _dir: tempfile::TempDir,
    project: PathBuf,
    store: Store,
}

impl Place {
    fn new() -> Place {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("game");
        create_dir_all(project.join("Docs/Design")).unwrap();
        create_dir_all(project.join("src")).unwrap();
        write(
            project.join("Docs/Design/Combat.md"),
            "# Combat\n\nA hit never stuns the player, because losing control\nis no fun.\n",
        )
        .unwrap();
        write(project.join("src/hit.rs"), "pub fn hit(life: u32) -> u32 {\n    life - 25\n}\n").unwrap();
        let store = Store(Some(dir.path().join("kept")));
        Place { _dir: dir, project, store }
    }

    fn judge(&self) -> impl FnMut(Value) -> Value {
        let mut judge = judge(&about(&self.store, &self.project));
        let transcript = self.project.parent().unwrap().join("talks").join("s1.jsonl");
        move |mut v| {
            if v["session_id"].is_null() {
                v["session_id"] = "s1".into();
            }
            v["transcript_path"] = json!(transcript);
            judge(&v)
        }
    }

    fn choose(&self, checks: Checks) {
        let mut mine = self.store.project(&self.project);
        mine.checks = checks;
        self.store.keep_project(&self.project, &mine).unwrap();
    }

    fn temp(&self, name: &str) -> String {
        self.project.parent().unwrap().join("temp").join(name).to_string_lossy().into_owned()
    }

    fn code(&self) -> String {
        self.project.join("src").join("hit.rs").to_string_lossy().into_owned()
    }
}

fn says(text: &str) -> Value {
    json!({"hook_event_name": "UserPromptSubmit", "prompt": text})
}

fn stops(text: &str) -> Value {
    json!({"hook_event_name": "Stop", "last_assistant_message": text})
}

fn uses(tool: &str, input: Value) -> Value {
    json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "tool_use_id": "t"})
}

fn refused(answer: &Value) -> Option<&str> {
    let out = &answer["hookSpecificOutput"];
    (out["permissionDecision"] == "deny").then(|| out["permissionDecisionReason"].as_str().unwrap())
}

const DESIGN: &str = "## Design check
Covers: src
User's view: a hit takes less life than before
Design rules: `Docs/Design/Combat.md:3` \"never stuns the player, because losing control is no fun\"
Existing code: `src/hit.rs:2` `life - 25`
Generic choice avoided: a stun after each hit, as most games have it
Open questions: none";

#[test]
fn a_cause_needs_its_line_of_code() {
    let place = Place::new();
    let mut ask = place.judge();
    let told = ask(says("why does a hit kill at once?"));
    let told = told["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert!(
        told.contains("[Cause check]") && told.contains("Docs/Design/Combat.md") && told.contains("design-check-s1.md")
    );
    assert_eq!(ask(says("why?")), json!({}), "told once");
    let blocked = |a: &Value| a["decision"] == "block";
    assert!(blocked(&ask(stops("The cause is the damage of 25."))));
    let wrong = ask(stops("The cause is the damage. Code: `hit.rs:2` `life - 99`"));
    assert!(wrong["reason"].as_str().unwrap().contains("is not at hit.rs:2"), "{wrong}");
    assert!(!blocked(&ask(stops("The cause is the damage."))), "never a third time");
    for good in [
        "The cause is the damage. Code: `src/hit.rs:2` `life - 25`",
        "The cause is the network. No code: the log of the router shows it",
        "I don't know the cause yet.",
        "It is done, all tests pass.",
        "```\nthe cause is\n```",
    ] {
        ask(says("why?"));
        assert!(!blocked(&ask(stops(good))), "{good}");
    }
    // What Claude has just put right is no longer there.
    let old = stops("The cause was: the damage is the cause. Code: `src/hit.rs:2` `life - 25`");
    ask(uses("Edit", json!({"file_path": place.code(), "old_string": "25", "new_string": "10"})));
    write(place.code(), "pub fn hit(life: u32) -> u32 {\n    life - 10\n}\n").unwrap();
    ask(says("why?"));
    assert!(!blocked(&ask(old)));
    // A question to the owner counts too.
    ask(says("why?"));
    let prompt = json!({"questions": [{"question": "The bug is the damage. Fix it?", "options": []}]});
    assert!(refused(&ask(uses("AskUserQuestion", prompt.clone()))).is_some());
    place.choose(Checks { cause: Some(false), ..Checks::default() });
    assert!(refused(&ask(uses("AskUserQuestion", prompt))).is_none(), "a switch counts at once");
}

#[test]
fn claude_is_told_to_close_its_test_programs() {
    let place = Place::new();
    let told = |a: Value| a.to_string().contains("[Close test programs]");
    let mut ask = place.judge();
    assert!(told(ask(says("test it"))));
    assert!(!told(ask(says("again"))), "once");
    ask(json!({"hook_event_name": "PreCompact"}));
    assert!(told(ask(says("go on"))), "the summary may have dropped it");
    let other = |id: &str| json!({"hook_event_name": "UserPromptSubmit", "prompt": "test it", "session_id": id});
    // A conversation that was told the other rules by a version without this one.
    let from_before = place.store.0.as_ref().unwrap().join("checks/sessions/s2.json");
    write(from_before, r#"{"told":true}"#).unwrap();
    let answer = ask(other("s2"));
    assert!(!answer.to_string().contains("[Cause check]") && told(answer));
    place.choose(Checks { close: Some(false), ..Checks::default() });
    let answer = ask(other("s3"));
    assert!(answer.to_string().contains("[Cause check]") && !told(answer));
}

#[test]
fn the_words_of_the_owner_count_and_not_what_the_app_adds() {
    let place = Place::new();
    let mut ask = place.judge();
    let blocks =
        json!([{"type": "text", "text": "Why? And skip design check"}, {"type": "text", "text": "[Claude HUD] Go on"}]);
    ask(json!({"hook_event_name": "Said", "content": blocks}));
    let told = ask(says("[Claude HUD] Go on"));
    assert!(!told.to_string().contains("[Design check]"), "{told}");
    assert_eq!(ask(stops("It died because of the damage."))["decision"], "block", "the owner asked why");
    ask(json!({"hook_event_name": "Said", "content": "Add a button"}));
    assert_eq!(ask(stops("It died because of the damage.")), json!({}));
}

#[test]
fn because_counts_only_if_the_owner_asked_why() {
    assert!(cause("It fails because the file is gone.", "why does it fail?").is_some());
    assert!(cause("It fails because the file is gone.", "add a button").is_none());
    assert!(cause("I'll keep it because you asked.", "why?").is_none());
    assert!(cause("The likely cause is the cache.", "add a button").is_some());
}

#[test]
fn code_is_changed_after_a_design_check_that_quotes_the_documents() {
    let place = Place::new();
    let mut ask = place.judge();
    ask(says("make hits weaker"));
    let edit = uses("Edit", json!({"file_path": place.code(), "old_string": "25", "new_string": "20"}));
    assert!(refused(&ask(edit.clone())).unwrap().contains("No design check covers src/hit.rs"));
    let hand = |text: &str| uses("Write", json!({"file_path": place.temp("design-check-s1.md"), "content": text}));
    let wrong = ask(hand(&DESIGN.replace("never stuns", "always stuns")));
    assert!(refused(&wrong).unwrap().contains("these words are not in"), "{wrong}");
    let open = ask(hand(&DESIGN.replace("questions: none", "questions: how much?")));
    assert!(refused(&open).unwrap().contains("open questions"));
    // A document of the project with that name is none.
    let own = place.project.join("design-check.md").to_string_lossy().into_owned();
    assert_eq!(ask(uses("Write", json!({"file_path": own, "content": "How we check"}))), json!({}));
    let good = ask(hand(DESIGN));
    assert_eq!(good, json!({}));
    assert_eq!(ask(edit.clone()), json!({}));
    // Known after a restart of Claude too, but not in another conversation.
    let mut again = place.judge();
    assert_eq!(again(edit.clone()), json!({}));
    let mut other = edit.clone();
    other["session_id"] = "s2".into();
    assert!(refused(&again(other.clone())).is_some());
    // Documents, files elsewhere and an owner who does not want it.
    for file in [place.project.join("notes.md").to_string_lossy().into_owned(), place.temp("try.rs")] {
        assert_eq!(again(uses("Write", json!({"file_path": file, "content": ""}))), json!({}));
    }
    let mut skip = says("Skip design check, just do it");
    skip["session_id"] = "s2".into();
    again(skip);
    assert_eq!(again(other), json!({}));
}

#[test]
fn a_design_check_never_holds_up_the_work_for_good() {
    let place = Place::new();
    let mut ask = place.judge();
    ask(says("make hits weaker"));
    let edit = uses("Edit", json!({"file_path": place.code()}));
    let tries = (0..6).filter(|_| refused(&ask(edit.clone())).is_some()).count();
    assert_eq!(tries, usize::from(MOST_DESIGNS));
    // Without design documents there is none.
    fs::remove_dir_all(place.project.join("Docs")).unwrap();
    let mut ask = place.judge();
    let told = ask(json!({"hook_event_name": "UserPromptSubmit", "prompt": "hi", "session_id": "s3"}));
    assert!(!told.to_string().contains("[Design check]"), "{told}");
    assert_eq!(ask(edit), json!({}));
}

#[test]
fn chosen_design_documents_take_the_place_of_those_found() {
    let place = Place::new();
    write(place.project.join("rules.md"), "Short names.").unwrap();
    let mut files = Files::at(&place.project);
    assert_eq!(files.docs(""), ["Docs/Design/Combat.md"]);
    assert_eq!(files.docs(" rules.md "), ["rules.md"]);
    assert_eq!(files.docs("docs\\design\\, rules.md").len(), 2);
}

#[test]
fn a_mistake_in_three_conversations_becomes_a_rule_that_is_tried_first() {
    let place = Place::new();
    let mut ask = place.judge();
    let error = "sed: -e expression #1, char 9: unknown command";
    let fails = |session: &str| {
        json!({"hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {"command": "sed -Q x a.txt"},
            "error": format!("Exit code 1\n{error}"), "tool_use_id": "f", "session_id": session})
    };
    assert_eq!(ask(fails("a")), json!({}));
    assert_eq!(ask(fails("a")), json!({}), "the same conversation counts once");
    assert_eq!(ask(fails("b")), json!({}));
    let told = ask(fails("c"));
    let told = told["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_owned();
    assert!(told.contains("[Mistake rules]"));
    assert_eq!(ask(fails("c")), json!({}), "asked once");

    // What the last conversations did.
    let talks = place.project.parent().unwrap().join("talks");
    create_dir_all(&talks).unwrap();
    let call = |id: &str, command: &str, error: Option<&str>| {
        let used = json!({"message": {"content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}});
        let result = json!({"message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": error.is_some(),
            "content": error.unwrap_or("fine")}]}});
        format!("{used}\n{result}\n")
    };
    let past = call("1", "sed -Q x a.txt", Some(error)) + &call("2", "sed -n 1p a.txt", None);
    write(talks.join("s1.jsonl"), past).unwrap();
    let name = mistake("Bash", error).unwrap();
    let hand = |has: &str| {
        let rule = json!({"mistake": name, "tool": "Bash", "has": [has], "message": "sed has no option Q, use -n with p",
            "bad": "sed -Q x a.txt", "good": "sed -n 1p a.txt"});
        uses("Write", json!({"file_path": place.temp("mistake-rule-s1.json"), "content": rule.to_string()}))
    };
    assert!(refused(&ask(hand("sed -"))).unwrap().contains("good"), "it would stop good work");
    assert!(refused(&ask(hand("sed -Q"))).is_none());
    let state = || Kept::of(&place.store, &place.project).rules()[0].state.clone();
    assert_eq!(state(), "trial");
    let bad = uses("Bash", json!({"command": "sed -Q y b.txt"}));
    assert_eq!(ask(bad.clone()), json!({}), "it only watches");
    ask(fails("c"));
    for n in 0..=TRIAL {
        let mut hello = says("go on");
        hello["session_id"] = format!("n{n}").into();
        ask(hello);
    }
    assert_eq!(state(), "on");
    assert!(refused(&ask(bad.clone())).unwrap().contains("use -n with p"));
    place.choose(Checks { mistakes: Some(false), ..Checks::default() });
    assert_eq!(ask(bad), json!({}));
    let mut kept = Kept::of(&place.store, &place.project);
    kept.remove(&name);
    assert!(Kept::of(&place.store, &place.project).rules().is_empty());
}

#[test]
fn a_rule_that_was_wrong_once_does_nothing_any_more() {
    let place = Place::new();
    let rule =
        json!({"mistake": "m", "tool": "Bash", "has": ["sed -Q"], "message": "use something else", "state": "trial"});
    Store::write(place.store.beside(&place.project, "checks"), &json!({"rules": [rule]})).unwrap();
    let mut ask = place.judge();
    ask(uses("Bash", json!({"command": "sed -Q y b.txt"})));
    ask(json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": "t"}));
    assert_eq!(Kept::of(&place.store, &place.project).rules()[0].state, "failed");
}

#[test]
fn a_large_note_file_is_told_once_until_it_grows() {
    let place = Place::new();
    let (file, checks) = (place.project.join("CLAUDE.md"), Checks::default());
    let told = || sizes(&place.store, &place.project, &checks).filter(|t| t.contains("CLAUDE.md is large"));
    write(&file, "x".repeat(10_240)).unwrap();
    assert_eq!(told(), None);
    write(&file, "x".repeat(10_300)).unwrap();
    assert!(told().unwrap().starts_with("CLAUDE.md is large: 11 KB, about 2500 tokens"));
    assert_eq!(told(), None);
    write(&file, "x".repeat(11_000)).unwrap();
    assert_eq!(told(), None, "a little more");
    write(&file, "x".repeat(12_000)).unwrap();
    assert!(told().is_some());
    // Rules for certain paths are not in every conversation.
    create_dir_all(place.project.join(".claude/rules")).unwrap();
    write(place.project.join(".claude/rules/a.md"), "---\npaths:\n  - x\n---\n").unwrap();
    write(place.project.join(".claude/rules/b.md"), "always").unwrap();
    let names: Vec<_> = notes(&place.project).into_iter().filter(|n| n.0.starts_with(&place.project)).collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn what_is_not_chosen_follows_the_defaults_and_all_is_kept() {
    let defaults = Checks { design: Some(false), largest: Some(20), ..Checks::default() };
    let mine = Checks { cause: Some(false), docs: "Docs".into(), ..Checks::default() };
    let all = mine.over(&defaults);
    assert_eq!((all.design, all.cause, all.mistakes, all.largest), (Some(false), Some(false), None, Some(20)));
    assert_eq!(Checks::read(&all.written()), all);
    assert_eq!(Checks::read(&json!(null)), Checks::default());
}

#[test]
fn claude_is_told_of_tidy_todos_only_where_it_is_on() {
    for (todos, told) in [(None, true), (Some(true), true), (Some(false), false)] {
        let place = Place::new();
        place.choose(Checks { todos, todos_clean: Some(2), ..Default::default() });
        write(place.project.join("TODOs.md"), "- one\n").unwrap();
        let mut ask = place.judge();
        let answer = ask(says("hello"))["hookSpecificOutput"]["additionalContext"].to_string();
        assert_eq!(answer.contains("--todo") && answer.contains("run `next` 2 time(s)"), told, "{answer}");
    }
}

#[test]
fn claude_is_told_to_shorten_large_notes_once_and_again_after_a_compaction() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), ..Default::default() });
    write(place.project.join("CLAUDE.md"), "x".repeat(11_000)).unwrap();
    let mut ask = place.judge();
    let mut told = |ask_with: Value| ask(ask_with)["hookSpecificOutput"]["additionalContext"].to_string();
    let first = told(says("hello"));
    assert!(first.contains("[Notes too large]") && first.contains("CLAUDE.md (11 KB)"), "{first}");
    assert!(!told(says("again")).contains("[Notes too large]"));
    told(json!({"hook_event_name": "PreCompact"}));
    let after = told(says("go on"));
    assert!(after.contains("[Notes too large]") && after.contains("--todo"), "{after}");
}

#[test]
fn one_test_at_a_time_is_off_until_it_is_chosen_and_then_projects_wait() {
    let place = Place::new();
    let other = place.project.parent().unwrap().join("other");
    create_dir_all(&other).unwrap();
    let mut first = judge(&about(&place.store, &other));
    let mut ask = place.judge();
    let mut run = uses("Bash", json!({"command": "run-tests-of-mine --all"}));
    run["session_id"] = "s2".into();
    let on = Checks { turns: Some(true), turns_also: "run-tests-of-mine".into(), ..Default::default() };
    for (turns, waits) in [(None, false), (Some(true), true), (Some(false), false)] {
        let mine = Checks { turns, ..on.clone() };
        place.choose(mine.clone());
        place.store.keep_project(&other, &crate::settings::Choices { checks: mine, ..Default::default() }).unwrap();
        assert_eq!(first(&run), json!({}), "nobody else is at it");
        let answer = ask(run.clone());
        assert_eq!(refused(&answer).is_some(), waits, "{turns:?}: {answer}");
        if let Some(why) = refused(&answer) {
            assert!(
                why.contains("other is at work") && why.contains("--wait-turn") && why.contains(turns::WAITING),
                "{why}"
            );
            let opened = json!({"program": "cmd.exe", "args": ["/c", "run-tests-of-mine --all"]});
            assert!(refused(&ask(uses("mcp__hud__window_open", opened))).is_some(), "not past the queue either");
            assert_eq!(refused(&ask(uses("mcp__hud__window_open", json!({"program": "notepad.exe"})))), None);
            assert_eq!(refused(&ask(uses("Bash", json!({"command": "git status"})))), None);
            let told = ask(says("hello"))["hookSpecificOutput"]["additionalContext"].to_string();
            assert!(told.contains("[Taking turns]"), "{told}");
        }
    }
    let log = std::fs::read_to_string(place.store.0.as_ref().unwrap().join("checks/log.txt")).unwrap();
    assert!(log.contains("| TURN |") && log.contains("| TURN waits |"), "{log}");
}

#[test]
fn a_todo_written_into_a_note_sends_claude_back() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), ..Default::default() });
    let plan = place.project.join("PLAN.md");
    write(&plan, "# Plan\n- [ ] old\n").unwrap();
    let mut ask = place.judge();
    ask(says("add these"));
    write(&plan, "# Plan\n- [ ] old, reworded\n").unwrap();
    assert_eq!(ask(stops("Done.")), json!({}), "no more than there were");
    write(&plan, "# Plan\n- [ ] old, reworded\n- [ ] new one\n").unwrap();
    let answer = ask(stops("Done."));
    let why = answer["reason"].as_str().unwrap();
    assert!(answer["decision"] == "block" && why.contains("PLAN.md: new one") && why.contains("--todo"), "{why}");
    assert_eq!(ask(stops("Done.")), json!({}), "once for each message");
    // Still not moved: the next message does not make it old.
    ask(says("and now?"));
    assert!(ask(stops("Done."))["reason"].as_str().unwrap().contains("new one"));
    write(&plan, "# Plan\n- [ ] old, reworded\n").unwrap();
    ask(says("thanks"));
    assert_eq!(ask(stops("Done.")), json!({}));
}

#[test]
fn tidy_that_rewrites_old_entries_in_their_list_sends_claude_back() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), todos_clean: Some(0), ..Default::default() });
    let list = place.project.join("TODOs.md");
    write(&list, "- one\n- two\n- three\n").unwrap();
    let tidy = "Bring this group of TODOs up to date: Sound (2 items)\nTODOs.md, about line:\n- 1: One\n- 2: Two\n\nRead each.";
    let mut ask = place.judge();
    ask(says(tidy));
    write(&list, "- one, rewritten\n- two, rewritten\n- three\n").unwrap();
    let answer = ask(stops("Done."));
    let why = answer["reason"].as_str().unwrap();
    assert!(answer["decision"] == "block" && why.contains("2 of the 2") && why.contains("`add`"), "{why}");
    assert_eq!(ask(stops("Done."))["decision"], "block", "a second time");
    assert_eq!(ask(stops("Done.")), json!({}), "and no more");
    // Moved over, or gone: nothing to say.
    write(&list, "- one\n- two\n- three\n").unwrap();
    ask(says(tidy));
    write(&list, "- three\n").unwrap();
    assert_eq!(ask(stops("Done.")), json!({}));
    // One item, and a word of the app in between does not end it.
    ask(says("Bring this TODO up to date: Three\nTODOs.md, about line 1, under \"Sound\", begins: three"));
    ask(says("[Claude HUD] go on"));
    assert!(ask(stops("Done."))["reason"].as_str().unwrap().contains("1 of the 1"));
    // "Do" goes over several turns: not while it waits, and the answers to its questions do not end it.
    ask(says("Resolve the TODO group: Sound (1 items)\nTODOs.md, about line:\n- 1: Three\n\nRead each."));
    assert_eq!(ask(stops("Testing.\nAUTO-RUN WAITING: the test")), json!({}));
    ask(says(&format!("{}\n- Keep it? => yes", crate::autorun::ANSWERS)));
    assert!(ask(stops("Done."))["reason"].as_str().unwrap().contains("1 of the 1"));
}

/// Owner, 2027-01-01: "a way to force Claude to Tidy/Qidy the TODO. No more leaving it in old TODOs."
#[test]
fn tidy_holds_the_turn_until_each_item_is_dealt_with() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), todos_clean: Some(0), ..Default::default() });
    let docs = place.project.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let kept = "# TODOs\n\n## Sound (SND)\n\n### SND-1 · bug · Hum\n- Added: 2020-01-01\n- Last checked: 2020-01-01\n";
    write(docs.join(crate::tidy::FILE), kept).unwrap();
    // A note that no list of old ones is: the panel has it all the same.
    let notes = place.project.join("NOTES.md");
    write(&notes, "# Notes\nThe rain should be louder.\n").unwrap();
    let tidy = "Bring this group of TODOs up to date: Sound (2 items)\ndocs/TODO-ITEMS.md, about line:\n- 5: SND-1 Hum\n\
        NOTES.md, about line:\n- 2: Rain\n\nDeal with each one now.";
    let mut ask = place.judge();
    ask(says(tidy));
    let why = ask(stops("Done."))["reason"].as_str().unwrap().to_owned();
    assert!(why.contains("SND-1: neither") && why.contains("NOTES.md: still there: The rain"), "{why}");
    // A word of the owner in between does not let go of it.
    ask(says("thanks"));
    write(&notes, "# Notes\n").unwrap();
    let why = ask(stops("Done."))["reason"].as_str().unwrap().to_owned();
    assert!(why.contains("SND-1") && !why.contains("NOTES.md"), "{why}");
    // Claude cannot be held for ever.
    assert_eq!(ask(stops("Done.")), json!({}));
    // Gone: nothing to say.
    ask(says(tidy));
    write(docs.join(crate::tidy::FILE), "# TODOs\n").unwrap();
    assert_eq!(ask(stops("Done.")), json!({}));
}

#[test]
fn a_task_without_an_old_todo_cleaned_sends_claude_back() {
    let place = Place::new();
    write(place.project.join("TODOs.md"), "- an old one\n").unwrap();
    let mut ask = place.judge();
    ask(says("do it"));
    assert_eq!(ask(stops("Just words.")), json!({}), "no work, no task");
    ask(uses("Bash", json!({"command": "ls"})));
    let answer = ask(stops("Done."));
    let why = answer["reason"].as_str().unwrap();
    assert!(answer["decision"] == "block" && why.contains("an old one") && why.contains("old-done"), "{why}");
    assert_eq!(ask(stops("Done.")), json!({}), "once for each message");
    // A word of the app does not start a task anew.
    ask(says("[Claude HUD] go on"));
    assert_eq!(ask(stops("Done.")), json!({}));
    // Taken by itself: nothing to say.
    ask(says("another"));
    ask(uses("Bash", json!({"command": "claude-hud --todo home project next | cat"})));
    assert_eq!(ask(stops("Done.")), json!({}));
    // An answer about an old TODO is no task of its own.
    ask(says("drop it"));
    ask(uses("Bash", json!({"command": "claude-hud --todo home project old-done 1a2b | cat"})));
    assert_eq!(ask(stops("Dropped.")), json!({}));
    ask(says("finished"));
    ask(uses("Bash", json!({"command": "claude-hud --todo home project done AI-3 | cat"})));
    assert_eq!(ask(stops("Removed.")), json!({}));
    // Adding one is a task: the word "done" in its text settles nothing.
    ask(says("add a TODO"));
    ask(uses("Bash", json!({"command": "claude-hud --todo home project add <<E\n{\"why\":\"not done yet\"}\nE"})));
    assert_eq!(ask(stops("Added."))["decision"], "block");
    place.choose(Checks { todos: Some(false), ..Default::default() });
    ask(says("third"));
    ask(uses("Bash", json!({"command": "ls"})));
    assert_eq!(ask(stops("Done.")), json!({}));
}

/// Owner, 2026-12-31: a change to the TODO procedures reaches open conversations at once.
#[test]
fn a_conversation_is_told_anew_once_the_todo_rule_has_changed() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), todos_clean: Some(1), ..Default::default() });
    write(place.project.join("TODOs.md"), "- one\n").unwrap();
    let mut ask = place.judge();
    let told = |v: Value| v.to_string();
    let first = told(ask(says("hi")));
    assert!(first.contains("[TODOs]") && !first.contains("replaces what you were told"), "{first}");
    assert!(!told(ask(says("again"))).contains("[TODOs]"), "once");
    place.choose(Checks { todos: Some(true), todos_clean: Some(2), ..Default::default() });
    let second = told(ask(says("and now?")));
    assert!(second.contains("replaces what you were told") && second.contains("`next` 2"), "{second}");
    // Told by a version that did not keep the words: it hears them once more, and no other rule again.
    let file = place.store.0.as_ref().unwrap().join("checks/sessions/s1.json");
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for key in ["told", "told_close", "told_todos"] {
        kept[key] = true.into();
    }
    write(&file, kept.to_string()).unwrap();
    let third = told(ask(says("after the update")));
    assert!(third.contains("replaces what you were told") && !third.contains("[Cause check]"), "{third}");
    assert!(!third.contains("[Close test programs]"), "{third}");
    assert!(!told(ask(says("once more"))).contains("[TODOs]"));
    let words = ask(json!({"hook_event_name": crate::todos::WORDS}));
    assert!(words["tidy"].as_str().unwrap().contains("--todo add"), "{words}");
}

#[test]
fn a_new_todo_counts_past_the_ones_in_other_copies_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("kept");
    let store = Store(Some(home.clone()));
    let copy = |name: &str| {
        let at = dir.path().join(name);
        create_dir_all(at.join(".git")).unwrap();
        write(at.join(".git/config"), "[remote \"origin\"]\n\turl = same\n").unwrap();
        store.keep_project(&at, &store.project(&at)).unwrap();
        at
    };
    let (one, two) = (copy("one"), copy("two"));
    let item = r#"{"area":"Sound","title":"Hum","why":"open","done_when":"heard","refs":["user: a"],"new_area":true}"#;
    let add = |at: &std::path::Path| crate::tidy::command(home.clone(), at, &["add".to_owned()], item);
    let (first, second) = (add(&one), add(&two));
    assert!(first.ends_with("-1") && second.ends_with("-2"), "{first} / {second}");
}

/// Owner, 2027-01-02: no command to tidy while only fresh TODOs exist.
#[test]
fn claude_is_told_to_clean_only_while_something_is_old_or_expired() {
    let place = Place::new();
    place.choose(Checks { todos: Some(true), todos_clean: Some(1), ..Default::default() });
    let docs = place.project.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let item = |checked: &str| format!("# TODOs\n\n## Sound (SND)\n\n### SND-1 · bug · Hum\n- Added: 2020-01-01\n- Last checked: {checked}\n");
    write(docs.join(crate::tidy::FILE), item("2999-01-01")).unwrap();
    let mut ask = place.judge();
    let fresh = ask(says("hi")).to_string();
    assert!(fresh.contains("only when the user asks") && !fresh.contains("time(s)"), "{fresh}");
    write(docs.join(crate::tidy::FILE), item("2020-01-01")).unwrap();
    let expired = ask(says("again")).to_string();
    assert!(expired.contains("run `next` 1 time(s)"), "{expired}");
}
