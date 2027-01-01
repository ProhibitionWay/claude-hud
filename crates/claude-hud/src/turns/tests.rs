use super::*;

const A: &str = "c:\\one\\game";
const B: &str = "c:\\two\\game";
const C: &str = "c:\\three";
/// Normal builds take a turn too.
static EVERY: LazyLock<Live> = LazyLock::new(|| Live { builds: true, ..Live::default() });

fn asks(state: &mut Value, project: &str, what: &str, now: u64, busy: Busy) -> Option<String> {
    ask(state, project, (what, Kind::named(what)), now, busy, &Live::default())
}

fn turn(state: &mut Value, project: &str, now: u64, busy: Busy) -> bool {
    super::turn(state, project, now, busy, &Live::default())
}

fn queue(state: &mut Value, busy: Busy, now: u64) -> Queue {
    super::queue(state, busy, now, &Live::default())
}

/// All others stop for it.
fn jump(state: &mut Value, project: &str, busy: &Busy, now: u64) {
    let out = in_the_way(state, busy, project, None, &Live::default()).unwrap();
    super::jump(state, project, busy, &out, now);
}

fn at_work(projects: &[&str]) -> Busy {
    projects.iter().map(|p| ((*p).to_owned(), Work { what: "run".into(), ..Work::default() })).collect()
}

#[test]
fn projects_take_turns_and_the_one_that_waited_longer_comes_first() {
    let s = &mut json!({});
    let t = 1_000_000;
    let (none, a, b) = (|| at_work(&[]), || at_work(&[A]), || at_work(&[B]));
    assert_eq!(asks(s, A, "x.ps1", t, none()), None, "nobody tests");
    assert!(asks(s, B, "y", t + 5, a()).unwrap().contains("game is at work (run)"));
    assert_eq!(asks(s, A, "z", t + 6, a()), None, "its own next test, same turn");
    assert!(!turn(s, B, t + 10, a()));
    assert!(asks(s, C, "r", t + 12, a()).is_some(), "third in line");
    assert!(!turn(s, C, t + 15, none()) && !turn(s, B, t + 20, none()), "a gap between two tests is not the end");
    assert_eq!(asks(s, A, "z", t + 25, a()), None);
    s["started"] = json!({});
    assert!(!turn(s, B, t + 30, a()));
    for more in [40, 45, 50] {
        assert!(!turn(s, C, t + more, none()) && !turn(s, B, t + more, none()));
    }
    assert!(asks(s, A, "z", t + 52, none()).unwrap().contains("it is the turn of"), "who waited longer comes first");
    assert!(!turn(s, C, t + 53, none()), "second in line");
    assert!(turn(s, B, t + 56, none()));
    assert!(!turn(s, C, t + 95, none()), "kept for the first");
    assert!(asks(s, C, "r", t + 96, none()).is_some());
    assert_eq!(asks(s, B, "y", t + 100, none()), None);
    assert!(asks(s, C, "r", t + 101, b()).is_some());
    // One that no longer waits holds nobody up.
    let s = &mut json!({});
    assert_eq!(asks(s, A, "x", t, none()), None);
    assert!(asks(s, B, "y", t + 1, none()).is_some(), "just started counts");
    assert_eq!(asks(s, C, "y", t + 1 + KEPT, none()), None);
}

#[test]
fn nobody_waits_for_one_that_is_done() {
    let t = 1_000_000;
    let runs = || Busy::from([(A.to_owned(), Work { what: "run".into(), since: t + 1, ..Work::default() })]);
    // A short test: seen, then gone.
    let s = &mut json!({});
    assert_eq!(asks(s, A, "x.ps1", t, Busy::new()), None);
    assert!(asks(s, B, "y.ps1", t + 1, Busy::new()).is_some());
    assert!(!turn(s, B, t + 2, Busy::new()), "only just started");
    assert!(!turn(s, B, t + 5, runs()));
    assert!(!turn(s, B, t + 20, Busy::new()) && !turn(s, B, t + 30, Busy::new()), "a gap");
    assert!(turn(s, B, t + 35, Busy::new()));
    // The one that had the turn waits for its next one: no gap to keep.
    let s = &mut json!({});
    assert_eq!(asks(s, A, "x.ps1", t, Busy::new()), None);
    assert!(asks(s, B, "y.ps1", t + 1, runs()).is_some());
    assert!(!turn(s, B, t + 5, runs()) && !turn(s, A, t + 6, runs()));
    assert!(turn(s, B, t + 10, Busy::new()));
}

#[test]
fn the_queue_knows_how_long_things_take() {
    let s = &mut json!({"projects": {A: {"shown": "C:\\One\\Game"}}});
    let t = 1_000_000;
    let seen =
        |p: &str, since: u64| Busy::from([(p.to_owned(), Work { what: "Engine".into(), since, kind: Kind::Play })]);
    let waits = |q: &Queue| q.waiting.iter().map(|r| (r.project.clone(), r.usual)).collect::<Vec<_>>();
    assert_eq!(asks(s, A, "test.ps1", t, Busy::new()), None);
    let q = queue(s, Busy::new(), t + 5);
    assert_eq!((q.at_work[0].what.as_str(), q.at_work[0].since, q.at_work[0].usual), ("test.ps1", Some(t), None));
    assert!(asks(s, B, "test.ps1", t + 10, seen(A, t + 3)).is_some());
    assert!(asks(s, C, "other.ps1", t + 11, seen(A, t + 3)).is_some());
    for at in (20..=600).step_by(20) {
        turn(s, B, t + at, seen(A, t + 3));
        turn(s, C, t + at, seen(A, t + 3));
    }
    let q = queue(s, seen(A, t + 3), t + 600);
    assert_eq!((q.at_work.len(), q.at_work[0].since), (1, Some(t)), "since its start, not since its last program");
    assert_eq!(waits(&q), [(B.to_owned(), None), (C.to_owned(), None)]);
    // It ends: 600 seconds, also for the same test of another project.
    for (at, its_turn) in [(610, false), (620, false), (625, true)] {
        turn(s, C, t + at, Busy::new());
        assert_eq!(turn(s, B, t + at, Busy::new()), its_turn);
    }
    turn(s, C, t + 640, Busy::new());
    assert_eq!(s["took"], json!([[A, "test.ps1", 600, "Auto-Test"]]));
    let q = queue(s, Busy::new(), t + 661);
    assert_eq!(waits(&q), [(B.to_owned(), Some(600)), (C.to_owned(), None)]);
    assert!(q.at_work.is_empty() && q.waiting[0].next && !q.waiting[1].next);
    // Its next start ends a run too. Without anybody looking the end is not known.
    assert_eq!(asks(s, B, "test.ps1", t + 700, Busy::new()), None);
    queue(s, seen(B, t + 701), t + 740);
    assert_eq!(asks(s, B, "x.ps1", t + 745, seen(B, t + 701)), None);
    queue(s, seen(B, t + 746), t + 750);
    assert_eq!(s["took"][1], json!([B, "test.ps1", 45, "Auto-Test"]));
    queue(s, Busy::new(), t + 5000);
    queue(s, Busy::new(), t + 5005);
    assert_eq!(s["took"].as_array().unwrap().len(), 2);
    assert_eq!(s["runs"], json!({}));
    // A program that Claude did not start, such as one the owner opened.
    let q = queue(s, seen(C, t + 5000), t + 5100);
    assert_eq!((q.at_work[0].what.as_str(), q.at_work[0].since), ("Engine", Some(t + 5000)));
    let list = |times: &[u64]| json!({"took": times.iter().map(|n| json!([A, "x", n])).collect::<Vec<_>>()});
    assert_eq!(usual(&list(&[10, 900, 30]), A, "x", Kind::Auto), Some(30), "the middle one");
    assert_eq!(usual(&list(&[10]), A, "", Kind::Auto), None);
    let other = |project, kind| usual(&list(&[10]), project, "new.ps1", kind);
    assert_eq!((other(A, Kind::Auto), other(A, Kind::Compile), other(B, Kind::Auto)), (Some(10), None, None));
}

