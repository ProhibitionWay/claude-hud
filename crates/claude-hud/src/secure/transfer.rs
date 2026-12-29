//! Brings the files of a message or a result from one PC to the other, in small pieces between the messages. Before it goes a file is
//! copied to a folder of the app, and only that copy is looked through and sent, so what is sent is what was checked. The other side asks
//! for each piece, and looks through the whole file again before it gets its name. Nothing is unpacked, and nothing opened by itself.

use super::{
    deal::{DAY, Deal, Gift, Key},
    files::{self, Checked},
};
use claude_link::gone;
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::SystemTime,
};

/// Of one piece, in bytes. Both ends have to have the same. As text it still fits into one message of the line.
pub const PIECE: u64 = 96 * 1024;
/// So many are asked for ahead. Few, so that messages still get through quickly.
const AHEAD: u64 = 4;

/// Files the owner is about to send.
#[derive(Default)]
pub struct Pack {
    /// Whose result they belong to. `None`: the message that is being written.
    pub of: Option<Key>,
    /// Where the copies are.
    folder: PathBuf,
    pub files: Vec<(Gift, Option<&'static str>)>,
    /// So many are being copied and looked through.
    pub at_work: usize,
    /// What can't go, and why.
    pub refused: Vec<String>,
}

enum Load {
    Coming,
    Checking,
    Failed(String),
}

/// A file on its way here.
struct Coming {
    key: Key,
    file: usize,
    gift: Gift,
    to: PathBuf,
    out: Option<File>,
    /// So much is here, and so much was asked for.
    got: u64,
    asked: u64,
    load: Load,
}

/// How a file is doing, for the page.
#[derive(Debug, PartialEq)]
pub enum Now<'a> {
    /// Nobody has asked for it.
    Waits,
    /// So much of it is here, from 0 to 1.
    Comes(f32),
    Failed(&'a str),
}

enum Msg {
    Packed(PathBuf, String, Result<Checked, String>),
    Here(Key, usize, Result<(), String>),
    View(Result<PathBuf, String>),
}

pub struct Transfer {
    root: PathBuf,
    /// Where tasks of the other person run that are in no project of the owner. What Claude makes there goes too.
    pub rooms: Vec<PathBuf>,
    /// Since when each of the folders here is there, by its path from the folder of the app.
    pub since: BTreeMap<String, u64>,
    pub packs: Vec<Pack>,
    /// Copies the owner wants to look at, ready to be opened.
    pub views: Vec<Result<PathBuf, String>>,
    coming: Vec<Coming>,
    wake: Arc<dyn Fn() + Send + Sync>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// Until it is whole and checked it has an ending no file that may go has.
const HALF: &str = ".part";
/// What begins like this is on its way out, and is only still there until it is overwritten.
const GONE: &str = "gone ";
/// One at a time overwrites what is to go.
static WIPES: Mutex<()> = Mutex::new(());

impl Transfer {
    pub fn new(root: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Transfer {
        let (tx, rx) = channel();
        Transfer {
            root,
            rooms: Vec::new(),
            since: BTreeMap::new(),
            packs: Vec::new(),
            views: Vec::new(),
            coming: Vec::new(),
            wake: Arc::new(wake),
            tx,
            rx,
        }
    }

    /// Where the files of this message or result are: the copies that go, or what came.
    pub fn folder(&self, d: &Deal) -> PathBuf {
        self.place(d.key, d.sends())
    }

    fn place(&self, (mine, id): Key, sends: bool) -> PathBuf {
        let what = if mine == sends { "message" } else { "result" };
        self.root.join(format!("{} {what} {id}", if sends { "sent" } else { "received" }))
    }

    /// Where Claude puts what it makes for a task.
    pub fn made(&self, mark: u64) -> PathBuf {
        self.root.join(format!("made {mark}"))
    }

    /// Takes a file or a folder away at once. That it is overwritten and deleted takes longer. False: a program has some of it open.
    fn away(&self, path: &Path) -> bool {
        let is_gone = self.put_away(path);
        self.wipe();
        is_gone
    }

    fn put_away(&self, path: &Path) -> bool {
        let Ok(about) = fs::symlink_metadata(path) else { return true };
        let to = self.root.join(format!("{GONE}{}", super::any()));
        if fs::create_dir_all(&self.root).and_then(|()| fs::rename(path, to)).is_ok() {
            return true;
        }
        // All of it that can go, goes.
        if about.is_dir() {
            for one in fs::read_dir(path).into_iter().flatten().flatten() {
                self.put_away(&one.path());
            }
        }
        fs::remove_dir(path).is_ok()
    }

    fn wipe(&self) {
        let root = self.root.clone();
        thread::spawn(move || {
            let _one = WIPES.lock();
            for one in fs::read_dir(root).into_iter().flatten().flatten() {
                if one.file_name().to_string_lossy().starts_with(GONE) {
                    // What can't go now is tried again with the next look round.
                    let _ = gone::wipe(&one.path());
                }
            }
        });
    }

    /// All files of this message or result go, here and on their way.
    pub fn forget(&mut self, key: Key) {
        self.coming.retain(|c| c.key != key);
        self.take_out(Some(key), None);
        self.put_away(&self.place(key, true));
        self.away(&self.place(key, false));
    }

    /// The same for what Claude made for a task.
    pub fn forget_made(&self, mark: u64) {
        self.away(&self.made(mark));
    }

    /// Goes through all folders here: what is a day old goes. `owned`: when the time of those that belong to something began, and
    /// whether Claude is still at work in it. For the others it began when they were first seen without that. Whether something is
    /// new here, and when to look again.
    pub fn sweep(&mut self, now: u64, owned: &HashMap<PathBuf, (u64, bool)>) -> (bool, Option<u64>) {
        let (mut since, mut next, mut left) = (BTreeMap::new(), None, false);
        let home = self.root.parent().unwrap_or(&self.root).to_path_buf();
        for dir in std::iter::once(self.root.clone()).chain(self.rooms.clone()) {
            for one in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let (path, name) = (one.path(), one.file_name());
                if dir == self.root && name.to_string_lossy().starts_with(GONE) {
                    left = true;
                    continue;
                }
                // The settings of a project.
                if dir != self.root && name.to_string_lossy().starts_with(".claude") {
                    continue;
                }
                let id = path.strip_prefix(&home).unwrap_or(&path).to_string_lossy().into_owned();
                let known = || (self.since.get(&id).copied().unwrap_or(now), false);
                let (at, at_work) = owned.get(&path).copied().unwrap_or_else(known);
                let at = at.min(now);
                if !at_work && at + DAY <= now {
                    self.coming.retain(|c| c.to.parent() != Some(&path));
                    self.packs.retain(|p| p.folder != path);
                    left = true;
                    if self.put_away(&path) {
                        continue;
                    }
                } else if !at_work {
                    next = Some(next.unwrap_or(u64::MAX).min(at + DAY));
                }
                since.insert(id, at);
            }
        }
        if left {
            self.wipe();
        }
        let new = since != self.since;
        self.since = since;
        (new, next)
    }

