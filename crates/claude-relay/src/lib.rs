//! Joins phones with their PC. Both call here; what they say to each other is encrypted between them, and this program can
//! neither read nor change it. It keeps nothing: who called is in memory only, the log has counts. `docs/RELAY.md`.
//! It also has the hall of Global Chat, where what one says goes on to the others (`docs/GLOBAL-CHAT.md`).
//! Strangers can call it, so everything has a limit.

use claude_line::{
    Key,
    relay::{ASK, Caller, EVERYBODY, FULL, GO, NOBODY, PATIENCE, SOMEBODY, frame, read_frame, receive, there},
};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Limits {
    /// Connections in all.
    pub all: usize,
    /// Of one address: a family or an office can share one.
    pub address: usize,
    /// New ones of one address in a minute.
    pub minute: u32,
    /// Calls of one PC that wait.
    pub waiting: usize,
    /// Phones of one PC at the same time.
    pub joined: usize,
    /// Bytes in a second, both ways together: of one phone with its PC, and of all.
    pub pair_rate: u64,
    pub rate: u64,
    /// After so long without a word a connection ends. Both sides say something every 20 seconds.
    pub silence: Duration,
    /// In the hall of Global Chat at the same time: in all, and of one address.
    pub hall: usize,
    pub hall_address: usize,
    /// Bytes in a second that one in the hall may say, and that the hall passes on in all.
    pub say_rate: u64,
    pub hall_rate: u64,
    /// Only the hall: no PC and no phone is joined.
    pub chat_only: bool,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            all: 1000,
            address: 40,
            minute: 90,
            waiting: 3,
            joined: 8,
            pair_rate: 1_500_000,
            rate: 3_000_000,
            silence: Duration::from_secs(90),
            hall: 500,
            hall_address: 6,
            chat_only: false,
            say_rate: 64_000,
            hall_rate: 1_000_000,
        }
    }
}

/// So much may go at once after a pause, in seconds of the rate.
const BURST: f64 = 2.0;
const STACK: usize = 192 * 1024;
/// Frames that wait for one in the hall. Who falls further behind is let go, and asks again when it is back.
const QUEUE: usize = 512;
/// A short frame counts as this many bytes, so that a flood of them is slowed too.
const LEAST: usize = 256;

/// Lets only so many bytes through in a second.
struct Tap {
    rate: f64,
    /// When all that was let through is paid for.
    paid: Mutex<Instant>,
}

impl Tap {
    fn new(rate: u64) -> Tap {
        Tap { rate: rate.max(1) as f64, paid: Mutex::new(Instant::now()) }
    }