#[test]
fn the_owner_says_who_comes_first() {
    let t = 1_000_000;
    let order = |s: &Value| {
        let all = s["queue"].as_array().unwrap().iter();
        all.map(|q| q["project"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let mut live = Live { play_first: true, ..Live::default() };
    live.give("high", 1);
    live.give("low", -1);
    let s = &mut json!({});
    for (project, what) in
        [("low", "a.ps1"), (A, "b.ps1"), ("high", "c.ps1"), (C, "d.ps1"), ("play", "Start-ManualTest.ps1")]
    {
        assert!(ask(s, project, (what, Kind::named(what)), t, at_work(&[B]), &live).is_some());
    }
    assert_eq!(order(s), ["play", "high", A, C, "low"]);
    // By hand. That holds for those that ask again.
    place(s, C, Some("play"));
    place(s, "play", None);
    place(s, "gone", None);
    place(s, A, Some(A));
    assert_eq!(order(s), [C, "high", A, "low", "play"]);
    assert!(ask(s, "play", ("Start-ManualTest.ps1", Kind::Play), t, at_work(&[B]), &live).is_some());
    assert_eq!(order(s)[4], "play");
    sort(s, t, &live);
    assert_eq!(order(s), ["play", "high", C, A, "low"]);
    place(s, C, Some("play"));
    // The first one needs no gap if it asks itself.
    assert_eq!(ask(s, C, ("d.ps1", Kind::Auto), t + 1, Busy::new(), &live), None);
}

#[test]
fn the_times_of_the_last_hours_can_decide() {
    let t = 1_000_000;
    let order = |s: &Value| s["queue"].as_array().unwrap().iter().map(|q| q["project"].clone()).collect::<Vec<_>>();
    let runs = |p: &str, since: u64| Busy::from([(p.to_owned(), Work { what: "x".into(), since, kind: Kind::Auto })]);
    let by = |order| Live { order, ..Live::default() };
    let s = &mut json!({});
    let look = |s: &mut Value, at: u64, busy: Busy, live: &Live| {
        for q in s["queue"].as_array_mut().into_iter().flatten() {
            q["seen"] = at.into();
        }
        super::queue(s, busy, at, live)
    };
    let asks = |s: &mut Value, p: &str, at: u64, busy: Busy, live: &Live| {
        assert!(ask(s, p, ("x.ps1", Kind::Auto), at, busy, live).is_some());
    };
    let sums = |s: &Value, at: u64| [A, B, C].map(|p| (sum(s, p, "waited", at), sum(s, p, "held", at)));
    // B waits 600 seconds while A runs, then runs itself for 100, with a short gap.
    let line = by(Order::Line);
    look(s, t, runs(A, t), &line);
    asks(s, B, t, runs(A, t), &line);
    look(s, t + 600, runs(A, t), &line);
    s["queue"] = json!([]);
    look(s, t + 650, runs(B, t + 610), &line);
    look(s, t + 710, runs(B, t + 660), &line);
    assert_eq!(sums(s, t + 710), [(0, 600), (600, 100), (0, 0)]);
    // C runs. A asks first, then B: the line says A, all waits say B, the hardware time says B too.
    asks(s, A, t + 720, runs(C, t + 715), &line);
    asks(s, B, t + 730, runs(C, t + 715), &line);
    assert_eq!(order(s), [A, B]);
    let (waited, held) = (by(Order::Waited), by(Order::Held));
    let q = look(s, t + 740, runs(C, t + 715), &waited);
    assert_eq!(order(s), [B, A]);
    assert_eq!((q.waiting[0].waited, q.waiting[0].held, q.at_work[0].held), (610, 100, 25));
    sort(s, t + 740, &line);
    assert_eq!(order(s), [A, B], "back to the line");
    look(s, t + 745, runs(C, t + 715), &held);
    assert_eq!(order(s), [B, A]);
    // A project that never had it goes before both, also if it comes last.
    asks(s, "new", t + 750, runs(C, t + 715), &held);
    assert_eq!(order(s), [json!("new"), json!(B), json!(A)]);
    // A priority goes before the times. One moved by hand keeps its place until something else is chosen.
    let mut high = held.clone();
    high.give(A, 1);
    look(s, t + 755, runs(C, t + 715), &high);
    assert_eq!(order(s), [json!(A), json!("new"), json!(B)]);
    place(s, B, Some(A));
    look(s, t + 760, runs(C, t + 715), &high);
    assert_eq!(order(s), [json!(B), json!(A), json!("new")]);
    sort(s, t + 760, &high);
    assert_eq!(order(s), [json!(A), json!("new"), json!(B)]);
    // It asked while its own test ran: it waits only from the end of that on.
    let s = &mut json!({"queue": [{"project": A, "asked": t, "seen": t, "waits": true}]});
    look(s, t + 100, runs(A, t - 50), &line);
    look(s, t + 130, runs(B, t + 110), &line);
    assert_eq!(sums(s, t + 130)[0], (30, 150));
    // Only the last 3 hours count, and what is older is forgotten.
    assert_eq!(sums(s, t + SPAN)[0].1, 100);
    s["queue"] = json!([]);
    look(s, t + 131 + SPAN, Busy::new(), &line);
    assert_eq!(s["spent"], json!({}));
}

#[test]
fn one_that_had_its_time_is_the_last_in_every_order() {
    let t = 1_000_000;
    let live = Live { longest: 10, order: Order::Held, ..Live::default() };
    let s = &mut json!({"spent": {B: {"held": [[t - 5000, t - 1000]]}}});
    let busy = || at_work(&[A]);
    assert_eq!(ask(s, A, ("x.ps1", Kind::Auto), t, Busy::new(), &live), None);
    assert!(ask(s, B, ("x.ps1", Kind::Auto), t + 5, busy(), &live).is_some());
    assert!(ask(s, A, ("y.ps1", Kind::Auto), t + 601, busy(), &live).is_none(), "nobody waits any more");
    assert!(ask(s, B, ("x.ps1", Kind::Auto), t + 602, busy(), &live).is_some());
    assert!(ask(s, A, ("y.ps1", Kind::Auto), t + 603, busy(), &live).unwrap().contains("has had its 10 minutes"));
    super::queue(s, busy(), t + 605, &live);
    assert_eq!(s["queue"][0]["project"], B, "though A used less");
}

#[test]
fn the_waiting_command_says_what_it_is_for() {
    let t = 1_000_000;
    let live = Live { play_first: true, ..Live::default() };
    let order = |s: &Value| s["queue"].as_array().unwrap().iter().map(|q| q["project"].clone()).collect::<Vec<_>>();
    let s = &mut json!({});
    for p in [A, B, C] {
        assert!(ask(s, p, ("test", Kind::Auto), t, at_work(&["x"]), &live).is_some());
    }
    for (project, word, after) in
        [(C, "play", [C, A, B]), (B, "play", [C, B, A]), (C, "test", [C, B, A]), (A, "", [C, B, A])]
    {
        assert!(ask(s, project, (word, Kind::named(word)), t + 1, at_work(&["x"]), &live).is_some());
        assert_eq!(order(s), after, "{project} {word}");
    }
    assert_eq!(Kind::ALL.map(|k| Kind::named(k.word())), Kind::ALL);
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    assert!(command(&store, dir.path(), "Bash", Kind::Play.word()).ends_with("\" play"));
}

#[test]
fn a_turn_can_have_an_end() {
    let t = 1_000_000;
    let live = Live { longest: 10, ranks: [(A.to_owned(), 1)].into(), ..Live::default() };
    let s = &mut json!({});
    let mut next =
        |project: &str, at: u64, busy: &[&str]| ask(s, project, ("x.ps1", Kind::Auto), t + at, at_work(busy), &live);
    assert_eq!(next(A, 0, &[]), None);
    assert_eq!(next(A, 700, &[A]), None, "nobody else waits");
    assert!(next(B, 710, &[A]).is_some());
    assert!(next(A, 720, &[A]).unwrap().contains("had its 10 minutes"));
    assert!(next(A, 900, &[]).unwrap().contains("which comes first"), "behind B, also with a high priority");
    assert!(turn(s, B, t + 910, at_work(&[A])) || s["queue"][0]["project"] == B);
}

#[test]
fn the_wait_is_all_that_comes_before() {
    let t = 1_000_000;
    let s = &mut json!({"took": [[A, "x.ps1", 600], [B, "x.ps1", 100]]});
    asks(s, A, "x.ps1", t, Busy::new());
    for p in [B, C] {
        asks(s, p, "x.ps1", t + 10, at_work(&[A]));
    }
    s["queue"][1]["what"] = "unknown".into();
    asks(s, "last", "x.ps1", t + 10, at_work(&[A]));
    let q = queue(s, at_work(&[A]), t + 100);
    assert_eq!((q.at_work[0].left, q.at_work[0].more), (500, false));
    let left: Vec<_> = q.waiting.iter().map(|r| (r.left, r.more)).collect();
    assert_eq!(left, [(515, false), (630, false), (645, true)]);
}

#[test]
fn one_that_does_not_say_what_it_waits_for_shows_its_last_task() {
    let t = 1_000_000;
    let s = &mut json!({"took": [[A, "x.ps1", 600], [A, "Start-ManualTest.ps1", 90, "Play-Test"], [B, "x.ps1", 5]]});
    for p in [A, C] {
        turn(s, p, t, at_work(&[B]));
    }
    let q = queue(s, at_work(&[B]), t + 1);
    let shown: Vec<_> = q.waiting.iter().map(|r| (r.kind, r.usual, r.guess)).collect();
    assert_eq!(shown, [(Some(Kind::Auto), Some(90), true), (None, None, true)]);
    asks(s, A, "x.ps1", t + 2, at_work(&[B]));
    let q = queue(s, at_work(&[B]), t + 3);
    assert_eq!((q.waiting[0].kind, q.waiting[0].guess), (Some(Kind::Auto), false), "now it said so");
}

#[test]
fn the_owner_lets_one_start_now_and_the_stopped_one_is_next() {
    let t = 1_000_000;
    let (none, a, b) = (|| at_work(&[]), || at_work(&[A]), || at_work(&[B]));
    let s = &mut json!({"projects": {B: {"shown": "C:\\Two\\Game"}}});
    assert_eq!(asks(s, A, "x.ps1", t, none()), None);
    for (p, what) in [(C, "watch.ps1"), (B, "y.ps1")] {
        assert!(asks(s, p, what, t + 1, a()).is_some());
        assert!(!turn(s, p, t + 2, a()));
    }
    let order = |s: &Value| s["queue"].as_array().unwrap().iter().map(|q| q["project"].clone()).collect::<Vec<_>>();
    assert_eq!(order(s), [C, B]);
    jump(s, B, &a(), t + 10);
    assert_eq!(order(s), [B, A, C], "the stopped one is right behind it");
    assert_eq!((&s["stopped"][A]["what"], &s["stopped"][A]["by"]), (&json!("x.ps1"), &json!("C:\\Two\\Game")));
    assert!(s["runs"][A].is_null() && s["took"].as_array().unwrap().is_empty(), "no run to learn from");
    // The stopped one can't go on by itself, and nobody else gets in between.
    assert!(asks(s, A, "x.ps1", t + 11, none()).is_some() && !turn(s, C, t + 12, none()));
    assert!(turn(s, B, t + 13, none()), "at once, without a pause");
    assert_eq!(asks(s, B, "y.ps1", t + 14, none()), None);
    // Its Claude takes long to notice, and a Play-Test comes along.
    let live = Live { play_first: true, ..Live::default() };
    for later in [100, 500, 900] {
        assert!(!turn(s, C, t + later, b()));
    }
    sort(s, 1_000_000, &live);
    let other = "c:\\four";
    assert!(ask(s, other, ("play.bat", Kind::Play), t + 901, b(), &live).is_some());
    assert_eq!(order(s), [A, other, C]);
    assert!(!turn(s, A, t + 902, b()));
    assert!(!turn(s, A, t + 910, none()) && turn(s, A, t + 926, none()));
    assert_eq!(asks(s, A, "x.ps1", t + 930, none()), None);
    assert!(s["stopped"][A].is_null());
    // One that had the turn and had not started yet is next as well, but there is nothing to tell.
    let s = &mut json!({"granted": {A: {"until": t + 300, "what": "x.ps1", "kind": "Auto-Test"}}});
    assert!(asks(s, B, "y.ps1", t, none()).is_some());
    jump(s, B, &none(), t + 1);
    assert_eq!((order(s), granted(s).collect::<Vec<_>>()), (vec![json!(B), json!(A)], vec![B]));
    assert!(s["stopped"][A].is_null());
}

#[test]
fn several_can_test_at_the_same_time_but_a_heavy_one_alone() {
    let t = 1_000_000;
    let live = Live { same: 2, heavy: [C.to_owned()].into(), ..Live::default() };
    let s = &mut json!({"projects": {C: {"shown": "C:\\Three"}}, "took": [[A, "x.ps1", 100], [B, "x.ps1", 300], [C, "x.ps1", 50]]});
    let start =
        |s: &mut Value, p: &str, at: u64, busy: &[&str]| ask(s, p, ("x.ps1", Kind::Auto), t + at, at_work(busy), &live);
    let look = |s: &mut Value, p: &str, at: u64, busy: &[&str]| super::turn(s, p, t + at, at_work(busy), &live);
    assert_eq!(start(s, A, 0, &[]), None);
    assert_eq!(start(s, B, 1, &[A]), None, "there is room for two");
    assert!(start(s, "d", 2, &[A, B]).unwrap().contains("; "), "both are named");
    assert!(start(s, C, 3, &[A, B]).unwrap().contains("tests alone"));
    assert!(start(s, "e", 4, &[A, B]).is_some());
    for p in ["d", C, "e"] {
        assert!(!look(s, p, 5, &[A, B]));
    }
    let q = super::queue(s, at_work(&[A, B]), t + 5, &live);
    let left: Vec<_> = q.waiting.iter().map(|r| (r.project.as_str(), r.left)).collect();
    // The first when A is done, the heavy one when both are done, the last after that.
    assert_eq!(left, [("d", 110), (C, 311), ("e", 376)]);
    // A is done: a gap is waited for here too.
    s["started"] = json!({});
    assert!(!look(s, "d", 10, &[B]) && !look(s, C, 12, &[B]) && !look(s, "e", 14, &[B]));
    assert!(look(s, "d", 26, &[B]));
    assert!(!look(s, C, 27, &[B]), "it was told to start: no room");
    assert_eq!(start(s, "d", 28, &[B]), None);
    s["started"] = json!({});
    for at in [40, 60, 80] {
        assert!(
            !look(s, C, at, &["d"]) && !look(s, "e", at, &["d"]),
            "nobody goes past the heavy one, though there is room"
        );
    }
    assert!(!look(s, C, 90, &[]) && look(s, C, 106, &[]));
    assert_eq!(start(s, C, 107, &[]), None);
    assert!(
        !look(s, "e", 130, &[C]) && !look(s, "e", 160, &[C]) && start(s, B, 161, &[C]).is_some(),
        "beside it nobody"
    );
    // One is told to start after the other, both have the turn then.
    s["started"] = json!({});
    assert!(!look(s, "e", 170, &[]) && !look(s, B, 171, &[]) && look(s, "e", 186, &[]));
    assert!(!look(s, B, 187, &[]) && look(s, B, 203, &[]));
    assert_eq!(granted(s).count(), 2);
}

#[test]
fn a_claude_that_chooses_says_for_each_test_whether_it_runs_alone() {
    let t = 1_000_000;
    let live = Live { same: 2, chooses: [A.to_owned(), B.to_owned()].into(), ..Live::default() };
    let start = |s: &mut Value, p: &str, said: Option<bool>, at: u64, busy: &[&str]| {
        if let Some(said) = said {
            set(s, "said", p, said.into());
        }
        ask(s, p, ("x.ps1", Kind::Auto), t + at, at_work(busy), &live)
    };
    // It has to say, and until then it is not in the queue either.
    let s = &mut json!({});
    assert_eq!(start(s, A, None, 0, &[]).as_deref(), Some(UNSAID));
    assert!(s["queue"].as_array().is_none_or(Vec::is_empty));
    assert_eq!(start(s, A, Some(false), 1, &[]), None);
    assert_eq!(start(s, B, Some(false), 2, &[A]), None, "two light ones side by side");
    // While it is at it, what it said holds.
    assert_eq!(start(s, A, None, 3, &[A, B]), None);
    // A heavy one waits for an empty PC, also beside a light one of its own.
    assert!(start(s, B, Some(true), 4, &[A, B]).is_some());
    assert_eq!(queued_word(s, B), Some(true));
    let q = super::queue(s, at_work(&[A]), t + 5, &live);
    assert!(q.waiting.is_empty() || q.waiting[0].alone, "{q:?}");
    // Nobody starts beside one that said heavy, and the next test is to be said again.
    let s = &mut json!({});
    assert_eq!(start(s, A, Some(true), 0, &[]), None);
    assert!(start(s, C, None, 1, &[A]).is_some());
    assert!(start(s, B, Some(false), 2, &[A]).is_some());
    let q = super::queue(s, at_work(&[A]), t + 3, &live);
    assert!(q.at_work[0].alone && !q.waiting.iter().any(|r| r.project == B && r.alone), "{q:?}");
    s["started"] = json!({});
    s["queue"] = json!([]);
    assert_eq!(start(s, A, None, 1000, &[]).as_deref(), Some(UNSAID));
    // With one at a time there is nothing to say.
    let one = Live { same: 1, ..live.clone() };
    assert_eq!(ask(&mut json!({}), A, ("x.ps1", Kind::Auto), t, at_work(&[]), &one), None);
}

#[test]
fn start_now_stops_no_more_than_it_has_to() {
    let live = Live { same: 2, heavy: [C.to_owned()].into(), ..Live::default() };
    let work = |since| Work { what: "x".into(), since, kind: Kind::Auto };
    let both = Busy::from([(A.to_owned(), work(5)), (B.to_owned(), work(9))]);
    let out = |state: &Value, busy: &Busy, project: &str, instead| in_the_way(state, busy, project, instead, &live);
    let none = json!({});
    assert_eq!(out(&none, &both, "d", None).unwrap(), [B], "the last one started loses least");
    assert_eq!(out(&none, &both, "d", Some(A)).unwrap(), [A]);
    assert_eq!(out(&none, &both, C, Some(A)).unwrap(), [A, B], "a heavy one needs all of it");
    let one = Busy::from([(A.to_owned(), work(5))]);
    assert!(out(&none, &one, "d", Some(A)).unwrap().is_empty(), "there is room");
    assert_eq!(out(&json!({"granted": {B: {}}}), &one, "d", Some(A)).unwrap(), [B], "it has not started yet");
    let other = Busy::from([(A.to_owned(), work(5)), (OTHER.to_owned(), work(9))]);
    assert_eq!(out(&none, &other, "d", None).unwrap(), [A]);
    assert_eq!(out(&none, &other, C, None), None, "not ours to end");
}

#[test]
fn older_waiting_commands_see_that_somebody_has_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let until = seconds() + 100;
    with(&store, |state| state["kept"] = json!({"project": A, "until": until, "what": "x.ps1", "kind": "Auto-Test"}))
        .unwrap();
    // `for_old` has written it from the list, which was empty: as an older one writes it.
    let file = dir.path().join("checks").join("turns.json");
    fs::write(&file, json!({"kept": {"project": A, "until": until}}).to_string()).unwrap();
    with(&store, |state| {
        assert_eq!(granted(state).collect::<Vec<_>>(), [A]);
        grant(state, B, &Value::Null, seconds());
    })
    .unwrap();
    let kept = || serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap()["kept"]["project"].clone();
    assert_eq!(kept(), A);
    with(&store, |state| state["granted"] = json!({})).unwrap();
    assert!(kept().is_null());
}

#[test]
fn a_stopped_claude_is_told_once_in_each_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let (store, home) = (Store(Some(dir.path().to_owned())), dir.path().to_owned());
    fs::write(dir.path().join("defaults.json"), json!({"checks": {"turns": true}}).to_string()).unwrap();
    let project = window::plain(dir.path());
    let given = |session: &str| json!({"cwd": dir.path(), "session_id": session, "tool_name": "Bash", "tool_input": {"command": "ls"}});
    let told = |session: &str| {
        let answer = hook(home.clone(), dir.path(), &given(session))?;
        Some(answer["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_owned())
    };
    assert_eq!(told("a"), None);
    let one = json!({"at": seconds(), "what": "x.ps1", "kind": "Play-Test", "by": "C:\\Two", "told": []});
    with(&store, |state| state["stopped"] = json!({project: one})).unwrap();
    let text = told("a").unwrap();
    assert!(text.contains("x.ps1") && text.contains("C:\\Two") && text.contains("from the beginning"), "{text}");
    assert!(text.contains("--wait-turn") && text.contains(" play\n"), "{text}");
    assert_eq!(told("a"), None);
    assert!(told("b").is_some());
}

#[test]
fn only_shells_with_a_task_belong_to_a_test() {
    assert!(starter("pwsh.exe", "\"C:\\Program Files\\pwsh.exe\" -File x.ps1") && starter("cmd.exe", "cmd /c x.bat"));
    assert!(!starter("pwsh.exe", "\"C:\\Program Files\\pwsh.exe\"") && !starter("cmd.exe", "cmd.exe "));
    assert!(!starter("2.1.358", "claude --print x") && !starter("explorer.exe", "explorer.exe /x"));
}

#[test]
fn builds_can_be_left_out() {
    let t = 1_000_000;
    let live = Live::default();
    let work = |kind| Work { what: "x".into(), since: t, kind };
    let both = Busy::from([(A.to_owned(), work(Kind::Compile)), (B.to_owned(), work(Kind::Auto))]);
    let counted =
        |live: &Live| both.clone().into_iter().filter(|b| !live.free(b.1.kind)).map(|b| b.0).collect::<Vec<_>>();
    assert_eq!(counted(&live), [B], "nobody waits for a build");
    assert_eq!(counted(&EVERY), [A, B]);

    // Chosen while some wait.
    let s = &mut json!({});
    for (p, what) in [(A, "Build.ps1"), (B, "x.ps1"), (C, "Build.ps1")] {
        asks(s, p, what, t, at_work(&["other"]));
    }
    turn(s, A, t + 1, at_work(&["other"]));
    s["started"][C] = json!({"at": t, "what": "Build.ps1", "kind": "Compile"});
    sort(s, 1_000_000, &live);
    let left: Vec<_> = s["queue"].as_array().unwrap().iter().map(|q| q["project"].clone()).collect();
    assert_eq!(left, [A, B], "one that has no waiting command is gone at once");
    assert!(s["started"][C].is_null());
    assert!(!let_go(s, B, &live) && !let_go(s, A, &EVERY));
    assert!(let_go(s, A, &live) && !let_go(s, A, &live));

    // As the hook asks it.
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let start = |command: &str| before(&store, dir.path(), command, dir.path(), ("cargo build, cargo test", ""), None);
    store.keep_live(&EVERY).unwrap();
    assert!(start("cargo build --release").is_some());
    store.keep_live(&live).unwrap();
    assert!(start("cargo build --release").is_none() && start("cargo test").is_some());
}

#[test]
fn a_test_has_a_limit_that_claude_is_told() {
    let t = 1_000_000;
    let live = Live { test: 10, ..Live::default() };
    let s = &mut json!({"took": [[A, "long.ps1", 1500], [A, "short.ps1", 60], [C, "long.ps1", 1500]]});
    let mut asks = |p: &str, what: &str, kind: Kind, at: u64, busy: Busy| {
        let r = asks_within(s, p, (what, kind), t + at, busy, &live);
        (r, s["started"][p].is_object())
    };
    let none = Busy::new;
    let ((wait, long, note), started) = asks(A, "short.ps1", Kind::Auto, 0, none());
    assert!(wait.is_none() && long.is_none() && started);
    assert!(note.unwrap().contains("10 minutes at most"), "told with the first one");
    assert_eq!(asks(A, "short.ps1", Kind::Auto, 10, none()), ((None, None, None), true), "and not each time");
    let ((_, long, _), _) = asks(A, "long.ps1", Kind::Auto, 20, none());
    assert!(long.unwrap().contains("long.ps1 usually takes about 25 minutes"));
    assert_eq!(asks(A, "long.ps1", Kind::Auto, 30, none()), ((None, None, None), true), "only once");
    // It has to wait: told with that, not held back once more after it.
    let ((wait, long, note), started) = asks(B, "long.ps1", Kind::Auto, 1010, at_work(&[C]));
    assert!(wait.is_some() && long.is_none() && note.unwrap().contains("usually takes") && !started);
    assert_eq!(asks(B, "long.ps1", Kind::Auto, 1300, none()), ((None, None, None), true));
    for kind in [Kind::Play, Kind::Compile] {
        assert_eq!(asks(B, "long.ps1", kind, 9000, none()).0, (None, None, None));
    }
    assert!(asks(B, "long.ps1", Kind::Auto, 9010, none()).0.1.is_some(), "after some hours again");
}

#[test]
fn the_hook_holds_back_a_long_test_once() {
    let dir = tempfile::tempdir().unwrap();
    let (store, home) = (Store(Some(dir.path().to_owned())), dir.path().to_owned());
    let checks = json!({"checks": {"turns": true, "turns_also": "cargo test"}});
    fs::write(dir.path().join("defaults.json"), checks.to_string()).unwrap();
    let project = window::plain(dir.path());
    store.keep_live(&Live { test: 7, ..Live::default() }).unwrap();
    with(&store, |state| state["took"] = json!([[project, "cargo", 900]])).unwrap();
    let given = json!({"cwd": dir.path(), "tool_name": "Bash", "tool_input": {"command": "cargo test"}});
    let answer = || hook(home.clone(), dir.path(), &given).map(|a| a["hookSpecificOutput"].clone());
    let first = answer().unwrap();
    assert_eq!(first["permissionDecision"], "deny");
    let why = first["permissionDecisionReason"].as_str().unwrap();
    assert!(why.starts_with("[Test limit]") && why.contains("7 minutes at most") && why.contains("about 15 minutes"));
    assert_eq!(answer(), None, "then it may");
    with(&store, |state| state["limits"] = json!({})).unwrap();
    store.keep_live(&Live { test: 20, ..Live::default() }).unwrap();
    let told = answer().unwrap();
    assert!(told["permissionDecision"].is_null() && told["additionalContext"].as_str().unwrap().contains("20 minutes"));
}

#[test]
fn who_waits_is_told_to_take_other_work_if_the_owner_wants_that() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let told = || refusal(&store, dir.path(), ("Bash", Kind::Auto), "B is at work");
    assert!(told().contains(&format!("\"{WAITING}\"")) && !told().contains("notes file"));
    store.keep_live(&Live { work: true, ..Live::default() }).unwrap();
    assert!(told().contains(&format!("\"{MEANWHILE}\"")) && told().contains("take nothing that one of them works on"));
    // The look after quiet tasks leaves both out.
    assert!(MEANWHILE.starts_with(WAITING));
}

#[test]
fn a_task_is_a_test_a_game_or_a_build() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write("Build.ps1", "$ubt='C:\\UE\\UnrealBuildTool.exe'\n& $ubt GameEditor Win64 Development");
    write("both.ps1", "& \"$PSScriptRoot\\Build.ps1\"\n& UnrealEditor.exe x.uproject -game");
    write("Start-ManualTest.ps1", "& UnrealEditor.exe x.uproject -game");
    let kind = |command: &str| starts(command, dir.path(), &Also::read("cargo build, cargo test")).unwrap().1.name();
    assert_eq!(kind("& ./Build.ps1"), "Compile");
    assert_eq!(kind("& ./both.ps1"), "Auto-Test");
    assert_eq!(kind("& ./Start-ManualTest.ps1"), "Play-Test");
    assert_eq!(kind("& C:\\UE\\UnrealEditor.exe a.uproject -game"), "Play-Test");
    assert_eq!(kind("& C:\\UE\\UnrealEditor.exe a.uproject -ExecCmds=\"Automation RunTests X\""), "Auto-Test");
    let names = ["AiPlayerTest.ps1", "WatchAiFight.ps1", "PlayGame", "Package-Server.ps1", "RunTourTest.ps1"];
    let names = names.map(|n| Kind::named(n).name());
    assert_eq!(names, ["Auto-Test", "Play-Test", "Play-Test", "Package", "Auto-Test"]);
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
    write(
        "measure.bat",
        "@echo off\nset LOG=a.log\ncall :run 0\nexit /b\n:run\npython ask.py >> %LOG% 2>&1 && out\\Server.exe >> %LOG% 2>&1",
    );
    write("asks.bat", "echo Server.exe && rem\npython ask.py && tasklist | findstr Server.exe");
    assert_eq!(starts("cmd //c 'measure.bat'", dir.path(), &also), Some(("measure.bat".into(), Kind::Auto)));
    let known = |command: &str| starts(command, dir.path(), &also).is_some();
    for yes in [
        "& ./Build.ps1 2>&1 | Select-Object -Last 3",
        "pwsh -Command '& ./Build.ps1' 2>&1 | tail -3",
        "$b = & ./Build.ps1 -Name x; $b",
        "R=.; pwsh -NoProfile -File $R/all.ps1",
        "cmd /c play.bat",
        "$L='.'; $f=\"$L\\all.ps1\"; [IO.File]::WriteAllText($f, 'x'); pwsh -NoProfile -File $f",
        "$f = './all.ps1'; & $f -Name x",
        "f=./all.ps1; bash \"$f\"",
        "$f = Join-Path . 'all.ps1'; pwsh -NoProfile -ExecutionPolicy Bypass -File $f",
        "pwsh -File above.ps1",
        "& \"C:\\Program Files\\UE\\Build.bat\" GameEditor Win64 Development",
        "$U=\"C:\\UE\\UnrealBuildTool.exe\"; & $U GameEditor Win64 Development",
        "$e=\"C:\\UE\\UnrealEditor-Cmd.exe\"\n& $e a.uproject -ExecCmds=\"Automation RunTests X\"",
        "& C:\\UE\\UnrealEditor-Cmd.exe a.uproject -run=Cook",
        "pwsh -File C:/x/RunMine.ps1",
        "cd app; cargo build --release",
        "Start-Process C:\\games\\ServerTwo.exe",
        "A=1 B='x y' cargo build",
        "$b = cargo build",
        "grep -c 'a|b' x.txt; cargo build",
        "bash -c \"sed -i 's/a/b/' x\"\ncargo build \"y\"",
    ] {
        assert!(known(yes), "{yes}");
    }
    for no in [
        "cat Build.ps1",
        "pwsh -File files.ps1",
        "& ./index.ps1",
        "& ./note.ps1; python note.py",
        "& ./note2.ps1",
        "cmd /c asks.bat",
        "& ./stop.ps1",
        "$U=\"C:\\UE\\UnrealBuildTool.exe\"; & $U -ProjectFiles -game",
        "Get-Process UnrealEditor,ServerTwo",
        "tasklist | grep -i UnrealBuildTool.exe",
        "git commit -m 'RunMine.ps1 waits'",
        "python - <<'E'\n& ./Build.ps1\nE\nls",
        "$t = @'\n& ./Build.ps1\n'@",
        "cargo fmt",
        "echo cargo build",
        "R=C:/work/ServerTwo; tail -n 5 $R/a.txt",
        "R=C:/work/ServerTwo grep x a.txt",
        "S=./Build.ps1; cat $S",
        "S=./Build.ps1; python - \"$S\"",
        "S=./Build.ps1; python note.py $S",
        "tasklist | grep -iE \"a|ServerTwo|b\"",
        "$r = \"C:/work/ServerTwo\"; Get-Date",
        "",
    ] {
        assert!(!known(no), "{no}");
    }
    let sub = dir.path().join("sub");
    assert!(starts("cd ..; ./Build.ps1", &sub, &also).is_some(), "it follows a change of the folder");
}

#[test]
fn a_program_opened_on_the_hidden_desktop_counts_like_a_command() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("run.bat"), "@echo off\r\nset A=1\r\ntarget\\debug\\host.exe > a.log 2>&1\r\n").unwrap();
    fs::write(dir.path().join("loop.bat"), "for %%c in (1 2) do (\r\n  @target\\host.exe\r\n)\r\n").unwrap();
    fs::write(dir.path().join("stop.bat"), "taskkill /im host.exe\r\necho host.exe\r\n").unwrap();
    let also = Also::read("host, cargo test");
    let opens = |program: &str, args: &[&str]| {
        let input = json!({"tool_name": OPENS, "cwd": dir.path(), "tool_input": {"program": program, "args": args}});
        let (line, folder) = given(&input, Path::new("C:/other")).unwrap();
        starts(&line, &folder, &also)
    };
    let full = dir.path().join("run.bat").to_string_lossy().into_owned();
    for (program, args) in [
        ("cmd.exe", vec!["/c", &full]),
        ("cmd.exe", vec!["/c", "run.bat"]),
        ("cmd", vec!["/c", "loop.bat"]),
        ("C:\\Windows\\System32\\cmd.exe", vec!["/c", "target\\host.exe > a.log"]),
        ("pwsh", vec!["-NoProfile", "-Command", "cargo test -p a"]),
        ("C:\\my games\\host.exe", vec!["-x"]),
        ("target/debug/host.exe", vec![]),
        ("C:\\UE\\UnrealEditor.exe", vec!["a.uproject", "-game"]),
    ] {
        assert!(opens(program, &args).is_some(), "{program} {args:?}");
    }
    for (program, args) in [
        ("cmd.exe", vec!["/c", "stop.bat"]),
        ("notepad.exe", vec!["host.exe"]),
        ("cmd.exe", vec![]),
        ("charmap", vec![]),
    ] {
        assert_eq!(opens(program, &args), None, "{program} {args:?}");
    }
}