    /// When the files that are about to go are deleted here, sent or not.
    pub fn pack_ends(&self, of: Option<Key>) -> u64 {
        let home = self.root.parent().unwrap_or(&self.root);
        let folder = self.pack(of).and_then(|p| p.folder.strip_prefix(home).ok());
        let since = folder.and_then(|f| self.since.get(&*f.to_string_lossy()));
        since.copied().unwrap_or_else(crate::timed::now) + DAY
    }

    /// Copies that nothing needs any more. What came, and what Claude made, stays until its day is over.
    pub fn tidy<'a>(&mut self, deals: impl Iterator<Item = &'a Deal>) {
        let needed: Vec<_> = deals.filter(|d| d.sends() && !d.files.is_empty()).map(|d| self.folder(d)).collect();
        for folder in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let (name, path) = (folder.file_name(), folder.path());
            let name = name.to_string_lossy();
            let copies = name.starts_with("sent ") || name.starts_with("to send ") || name.starts_with("to view ");
            if copies && !needed.contains(&path) && folder.file_type().is_ok_and(|t| t.is_dir()) {
                self.put_away(&path);
            }
        }
        self.wipe();
        self.packs.clear();
    }

    pub fn pack(&self, of: Option<Key>) -> Option<&Pack> {
        self.packs.iter().find(|p| p.of == of)
    }

