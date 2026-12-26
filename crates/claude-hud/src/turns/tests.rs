use super::*;

const A: &str = "c:\\one\\game";
const B: &str = "c:\\two\\game";
const C: &str = "c:\\three";

fn at_work(projects: &[&str]) -> Busy {
    projects.iter().map(|p| ((*p).to_owned(), Work { what: "run".into(), since: 0 })).collect()
}

#[test]
fn projects_take_turns_and_the_one_that_waited_longer_comes_first() {
    let s = &mut json!({});
    let t = 1_000_000;
    let (none, a, b) = (|| at_work(&[]), || at_work(&[A]), || at_work(&[B]));
    assert_eq!(ask(s, A, "x.ps1", t, none()), None, "nobody tests");
    assert!(ask(s, B, "y", t + 5, a()).unwrap().contains("game is at work (run)"));
    assert_eq!(ask(s, A, "z", t + 6, a()), None, "its own next test, same turn");
    assert!(!turn(s, B, t + 10, a()));
    assert!(ask(s, C, "r", t + 12, a()).is_some(), "third in line");
    assert!(!turn(s, C, t + 15, none()) && !turn(s, B, t + 20, none()), "a gap between two tests is not the end");
    assert_eq!(ask(s, A, "z", t + 25, a()), None);
    s["started"] = json!({});
    assert!(!turn(s, B, t + 30, a()));
    for more in [40, 50, 60, 70] {
        assert!(!turn(s, C, t + more, none()) && !turn(s, B, t + more, none()));
    }
    assert!(ask(s, A, "z", t + 81, none()).unwrap().contains("it is the turn of"), "who waited longer comes first");
    assert!(!turn(s, C, t + 90, none()), "second in line");
    assert!(turn(s, B, t + 91, none()));
    assert!(!turn(s, C, t + 95, none()), "kept for the first");
    assert!(ask(s, C, "r", t + 96, none()).is_some());
    assert_eq!(ask(s, B, "y", t + 100, none()), None);
    assert!(ask(s, C, "r", t + 101, b()).is_some());
    // One that no longer waits holds nobody up.
    let s = &mut json!({});
    assert_eq!(ask(s, A, "x", t, none()), None);
    assert!(ask(s, B, "y", t + 1, none()).is_some(), "just started counts");
    assert_eq!(ask(s, C, "y", t + 1 + KEPT, none()), None);
}

#[test]
fn the_queue_knows_how_long_things_take() {
    let s = &mut json!({"projects": {A: {"shown": "C:\\One\\Game"}}});
    let t = 1_000_000;
    let seen = |p: &str, since: u64| Busy::from([(p.to_owned(), Work { what: "Engine".into(), since })]);
    let waits = |q: &Queue| q.waiting.iter().map(|r| (r.project.clone(), r.usual)).collect::<Vec<_>>();
    assert_eq!(ask(s, A, "test.ps1", t, Busy::new()), None);
    let q = queue(s, Busy::new(), t + 5);
    assert_eq!((q.at_work[0].what.as_str(), q.at_work[0].since, q.at_work[0].usual), ("test.ps1", Some(t), None));
    assert!(ask(s, B, "test.ps1", t + 10, seen(A, t + 3)).is_some());
    assert!(ask(s, C, "other.ps1", t + 11, seen(A, t + 3)).is_some());
    for at in (20..=600).step_by(20) {
        turn(s, B, t + at, seen(A, t + 3));
        turn(s, C, t + at, seen(A, t + 3));
    }
    let q = queue(s, seen(A, t + 3), t + 600);
    assert_eq!((q.at_work.len(), q.at_work[0].since), (1, Some(t)), "since its start, not since its last program");
    assert_eq!(waits(&q), [(B.to_owned(), None), (C.to_owned(), None)]);
    // It ends: 600 seconds, also for the same test of another project.
    for at in [610, 620, 630, 640, 650, 655, 660] {
        turn(s, C, t + at, Busy::new());
        turn(s, B, t + at, Busy::new());
    }
    assert_eq!(s["took"], json!([[A, "test.ps1", 600]]));
    let q = queue(s, Busy::new(), t + 661);
    assert_eq!(waits(&q), [(B.to_owned(), Some(600)), (C.to_owned(), None)]);
    assert!(q.at_work.is_empty() && q.waiting[0].next && !q.waiting[1].next);
    // Its next start ends a run too. Without anybody looking the end is not known.
    assert_eq!(ask(s, B, "test.ps1", t + 700, Busy::new()), None);
    queue(s, seen(B, t + 701), t + 740);
    assert_eq!(ask(s, B, "x.ps1", t + 745, seen(B, t + 701)), None);
    queue(s, seen(B, t + 746), t + 750);
    assert_eq!(s["took"][1], json!([B, "test.ps1", 45]));
    queue(s, Busy::new(), t + 5000);
    queue(s, Busy::new(), t + 5005);
    assert_eq!(s["took"].as_array().unwrap().len(), 2);
    assert_eq!(s["runs"], json!({}));
    // A program that Claude did not start, such as one the owner opened.
    let q = queue(s, seen(C, t + 5000), t + 5100);
    assert_eq!((q.at_work[0].what.as_str(), q.at_work[0].since), ("Engine", Some(t + 5000)));
    let list = |times: &[u64]| json!({"took": times.iter().map(|n| json!([A, "x", n])).collect::<Vec<_>>()});
    assert_eq!(usual(&list(&[10, 900, 30]), A, "x"), Some(30), "the middle one");
    assert_eq!(usual(&list(&[10]), A, ""), None);
}

