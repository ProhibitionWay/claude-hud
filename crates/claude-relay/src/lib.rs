//! Joins phones with their PC. Both call here; what they say to each other is encrypted between them, and this program can
//! neither read nor change it. It keeps nothing: who called is in memory only, the log has counts. `docs/RELAY.md`.
//! Strangers can call it, so everything has a limit.

use claude_line::{
    Key,
    relay::{ASK, Caller, FULL, GO, NOBODY, PATIENCE, receive, there},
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
        }
    }
}

/// So much may go at once after a pause, in seconds of the rate.
const BURST: f64 = 2.0;
const STACK: usize = 192 * 1024;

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
    next: AtomicU64,
    joined: AtomicU64,
    refused: AtomicU64,
    bytes: AtomicU64,
}

impl Relay {
    pub fn new(limits: Limits) -> Arc<Relay> {
        Arc::new(Relay {
            tap: Tap::new(limits.rate),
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
            "{} connections, {pcs} PCs, {now} phones; since the last line {} joined, {} refused, {} KB",
            self.open.load(Relaxed),
            self.joined.swap(0, Relaxed),
            self.refused.swap(0, Relaxed),
            self.bytes.swap(0, Relaxed) / 1000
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
            Some((Caller::Host, room)) => self.host(call, room),
            Some((Caller::Guest, room)) => self.guest(Guest { from: call, until: Instant::now() + PATIENCE }, room),
            None => {}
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