#[test]
fn a_command_that_many_projects_have_is_only_that_of_one_that_just_started_something() {
    let now = 10_000_000;
    let state = json!({"projects": {A: {"also": "host, cargo test"}, B: {"also": ""}}, "history": [[A, now - 5000], [B, now - 100]]});
    let is = |name: &str, line: &str, born: u64| {
        busy(
            &state,
            &[Program { pid: 1, name: name.into(), line: line.into(), born, folder: None, file: None }],
            now,
            0,
            &EVERY,
        )
        .into_keys()
        .next()
    };
    assert_eq!(is("host.exe", "target\\debug\\host.exe", now - 50).as_deref(), Some(A), "nobody else has that");
    assert_eq!(is("cargo.exe", "cargo.exe test", now - 50), None, "that of another project, which does not take part");
    assert_eq!(is("cargo.exe", "cargo.exe test", now - 4990).as_deref(), Some(A));
    // The folder it runs in tells it for certain, whoever started something before.
    let runs_in = |name: &str, folder: &str, born: u64| {
        let p = Program {
            pid: 1,
            name: name.into(),
            line: format!("{name} test"),
            born,
            folder: Some(folder.into()),
            file: None,
        };
        busy(&state, &[p], now, 0, &EVERY).into_keys().next()
    };
    assert_eq!(runs_in("cargo.exe", "C:\\One\\Game\\", now - 50).as_deref(), Some(A));
    assert_eq!(runs_in("cargo.exe", "C:\\One\\Game\\tools", now - 50).as_deref(), Some(A));
    assert_eq!(runs_in("cargo.exe", B, now - 4990), None, "right after a test of A, but in the folder of B");
    assert_eq!(runs_in("cargo.exe", "D:\\else", now - 4990), None, "in no project's folder");
    assert_eq!(runs_in("host.exe", "D:\\else", now - 50).as_deref(), Some(A), "nobody else has that");
    let kind = |name: &str| {
        let line = format!("{name} test");
        let p = Program {
            pid: 1,
            name: name.into(),
            line,
            born: now - 50,
            folder: Some("C:\\One\\Game".into()),
            file: None,
        };
        busy(&state, &[p], now, 0, &EVERY)[A].kind
    };
    assert_eq!((kind("host.exe"), kind("cargo.exe")), (Kind::Play, Kind::Auto), "nobody plays with a tool");
    // Started in a way that was not recognised: then it is what its project got the turn for.
    for (wants, at, is) in [("Auto-Test", 60, Kind::Auto), ("Play-Test", 60, Kind::Play), ("Auto-Test", 40, Kind::Play)]
    {
        let mut state = state.clone();
        grant(&mut state, A, &json!({"kind": wants}), now - at);
        let line = "target\\debug\\host.exe".into();
        let p = Program { pid: 1, name: "host.exe".into(), line, born: now - 50, folder: None, file: None };
        assert_eq!(busy(&state, &[p], now, 0, &EVERY)[A].kind, is, "{wants} {at}");
    }
}

