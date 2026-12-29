//! PCs, phones and a relay, all on this PC.

use claude_line::{Line, News, PHONE, Peer, Port, Route, relay::Room};
use claude_relay::{Limits, Relay};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn relay(limits: Limits) -> (Arc<Relay>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let relay = Relay::new(limits);
    let of = relay.clone();
    thread::spawn(move || of.serve(&listener));
    (relay, address)
}

/// A PC that only the relay leads to.
fn pc(relay: &str) -> (Port, Room) {
    let (own, name) = Room::keys().unwrap();
    let room = Room { relay: relay.into(), own, name };
    let port = Port::open(&[], 0);
    port.relay(&room);
    let end = Instant::now() + Duration::from_secs(10);
    while port.relay_problem().is_some() {
        assert!(Instant::now() < end, "{:?}", port.relay_problem());
        thread::sleep(Duration::from_millis(20));
    }
    (port, room)
}

fn wait(line: &Line) -> News {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(news) = line.news() {
            return news;
        }
        assert!(Instant::now() < end, "nothing came");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Pairs a phone, as the owner does it with the code.
fn pair(port: &Port, address: &str) -> (Peer, Peer) {
    let (host, invitation, own) = port.invite(PHONE, address.into(), Duration::from_secs(60), || {}).unwrap();
    let (guest, mine) = Line::accept_for(PHONE, &invitation, || {}).unwrap();
    let (News::Number { number: a, theirs: guest_key, secret }, News::Number { number: b, theirs: host_key, .. }) =
        (wait(&host), wait(&guest))
    else {
        panic!("no number")
    };
    assert_eq!(a, b);
    (
        Peer { hosts: true, address: String::new(), own, theirs: guest_key, secret },
        Peer { hosts: false, address: address.into(), own: mine, theirs: host_key, secret },
    )
}

#[test]
fn a_phone_is_paired_and_talks_over_the_relay() {
    let (_relay, at) = relay(Limits::default());
    let (port, room) = pc(&at);
    // Nobody is at the first one: the relay is tried after it.
    let (host, guest) = pair(&port, &format!("127.0.0.1:9,{}", room.address()));
    let (host, guest) = (port.expect(PHONE, &host, || {}), Line::again_for(PHONE, &guest, || {}));
    assert_eq!((wait(&host), wait(&guest)), (News::There, News::There));
    assert_eq!(guest.tried(), [(Route::Near, "no answer"), (Route::Relay, "")]);
    let long = json!({"t": "say", "text": "x".repeat(500_000)});
    assert!(guest.say(long.clone()) && host.say(json!({"t": "hello"})));
    assert_eq!(wait(&host), News::Heard(long));
    assert_eq!(wait(&guest), News::Heard(json!({"t": "hello"})));
    drop(guest);
    assert_eq!(wait(&host), News::Gone);
}

#[test]
fn each_phone_gets_only_its_own_pc() {
    let (_relay, at) = relay(Limits::default());
    let ((one, room_one), (two, room_two)) = (pc(&at), pc(&at));
    let ((host_one, guest_one), (host_two, guest_two)) =
        (pair(&one, &room_one.address()), pair(&two, &room_two.address()));
    let (a, b) = (one.expect(PHONE, &host_one, || {}), two.expect(PHONE, &host_two, || {}));
    let (x, y) = (Line::again_for(PHONE, &guest_one, || {}), Line::again_for(PHONE, &guest_two, || {}));
    for line in [&a, &b, &x, &y] {
        assert_eq!(wait(line), News::There);
    }
    x.say(json!({"t": "one"}));
    y.say(json!({"t": "two"}));
    assert_eq!((wait(&a), wait(&b)), (News::Heard(json!({"t": "one"})), News::Heard(json!({"t": "two"}))));
    // The phone of the first one, in the room of the second: it knocks, and that is all.
    let wrong = Peer { address: room_two.address(), ..guest_one };
    let wrong = Line::again_for(PHONE, &wrong, || {});
    assert!(matches!(wait(&wrong), News::Failed(_)));
    assert!(b.news().is_none());
}

#[test]
fn nobody_can_wait_in_the_room_of_another() {
    let (_relay, at) = relay(Limits::default());
    let (_, name) = Room::keys().unwrap();
    let (own, _) = Room::keys().unwrap();
    let port = Port::open(&[], 0);
    port.relay(&Room { relay: at, own, name });
    thread::sleep(Duration::from_secs(2));
    assert!(port.relay_problem().is_some());
}

#[test]
fn a_phone_hears_that_its_pc_is_not_there() {
    let (_relay, at) = relay(Limits::default());
    let (port, room) = pc(&at);
    let (_, guest) = pair(&port, &room.address());
    drop(port);
    thread::sleep(Duration::from_secs(3));
    let guest = Line::again_for(PHONE, &guest, || {});
    let News::Failed(why) = wait(&guest) else { panic!() };
    assert!(why.contains("not open on the PC"), "{why}");
}

#[test]
fn strangers_and_too_many_are_closed() {
    let (relay, at) = relay(Limits { address: 3, minute: 5, ..Limits::default() });
    let closed = |mut s: TcpStream| {
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        // Closed, or broken off because of what was not read.
        !matches!(s.read(&mut [0; 8]), Ok(1..)) && s.read(&mut [0; 8]).map_or(true, |n| n == 0)
    };
    let mut stranger = TcpStream::connect(&at).unwrap();
    stranger.write_all(&[b'x'; 37]).unwrap();
    assert!(closed(stranger));
    let held: Vec<_> = (0..3).map(|_| TcpStream::connect(&at).unwrap()).collect();
    thread::sleep(Duration::from_millis(300));
    assert!(closed(TcpStream::connect(&at).unwrap()));
    assert!(relay.counts().starts_with("3 connections, 0 PCs, 0 phones; since the last line 0 joined, 1 refused"));
    drop(held);
}

#[test]
fn it_is_no_faster_than_it_may_be() {
    let (_relay, at) = relay(Limits { pair_rate: 200_000, ..Limits::default() });
    let (port, room) = pc(&at);
    let (host, guest) = pair(&port, &room.address());
    let (host, guest) = (port.expect(PHONE, &host, || {}), Line::again_for(PHONE, &guest, || {}));
    assert_eq!((wait(&host), wait(&guest)), (News::There, News::There));
    let start = Instant::now();
    guest.say(json!({"t": "say", "text": "x".repeat(1_000_000)}));
    assert!(matches!(wait(&host), News::Heard(_)));
    // Five seconds' worth, of which two may come at once.
    assert!(start.elapsed() > Duration::from_millis(2500), "{:?}", start.elapsed());
}
