use super::*;

fn put(root: &Path, name: &str, text: &str) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn source(name: &str, text: &str) -> Source {
    Source { name: name.into(), path: name.into(), text: text.into() }
}

fn e(area: &str, title: &str, file: usize, line: usize) -> Entry {
    Entry { area: area.into(), title: title.into(), file, line }
}

/// A Claude that gives these answers, one after the other, and what it was asked.
fn played(answers: &[(Step, &str)], run: impl FnOnce(&Claude<'_>) -> Result<Kept, String>) -> (Kept, Vec<String>) {
    let state = Mutex::new((answers.iter(), Vec::new()));
    let claude = |step: Step, text: &str| {
        let mut state = state.lock().unwrap();
        let (wanted, answer) = state.0.next().unwrap_or_else(|| panic!("not to be asked: {step:?} {text}"));
        assert_eq!(*wanted, step, "{text}");
        state.1.push(text.to_owned());
        Ok((*answer).to_owned())
    };
    let kept = run(&claude).unwrap();
    let (mut left, asked) = state.into_inner().unwrap();
    assert!(left.next().is_none(), "asked too seldom");
    (kept, asked)
}

fn told(kept: &Kept) -> Vec<String> {
    let one = |e: &Entry| format!("{}/{} {}:{}", e.area, e.title, kept.sources[e.file].name, e.line);
    kept.entries.iter().map(one).collect()
}

const FOUND: &str = r#"Here: {"files":["Docs/TODOs/*.md","plan.md","../out.md","C:/x.md","logins.txt","gone.md"]}"#;

#[test]
fn claude_finds_the_files_makes_the_list_and_hears_only_of_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = [dir.path().join("game")];
    put(dir.path(), "out.md", "- Not ours\n");
    put(&root[0], "logins.txt", "- A secret\n");
    put(&root[0], "plan.md", "# Plan\n\n- Lamps go out after a while\n");
    put(&root[0], "Docs/TODOs/Bugs.md", "- Bots walk through lava every time\n- The rain never stops falling\n");
    let list = r#"{"groups":[{"name":"Bugs","items":[["Stop bots in lava",0,1],["Stop the rain",0,2],["No such file",7,1]]},
        {"name":"Light","items":[["Fix the lamps",1,3]]}]}"#;
    let (kept, asked) = played(&[(Step::Find, FOUND), (Step::Make, list)], |c| next(&root, None, Why::Fresh, 1000, c));
    assert_eq!(kept.patterns, ["Docs/TODOs/*.md", "plan.md", "logins.txt", "gone.md"]);
    assert!(asked[1].starts_with("<file 0 name=\"Docs/TODOs/Bugs.md\">\n1 - Bots walk"), "{}", asked[1]);
    assert!(asked[1].contains("\n3 - Lamps") && !asked[1].contains("secret") && !asked[1].contains("Not ours"));
    let all = ["Bugs/Stop bots in lava Docs/TODOs/Bugs.md:1", "Bugs/Stop the rain Docs/TODOs/Bugs.md:2"];
    assert_eq!(told(&kept)[..2], all);
    assert_eq!(told(&kept)[2], "Light/Fix the lamps plan.md:3");
    assert_eq!(Kept::read(&kept.written()).map(|k| told(&k)), Some(told(&kept)), "kept and read again");

    // Nothing has changed: no Claude. After a week it looks for the files again, and for nothing else.
    let copy = || Kept::read(&kept.written());
    let (same, _) = played(&[], |c| next(&root, copy(), Why::Fresh, 2000, c));
    assert_eq!(told(&same), told(&kept));
    played(&[], |c| next(&root, copy(), Why::Update, 1000 + FIND_AGAIN, c));
    let (again, _) = played(&[(Step::Find, FOUND)], |c| next(&root, copy(), Why::Fresh, 1000 + FIND_AGAIN, c));
    assert_eq!((told(&again), again.found), (told(&kept), 1000 + FIND_AGAIN));

    // A line that is gone and one that moved: the app sees it itself.
    put(&root[0], "Docs/TODOs/Bugs.md", "- The rain never stops falling\n");
    let (less, _) = played(&[], |c| next(&root, copy(), Why::Update, 2000, c));
    assert_eq!(told(&less)[0], "Bugs/Stop the rain Docs/TODOs/Bugs.md:1");
    assert_eq!(less.entries.len(), 2);

    // A new file in the folder: only that is told.
    put(&root[0], "Docs/TODOs/Sound.md", "# Sound\n- The rattle never fades\n");
    let new = r#"{"lines":[[1,1,"","",null],[1,2,"Bugs","Let the rattle fade",0],[0,1,"Bugs","stop the rain",null],[1,2,"Bugs","Fix the lamps soon",1]],"gone":[1],"text":[[1,"Repair the lamps"]]}"#;
    let (more, asked) = played(&[(Step::Update, new)], |c| next(&root, copy(), Why::Update, 2000, c));
    assert!(asked[0].contains("+ 2 - The rattle never fades") && !asked[0].contains("+ 1 - The rain"), "{}", asked[0]);
    let now = [
        "Bugs/Stop the rain Docs/TODOs/Bugs.md:1",
        "Bugs/Let the rattle fade Docs/TODOs/Sound.md:2",
        "Light/Repair the lamps plan.md:3",
    ];
    assert_eq!(told(&more), now);

    // "Start over" asks for everything.
    played(&[(Step::Find, FOUND), (Step::Make, list)], |c| next(&root, copy(), Why::Over, 2000, c));
}

