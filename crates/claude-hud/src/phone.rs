//! The phone app (`android/`): who may connect, and what each phone has on its screen. The phone shows the state of this window
//! and asks it to do things from a fixed list (`app/phone.rs`, `window/phone.rs`), so PC and phone never disagree. Off until
//! the owner switches it on, and it listens only on the addresses they choose.

use crate::{afar, screen, settings::Store, theme};
use claude_line::{Key, Line, News, PHONE, Peer, Port, port_of, relay::Room, unhex};
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::{Value, json};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::Write,
    net::{IpAddr, Ipv4Addr, ToSocketAddrs, UdpSocket},
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PORT: u16 = 47_830;
/// The one port of a relay, for all who use it (`docs/RELAY.md`).
const RELAY_PORT: u16 = 47_831;
/// The relay for everybody. It is used only where the owner switches it on.
const RELAY: &str = "claudehud.duckdns.org:47831";
/// So long a code can be used.
const CODE: Duration = Duration::from_secs(300);
/// With one who is not here: it goes over a chat, and then the number comes back.
const AFAR: Duration = Duration::from_secs(900);
/// No more often than this a phone hears what has changed.
pub const PAUSE: Duration = Duration::from_millis(120);
/// The addresses of this PC are looked at again after this.
const LOOK: Duration = Duration::from_secs(30);
/// Items of a conversation a phone gets at first, and with each "earlier".
const PART: usize = 80;
const LOG: u64 = 1_000_000;
/// Two that both listen need different ports only on one PC.
const FEWEST: u16 = 1024;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What a phone has already.
#[derive(Default)]
pub struct View {
    /// The tab on its screen.
    pub key: Option<u64>,
    hub: Value,
    tab: Value,
    live: (String, String),
    /// Of which conversation the items are, where they begin, how many there were, and what each was.
    pub talk: Option<(u64, u64)>,
    first: usize,
    len: usize,
    items: Vec<u64>,
    told: Option<Instant>,
    /// It takes a message back: the text goes to its message field, not to that of the PC.
    pub takes: bool,
}

impl View {
    /// Another tab, or the same from the start.
    pub fn see(&mut self, key: Option<u64>) {
        *self = View { key, hub: std::mem::take(&mut self.hub), ..View::default() };
    }

    /// Whether there are earlier items here; they come next.
    pub fn earlier(&mut self) -> bool {
        let more = self.first > 0;
        self.first = self.first.saturating_sub(PART);
        self.items.clear();
        more
    }

    /// Which items the phone wants, of so many. After older ones were read from the file only the last of those.
    pub fn from(&mut self, talk: (u64, u64), len: usize) -> usize {
        if self.talk != Some(talk) || len < self.first {
            (self.talk, self.first) = (Some(talk), len.saturating_sub(PART));
            self.items.clear();
            self.live = Default::default();
        } else if len > self.len + PART / 2 && self.first == 0 && self.len > 0 {
            self.first = (len - self.len).saturating_sub(PART);
            self.items.clear();
        }
        self.len = len;
        self.first
    }

    /// The items from the first one that changed.
    pub fn items(&mut self, all: Vec<Value>) -> Option<Value> {
        let hash = |v: &Value| {
            let mut h = DefaultHasher::new();
            v.to_string().hash(&mut h);
            h.finish()
        };
        let new: Vec<u64> = all.iter().map(hash).collect();
        let at = new.iter().zip(&self.items).take_while(|(a, b)| a == b).count();
        if at == new.len() && at == self.items.len() && self.told.is_some() {
            return None;
        }
        self.items = new;
        let list: Vec<Value> = all.into_iter().skip(at).collect();
        Some(json!({"t": "items", "first": self.first, "from": self.first + at, "list": list}))
    }

    /// The text that is being written: only what was added, as long as it is the same one.
    pub fn live(&mut self, text: &str, thinking: &str) -> Option<Value> {
        if self.live.0 == text && self.live.1 == thinking {
            return None;
        }
        let v = match (text.strip_prefix(self.live.0.as_str()), thinking.strip_prefix(self.live.1.as_str())) {
            (Some(text), Some(thinking)) => json!({"t": "live", "add": true, "text": text, "thinking": thinking}),
            _ => json!({"t": "live", "text": text, "thinking": thinking}),
        };
        self.live = (text.to_owned(), thinking.to_owned());
        Some(v)
    }