#[test]
fn projects_in_the_queue_have_their_names() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let folders = ["C:\\One\\Game", "C:\\Two\\Game", "C:\\Three\\Game", "C:\\Else"].map(Path::new);
    let named = crate::settings::Choices { name: Some("Mine".into()), ..Default::default() };
    store.keep_project(folders[2], &named).unwrap();
    with(&store, |state| {
        for f in folders {
            let key = knows(state, f, ("", ""));
            turn(state, &key, seconds(), at_work(&["x"]));
        }
    })
    .unwrap();
    let names: Vec<String> = look(&store).waiting.into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["One", "Two", "Mine", "Else"]);
}

#[test]
fn a_command_that_starts_a_test_or_a_build_is_known() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write("Build.ps1", "$ubt='C:\\UE\\UnrealBuildTool.exe'\n& $ubt GameEditor Win64 Development");
    write("files.ps1", "$ubt='C:\\UE\\UnrealBuildTool.exe'\n& $ubt -projectfiles -game");
    write("index.ps1", "$ubt='C:\\UE\\UnrealBuildTool.exe'\n& $ubt -mode=GenerateClangDatabase Game Win64");
    write("all.ps1", "& \"$PSScriptRoot\\Build.ps1\" -Name a");
    write("play.bat", "\"C:\\UE\\UnrealEditor.exe\" x.uproject -game");
    write("note.ps1", "# UnrealEditor.exe -game\nGet-Date");
    write("note.py", "text = 'UnrealEditor.exe -game'");
    write("above.ps1", "$c = Split-Path $PSScriptRoot; & \"$c\\Build.ps1\"");
    write("stop.ps1", "Get-Process | Where-Object Path -like '*ServerTwo.exe' | Stop-Process");
    let also = Also::read("RunMine, cargo build, Server*, -note2");
    write("note2.ps1", "& UnrealEditor.exe -game");
    let known = |command: &str| starts(command, dir.path(), &also).is_some();
    for yes in [
        "& ./Build.ps1 2>&1 | Select-Object -Last 3",
        "pwsh -Command '& ./Build.ps1' 2>&1 | tail -3",
        "$b = & ./Build.ps1 -Name x; $b",
        "R=.; pwsh -NoProfile -File $R/all.ps1",
        "cmd /c play.bat",
        "pwsh -File above.ps1",
        "& \"C:\\Program Files\\UE\\Build.bat\" GameEditor Win64 Development",
        "$U=\"C:\\UE\\UnrealBuildTool.exe\"; & $U GameEditor Win64 Development",
        "$e=\"C:\\UE\\UnrealEditor-Cmd.exe\"\n& $e a.uproject -ExecCmds=\"Automation RunTests X\"",
        "& C:\\UE\\UnrealEditor-Cmd.exe a.uproject -run=Cook",
        "pwsh -File C:/x/RunMine.ps1",
        "cd app; cargo build --release",
        "Start-Process C:\\games\\ServerTwo.exe",
    ] {
        assert!(known(yes), "{yes}");
    }
    for no in [
        "cat Build.ps1",
        "pwsh -File files.ps1",
        "& ./index.ps1",
        "& ./note.ps1; python note.py",
        "& ./note2.ps1",
        "& ./stop.ps1",
        "$U=\"C:\\UE\\UnrealBuildTool.exe\"; & $U -ProjectFiles -game",
        "Get-Process UnrealEditor,ServerTwo",
        "tasklist | grep -i UnrealBuildTool.exe",
        "git commit -m 'RunMine.ps1 waits'",
        "python - <<'E'\n& ./Build.ps1\nE\nls",
        "$t = @'\n& ./Build.ps1\n'@",
        "cargo fmt",
        "echo cargo build",
        "",
    ] {
        assert!(!known(no), "{no}");
    }
    let sub = dir.path().join("sub");
    assert!(starts("cd ..; ./Build.ps1", &sub, &also).is_some(), "it follows a change of the folder");
}