    fn wait(&self, bytes: usize) {
        let ahead = {
            let mut paid = lock(&self.paid);
            let now = Instant::now();
            *paid = (*paid).max(now) + Duration::from_secs_f64(bytes as f64 / self.rate);
            paid.duration_since(now)
        };
        thread::sleep(ahead.saturating_sub(Duration::from_secs_f64(BURST)));
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Home {
    waiting: Vec<(u64, SyncSender<Guest>)>,
    joined: usize,
}

struct Address {
    open: usize,
    since: Instant,
    new: u32,
}

/// A connection that counts for its address until it is dropped.
struct Counted {
    relay: Arc<Relay>,
    address: IpAddr,
    stream: TcpStream,
}

impl Drop for Counted {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
        self.relay.open.fetch_sub(1, Relaxed);
        if let Some(a) = lock(&self.relay.addresses).get_mut(&self.address) {
            a.open -= 1;
        }
    }
}

/// One in the hall.
struct Member {
    address: IpAddr,
    to: SyncSender<Arc<[u8]>>,
    stream: TcpStream,
}

#[derive(Default)]
struct Hall {
    all: HashMap<u32, Member>,
    last: u32,
    /// For the one of the others whom a frame for somebody goes to.
    turn: usize,
}

impl Hall {
    /// Who has fallen too far behind is let go.
    fn pass(&mut self, from: u32, to: u32, what: &[u8]) {
        let frame: Arc<[u8]> = frame(from, what).into();
        let mut others: Vec<u32> = self.all.keys().copied().filter(|n| *n != from).collect();
        if to == SOMEBODY {
            others.sort_unstable();
            self.turn = self.turn.wrapping_add(1);
            others = others.get(self.turn % others.len().max(1)).copied().into_iter().collect();
        } else if to != EVERYBODY {
            others.retain(|n| *n == to);
        }
        for n in others {
            if self.all.get(&n).is_some_and(|m| m.to.try_send(frame.clone()).is_err())
                && let Some(slow) = self.all.remove(&n)
            {
                let _ = slow.stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// Tells each how many others are there.
    fn count(&mut self) {
        let others = u32::try_from(self.all.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let frame: Arc<[u8]> = frame(EVERYBODY, &others.to_be_bytes()).into();
        for m in self.all.values() {
            let _ = m.to.try_send(frame.clone());
        }
    }
}

struct Guest {
    from: Counted,
    until: Instant,
}

pub struct Relay {
    limits: Limits,
    tap: Tap,
    open: AtomicUsize,
    addresses: Mutex<HashMap<IpAddr, Address>>,
    homes: Mutex<HashMap<Key, Home>>,
    hall: Mutex<Hall>,
    hall_tap: Tap,
    next: AtomicU64,
    joined: AtomicU64,
    refused: AtomicU64,
    bytes: AtomicU64,
}

impl Relay {
    pub fn new(limits: Limits) -> Arc<Relay> {
        Arc::new(Relay {
            tap: Tap::new(limits.rate),
            hall: Mutex::default(),
            hall_tap: Tap::new(limits.hall_rate),
            limits,
            open: AtomicUsize::new(0),
            addresses: Mutex::default(),
            homes: Mutex::default(),
            next: AtomicU64::new(0),
            joined: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        })
    }

    /// How it goes, without anything about anybody. What it counts begins again.
    pub fn counts(&self) -> String {
        let (pcs, now) = {
            let homes = lock(&self.homes);
            (homes.len(), homes.values().map(|h| h.joined).sum::<usize>())
        };
        format!(
            "{} connections, {pcs} PCs, {now} phones; since the last line {} joined, {} refused, {} KB; {} in the hall",
            self.open.load(Relaxed),
            self.joined.swap(0, Relaxed),
            self.refused.swap(0, Relaxed),
            self.bytes.swap(0, Relaxed) / 1000,
            lock(&self.hall).all.len()
        )
    }

    /// Takes calls for ever.
    pub fn serve(self: &Arc<Self>, listener: &TcpListener) {
        loop {
            let Ok((stream, from)) = listener.accept() else {
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            // Whoever is over the limit hears nothing: an answer would cost more than the call.
            let Some(call) = self.count(stream, from.ip()) else {
                self.refused.fetch_add(1, Relaxed);
                continue;
            };
            let relay = self.clone();
            let _ = thread::Builder::new().stack_size(STACK).spawn(move || relay.meet(call));
        }
    }

    fn count(self: &Arc<Self>, stream: TcpStream, address: IpAddr) -> Option<Counted> {
        if self.open.load(Relaxed) >= self.limits.all {
            return None;
        }
        let (now, minute) = (Instant::now(), Duration::from_secs(60));
        let mut all = lock(&self.addresses);
        if all.len() > self.limits.all {
            all.retain(|_, a| a.open > 0 || now.duration_since(a.since) < minute);
            // More new addresses in a minute than anybody needs: remembering them all would fill the memory.
            if all.len() > self.limits.all * 20 {
                return None;
            }
        }
        let a = all.entry(address).or_insert(Address { open: 0, since: now, new: 0 });
        if now.duration_since(a.since) >= minute {
            (a.since, a.new) = (now, 0);
        }
        if a.open >= self.limits.address || a.new >= self.limits.minute {
            return None;
        }
        (a.open, a.new) = (a.open + 1, a.new + 1);
        self.open.fetch_add(1, Relaxed);
        Some(Counted { relay: self.clone(), address, stream })
    }

    fn meet(self: &Arc<Self>, call: Counted) {
        match receive(&call.stream) {
            Some((Caller::Host | Caller::Guest, _)) if self.limits.chat_only => {}
            Some((Caller::Host, room)) => self.host(call, room),
            Some((Caller::Guest, room)) => self.guest(Guest { from: call, until: Instant::now() + PATIENCE }, room),
            Some((Caller::Chat, _)) => self.chat(call),
            None => {}
        }
    }

    /// One in the hall, until it goes.
    fn chat(&self, call: Counted) {
        let (tx, rx) = sync_channel::<Arc<[u8]>>(QUEUE);
        let _ = call.stream.set_write_timeout(Some(Duration::from_secs(30)));
        let _ = call.stream.set_read_timeout(Some(self.limits.silence));
        thread::scope(|s| {
            let writer = thread::Builder::new().stack_size(STACK).spawn_scoped(s, || {
                let mut to = &call.stream;
                for frame in rx {
                    if to.write_all(&frame).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(Shutdown::Both);
            });
            if writer.is_ok()
                && let Some(number) = self.let_in(&call, tx)
            {
                self.hear(&call.stream, number);
                let mut hall = lock(&self.hall);
                // Without it the writer has nothing more to wait for.
                hall.all.remove(&number);
                hall.count();
            }
        });
    }

    /// The number in the hall, if there is room.
    fn let_in(&self, call: &Counted, to: SyncSender<Arc<[u8]>>) -> Option<u32> {
        let stream = call.stream.try_clone().ok()?;
        let mut hall = lock(&self.hall);
        let here = hall.all.values().filter(|m| m.address == call.address).count();
        if hall.all.len() >= self.limits.hall || here >= self.limits.hall_address {
            let _ = to.try_send([FULL].into());
            return None;
        }
        // Never the two numbers that mean something else.
        hall.last = hall.last % (SOMEBODY - 1) + 1;
        let number = hall.last;
        // The first thing it hears; whoever hears it is counted.
        let _ = to.try_send([GO].into());
        hall.all.insert(number, Member { address: call.address, to, stream });
        hall.count();
        Some(number)
    }

    fn hear(&self, mut from: &TcpStream, number: u32) {
        let tap = Tap::new(self.limits.say_rate);
        while let Ok((to, what)) = read_frame(&mut from) {
            tap.wait(what.len().max(LEAST));
            let mut hall = lock(&self.hall);
            if what.is_empty() {
                if let Some(me) = hall.all.get(&number) {
                    let _ = me.to.try_send(frame(EVERYBODY, &[]).into());
                }
                continue;
            }
            let others = match to {
                EVERYBODY => hall.all.len().saturating_sub(1),
                _ => 1,
            };
            let bytes = what.len().max(LEAST) * others;
            hall.pass(number, to, &what);
            drop(hall);
            self.bytes.fetch_add(bytes as u64, Relaxed);
            self.hall_tap.wait(bytes);
        }
    }

    fn host(self: &Arc<Self>, mut call: Counted, room: Key) {
        let (tx, rx) = sync_channel(1);
        let number = self.next.fetch_add(1, Relaxed);
        let full = {
            let mut homes = lock(&self.homes);
            let home = homes.entry(room).or_default();
            // The oldest goes: after a break its PC may not be there any more, and nobody has noticed yet.
            if home.waiting.len() >= self.limits.waiting {
                home.waiting.remove(0);
            }
            home.waiting.push((number, tx));
            home.joined >= self.limits.joined
        };
        let guest = if full { None } else { self.wait(&call, &rx) };
        self.leave(&room, number);
        // One that was sent at the last moment looks for another call of the PC.
        let late = rx.try_recv().ok();
        drop(rx);
        if let Some(late) = late {
            self.send_on(late, room);
        }
        if full {
            let _ = call.stream.write_all(&[FULL]);
        }
        let Some(guest) = guest else { return };
        if !there(&call.stream) {
            drop(call);
            self.guest(guest, room);
            return;
        }
        if !self.enter(&room) {
            let _ = (&guest.from.stream).write_all(&[FULL]);
            return;
        }
        if call.stream.write_all(&[GO]).is_ok() && (&guest.from.stream).write_all(&[GO]).is_ok() {
            self.joined.fetch_add(1, Relaxed);
            self.join(&call.stream, &guest.from.stream);
        }
        self.out(&room);
    }

    fn send_on(self: &Arc<Self>, guest: Guest, room: Key) {
        let relay = self.clone();
        let _ = thread::Builder::new().stack_size(STACK).spawn(move || relay.guest(guest, room));
    }

    /// Until a phone comes. `None`: the PC is gone, or newer calls of it have taken the place.
    fn wait(&self, call: &Counted, rx: &Receiver<Guest>) -> Option<Guest> {
        // At once too: so the PC knows that it is let in.
        while there(&call.stream) {
            match rx.recv_timeout(ASK) {
                Ok(guest) => return Some(guest),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }

    fn leave(&self, room: &Key, number: u64) {
        let mut homes = lock(&self.homes);
        if let Some(home) = homes.get_mut(room) {
            home.waiting.retain(|w| w.0 != number);
            if home.waiting.is_empty() && home.joined == 0 {
                homes.remove(room);
            }
        }
    }

    fn enter(&self, room: &Key) -> bool {
        let mut homes = lock(&self.homes);
        let home = homes.entry(*room).or_default();
        let fits = home.joined < self.limits.joined;
        home.joined += usize::from(fits);
        fits
    }

    fn out(&self, room: &Key) {
        let mut homes = lock(&self.homes);
        if let Some(home) = homes.get_mut(room) {
            home.joined = home.joined.saturating_sub(1);
            if home.waiting.is_empty() && home.joined == 0 {
                homes.remove(room);
            }
        }
    }

    /// Gives the phone to a call of its PC that waits.
    fn guest(&self, mut guest: Guest, room: Key) {
        loop {
            let to =
                lock(&self.homes).get_mut(&room).and_then(|h| (!h.waiting.is_empty()).then(|| h.waiting.remove(0).1));
            if let Some(to) = to {
                match to.send(guest) {
                    Ok(()) => return,
                    Err(back) => guest = back.0,
                }
            } else if Instant::now() >= guest.until {
                let _ = (&guest.from.stream).write_all(&[NOBODY]);
                return;
            } else {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn join(&self, a: &TcpStream, b: &TcpStream) {
        let tap = Tap::new(self.limits.pair_rate);
        thread::scope(|s| {
            let other = thread::Builder::new().stack_size(STACK).spawn_scoped(s, || self.pass(a, b, &tap));
            if other.is_ok() {
                self.pass(b, a, &tap);
            }
        });
    }

    /// One way, until either of them ends it.
    fn pass(&self, mut from: &TcpStream, mut to: &TcpStream, tap: &Tap) {
        let mut all = vec![0; 16 * 1024];
        let _ = from.set_read_timeout(Some(self.limits.silence));
        let _ = to.set_write_timeout(Some(Duration::from_secs(30)));
        loop {
            match from.read(&mut all) {
                Ok(0) => break,
                Ok(n) => {
                    tap.wait(n);
                    self.tap.wait(n);
                    self.bytes.fetch_add(n as u64, Relaxed);
                    if to.write_all(&all[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    }
}