    fn changed(was: &mut Value, now: Value, t: &str) -> Option<Value> {
        let all = now.as_object()?;
        let set: serde_json::Map<_, _> =
            all.iter().filter(|(k, v)| was.get(k.as_str()) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        *was = now;
        (!set.is_empty()).then(|| json!({"t": t, "set": set}))
    }

    pub fn hub(&mut self, now: Value) -> Option<Value> {
        View::changed(&mut self.hub, now, "hub")
    }

    pub fn tab(&mut self, now: Value) -> Option<Value> {
        let key = self.key;
        let mut v = View::changed(&mut self.tab, now, "tab")?;
        v["key"] = key.into();
        Some(v)
    }
}

pub struct Phone {
    pub id: u64,
    pub name: String,
    peer: Peer,
    added: u64,
    seen: u64,
    pub line: Option<Line>,
    pub there: bool,
    pub view: View,
}

/// A phone that is being added.
struct Pairs {
    line: Line,
    code: String,
    qr: Option<(usize, Vec<bool>)>,
    own: Key,
    until: Instant,
    number: Option<(String, Peer)>,
    /// The name the phone gave when its owner said that the numbers are the same.
    theirs: Option<String>,
    ours: bool,
    /// It was asked for by a command: the number has to come the same way, and it ends by itself.
    afar: bool,
    problem: Option<String>,
}

pub struct Phones {
    ctx: egui::Context,
    folder: Option<PathBuf>,
    pub on: bool,
    /// The network this PC is in, and Tailscale.
    home: bool,
    tailscale: bool,
    /// Over a relay, from everywhere: whether, which, and what is being written.
    far: bool,
    relay: String,
    typed: String,
    /// The key to the room of this PC there.
    room: Option<(Key, Key)>,
    port: u16,
    pub all: Vec<Phone>,
    open: Option<(Vec<IpAddr>, Port, Option<Room>)>,
    looked: Option<Instant>,
    wishes: Option<Receiver<afar::Wish>>,
    pairs: Option<Pairs>,
    problem: Option<String>,
    pub tx: Sender<(u64, Value)>,
    rx: Receiver<(u64, Value)>,
    /// For checks: only this PC itself can connect.
    pub only_here: Option<&'static str>,
}

/// Which of the addresses belong to a home network, and which to Tailscale.
fn kind(a: Ipv4Addr) -> Option<bool> {
    let [x, y, ..] = a.octets();
    match () {
        () if x == 100 && (64..128).contains(&y) => Some(false),
        () if a.is_private() => Some(true),
        () => None,
    }
}

/// The addresses of this PC in the home network and in Tailscale.
fn addresses(home: bool, tailscale: bool) -> Vec<IpAddr> {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let all = (name.as_str(), 0).to_socket_addrs().into_iter().flatten().filter_map(|a| match a.ip() {
        IpAddr::V4(a) => Some(a),
        IpAddr::V6(_) => None,
    });
    // Virtual networks have addresses too: the one that leads out is the real one. Nothing is sent for this.
    let out = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|()| s.local_addr()));
    let out = out.ok().map(|a| a.ip());
    let mut found: Vec<IpAddr> = Vec::new();
    for a in all {
        let fits = match kind(a) {
            Some(true) => {
                home && out.is_none_or(|o| o == IpAddr::V4(a) || !matches!(o, IpAddr::V4(o) if kind(o) == Some(true)))
            }
            Some(false) => tailscale,
            None => false,
        };
        if fits && !found.contains(&a.into()) {
            found.push(a.into());
        }
    }
    // Home first: that is tried first.
    found.sort_by_key(|a| !matches!(a, IpAddr::V4(a) if kind(*a) == Some(true)));
    found
}

impl Phones {
    pub fn new(ctx: &egui::Context, folder: Option<PathBuf>) -> Phones {
        let (tx, rx) = channel();
        let mut p = Phones {
            ctx: ctx.clone(),
            folder,
            on: false,
            home: true,
            tailscale: true,
            far: false,
            relay: RELAY.into(),
            typed: RELAY.into(),
            room: None,
            port: PORT,
            all: Vec::new(),
            open: None,
            looked: None,
            wishes: None,
            pairs: None,
            problem: None,
            tx,
            rx,
            only_here: None,
        };
        p.read();
        // For a try with the emulator (`docs/PHONE.md`, "Try"), which finds this PC under an address of its own.
        if cfg!(debug_assertions)
            && let Some(file) = std::env::var_os("CLAUDE_HUD_PHONE_TRY")
        {
            (p.on, p.only_here) = (true, Some("10.0.2.2"));
            p.start_pairing();
            if let Some(pairs) = &p.pairs {
                let _ = std::fs::write(file, &pairs.code);
            }
        }
        p
    }