#[test]
fn programs_belong_to_a_project() {
    let now = 10_000_000;
    let state = json!({"projects": {A: {"also": "Dedicated"}, B: {"also": ""}, "c:\\one": {"also": ""}}, "also": "cargo build",
        "started": {A: {"at": 1, "what": "check.ps1"}}, "history": [[A, now - 5000], [B, now - 100]]});
    let seen = |name: &str, line: &str, born: u64, untouched: u64| {
        let all = [Program { pid: 1, name: name.into(), line: line.into(), born, folder: None, file: None }];
        busy(&state, &all, now, untouched, &EVERY).into_keys().next()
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

#[test]
fn a_game_that_nobody_named_holds_the_turn_of_its_project() {
    let t = 10_000_000;
    let s = &mut json!({"projects": {A: {"also": ""}, B: {"also": "-helper"}}});
    let runs = |name: &str, file: &str, born: u64| Program {
        pid: 1,
        name: name.into(),
        line: name.into(),
        born,
        folder: None,
        file: Some(file.into()),
    };
    let game = |born: u64| [runs("orbit.exe", "C:\\One\\Game\\target\\debug\\orbit.exe", born)];
    let whose =
        |s: &Value, all: &[Program], now: u64| busy(s, all, now, 0, &EVERY).into_iter().next().map(|b| (b.0, b.1.kind));
    assert_eq!(whose(s, &game(t), t), None, "it did not have the turn");
    // It waited to open a game, and got the turn.
    grant(s, A, &json!({"kind": "Play-Test"}), t);
    let play = Some((A.to_owned(), Kind::Play));
    assert_eq!(whose(s, &game(t - 60), t + 10), None, "open since before");
    assert_eq!(whose(s, &game(t + 9), t + 10), play);
    let is = |name: &str, file: &str| whose(s, &[runs(name, file, t + 9)], t + 10);
    assert_eq!(is("orbit.exe", "C:\\Two\\Game\\orbit.exe"), None, "of a project without the turn");
    assert_eq!(is("orbit.exe", "C:\\One\\Game2\\orbit.exe"), None);
    assert_eq!(is("python.exe", "C:\\One\\Game\\.venv\\Scripts\\python.exe"), None);
    assert_eq!(is("lld.exe", "C:\\One\\Game\\.venv\\Lib\\lld.exe"), None, "a tool it brings along");
    assert_eq!(is("build_script_build.exe", "C:\\One\\Game\\target\\debug\\build_script_build.exe"), None);
    let test = is("swap-1.exe", "C:\\One\\Game\\target\\debug\\deps\\swap-1.exe");
    assert_eq!(test, Some((A.to_owned(), Kind::Auto)), "nobody plays with a test");
    let mut soon = s.clone();
    let seen = busy(&soon, &game(t + 9), t + 10, 0, &EVERY);
    assert!(!turn(&mut soon, B, t + 10, seen) && granted(&soon).next().is_none(), "it has used its turn");
    assert!(!turn(&mut soon, B, t + 20, at_work(&[])) && turn(&mut soon, B, t + 40, at_work(&[])), "closed soon");
    // It stays open far longer than the turn is kept for one who starts nothing: nobody passes it.
    let looks = |s: &mut Value, now: u64| {
        let busy = busy(s, &game(t + 9), now, 0, &EVERY);
        turn(s, B, now, busy)
    };
    assert!((1..200).all(|n| !looks(s, t + n * 10)), "half an hour");
    // Closed and opened again in the same turn.
    let now = t + 2100;
    assert_eq!(whose(s, &game(now), now), play);
    assert!(!turn(s, B, now, at_work(&[])) && turn(s, B, now + QUIET, at_work(&[])), "closed: the next one");
    // Never counts, says the owner.
    let helper = [runs("helper.exe", "C:\\Two\\Game\\helper.exe", now + 20)];
    assert_eq!(whose(s, &helper, now + 21), None);
    assert!(whose(s, &[runs("game.exe", "C:\\Two\\Game\\game.exe", now + 20)], now + 21).is_some());
    grant(s, C, &json!({"kind": "Compile"}), now);
    assert!(s["opened"][C].is_null(), "a build opens no game");
}

#[test]
fn a_packaged_build_is_told_from_a_normal_one() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write("Build.ps1", "$ubt='C:\\UE\\UnrealBuildTool.exe'\n& $ubt Game Win64 Shipping");
    write("One.bat", "set UAT=C:\\UE\\RunUAT.bat\ncall \"%UAT%\" BuildCookRun -project=a.uproject -cook -pak");
    write("Two.ps1", "$a = 'BuildCookRun', '-cook'\n& (Join-Path $e 'Engine\\RunUAT.bat') @a");
    write("Three.ps1", "& \"$PSScriptRoot\\Build.ps1\"\n& \"$PSScriptRoot\\One.bat\"\n& \"$PSScriptRoot\\Test.ps1\"");
    write("Test.ps1", "& C:\\UE\\UnrealEditor.exe a.uproject -game");
    write("Gauntlet.bat", "echo Run One.bat first.\ncall C:\\UE\\RunUAT.bat RunUnreal -platform=Win64 -test=a");
    write("Says.ps1", "Write-Host 'then run One.bat'\n& ./Build.ps1");
    let kind = |command: &str| starts(command, dir.path(), &Also::default()).map(|s| s.1);
    for (command, is) in [
        ("./Build.ps1", Kind::Compile),
        ("cmd /c One.bat", Kind::Package),
        ("pwsh -File Two.ps1", Kind::Package),
        ("./Three.ps1", Kind::Package),
        ("& C:\\UE\\RunUAT.bat BuildCookRun -project=a.uproject", Kind::Package),
        ("$u = 'C:\\UE\\RunUAT.bat'; $a = 'BuildCookRun','-cook'; & $u @a", Kind::Package),
        ("& C:\\UE\\RunUAT.bat BuildPlugin -Plugin=a", Kind::Compile),
        ("& C:\\UE\\UnrealEditor-Cmd.exe a.uproject -run=Cook -targetplatform=Windows", Kind::Package),
        ("& C:\\UE\\UnrealEditor-Cmd.exe a.uproject -run=ResavePackages", Kind::Compile),
        ("cmd /c Gauntlet.bat", Kind::Auto),
        ("& C:\\UE\\RunUAT.bat RunUnreal -test=a", Kind::Auto),
        ("./Says.ps1", Kind::Compile),
        // The one that says most, wherever it stands.
        ("./Build.ps1; ./Test.ps1", Kind::Auto),
        ("./Build.ps1 && ./One.bat", Kind::Package),
    ] {
        assert_eq!(kind(command), Some(is), "{command}");
    }
    let named = ["PackageGame.bat", "Package-Server.ps1", "cook", "ResavePackages.ps1", "Build.ps1"].map(Kind::named);
    assert_eq!(named, [Kind::Package, Kind::Package, Kind::Package, Kind::Compile, Kind::Compile]);

    // While it runs: the build within it, seen first, does not hide it, and a normal build is not seen.
    let now = 10_000_000;
    let state = json!({"projects": {A: {"also": ""}, B: {"also": ""}}});
    let one =
        |name: &str, line: String| Program { pid: 1, name: name.into(), line, born: now - 9, folder: None, file: None };
    let build =
        |of: &str| one("dotnet.exe", format!("dotnet UnrealBuildTool.dll Game Win64 -Project={of}\\a.uproject"));
    let pack = one("dotnet.exe", format!("dotnet AutomationTool.dll BuildCookRun -project={A}\\a.uproject"));
    let cook = one("UnrealEditor-Cmd.exe", format!("UnrealEditor-Cmd.exe {A}\\a.uproject -run=Cook"));
    let kinds = |all: &[Program], live: &Live| {
        busy(&state, all, now, 0, live).into_iter().map(|b| (b.0, b.1.kind)).collect::<Vec<_>>()
    };
    let package = [(A.to_owned(), Kind::Package)];
    assert_eq!(kinds(&[build(A), pack, build(B)], &Live::default()), package);
    assert_eq!(kinds(&[cook], &Live::default()), package);
    assert_eq!(kinds(&[build(A)], &EVERY), [(A.to_owned(), Kind::Compile)]);
}

#[test]
fn a_play_test_runs_alone_if_the_owner_wants_that() {
    let t = 1_000_000;
    let two = Live { same: 2, ..Live::default() };
    let heavy = Live { heavy_play: true, ..two.clone() };
    let test = |p: &str| Busy::from([(p.to_owned(), Work { what: "run".into(), since: t, kind: Kind::Auto })]);
    let play = ("RunGame.ps1", Kind::Play);
    assert_eq!(ask(&mut json!({}), A, play, t, test(B), &two), None, "off at first");
    let why = ask(&mut json!({}), A, play, t, test(B), &heavy).unwrap();
    assert!(why.contains("a Play-Test runs alone"), "{why}");
    assert_eq!(ask(&mut json!({}), A, play, t, test(A), &heavy), None, "beside a test of its own");
    assert_eq!(Live::read(&heavy.written()), heavy);
}

#[test]
fn a_packaged_build_waits_for_its_turn_and_runs_alone() {
    let t = 1_000_000;
    let two = Live { same: 2, ..Live::default() };
    let light = Live { light_packages: true, ..two.clone() };
    let run = |p: &str, kind| (p.to_owned(), Work { what: "run".into(), since: t, kind });
    let test = |p: &str| Busy::from([run(p, Kind::Auto)]);
    let pack = ("PackageGame.bat", Kind::Package);
    let x = ("x.ps1", Kind::Auto);

    // It waits until nobody else is at it, and then nobody starts beside it.
    let s = &mut json!({});
    let why = ask(s, A, pack, t + 1, test(B), &two).unwrap();
    assert!(why.contains("a packaged build runs alone"), "{why}");
    assert!(!super::turn(s, A, t + 5, test(B), &two));
    assert!(!super::turn(s, A, t + 10, Busy::new(), &two) && super::turn(s, A, t + 30, Busy::new(), &two));
    assert!(ask(s, B, x, t + 31, Busy::new(), &two).is_some(), "also before its programs are seen");
    assert_eq!(ask(s, A, pack, t + 32, Busy::new(), &two), None);
    assert!(ask(s, B, x, t + 33, Busy::new(), &two).is_some(), "just started");
    let packs = || Busy::from([run(A, Kind::Package)]);
    assert!(ask(s, B, x, t + 40, packs(), &two).is_some());
    // The tests of the same project are not heavy by this.
    assert_eq!(ask(&mut json!({}), B, x, t, test(A), &two), None);
    // Not even its own turn lets it start beside another one.
    let both = || Busy::from([run(A, Kind::Auto), run(B, Kind::Auto)]);
    let s = &mut json!({});
    assert!(ask(s, A, pack, t, both(), &two).is_some());
    assert!(!super::turn(s, A, t + 5, both(), &two));
    assert_eq!(ask(&mut json!({}), A, pack, t, test(A), &two), None, "alone it goes on");

    // Chosen otherwise: beside others, or without a turn.
    assert_eq!(ask(&mut json!({}), A, pack, t, test(B), &light), None);
    let free = Live { free_packages: true, ..two.clone() };
    assert!(free.free(Kind::Package) && !free.alone(Kind::Package) && !two.free(Kind::Package));

    // On the screen: B can only start after it.
    let s = &mut json!({"took": [[A, "PackageGame.bat", 600, "Package"]]});
    s["started"][A] = json!({"at": t, "what": "PackageGame.bat", "kind": "Package"});
    assert!(ask(s, B, x, t + 10, packs(), &two).is_some());
    let q = super::queue(s, packs(), t + 10, &two);
    assert_eq!((q.at_work[0].kind, q.waiting[0].left), (Some(Kind::Package), 590 + QUIET));
    assert!(q.live.heavy.is_empty(), "what is chosen for the projects stays");
}

#[test]
fn as_the_hook_asks_a_packaged_build_takes_a_turn_and_a_normal_one_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(Some(dir.path().to_owned()));
    let start = |command: &str| before(&store, dir.path(), command, dir.path(), ("", ""), None).map(|s| s.kind);
    let (build, pack) = ("& C:\\UE\\Build.bat Game Win64 Shipping", "& C:\\UE\\RunUAT.bat BuildCookRun -cook");
    assert_eq!((start(build), start(pack)), (None, Some(Kind::Package)));
    store.keep_live(&Live { builds: true, free_packages: true, ..Live::default() }).unwrap();
    assert_eq!((start(build), start(pack)), (Some(Kind::Compile), None));
}