    /// The files that go with it, if all are ready.
    pub fn ready(&self, of: Option<Key>) -> Result<Vec<Gift>, String> {
        let Some(p) = self.pack(of) else { return Ok(Vec::new()) };
        if p.at_work > 0 {
            return Err("The files are still being checked".into());
        }
        if p.files.is_empty() {
            return Ok(Vec::new());
        }
        files::set(p.files.iter().map(|f| (f.0.name.as_str(), f.0.size)))?;
        Ok(p.files.iter().map(|f| f.0.clone()).collect())
    }

    /// Copies these and looks through the copies. `find`: what must not leave.
    pub fn add(
        &mut self,
        of: Option<Key>,
        paths: Vec<PathBuf>,
        find: impl Fn(&str) -> Option<String> + Send + 'static,
    ) {
        if paths.is_empty() {
            return;
        }
        let at = self.packs.iter().position(|p| p.of == of).unwrap_or_else(|| {
            let folder = self.root.join(format!("to send {}", super::any()));
            self.packs.push(Pack { of, folder, ..Pack::default() });
            self.packs.len() - 1
        });
        let p = &mut self.packs[at];
        p.refused.clear();
        let mut take = Vec::new();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let twice = p.files.iter().any(|f| f.0.name.eq_ignore_ascii_case(&name));
            if let Err(why) = files::name(&name) {
                p.refused.push(format!("{}: {why}", super::clean(&name).0));
            } else if twice {
                p.refused.push(format!("{name}: it is there already"));
            } else if p.files.len() + take.len() >= files::FILES {
                p.refused.push(format!("{name}: a set has at most {} files", files::FILES));
            } else {
                take.push((path, name));
            }
        }
        p.at_work += take.len();
        let (folder, tx, wake) = (p.folder.clone(), self.tx.clone(), self.wake.clone());
        thread::spawn(move || {
            for (path, name) in take {
                let to = folder.join(&name);
                let checked = copy(&path, &to).and_then(|()| files::check(&to, &name, &find));
                if checked.is_err() {
                    let _ = gone::wipe(&to);
                }
                let _ = tx.send(Msg::Packed(folder.clone(), name, checked));
                wake();
            }
        });
    }

    /// The owner wants to look at one that is about to go. A program that has it open would hold it here, or change it after it was
    /// checked, so it gets a copy of its own.
    pub fn view(&self, of: Option<Key>, name: &str) {
        let Some(p) = self.pack(of).filter(|p| p.files.iter().any(|f| f.0.name == name)) else { return };
        let (from, to) = (p.folder.join(name), self.root.join(format!("to view {}", super::any())).join(name));
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        thread::spawn(move || {
            let _ = tx.send(Msg::View(copy(&from, &to).map(|()| to)));
            wake();
        });
    }

    /// Takes one out of the set, or all.
    pub fn take_out(&mut self, of: Option<Key>, name: Option<&str>) {
        let Some(at) = self.packs.iter().position(|p| p.of == of) else { return };
        match name {
            Some(name) => {
                let p = &mut self.packs[at];
                p.files.retain(|f| f.0.name != name);
                let file = p.folder.join(name);
                self.away(&file);
            }
            None => {
                let folder = self.packs.remove(at).folder;
                self.away(&folder);
            }
        }
    }

    /// The set leaves with this message or result. Only what the owner saw: `files` is what `ready` gave.
    pub fn send(&mut self, of: Option<Key>, key: Key, files: &[Gift]) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        if self.ready(of)? != files {
            return Err("The files have changed meanwhile".into());
        }
        let at = self.packs.iter().position(|p| p.of == of).ok_or("The files are gone")?;
        let to = self.place(key, true);
        // Only copies of the practice, whose numbers begin again each time.
        self.away(&to);
        fs::rename(&self.packs[at].folder, to).map_err(|e| format!("The files could not be put aside: {e}"))?;
        self.packs.remove(at);
        Ok(())
    }

    /// One piece for the other side. `None`: it is not there any more.
    pub fn piece(&self, d: &Deal, file: usize, from: u64) -> Option<Vec<u8>> {
        let gift = d.files.get(file).filter(|g| d.sends() && from < g.size)?;
        let mut open = File::open(self.folder(d).join(&gift.name)).ok()?;
        let mut piece = vec![0; (gift.size - from).min(PIECE) as usize];
        open.seek(SeekFrom::Start(from)).and_then(|_| open.read_exact(&mut piece)).ok()?;
        Some(piece)
    }

    /// The other side has it: the copy is of no use any more.
    pub fn has_it(&self, d: &Deal, file: usize) {
        if let Some(gift) = d.files.get(file).filter(|_| d.sends()) {
            self.away(&self.folder(d).join(&gift.name));
            // Only once it is empty.
            let _ = fs::remove_dir(self.folder(d));
        }
    }

    /// The files of this one are to come, but for those that are here.
    pub fn fetch(&mut self, d: &Deal) {
        if d.sends() {
            return;
        }
        for (file, gift) in d.files.iter().enumerate().filter(|(i, _)| !d.has(*i)) {
            self.coming.retain(|c| (c.key, c.file) != (d.key, file) || !matches!(c.load, Load::Failed(_)));
            if self.coming.iter().any(|c| (c.key, c.file) == (d.key, file)) {
                continue;
            }
            let to = self.folder(d).join(&gift.name);
            let mut one =
                Coming { key: d.key, file, gift: gift.clone(), to, out: None, got: 0, asked: 0, load: Load::Coming };
            match one.open() {
                Ok(()) => {}
                Err(e) => one.load = Load::Failed(format!("It can't be saved: {e}")),
            }
            self.coming.push(one);
        }
        self.look();
    }

    /// What came before a restart may be whole already.
    fn look(&mut self) {
        for c in self.coming.iter_mut().filter(|c| matches!(c.load, Load::Coming) && c.got == c.gift.size) {
            (c.load, c.out) = (Load::Checking, None);
            let (key, file, gift, to) = (c.key, c.file, c.gift.clone(), c.to.clone());
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            thread::spawn(move || {
                let _ = tx.send(Msg::Here(key, file, finish(&gift, &to)));
                wake();
            });
        }
    }

    /// The pieces to ask for now: of one file after the other.
    pub fn wants(&mut self) -> Vec<(Key, usize, u64)> {
        let mut all = Vec::new();
        if let Some(c) = self.coming.iter_mut().find(|c| matches!(c.load, Load::Coming)) {
            while c.asked < c.gift.size.min(c.got + AHEAD * PIECE) {
                all.push((c.key, c.file, c.asked));
                c.asked = (c.asked + PIECE).min(c.gift.size);
            }
        }
        all
    }

    /// A piece came, or the word that there is none. What nobody asked for is thrown away.
    pub fn came(&mut self, key: Key, file: usize, from: u64, piece: Option<&[u8]>) {
        let here = |c: &&mut Coming| (c.key, c.file) == (key, file) && matches!(c.load, Load::Coming);
        let Some(c) = self.coming.iter_mut().find(here).filter(|c| c.got == from && from < c.asked) else { return };
        let Some(piece) = piece else {
            (c.load, c.out) = (Load::Failed("It is not there any more on the other PC".into()), None);
            return;
        };
        if piece.len() as u64 != (c.gift.size - from).min(PIECE) {
            (c.load, c.out) = (Load::Failed("It came damaged".into()), None);
            return;
        }
        match c.out.as_mut().ok_or(io::ErrorKind::NotFound.into()).and_then(|out| out.write_all(piece)) {
            Ok(()) => c.got += piece.len() as u64,
            Err(e) => (c.load, c.out) = (Load::Failed(format!("It can't be saved: {e}")), None),
        }
        self.look();
    }

    /// The connection is a new one: what was asked for and did not come has to be asked for again.
    pub fn again(&mut self) {
        self.coming.iter_mut().for_each(|c| c.asked = c.got);
    }

    /// Nothing comes any more. What is whole and checked stays.
    pub fn end(&mut self) {
        for c in std::mem::take(&mut self.coming) {
            drop(c.out);
            if !matches!(c.load, Load::Checking) {
                self.away(&half(&c.to));
            }
        }
    }

    /// What the threads have done. Gives the files that are here now.
    pub fn tick(&mut self) -> Vec<(Key, usize)> {
        let mut here = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Packed(folder, name, checked) => {
                    let Some(p) = self.packs.iter_mut().find(|p| p.folder == folder) else {
                        // It was taken away meanwhile.
                        self.away(&folder);
                        continue;
                    };
                    p.at_work -= 1;
                    match checked {
                        Ok(c) => p.files.push((Gift { name, size: c.size, hash: c.hash }, c.warning)),
                        Err(why) => p.refused.push(format!("{name}: {why}")),
                    }
                }
                Msg::View(copy) => self.views.push(copy),
                Msg::Here(key, file, result) => {
                    let Some(at) = self.coming.iter().position(|c| (c.key, c.file) == (key, file)) else { continue };
                    match result {
                        Ok(()) => {
                            self.coming.remove(at);
                            here.push((key, file));
                        }
                        Err(why) => self.coming[at].load = Load::Failed(why),
                    }
                }
            }
        }
        here
    }

    pub fn now(&self, key: Key, file: usize) -> Now<'_> {
        match self.coming.iter().find(|c| (c.key, c.file) == (key, file)) {
            None => Now::Waits,
            Some(Coming { load: Load::Failed(why), .. }) => Now::Failed(why),
            Some(c) => Now::Comes(c.got as f32 / c.gift.size as f32),
        }
    }

    /// What Claude has made for a task since then, straight in its folder. A file that was copied there keeps its old time, so it
    /// is told apart. One that was saved anew on purpose is not.
    pub fn made_since(&self, mark: u64, since: SystemTime) -> (Vec<PathBuf>, Vec<String>) {
        let (mut new, mut old) = (Vec::new(), Vec::new());
        for one in fs::read_dir(self.made(mark)).into_iter().flatten().flatten() {
            let name = one.file_name().to_string_lossy().into_owned();
            // Of the file itself, so a link is none.
            match one.metadata() {
                Ok(m) if m.is_file() && m.modified().is_ok_and(|t| t >= since) => new.push(one.path()),
                Ok(m) if m.is_file() => old.push(format!("{name}: it was on this PC before the request")),
                _ => old.push(format!("{name}: only files go, no folders and no links")),
            }
        }
        new.sort();
        old.sort();
        (new, old)
    }

    /// Says on the page of this set what was left out.
    pub fn refuse(&mut self, of: Option<Key>, why: Vec<String>) {
        if why.is_empty() {
            return;
        }
        match self.packs.iter_mut().find(|p| p.of == of) {
            Some(p) => p.refused.extend(why),
            None => {
                let folder = self.root.join(format!("to send {}", super::any()));
                self.packs.push(Pack { of, folder, refused: why, ..Pack::default() });
            }
        }
    }
}