    /// Adding a phone from afar, by a command.
    pub fn hears(mut self, name: Option<String>) -> Phones {
        self.wishes = name.map(|n| afar::listen(n, self.wake()));
        self
    }

    /// A command of `afar.rs`.
    pub fn wished(&mut self, v: &Value) -> Result<String, String> {
        match v["do"].as_str() {
            Some("add") => {
                if let Some(relay) = v["relay"].as_str() {
                    let relay = relay_at(relay).ok_or("This is no address of a relay: a name, or a name and :port")?;
                    self.typed.clone_from(&relay);
                    (self.far, self.relay) = (true, relay);
                }
                // The owner is not here to press the switch, and has asked for this.
                (self.on, self.looked) = (true, None);
                self.keep();
                self.pair_for(AFAR);
                let Some(p) = self.pairs.as_mut().filter(|_| self.problem.is_none()) else {
                    return Err(self.problem.clone().unwrap_or("There is no code".into()));
                };
                p.afar = true;
                let code = p.code.clone();
                self.log("A phone", "may be added from afar, by a command on this PC");
                Ok(format!(
                    "{code}\n\nThis code counts once, for 15 minutes. In the Claude HUD app on the phone: paste it, press \"Yes, the \
                     same\", and tell the 12 digits that it shows. Then: --phone-number \"the digits\". They have to come from the owner."
                ))
            }
            Some("number") => {
                let digits = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
                let told = digits(v["number"].as_str().unwrap_or_default());
                let Some(p) = self.pairs.as_mut().filter(|p| p.afar) else {
                    return Err("No phone is being added from afar. Make a code first.".into());
                };
                let Some((number, _)) = &p.number else { return Err("No phone has used the code yet.".into()) };
                // One guess: somebody else may be at the other end.
                if digits(number) != told {
                    self.pairs = None;
                    self.log("A phone", "was refused: the number was not the same");
                    return Err("That is not the number. For safety the code is void now. Make a new one.".into());
                }
                // It may have left before the yes there. Whoever tells the number has seen it on the phone.
                p.theirs.get_or_insert_with(|| "Phone".into());
                self.same_number();
                Ok("The phone was added.".into())
            }
            _ => Err("This version does not know this wish.".into()),
        }
    }

