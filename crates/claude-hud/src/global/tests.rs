//! Two and three apps in one hall, over a relay on this PC.

use super::*;
use claude_relay::{Limits, Relay};
use std::{net::TcpListener, thread};

fn relay() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let relay = Relay::new(Limits::default());
    thread::spawn(move || relay.serve(&listener));
    address
}

fn app(folder: &Path, relay: &str, name: &str) -> Global {
    let mut app = Global::at(&eframe::egui::Context::default(), Some(folder), true, relay.to_owned());
    assert!(app.join(name) || name.is_empty());
    app.switch(true);
    app
}

#[track_caller]
fn until(all: &mut [&mut Global], so: impl Fn(&[&mut Global]) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        all.iter_mut().for_each(|a| a.tick());
        if so(all) {
            return;
        }
        let why: Vec<_> = all.iter().map(|a| (a.trouble, a.others, a.store.shown().len())).collect();
        assert!(Instant::now() < end, "it did not come: {why:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn texts(app: &Global) -> Vec<String> {
    app.store.shown().iter().map(|p| p.1.text.clone()).collect()
}

#[test]
fn what_is_said_reaches_the_others_and_who_comes_later() {
    let relay = relay();
    let folders: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let mut ann = app(folders[0].path(), &relay, "Ann");
    // Written while not connected yet: it goes out once in.
    ann.post("early 👍").unwrap();
    let mut bob = app(folders[1].path(), &relay, "Bob");
    until(&mut [&mut ann, &mut bob], |a| a[0].others == 1 && a[1].others == 1 && texts(a[1]) == ["early 👍"]);
    assert!(bob.is_unseen() && !ann.is_unseen());
    let id = bob.store.shown()[0].0;
    assert!(!bob.change(id, "not yours"));
    assert!(bob.react(id, "❤\u{fe0f}"));
    until(&mut [&mut ann, &mut bob], |a| a[0].store.reactions(id, None).len() == 1);
    assert!(ann.change(id, "edited"));
    until(&mut [&mut ann, &mut bob], |a| texts(a[1]) == ["edited"]);
    assert!(bob.react(id, "❤\u{fe0f}"));
    until(&mut [&mut ann, &mut bob], |a| a[0].store.reactions(id, None).is_empty());

    let mut cat = app(folders[2].path(), &relay, "Cat");
    until(&mut [&mut ann, &mut bob, &mut cat], |a| texts(a[2]) == ["edited"] && a[2].others == 2);
    assert!(ann.change(id, ""));
    until(&mut [&mut ann, &mut bob, &mut cat], |a| a.iter().all(|a| texts(a).is_empty()));

    // Kept over a restart, and not as it reads.
    cat.post("still here").unwrap();
    let who = cat.me.as_ref().unwrap().who();
    cat.shut();
    let file = fs::read(folders[2].path().join(FILE)).unwrap();
    assert!(!file.windows(10).any(|w| w == b"still here"));
    let again = app(folders[2].path(), &relay, "");
    assert_eq!((texts(&again), again.name()), (vec!["still here".to_owned()], Some("Cat")));
    assert_eq!(again.me.as_ref().unwrap().who(), who);
}

#[test]
fn a_relay_without_the_hall_is_said() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    // An older relay just hangs up.
    thread::spawn(move || listener.incoming().for_each(drop));
    let folder = tempfile::tempdir().unwrap();
    let mut ann = app(folder.path(), &address, "Ann");
    until(&mut [&mut ann], |a| a[0].trouble.is_some_and(|t| t.contains("may not know Global Chat")));
}

#[test]
fn the_relay_of_the_settings_is_one_for_all_windows() {
    let folder = tempfile::tempdir().unwrap();
    let window = || Global::at(&eframe::egui::Context::default(), Some(folder.path()), true, relay());
    let (mut one, mut two) = (window(), window());
    let (mut first, mut second) = (String::new(), String::new());
    one.share_relay(&mut first);
    two.share_relay(&mut second);
    first = "127.0.0.1".into();
    one.share_relay(&mut first);
    thread::sleep(SHARE);
    two.share_relay(&mut second);
    assert_eq!(second, "127.0.0.1");
    // Emptied again: that holds too, also in a window that starts with an old setting.
    second.clear();
    two.share_relay(&mut second);
    let mut old = "127.0.0.1".to_owned();
    window().share_relay(&mut old);
    assert_eq!(old, "");
}