#[test]
fn programs_belong_to_a_project() {
    let now = 10_000_000;
    let state = json!({"projects": {A: {"also": "Dedicated"}, B: {"also": ""}, "c:\\one": {"also": ""}}, "also": "cargo build",
        "started": {A: {"at": 1, "what": "check.ps1"}}, "history": [[A, now - 5000], [B, now - 100]]});
    let seen = |name: &str, line: &str, born: u64, untouched: u64| {
        let all = [Program { name: name.into(), line: line.into(), born }];
        busy(&state, &all, now, untouched).into_keys().next()
    };
    let is = |name: &str, line: &str| seen(name, line, now - 50, 0);
    let game = "\"C:\\UE\\UnrealEditor.exe\" C:/One/Game/x.uproject -game";
    assert_eq!(is("UnrealEditor.exe", game).as_deref(), Some(A), "the longest path that fits");
    assert_eq!(seen("UnrealEditor.exe", game, now - 5 * 3600, 0).as_deref(), Some(A), "open for the owner");
    assert_eq!(seen("UnrealEditor.exe", game, now - 5 * 3600, 7200), None, "forgotten");
    assert_eq!(is("UnrealEditor.exe", "UnrealEditor.exe C:\\one\\game\\x.uproject"), None, "only the editor");
    let build = "dotnet \"..\\UnrealBuildTool.dll\" Game Win64 Shipping -Project=C:\\two\\game\\x.uproject";
    assert_eq!(is("dotnet.exe", build).as_deref(), Some(B));
    assert_eq!(is("dotnet.exe", "dotnet.exe MSBuild.dll /noautores /nodemode:1"), None, "an idle helper");
    assert_eq!(is("UnrealBuildTool.exe", "UnrealBuildTool.exe -projectfiles -project=C:\\two\\game\\x"), None);
    assert_eq!(is("Dedicated.exe", "C:\\server\\Dedicated.exe -batch").as_deref(), Some(A), "named by one project");
    assert_eq!(is("cargo.exe", "\"C:\\bin\\cargo.exe\" build --release").as_deref(), Some(B), "started just before");
    assert_eq!(is("cargo.exe", "cargo.exe fmt"), None);
    let packaged = |folder: &str| is("Game-Win64-Shipping.exe", &format!("{folder}\\out\\Game-Win64-Shipping.exe"));
    assert_eq!(packaged(A).as_deref(), Some(A));
    assert_eq!(packaged("D:\\Games"), None, "only played");
    let old = seen("cargo.exe", "cargo build", now - 9000, 0);
    assert_eq!(old.as_deref(), Some(OTHER), "whose is not known: all wait");
    let script = "pwsh -NoProfile -File C:\\one\\game\\runs\\check.ps1 -Tag a";
    assert_eq!(is("pwsh.exe", script).as_deref(), Some(A), "between two tests of a script");
    assert_eq!(is("bash.exe", "bash.exe -c \"pwsh -File C:\\one\\game\\runs\\check.ps1\""), None);
}

#[test]
fn the_running_programs_are_read_with_their_commands() {
    let mut child =
        std::process::Command::new("cmd").args(["/c", "ping -n 20 127.0.0.1 >nul & rem unmistakable"]).spawn().unwrap();
    let all = claude_link::programs(|n| n.eq_ignore_ascii_case("cmd.exe"));
    let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    let _ = child.wait();
    let ours = all.iter().find(|p| p.line.contains("unmistakable")).expect("with its command");
    assert!(seconds().abs_diff(ours.born) < 30, "{ours:?}");
}