    fn file(&self) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join("phones.dat"))
    }

    fn read(&mut self) {
        let kept = self.file().and_then(|f| fs::read(f).ok()).and_then(|b| claude_link::secret::show(&b));
        let Some(v) = kept.and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        self.on = v["on"] == true;
        (self.home, self.tailscale) = (v["home"] != false, v["tailscale"] != false);
        self.port = v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p >= FEWEST).unwrap_or(PORT);
        self.far = v["far"] == true;
        self.relay = v["relay"].as_str().and_then(relay_at).unwrap_or_else(|| RELAY.into());
        self.typed.clone_from(&self.relay);
        let half = |i: usize| unhex(v["room"][i].as_str()?);
        self.room = half(0).zip(half(1));
        let phone = |v: &Value| {
            Some(Phone {
                id: v["id"].as_u64()?,
                name: v["name"].as_str()?.to_owned(),
                peer: Peer::read(&v["peer"])?,
                added: v["added"].as_u64().unwrap_or_default(),
                seen: v["seen"].as_u64().unwrap_or_default(),
                line: None,
                there: false,
                view: View::default(),
            })
        };
        self.all = v["phones"].as_array().into_iter().flatten().filter_map(phone).collect();
    }

    /// With the keys of the phones, so only this user of this PC can read it.
    fn keep(&mut self) {
        let Some(file) = self.file() else { return };
        let phone =
            |p: &Phone| json!({"id": p.id, "name": p.name, "peer": p.peer.written(), "added": p.added, "seen": p.seen});
        let all: Vec<Value> = self.all.iter().map(phone).collect();
        let hex = |k: Key| k.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let mut v = json!({"on": self.on, "home": self.home, "tailscale": self.tailscale, "far": self.far, "port": self.port,
            "room": self.room.map(|(own, name)| [hex(own), hex(name)]), "phones": all});
        // The one for everybody is not kept, so that an update can give another.
        if self.relay != RELAY {
            v["relay"] = self.relay.clone().into();
        }
        let kept = claude_link::secret::hide(v.to_string().as_bytes())
            .ok_or_else(|| std::io::Error::other("Windows could not encrypt it"))
            .and_then(|b| {
                file.parent().map_or(Ok(()), fs::create_dir_all)?;
                let new = file.with_extension("new");
                fs::write(&new, b).and_then(|()| fs::rename(&new, &file))
            });
        self.problem = kept.err().map(|e| format!("The phones could not be saved: {e}"));
    }

    /// What a phone did, for the owner to look up.
    pub fn log(&self, name: &str, what: &str) {
        let Some(file) = self.folder.as_ref().map(|d| d.join("phones.log")) else { return };
        if fs::metadata(&file).is_ok_and(|m| m.len() > LOG) {
            let _ = fs::rename(&file, file.with_extension("old.log"));
        }
        let _ = file.parent().map(fs::create_dir_all);
        let what: String = what.chars().take(300).map(|c| if c.is_control() { ' ' } else { c }).collect();
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(f, "{} {name}: {what}", crate::timed::shown(now(), 0));
        }
    }

    fn wake(&self) -> impl Fn() + Send + Sync + 'static {
        let ctx = self.ctx.clone();
        move || ctx.request_repaint()
    }

    fn written(&self, places: &[IpAddr]) -> String {
        if let Some(place) = self.only_here {
            return format!("{place}:{}", self.port);
        }
        places.iter().map(|p| format!("{p}:{}", self.port)).collect::<Vec<_>>().join(",")
    }

    /// Where a phone finds this PC now: it may have got another address since it was added.
    pub fn address(&self) -> String {
        let Some((places, _, room)) = &self.open else { return String::new() };
        let near = Some(self.written(places)).filter(|a| !a.is_empty());
        near.into_iter().chain(room.as_ref().map(Room::address)).collect::<Vec<_>>().join(",")
    }

    /// Where this PC waits at the relay, if it shall.
    fn room(&mut self) -> Option<Room> {
        if !self.far || self.relay.is_empty() {
            return None;
        }
        if self.room.is_none() {
            self.room = Room::keys();
            self.keep();
        }
        self.room.map(|(own, name)| Room { relay: self.relay.clone(), own, name })
    }

    /// Listens as the owner has chosen.
    fn listen(&mut self) {
        if !self.on {
            if self.open.take().is_some() {
                self.all.iter_mut().for_each(|p| (p.line, p.there) = (None, false));
                self.pairs = None;
            }
            self.looked = None;
            return;
        }
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK) {
            self.looked = Some(Instant::now());
            let places = if self.only_here.is_some() {
                vec![Ipv4Addr::LOCALHOST.into()]
            } else {
                addresses(self.home, self.tailscale)
            };
            let room = self.room();
            if self.open.as_ref().is_none_or(|o| o.0 != places || o.2 != room) {
                let port = Port::open(&places, self.port);
                if let Some(room) = &room {
                    port.relay(room);
                }
                self.open = Some((places, port, room));
                // Those that are connected over the old one come again.
                self.all.iter_mut().for_each(|p| (p.line, p.there) = (None, false));
                self.pairs = None;
            }
        }
        let wake = self.wake();
        let wake = std::sync::Arc::new(wake);
        if let Some((_, port, _)) = &self.open {
            for p in self.all.iter_mut().filter(|p| p.line.is_none()) {
                let wake = wake.clone();
                p.line = Some(port.expect(PHONE, &p.peer, move || wake()));
            }
        }
    }

    pub fn start_pairing(&mut self) {
        self.pair_for(CODE);
    }

    fn pair_for(&mut self, time: Duration) {
        self.pairs = None;
        self.listen();
        let (address, wake) = (self.address(), self.wake());
        let Some((_, port, _)) = self.open.as_ref().filter(|o| !o.0.is_empty() || o.2.is_some()) else {
            self.problem = Some("This PC has no address in the networks that are chosen".into());
            return;
        };
        let Some((line, invitation, own)) = port.invite(PHONE, address, time, wake) else { return };
        self.problem = None;
        let code = invitation.written();
        self.pairs = Some(Pairs {
            line,
            qr: square(&code),
            code,
            own,
            until: Instant::now() + time,
            number: None,
            theirs: None,
            ours: false,
            afar: false,
            problem: None,
        });
    }

    #[cfg(test)]
    pub fn code(&self) -> Option<&str> {
        self.pairs.as_ref().map(|p| p.code.as_str())
    }

    #[cfg(test)]
    pub fn for_test(&mut self, port: u16) {
        (self.on, self.only_here, self.port) = (true, Some("127.0.0.1"), port);
    }

    #[cfg(test)]
    pub fn relay_for_test(&mut self, relay: &str) {
        (self.far, self.relay, self.looked) = (true, relay_at(relay).unwrap(), None);
    }

    #[cfg(test)]
    pub fn number(&self) -> Option<&str> {
        self.pairs.as_ref()?.number.as_ref().map(|n| n.0.as_str())
    }

    /// The owner says at the PC that both numbers are the same.
    pub fn same_number(&mut self) {
        self.pairs.iter_mut().filter(|p| p.number.is_some()).for_each(|p| p.ours = true);
        self.finish_pairing();
    }

    fn finish_pairing(&mut self) {
        let ready = |p: &&mut Pairs| p.ours && p.theirs.is_some() && p.number.is_some();
        if self.pairs.as_mut().filter(ready).is_none() {
            return;
        }
        let Some(Pairs { line, number: Some((_, peer)), theirs: Some(name), .. }) = self.pairs.take() else { return };
        line.say(json!({"t": "paired"}));
        let id = self.all.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.log(&name, "was added");
        self.all.push(Phone {
            id,
            name,
            peer,
            added: now(),
            seen: now(),
            line: None,
            there: false,
            view: View::default(),
        });
        self.keep();
        self.listen();
    }

    fn pair(&mut self) {
        let Some(p) = &mut self.pairs else { return };
        while let Some(news) = p.line.news() {
            match news {
                News::Number { number, theirs, secret } => {
                    let peer = Peer { hosts: true, address: String::new(), own: p.own, theirs, secret };
                    p.number = Some((number, peer));
                }
                // Only after the number: before it nobody can say anything.
                News::Heard(v) if v["t"] == "yes" => {
                    let name = v["name"].as_str().unwrap_or("Phone").chars().filter(|c| !c.is_control()).take(40);
                    p.theirs = Some(name.collect());
                }
                News::Failed(why) => p.problem = Some(why),
                // It went to the background, where its owner tells the number: it calls again as one that is known.
                News::Gone if p.theirs.is_some() || p.afar && p.number.is_some() => {}
                News::Gone => p.problem = Some("The phone has ended it. Make a new code.".into()),
                _ => {}
            }
        }
        if p.afar && p.until + AFAR < Instant::now() {
            self.pairs = None;
        }
        self.finish_pairing();
    }

    /// Everything that phones have asked for since the last time. To be called often.
    pub fn tick(&mut self) -> Vec<(u64, Value)> {
        let wishes: Vec<afar::Wish> = self.wishes.iter().flat_map(Receiver::try_iter).collect();
        for (wish, back) in wishes {
            let said = self.wished(&wish);
            let _ = back.try_send(said.map_or_else(|e| json!({"error": e}), |said| json!({"said": said})));
        }
        self.listen();
        self.pair();
        for (id, answer) in self.rx.try_iter() {
            if let Some(line) = self.all.iter().find(|p| p.id == id).and_then(|p| p.line.as_ref()) {
                line.say(answer);
            }
        }
        let (mut asked, mut met) = (Vec::new(), false);
        let address = self.address();
        for p in &mut self.all {
            let Some(line) = &p.line else { continue };
            while let Some(news) = line.news() {
                match news {
                    News::There => {
                        (p.there, p.view, p.seen, met) = (true, View::default(), now(), true);
                        line.say(json!({"t": "hello", "address": address}));
                    }
                    News::Gone => p.there = false,
                    News::Heard(v) => asked.push((p.id, v)),
                    _ => {}
                }
            }
        }
        if met {
            self.keep();
        }
        if self.on {
            self.ctx.request_repaint_after(if self.anybody() { Duration::from_secs(1) } else { LOOK });
        }
        asked
    }

    pub fn anybody(&self) -> bool {
        self.all.iter().any(|p| p.there)
    }

    pub fn name(&self, id: u64) -> String {
        self.all.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default()
    }

    /// `false`: it is not connected, or did not keep up.
    pub fn say(&self, id: u64, what: Value) -> bool {
        let line = self.all.iter().find(|p| p.id == id && p.there).and_then(|p| p.line.as_ref());
        line.is_some_and(|l| l.say(what))
    }

    /// The phones that may hear something now.
    pub fn due(&mut self) -> Vec<u64> {
        let mut due = Vec::new();
        for p in self.all.iter_mut().filter(|p| p.there) {
            match p.view.told.map(|t| t.elapsed()).filter(|t| *t < PAUSE) {
                Some(since) => self.ctx.request_repaint_after(PAUSE - since),
                None => due.push(p.id),
            }
        }
        due
    }

    pub fn view(&mut self, id: u64) -> Option<&mut View> {
        self.all.iter_mut().find(|p| p.id == id).map(|p| &mut p.view)
    }

    pub fn told(&mut self, id: u64) {
        self.view(id).into_iter().for_each(|v| v.told = Some(Instant::now()));
    }

    /// Its connection ends at once, and it does not come in again.
    pub fn remove(&mut self, id: u64) {
        self.log(&self.name(id), "was removed");
        self.all.retain(|p| p.id != id);
        self.keep();
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        let was = (self.on, self.home, self.tailscale, self.far);
        let text = "Your phone shows the conversations of this app, and you can write, answer and start chats there. It works while \
                    this app is open on this PC. While it is on, \"Phone\" is at the top. Off: nothing listens.";
        screen::switch(ui, &mut self.on, "Let my phone connect", text);
        if self.on {
            ui.checkbox(&mut self.home, "At home: the network this PC is in");
            ui.checkbox(&mut self.tailscale, "On the way: Tailscale, if both have it");
            ui.checkbox(&mut self.far, "From everywhere: over a relay, without Tailscale").on_hover_text(
                "A server that joins your phone with this PC. What they say is encrypted between them, the server can't read it. \
                 It does see the internet addresses of both, and when and how much they send.",
            );
            if self.far {
                self.relay_field(ui);
            }
        }
        if was != (self.on, self.home, self.tailscale, self.far) {
            self.looked = None;
            self.keep();
        }
        if let Some(why) = &self.problem {
            ui.label(RichText::new(why).color(theme::bad()));
        }
        if !self.on {
            return;
        }
        if let Some((places, port, room)) = &self.open {
            let text = match places.as_slice() {
                [] if !self.home && !self.tailscale => "Listens on no address of this PC".to_owned(),
                [] => "This PC has no address in these networks now".to_owned(),
                _ => format!("Listens on {}", self.written(places).replace(',', ", ")),
            };
            ui.label(RichText::new(text).small().color(theme::dim()));
            for (place, why) in port.problems() {
                ui.label(RichText::new(format!("{place}: {why}")).small().color(theme::warn()));
            }
            if room.is_some() {
                let (text, color) = match port.relay_problem() {
                    None => ("Waits for your phones at the relay".to_owned(), theme::dim()),
                    Some(why) => (format!("Relay: {why}"), theme::warn()),
                };
                ui.label(RichText::new(text).small().color(color));
            }
        }
        ui.add_space(6.0);
        let mut gone = None;
        for p in &self.all {
            ui.horizontal(|ui| {
                ui.label(&p.name);
                let (text, color) = match p.there {
                    true => ("connected".to_owned(), theme::good()),
                    false => (format!("last seen {}", crate::timed::shown(p.seen, now())), theme::dim()),
                };
                ui.label(RichText::new(text).small().color(color));
                if ui.small_button("Remove").on_hover_text("Ends its connection at once").clicked() {
                    gone = Some(p.id);
                }
            });
        }
        if let Some(id) = gone {
            self.remove(id);
        }
        let (mut stop, mut again, mut same) = (false, false, false);
        match &self.pairs {
            None => again = ui.button("Add a phone").clicked(),
            Some(p) => {
                stop = p.until <= Instant::now() && p.number.is_none();
                if let Some(why) = &p.problem {
                    ui.label(RichText::new(why).color(theme::warn()));
                } else if let Some((number, _)) = &p.number {
                    if p.afar {
                        ui.label("This phone is being added by a command on this PC, from afar");
                    }
                    ui.label("Is this number on the phone too?");
                    ui.label(RichText::new(number).heading().color(theme::accent()));
                    if p.ours {
                        ui.label(RichText::new("Now say so on the phone").color(theme::dim()));
                    } else {
                        same = ui.button("Yes, they are the same").clicked();
                    }
                } else {
                    ui.label("Scan this with the Claude HUD app on the phone. It counts once, for 5 minutes.");
                    if let Some((wide, dots)) = &p.qr {
                        draw_square(ui, *wide, dots);
                    }
                    if ui.button("Copy the code as text").clicked() {
                        ui.copy_text(p.code.clone());
                    }
                }
                ui.horizontal(|ui| {
                    stop |= ui.button("Cancel").clicked();
                    again = p.problem.is_some() && ui.button("New code").clicked();
                });
            }
        }
        if same {
            self.same_number();
        }
        if stop {
            self.pairs = None;
        }
        if again {
            self.start_pairing();
        }
    }
}