/// `HUD_SCRIPTS=<files with ;> cargo test real_scripts -- --ignored --nocapture`: what each of them counts as.
#[test]
#[ignore = "reads real scripts"]
fn real_scripts() {
    for file in std::env::var("HUD_SCRIPTS").unwrap().split(';') {
        let kind = script_starts(Path::new(file), &Also::default(), 0, &mut HashSet::new());
        println!("{:<10} {file}", kind.map_or("-", Kind::name));
    }
}

fn play(project: &str, since: u64) -> Row {
    Row { project: project.into(), what: "try".into(), kind: Some(Kind::Play), since: Some(since), ..Row::default() }
}

#[test]
fn without_the_owner_a_play_test_waits_and_holds_up_nobody() {
    let present = Live { away: 10, ..Live::default() };
    let away = Live { absent: true, ..present.clone() };
    assert!(present.gone(600) && !present.gone(599) && !Live::default().gone(u64::MAX));
    let mut state = json!({});
    let none = Busy::new;
    assert!(
        ask(&mut state, "a", ("try", Kind::Play), 1000, none(), &away).unwrap().contains("nobody is there to play")
    );
    assert_eq!(ask(&mut state, "b", ("tests", Kind::Auto), 1001, none(), &away), None, "it is passed over");
    // Both wait for a third one: the test goes, the game keeps its place.
    let mut state = json!({});
    ask(&mut state, "c", ("tests", Kind::Auto), 1000, none(), &present);
    ask(&mut state, "a", ("try", Kind::Play), 1001, at_work(&["c"]), &present).unwrap();
    ask(&mut state, "b", ("tests", Kind::Auto), 1002, at_work(&["c"]), &present).unwrap();
    for p in ["a", "b"] {
        assert!(!super::turn(&mut state, p, 1300, at_work(&["c"]), &away));
    }
    let mut got = Vec::new();
    for now in (1305..1340).step_by(5) {
        for p in ["a", "b"] {
            // The command that waits ends with its turn.
            if !got.contains(&p) && super::turn(&mut state, p, now, none(), &away) {
                got.push(p);
            }
        }
    }
    assert_eq!(got, ["b"]);
    assert_eq!(state["queue"][0]["project"], "a");
    // Back again it is its turn once the other one is done.
    state["granted"] = json!({});
    let got = (1700..1740).step_by(5).any(|now| {
        state["queue"][0]["seen"] = now.into();
        super::turn(&mut state, "a", now, none(), &present)
    });
    assert!(got);
}