fn half(to: &Path) -> PathBuf {
    let mut half = to.as_os_str().to_owned();
    half.push(HALF);
    half.into()
}

impl Coming {
    /// Goes on where it stopped before a restart.
    fn open(&mut self) -> io::Result<()> {
        fs::create_dir_all(self.to.parent().unwrap_or(Path::new("")))?;
        let mut out = OpenOptions::new().create(true).append(true).open(half(&self.to))?;
        self.got = out.metadata()?.len();
        if self.got > self.gift.size {
            out.set_len(0)?;
            self.got = 0;
        }
        out.seek(SeekFrom::End(0))?;
        (self.asked, self.out) = (self.got, Some(out));
        Ok(())
    }
}

/// Only what is in the file: nothing that Windows keeps beside it.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let about = fs::symlink_metadata(from).map_err(|e| format!("it can't be read: {e}"))?;
    if !about.is_file() {
        return Err("only files go, no folders and no links".into());
    }
    if about.len() > files::BYTES {
        return Err(format!("it is larger than {} MB", files::BYTES >> 20));
    }
    let copy = || -> io::Result<()> {
        fs::create_dir_all(to.parent().unwrap_or(Path::new("")))?;
        io::copy(&mut File::open(from)?.take(files::BYTES + 1), &mut File::create(to)?).map(|_| ())
    };
    copy().map_err(|e| format!("it can't be copied: {e}"))
}