impl Phones {
    fn relay_field(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let label = ui.label("Address of the relay");
            let field = egui::TextEdit::singleline(&mut self.typed).hint_text("name.example.org").desired_width(260.0);
            if ui.add(field).labelled_by(label.id).lost_focus() {
                let typed = self.typed.trim();
                // Empty: the one for everybody again.
                let new = if typed.is_empty() { Some(RELAY.to_owned()) } else { relay_at(typed) };
                if let Some(new) = new {
                    self.typed.clone_from(&new);
                    if new != self.relay {
                        (self.relay, self.looked) = (new, None);
                        self.keep();
                    }
                }
            }
        });
        if self.typed.trim().is_empty() {
            ui.label(RichText::new("Write the address of a relay here").small().color(theme::warn()));
        } else if relay_at(&self.typed).is_none() {
            ui.label(RichText::new("This is no address: a name, or a name and :port").small().color(theme::warn()));
        }
    }
}

/// The address of a relay as it was written, with its port. It goes into a list with commas, with the room behind it.
fn relay_at(text: &str) -> Option<String> {
    let text = text.trim();
    let name = text.split_once(':').map_or(text, |t| t.0);
    let fits = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    match text.contains(':') {
        _ if !fits => None,
        true => port_of(text).map(|port| format!("{name}:{port}")).filter(|t| t == text),
        false => Some(format!("{name}:{RELAY_PORT}")),
    }
}