#[test]
fn a_changed_line_is_for_claude_to_judge() {
    let old = [source("a.md", "# Open\n- One long task here\n- Two other things there\n- Three\n\n# Done\n- Old\n")];
    let new = [source(
        "a.md",
        "# Open\n- One long task here\n  Finished today\n- Four\n\n# Done\n- Old\n- Two other things there\n",
    )];
    let items = [e("A", "One", 0, 2), e("A", "Two", 0, 3), e("A", "Three", 0, 4)];
    let change = Change::between(&old, &items, &new);
    assert_eq!(items.each_ref().map(|i| change.fate(i)), [Fate::At(0, 2), Fate::At(0, 8), Fate::At(0, 3)]);
    for part in ["under: # Open\nin: - One long task here\n", "+ 3   Finished today", "under: # Done\n+ 8 - Two other"]
    {
        assert!(change.told.contains(part), "{part}: {}", change.told);
    }
    let asked = Mutex::new(String::new());
    let claude = |_: Step, text: &str| {
        text.clone_into(&mut asked.lock().unwrap());
        Ok(r#"{"gone":[0,1],"lines":[[0,4,"A","Four",2]],"text":[]}"#.into())
    };
    let left = update(&items, &change, &new, &claude).unwrap();
    let asked = asked.into_inner().unwrap();
    assert_eq!(left, [e("A", "Three", 0, 3)]);
    assert!(asked.starts_with("0 [A] One (file 0, line 2)\n1 [A] Two (file 0, line 3)\n"), "{asked}");
    // Unless Claude says that it is the same, what stands in its place is another task.
    let four = |_: Step, _: &str| Ok(r#"{"lines":[[0,4,"A","Four",null]]}"#.into());
    assert_eq!(update(&items[2..], &change, &new, &four).unwrap(), [e("A", "Four", 0, 4)]);
    // What has not changed cannot be done now, whatever Claude says.
    let still = [e("A", "One", 0, 2), e("A", "Old", 0, 7)];
    let wrong = |_: Step, _: &str| Ok(r#"{"gone":[0,1],"lines":[]}"#.into());
    assert_eq!(update(&still, &change, &new, &wrong).unwrap(), [e("A", "Old", 0, 7)]);
    for bad in ["no", "{\"groups\":[]}", "{"] {
        assert!(update(&items, &change, &new, &|_, _| Ok(bad.into())).is_err(), "{bad}");
    }
}

#[test]
fn a_task_said_in_other_words_or_in_another_file_is_the_same() {
    let old = [
        source("a.md", "- Lamps in the cave go out after ten minutes\n- Rain\n"),
        source("b.md", "- Doors stay open for ever\n"),
    ];
    let new = [
        source("c.md", "- Doors stay open for ever\n- In the cave lamps go out after some minutes\n"),
        source("a.md", "- Rain\n"),
    ];
    let items = [e("A", "Lamps", 0, 1), e("A", "Rain", 0, 2), e("A", "Doors", 1, 1)];
    let change = Change::between(&old, &items, &new);
    assert_eq!(items.each_ref().map(|i| change.fate(i)), [Fate::At(0, 2), Fate::At(1, 1), Fate::At(0, 1)]);
}

#[test]
fn a_project_without_such_a_file_shows_the_marks_in_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let root = [dir.path().to_owned()];
    put(&root[0], "src/a.rs", "fn a() {}\n// TODO: faster\nlet todo = 1;\n  x(); // FIXME wrong\n");
    put(&root[0], "readme.md", "TODO is a word\n");
    let list = r#"{"groups":[{"name":"Code","items":[["Make it faster",0,2]]}]}"#;
    let (kept, asked) =
        played(&[(Step::Find, r#"{"files":[]}"#), (Step::Make, list)], |c| next(&root, None, Why::Fresh, 1, c));
    assert_eq!(asked[1], "<file 0 name=\"src/a.rs\">\n2 // TODO: faster\n4   x(); // FIXME wrong\n</file>\n");
    assert_eq!(told(&kept), ["Code/Make it faster src/a.rs:2"]);
    // Nothing at all: no list to ask for.
    put(&root[0], "src/a.rs", "fn a() {}\n");
    let (none, _) = played(&[(Step::Find, r#"{"files":[]}"#)], |c| next(&root, None, Why::Fresh, 1, c));
    assert!(none.entries.is_empty() && none.sources.is_empty());
}

#[test]
fn long_lines_and_too_many_files_are_cut() {
    let line = format!("- {}end", "x".repeat(1000));
    assert_eq!(short(&line, CUT).chars().count(), 230 + 3 + 70);
    assert!(short(&line, CUT).ends_with("end"));
    let dir = tempfile::tempdir().unwrap();
    let root = [dir.path().to_owned()];
    for i in 0..6 {
        put(&root[0], &format!("l/{i}.md"), &format!("- {}\n", "word ".repeat(18)).repeat(1000));
    }
    let (sources, left) = gather(&root, &["l/*".into()]);
    assert_eq!((sources.len(), left), (4, 2));
}

#[test]
fn much_is_read_in_parts_and_none_of_it_is_lost() {
    let mut text = "# One\n".to_owned();
    for i in 0..900 {
        text += &format!("- A task with the number {i} that has some words\n  and a second line\n");
        if i == 450 {
            text += "# Two\n";
        }
    }
    let sources = [source("a.md", &text), source("b.md", "- Small\n")];
    let all = parts(&sources);
    assert!(all.len() > 2 && all.iter().all(|p| p.len() < PART + 200 && p.ends_with("</file>\n")));
    assert!(all[1].starts_with("<file 0 name=\"a.md\">\nunder: # One\n"), "{:.80}", all[1]);
    assert_eq!(all.iter().map(|p| p.matches("- A task").count()).sum::<usize>(), 900);
    let few = |n: usize| {
        (0..n)
            .flat_map(|i| (0..if i == 3 { 1 } else { 4 }).map(move |t| e(&format!("A{i}"), &format!("{t}"), i / 5, 1)))
    };
    let groups = |all: Vec<Entry>| all.iter().map(|e| e.area.clone()).collect::<HashSet<_>>().len();
    assert_eq!((groups(fewer(few(GROUPS).collect())), groups(fewer(few(GROUPS + 1).collect()))), (GROUPS, GROUPS));
    // Each part is answered once, one of them badly at first. The same area of two parts is one.
    let bad = AtomicBool::new(true);
    let claude = |_: Step, part: &str| {
        if part.contains("number 899 ") && bad.swap(false, Ordering::Relaxed) {
            return Ok("Sorry".into());
        }
        let line = part.lines().find(|l| l.contains("- ")).and_then(|l| l.split(' ').next()).unwrap();
        Ok(format!(
            r#"{{"groups":[{{"name":"Work","items":[["Task {line}",0,{line}]]}},{{"name":"L{line}","items":[["x",0,1]]}}]}}"#
        ))
    };
    let made = make(&sources, &claude).unwrap();
    assert_eq!(made.len(), 2 * all.len());
    assert!(made[..all.len()].iter().all(|e| e.area == "Work") && made[all.len()..].iter().all(|e| e.area != "Work"));
}

#[test]
fn copies_of_a_repository_share_the_newest_of_each_file_and_one_list() {
    let dir = tempfile::tempdir().unwrap();
    let [one, two, other] = ["one", "two", "other"].map(|n| dir.path().join(n));
    for (root, url) in [(&one, "a"), (&two, "a"), (&other, "b")] {
        put(root, ".git/config", &format!("[core]\n[remote \"origin\"]\n\turl = https://x/{url}\n[branch \"m\"]\n"));
    }
    put(&one, "game/A.md", "- Old\n");
    put(&one, "game/B.md", "- Mine\n");
    put(&two, "game/A.md", "- New\n");
    put(&other, "game/A.md", "- Not ours\n");
    let past = SystemTime::now() - Duration::from_secs(100);
    fs::File::options().write(true).open(one.join("game/A.md")).unwrap().set_modified(past).unwrap();
    let open = [&one, &two, &other].map(|r| r.join("game"));
    let (sources, _) = gather(&copies(&open[0], &open), &["*.md".into()]);
    assert_eq!(sources.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["- New\n", "- Mine\n"]);
    let store = Store(Some(dir.path().join("kept")));
    let [a, b, c] = open.each_ref().map(|o| kept_in(&store, o).unwrap().0);
    assert!(a == b && a != c, "{a} {b} {c}");
    // One Claude at a time for it.
    let working = Working::on(&a).unwrap();
    assert!(Working::on(&b).is_none() && Working::on(&c).is_some() && at_work(&a));
    drop(working);
    assert!(!at_work(&a));
    // A worktree belongs to its main one; Mercurial goes by the first change.
    put(dir.path(), "tree/.git", &format!("gitdir: {}", one.join(".git/worktrees/tree").display()));
    assert_eq!(place(&dir.path().join("tree")), place(&one));
    for hg in ["h1", "h2"] {
        put(dir.path(), &format!("{hg}/.hg/store/00changelog.i"), &"x".repeat(60));
    }
    assert!(place(&dir.path().join("h1")).is_some_and(|p| Some(p) == place(&dir.path().join("h2"))));
}

#[test]
fn the_cost_is_kept_for_each_project() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let usage = json!({"input_tokens": 10, "cache_creation_input_tokens": 1000, "cache_read_input_tokens": 500, "output_tokens": 90});
    spend(&store, "a", "Game", Some(Step::Find), 0.002, &usage);
    spend(&store, "a", "Game", Some(Step::Make), 0.005, &usage);
    spend(&store, "b", "Tool", Some(Step::Update), 1.5, &usage);
    spend(&store, "a", "Game", Some(Step::Update), 0.001, &usage);
    let all: Vec<String> = spent(&store).iter().map(|s| format!("{} {}: {}", s.name, s.money(), s.told())).collect();
    assert_eq!(
        all,
        ["Tool $1.50: 0 full lists, 1 update, 2k tokens", "Game 0.8 cents: 1 full list, 1 update, 5k tokens"]
    );
}

/// With the real Claude, on real projects that are only read. The lists are made in `HUD_KEPT`, or taken from there; then `HUD_TRIES`
/// updates each, as if two tasks were new and one was gone:
/// `HUD_CLAUDE=<exe> HUD_KEPT=<folder> HUD_TODOS=<folders with ;> cargo test real_todos -- --ignored --nocapture`.
#[test]
#[ignore = "costs tokens"]
fn real_todos() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is missing"));
    let open: Vec<PathBuf> = var("HUD_TODOS").split(';').map(PathBuf::from).collect();
    let (exe, store) = (PathBuf::from(var("HUD_CLAUDE")), Store(Some(PathBuf::from(var("HUD_KEPT")))));
    let tries: usize = std::env::var("HUD_TRIES").map_or(3, |t| t.parse().unwrap());
    std::thread::scope(|s| {
        for cwd in &open {
            let (store, exe, open) = (&store, &exe, &open);
            s.spawn(move || {
                let file = kept_in(store, cwd).unwrap().1;
                let mut out = String::new();
                if !file.is_file() {
                    let start = Instant::now();
                    let done = work(store, exe, cwd, open, Why::Fresh);
                    out += &format!("made {done:?} in {:?}\n", start.elapsed());
                }
                let (real, list) = (kept(&file).unwrap(), load(store, cwd, open));
                let spent = list.spent.clone().unwrap_or_default();
                out += &format!("== {}: {} items, {}, {}\n", list.key, real.entries.len(), spent.money(), spent.told());
                for (f, s) in real.sources.iter().enumerate() {
                    let begins = |l: &&str| entry_starts(l);
                    let (heads, items) =
                        (s.text.lines().filter(begins).count(), real.entries.iter().filter(|e| e.file == f));
                    out += &format!("  [{} of {heads} entries] {}\n", items.count(), s.name);
                }
                for g in &list.groups {
                    out += &format!("  {} ({})\n", g.name, g.items.len());
                }
                for t in 0..tries {
                    out += &tried(&real, exe, cwd, t);
                }
                println!("{out}");
            });
        }
    });
}

fn entry_starts(l: &str) -> bool {
    l.starts_with("- ") || l.starts_with("* ") || l.starts_with(|c: char| c.is_ascii_digit())
}

fn tried(real: &Kept, exe: &Path, cwd: &Path, t: usize) -> String {
    let mut old = Kept::read(&real.written()).unwrap();
    let line = |e: &Entry| real.sources[e.file].text.lines().nth(e.line - 1).unwrap_or_default().to_owned();
    // Entries with one task each, at different places for each try.
    let one = |e: &&Entry| {
        entry_starts(&line(e))
            && real.entries.iter().filter(|o| o.file == e.file && o.line.abs_diff(e.line) < 2).count() == 1
    };
    let all: Vec<&Entry> = real.entries.iter().filter(one).collect();
    let at = |n: usize| all[(t * 7 + n) * 31 % all.len()].clone();
    let (new, other) = (at(1), at(3));
    let mut lines: Vec<Vec<String>> =
        real.sources.iter().map(|s| s.text.lines().map(str::to_owned).collect()).collect();
    lines[other.file][other.line - 1] = "- The export button writes an empty file when the name has an umlaut".into();
    lines[new.file][new.line - 1] = String::new();
    lines[0].push("- Buy a new keyboard for the office".into());
    old.entries.retain(|e| *e != new && *e != other);
    let mut fake = e("Office", "Fix the empty export file", other.file, other.line);
    old.entries.push(fake.clone());
    fake = e("Office", "Buy a keyboard", 0, lines[0].len());
    old.entries.push(fake);
    old.sources.iter_mut().zip(&lines).for_each(|(s, l)| s.text = l.join("\n"));
    let change = Change::between(&old.sources, &old.entries, &real.sources);
    let (cost, start) = (Mutex::new((0.0, String::new())), Instant::now());
    let claude = |step: Step, text: &str| {
        let end = ask(exe, cwd, step, text)?;
        *cost.lock().unwrap() = (end.cost_usd.unwrap_or_default(), end.text.clone().unwrap_or_default());
        end.text.ok_or_else(String::new)
    };
    let after = match update(&old.entries, &change, &real.sources, &claude) {
        Ok(after) => after,
        Err(e) => return format!("  TRY {t} failed: {e}\n"),
    };
    let there = |w: &Entry| after.iter().any(|e| e.file == w.file && e.line == w.line && !e.title.contains("export"));
    let lost = real.entries.iter().filter(|e| **e != new && **e != other && !after.contains(e)).count();
    let fakes = after.iter().filter(|e| e.title.contains("export") || e.title.contains("keyboard")).count();
    let (usd, said) = cost.into_inner().unwrap();
    let ok = |b: bool| if b { "yes" } else { "NO" };
    let mut out = format!(
        "  TRY {t} new {} replaced {} lost {lost} fakes {fakes} {:.2} cents {:.0?}\n",
        ok(there(&new)),
        ok(there(&other)),
        usd * 100.0,
        start.elapsed()
    );
    if !there(&new) || !there(&other) || lost + fakes > 0 {
        for one in answer(&said).unwrap()["lines"].as_array().into_iter().flatten() {
            let same = one[4].as_u64().and_then(|i| old.entries.get(i as usize));
            out += &format!("      {one} is the same as {:?}\n", same.map(|e| &e.title));
        }
        out += &format!(
            "{}      said {said}\n",
            change.told.lines().map(|l| format!("      | {l}\n")).collect::<String>()
        );
    }
    out
}

/// Owner, 2026-12-31: "Update" stopped with "Claude did not answer" after a lot of work in the notes.
#[test]
fn a_large_or_unanswered_update_makes_the_list_in_parts() {
    let dir = tempfile::tempdir().unwrap();
    let root = [dir.path().to_owned()];
    let first: String = (0..900).map(|i| format!("- Task number {i} {}\n", "word ".repeat(12))).collect();
    put(&root[0], "plan.md", &first);
    let asked = Mutex::new(Vec::new());
    let claude = |step: Step, _: &str| {
        asked.lock().unwrap().push(step);
        match step {
            Step::Find => Ok(r#"{"files":["plan.md"]}"#.into()),
            Step::Make => Ok(r#"{"groups":[{"name":"A","items":[["Do it",0,1]]}]}"#.into()),
            Step::Update => Err(settings::NO_ANSWER.into()),
        }
    };
    let kept = next(&root, None, Why::Fresh, 1, &claude).unwrap();
    // Small: asked once, and made anew as there is no answer.
    put(&root[0], "plan.md", &format!("{first}- One more\n"));
    asked.lock().unwrap().clear();
    let small = next(&root, Some(kept.clone()), Why::Update, 2, &claude).unwrap();
    let steps = asked.lock().unwrap().clone();
    assert!(steps[0] == Step::Update && steps[1..].iter().all(|s| *s == Step::Make) && steps.len() > 1);
    assert!(!small.entries.is_empty());
    // Large: not asked at all.
    let more: String = (0..700).map(|i| format!("- New task {i} {}\n", "word ".repeat(12))).collect();
    put(&root[0], "plan.md", &format!("{first}{more}"));
    asked.lock().unwrap().clear();
    next(&root, Some(kept), Why::Update, 3, &claude).unwrap();
    assert!(asked.lock().unwrap().iter().all(|s| *s == Step::Make));
}