/// The same look as before it left, and it has to be the very file that was promised.
fn finish(gift: &Gift, to: &Path) -> Result<(), String> {
    let half = half(to);
    let checked = files::check(&half, &gift.name, &|_| None);
    let checked = checked.and_then(|c| match c.hash == gift.hash && c.size == gift.size {
        true => Ok(()),
        false => Err("it is not the file that was promised".into()),
    });
    if let Err(why) = checked {
        let _ = gone::wipe(&half);
        return Err(format!("It was thrown away: {why}"));
    }
    fs::rename(&half, to).map_err(|e| format!("It can't be saved: {e}"))?;
    // As a browser does: Windows and other programs then know that it came from elsewhere.
    let mut mark = to.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{super::deal::Deals, super::files::tests::PNG, *};
    use std::time::{Duration, Instant};

    fn wait(t: &mut Transfer, so: impl Fn(&Transfer) -> bool) -> Vec<(Key, usize)> {
        let (end, mut here) = (Instant::now() + Duration::from_secs(30), Vec::new());
        while !so(t) {
            assert!(Instant::now() < end);
            here.extend(t.tick());
            thread::sleep(Duration::from_millis(2));
        }
        here
    }

    /// Two PCs with a folder each, and one with a set that is ready.
    fn two(files: &[(&str, &[u8])]) -> (tempfile::TempDir, Transfer, Transfer) {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, b) = (Transfer::new(dir.path().join("a"), || {}), Transfer::new(dir.path().join("b"), || {}));
        let paths = files.iter().map(|(name, bytes)| {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        });
        a.add(None, paths.collect(), |text| text.contains("kiwi").then(|| "a word".into()));
        assert!(a.ready(None).is_err(), "still at work");
        wait(&mut a, |t| t.packs[0].at_work == 0);
        (dir, a, b)
    }

    /// The set as a message, at both ends.
    fn said(a: &mut Transfer) -> (Deals, Deals) {
        let files = a.ready(None).unwrap();
        let (mut one, mut other) = (Deals::default(), Deals::default());
        a.send(None, (true, 1), &files).unwrap();
        other.take(one.say("look", files).unwrap()).unwrap();
        (one, other)
    }

    /// Hands over all pieces that are asked for.
    fn bring(a: &Transfer, b: &mut Transfer, d: &Deal) {
        loop {
            let wants = b.wants();
            if wants.is_empty() {
                return;
            }
            assert!(wants.len() as u64 <= AHEAD);
            wants.into_iter().for_each(|(key, file, from)| b.came(key, file, from, a.piece(d, file, from).as_deref()));
        }
    }

    #[test]
    fn a_set_arrives_whole_and_the_copies_go() {
        let large = [PNG, &vec![7; PIECE as usize * 9 + 5]].concat();
        let (_dir, mut a, mut b) =
            two(&[("a.png", &large), ("b.txt", b"hello"), ("c.txt", b"my kiwi"), ("d.exe", b"MZ")]);
        assert_eq!(a.packs[0].refused.len(), 2, "{:?}", a.packs[0].refused);
        let (mut one, other) = said(&mut a);
        assert!(a.packs.is_empty());
        let (sent, got) = (a.folder(&one.all[0]), b.folder(&other.all[0]));
        assert_eq!(b.now((false, 1), 0), Now::Waits);
        b.fetch(&other.all[0]);
        // Broken off in the middle, and the app is started again.
        for (key, file, from) in b.wants() {
            b.came(key, file, from, a.piece(&one.all[0], file, from).as_deref());
        }
        assert!(matches!(b.now((false, 1), 0), Now::Comes(x) if x > 0.3 && x < 0.6));
        let root = b.root.clone();
        drop(b);
        let mut b = Transfer::new(root, || {});
        b.fetch(&other.all[0]);
        assert_eq!(b.wants()[0].2, AHEAD * PIECE, "goes on where it was");
        b.again();
        bring(&a, &mut b, &one.all[0]);
        let mut here = wait(&mut b, |t| t.coming.is_empty());
        here.sort();
        assert_eq!(here, [((false, 1), 0), ((false, 1), 1)]);
        assert!(fs::read(got.join("a.png")).unwrap() == large && !got.join("a.png.part").exists());
        assert_eq!(fs::read(got.join("b.txt")).unwrap(), b"hello");
        assert!(fs::read_to_string(got.join("a.png:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        // The copies go once the other side has the files.
        assert!(sent.join("a.png").exists());
        for file in 0..2 {
            a.has_it(&one.all[0], file);
            one.arrived((true, 1), file);
        }
        assert!(!sent.exists());
        assert!(a.piece(&one.all[0], 0, 0).is_none());
    }

    #[test]
    fn only_what_was_promised_counts() {
        let (_dir, mut a, mut b) = two(&[("a.txt", b"hello")]);
        let (one, other) = said(&mut a);
        let (d, key) = (&other.all[0], (false, 1));
        // Nobody asked.
        b.came(key, 0, 0, Some(b"hello"));
        b.fetch(d);
        b.came(key, 0, 0, Some(b"hello"));
        assert_eq!(b.now(key, 0), Now::Comes(0.0));
        assert_eq!(b.wants(), [(key, 0, 0)]);
        // Other bytes, too many of them, none.
        b.came(key, 0, 0, Some(b"olleh"));
        wait(&mut b, |t| matches!(t.now(key, 0), Now::Failed(_)));
        for bad in [Some(&b"hello and more"[..]), Some(b""), None] {
            b.fetch(d);
            b.wants();
            b.came(key, 0, 0, bad);
            assert!(matches!(b.now(key, 0), Now::Failed(_)));
            assert!(b.wants().is_empty());
        }
        assert!(!b.folder(d).join("a.txt").exists());
        // It still works afterwards.
        b.fetch(d);
        bring(&a, &mut b, &one.all[0]);
        assert_eq!(wait(&mut b, |t| t.coming.is_empty()), [(key, 0)]);
        // Only from the list, and only from the side that sends.
        assert!(a.piece(&one.all[0], 1, 0).is_none() && a.piece(&one.all[0], 0, 5).is_none());
        assert!(b.piece(d, 0, 0).is_none());
    }

    #[test]
    fn what_the_owner_changed_does_not_leave() {
        let (_dir, mut a, _) = two(&[("a.png", PNG), ("b.png", PNG)]);
        let seen = a.ready(None).unwrap();
        a.take_out(None, Some("a.png"));
        assert!(a.send(None, (true, 1), &seen).is_err());
        assert_eq!(a.ready(None).unwrap().len(), 1);
        let folder = a.packs[0].folder.clone();
        assert!(folder.join("b.png").exists() && !folder.join("a.png").exists());
        a.take_out(None, None);
        assert!(!folder.exists() && a.ready(None).unwrap().is_empty());
        // The app starts again: copies nobody needs go, and what came stays.
        for name in ["to send 5", "sent message 5", "received message 5", "made 5"] {
            fs::create_dir_all(a.root.join(name)).unwrap();
        }
        a.tidy([].iter());
        let left = |name: &str| a.root.join(name).exists();
        assert!(!left("to send 5") && !left("sent message 5") && left("received message 5") && left("made 5"));
    }

    #[test]
    fn folders_go_a_day_after_their_time_began() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Transfer::new(dir.path().join("files"), || {});
        t.rooms = vec![dir.path().join("room")];
        let old = [
            "files/made 1",
            "files/made 2",
            "files/received message 3",
            "files/to view 4",
            "room/house",
            "room/.claude",
        ];
        for name in old {
            fs::create_dir_all(dir.path().join(name)).unwrap();
            fs::write(dir.path().join(name).join("a.txt"), "content").unwrap();
        }
        let left = || old.iter().filter(|n| dir.path().join(n).exists()).copied().collect::<Vec<_>>();
        let start = 1_000_000;
        // One belongs to a message that is older, and in one Claude is still at work.
        let owned = HashMap::from([
            (dir.path().join(old[2]), (start - 100, false)),
            (dir.path().join(old[1]), (start - 2 * DAY, true)),
        ]);
        assert_eq!(t.sweep(start, &owned), (true, Some(start - 100 + DAY)));
        assert_eq!(t.sweep(start + 60, &owned).0, false, "nothing new to be kept");
        assert_eq!(left().len(), 6);
        // That message is forgotten meanwhile: its time goes on, also after a restart.
        let since = t.since.clone();
        let mut t = Transfer { since, ..t };
        t.sweep(start - 100 + DAY, &HashMap::from([(dir.path().join(old[1]), (start - 2 * DAY, true))]));
        assert_eq!(left(), [old[0], old[1], old[3], old[4], old[5]]);
        // A program has one open: all else goes, and that with a later look.
        let open = {
            use std::os::windows::fs::OpenOptionsExt;
            OpenOptions::new().read(true).share_mode(1).open(dir.path().join(old[3]).join("a.txt")).unwrap()
        };
        fs::write(dir.path().join(old[3]).join("b.txt"), "content").unwrap();
        t.sweep(start + DAY, &HashMap::new());
        assert_eq!(left(), [old[3], old[5]]);
        assert!(!dir.path().join(old[3]).join("b.txt").exists());
        drop(open);
        t.sweep(start + DAY + 300, &HashMap::new());
        assert_eq!(left(), [old[5]]);
        // And nothing is left of them on the disk.
        let end = Instant::now() + Duration::from_secs(30);
        while fs::read_dir(&t.root).unwrap().count() > 0 {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(t.since.is_empty());
    }

    #[test]
    fn a_file_from_before_the_request_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let t = Transfer::new(dir.path().join("t"), || {});
        let old = dir.path().join("old.png");
        fs::write(&old, PNG).unwrap();
        let hour = Duration::from_secs(3600);
        File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - hour).unwrap();
        let since = SystemTime::now() - Duration::from_secs(5);
        fs::create_dir_all(t.made(1).join("folder")).unwrap();
        // As Windows copies: the time stays.
        fs::copy(&old, t.made(1).join("old.png")).unwrap();
        fs::write(t.made(1).join("new.png"), PNG).unwrap();
        let (new, left) = t.made_since(1, since);
        assert_eq!(new, [t.made(1).join("new.png")]);
        assert!(left.len() == 2 && left[1].contains("old.png: it was on this PC before"), "{left:?}");
        assert!(t.made_since(2, since).0.is_empty());
    }
}