fn square(code: &str) -> Option<(usize, Vec<bool>)> {
    // Without the lines between it is shorter, and in capital letters and digits it takes less room.
    let made = qrcode::QrCode::with_error_correction_level(code.replace('-', ""), qrcode::EcLevel::L).ok()?;
    Some((made.width(), made.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()))
}

/// Dark on white, whatever the look: not every camera reads it the other way round.
fn draw_square(ui: &mut Ui, wide: usize, dots: &[bool]) {
    let dot = 5.0;
    let size = (wide + 8) as f32 * dot;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Code for the phone"));
    ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
    for (i, _) in dots.iter().enumerate().filter(|d| *d.1) {
        let at = rect.min + egui::vec2((i % wide + 4) as f32 * dot, (i / wide + 4) as f32 * dot);
        ui.painter().rect_filled(egui::Rect::from_min_size(at, egui::Vec2::splat(dot)), 0.0, Color32::BLACK);
    }
}

/// How the phone calls a color: it has its own look.
pub fn tone(c: Color32) -> &'static str {
    let all = [
        (theme::bad(), "bad"),
        (theme::warn(), "warn"),
        (theme::good(), "good"),
        (theme::accent(), "accent"),
        (theme::fill(), "fill"),
        (theme::dim(), "dim"),
    ];
    all.iter().find(|a| a.0 == c).map_or("text", |a| a.1)
}

/// Where files from phones go.
pub fn inbox(store: &Store) -> Option<PathBuf> {
    Some(store.0.as_ref()?.join("From phone"))
}

#[cfg(test)]
mod tests {
    use super::relay_at;

    #[test]
    fn an_address_of_a_relay_gets_its_port_and_nothing_else_fits() {
        assert_eq!(relay_at(" relay.example.org ").as_deref(), Some("relay.example.org:47831"));
        assert_eq!(relay_at("192.0.2.1:5000").as_deref(), Some("192.0.2.1:5000"));
        for wrong in ["", ":5000", "a:0", "a:x", "a:1:2", "a/b", "a,b", "https://a", "a b"] {
            assert_eq!(relay_at(wrong), None, "{wrong}");
        }
    }
}