#[test]
fn a_play_test_is_put_off_once_unless_it_needs_nobody() {
    let away = Live { away: 10, absent: true, ..Live::default() };
    let present = Live { absent: false, ..away.clone() };
    let mut state = json!({});
    assert_eq!(put_off(&mut state, "a", "try", "s1", &present), Ok(false));
    let told = put_off(&mut state, "a", "try", "s1", &away).unwrap_err();
    assert!(told.contains("for 10 minutes") && told.contains("as soon as the user is back"));
    // They come back: the conversation is told, once.
    let (words, still) = presence(&mut state, &[], 2000, 3, &present);
    assert_eq!((words.len(), words[0].session.as_str(), still.len()), (1, "s1", 0));
    assert!(words[0].text.contains("is back") && words[0].text.contains("(try)"));
    assert!(presence(&mut state, &[], 2005, 3, &present).0.is_empty());
    // The same command again: automatic. It stays so until they are back, and nobody is told anything.
    put_off(&mut state, "a", "try", "s1", &away).unwrap_err();
    for _ in 0..3 {
        assert_eq!(put_off(&mut state, "a", "try", "s1", &away), Ok(true));
    }
    assert!(put_off(&mut state, "a", "another", "s1", &away).is_err());
    assert_eq!(put_off(&mut state, "a", "another", "s1", &away), Ok(true));
    assert!(presence(&mut state, &[], 2010, 3, &present).0.is_empty());
}

#[test]
fn an_open_play_test_is_closed_when_the_owner_has_gone() {
    let live = Live { away: 10, ..Live::default() };
    let mut state = json!({"player": {"a": "s1"}});
    let rows = [play("a", 1000)];
    let mut see = |rows: &[Row], now: u64, untouched: u64| presence(&mut state, rows, now, untouched, &live);
    // Gone for long when it opens: from then on they have the whole time.
    assert_eq!(see(&rows, 1500, 560), (vec![], vec![]));
    assert_eq!(see(&rows, 1545, 5000), (vec![], vec!["a".to_owned()]), "asked a minute before");
    assert_eq!(see(&rows, 1550, 2), (vec![], vec![]), "they moved the mouse");
    let (words, still) = see(&rows, 1700, 600);
    assert_eq!((words.len(), words[0].session.as_str(), still.len()), (1, "s1", 0));
    assert!(words[0].text.contains("close what you opened"));
    assert_eq!(see(&rows, 1705, 605), (vec![], vec![]), "once");
    assert_eq!(see(&[], 1800, 700), (vec![], vec![]), "closed, and still nobody there");
    assert_eq!(see(&[], 1900, 0).0.len(), 1, "back");
    // One that Claude left open for a reason: no word about it.
    let rows = [play("a", 3000)];
    assert_eq!(see(&rows, 4000, 700).0.len(), 1);
    assert_eq!(see(&rows, 4200, 0), (vec![], vec![]));
    // Back while Claude is still closing it: it must not wait for a word that never comes.
    assert_eq!(see(&rows, 5000, 700).0.len(), 1);
    let (words, _) = see(&rows, 5030, 0);
    assert!(words.len() == 1 && words[0].text.contains("still open, leave it open"));
    // Switched off nothing of this happens.
    let off = Live::default();
    assert_eq!(presence(&mut state, &rows, 9000, 9000, &off), (vec![], vec![]));
}
