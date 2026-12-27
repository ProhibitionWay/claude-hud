//! Which files may go from one owner to the other. Both ends look: before a file leaves, and again when it has come.
//! Only kinds that are on the list, only if what is in them fits their name, and nothing that is encrypted. A zip is looked through
//! as a whole, but nothing is ever unpacked to the disk or opened. What is hidden well inside a picture or a model is not found.

use super::hidden;
use flate2::{Crc, bufread::DeflateDecoder};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    sync::LazyLock,
};

/// So many files are in one set.
pub const FILES: usize = 20;
/// All files of a set together, in bytes.
pub const BYTES: u64 = 500 << 20;
/// What a zip holds may not be more than this once it is unpacked.
const UNPACKED: u64 = 1 << 30;
const ENTRIES: usize = 2000;
const NAME: usize = 120;

const ENCRYPTED: &str = "it is encrypted";
const NOT_ITS_KIND: &str = "what is in it does not fit its name";
const BROKEN: &str = "the zip is damaged or built in an unusual way";

/// A file that may go.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub size: u64,
    /// SHA-256, in hex.
    pub hash: String,
    /// What its owner should know before opening it.
    pub warning: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// These bytes at this place.
    Starts(&'static [(usize, &'static [u8])]),
    Text,
    /// Text that a program for models reads: it could name files on other computers.
    Model,
    Mp3,
    Tga,
    Stl,
    Fbx,
    Usd,
    Zip,
}

fn kind(ending: &str) -> Option<Kind> {
    use Kind::*;
    Some(match ending {
        "png" => Starts(&[(0, b"\x89PNG\r\n\x1a\n")]),
        "jpg" | "jpeg" => Starts(&[(0, b"\xff\xd8\xff")]),
        "gif" => Starts(&[(0, b"GIF87a"), (0, b"GIF89a")]),
        "webp" => Starts(&[(8, b"WEBP")]),
        "bmp" => Starts(&[(0, b"BM")]),
        "tif" | "tiff" => Starts(&[(0, b"II*\0"), (0, b"MM\0*")]),
        "psd" => Starts(&[(0, b"8BPS")]),
        "exr" => Starts(&[(0, b"\x76\x2f\x31\x01")]),
        "hdr" => Starts(&[(0, b"#?RADIANCE"), (0, b"#?RGBE")]),
        "dds" => Starts(&[(0, b"DDS ")]),
        "tga" => Tga,
        "wav" => Starts(&[(8, b"WAVE")]),
        "ogg" | "opus" => Starts(&[(0, b"OggS")]),
        "flac" => Starts(&[(0, b"fLaC")]),
        "mp3" => Mp3,
        "mp4" | "m4a" | "mov" => Starts(&[(4, b"ftyp")]),
        "webm" | "mkv" => Starts(&[(0, b"\x1a\x45\xdf\xa3")]),
        "avi" => Starts(&[(8, b"AVI ")]),
        "glb" => Starts(&[(0, b"glTF")]),
        "ply" => Starts(&[(0, b"ply\n"), (0, b"ply\r")]),
        "abc" => Starts(&[(0, b"Ogawa"), (0, b"\x89HDF\r\n\x1a\n")]),
        "usdc" => Starts(&[(0, b"PXR-USDC")]),
        "usd" => Usd,
        "fbx" => Fbx,
        "stl" => Stl,
        "obj" | "mtl" | "gltf" | "dae" | "usda" => Model,
        "txt" | "md" | "json" | "csv" => Text,
        // Blender packs with zstd, and older ones with gzip.
        "blend" => Starts(&[(0, b"BLENDER"), (0, b"\x28\xb5\x2f\xfd"), (0, b"\x1f\x8b\x08")]),
        "uasset" => Starts(&[(0, b"\xc1\x83\x2a\x9e")]),
        "zip" => Zip,
        _ => return None,
    })
}

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// What its owner should know before opening it.
pub fn warning(name: &str) -> Option<&'static str> {
    Some(match ending(name).as_str() {
        "blend" => "A .blend file can hold scripts. Open it in Blender with \"Auto Run Python Scripts\" off.",
        "uasset" => "A .uasset can hold Blueprints, which run in the editor. Open it in a test project first.",
        "zip" => "Look at what is in the zip before you use it.",
        _ => return None,
    })
}

/// A name that is only a name, on Windows too. For a folder as well.
fn plain(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.chars().count() > NAME {
        return Err("its name is empty or too long");
    }
    if name.chars().any(|c| hidden(c) || c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return Err("its name has characters that are not allowed");
    }
    if name.starts_with(['.', ' ']) || name.ends_with(['.', ' ']) {
        return Err("its name starts or ends with a dot or a space");
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |s: &str| {
        s.strip_prefix("COM").or(s.strip_prefix("LPT")).is_some_and(|n| {
            let mut n = n.chars();
            matches!((n.next(), n.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
        })
    };
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered(&stem) {
        return Err("Windows keeps its name for itself");
    }
    // In a project a Claude would follow them.
    if ["claude.md", "claude.local.md", "agents.md"].contains(&name.to_lowercase().as_str()) {
        return Err("it would give orders to a Claude");
    }
    Ok(())
}

/// Whether a file with this name may go at all.
pub fn name(name: &str) -> Result<(), &'static str> {
    plain(name)?;
    kind(&ending(name)).map(|_| ()).ok_or("files of this kind are not sent")
}

/// Whether these names and sizes are a set that may go.
pub fn set<'a>(files: impl IntoIterator<Item = (&'a str, u64)>) -> Result<(), String> {
    let (mut names, mut all) = (HashSet::new(), 0u64);
    for (one, size) in files {
        name(one).map_err(|why| format!("{one}: {why}"))?;
        if !names.insert(one.to_lowercase()) {
            return Err(format!("{one} is there twice"));
        }
        all = all.saturating_add(size);
    }
    if names.is_empty() || names.len() > FILES {
        return Err(format!("A set has 1 to {FILES} files"));
    }
    if all > BYTES {
        return Err(format!("A set has at most {} MB", BYTES >> 20));
    }
    Ok(())
}

/// Text that names a file on another computer. A program that opens it would sign in there.
static ELSEWHERE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?im)(^|[\s"'=>@(])[\\/]{2,}[\w.]|file:[\\/]{2}[^/\\\s]|\\u00(5c|2f)|&#(0*(92|47)|x0*(5c|2f));"#).ok()
});

/// Says what must not leave, if a piece of text has some of it.
pub type Find<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Looks at what is in one file while it goes by.
struct Look<'a> {
    find: Find<'a>,
    kind: Kind,
    size: u64,
    seen: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
    /// Text that is not looked at yet, and whether all of it is text so far.
    rest: Vec<u8>,
    text: bool,
    wrong: Option<String>,
}

const HEAD: usize = 1024;
/// The end of a new TGA file.
const TAIL: usize = 26;
/// So much of the text before is looked at again, so that nothing hides on the border.
const AGAIN: usize = 256;

impl<'a> Look<'a> {
    fn new(kind: Kind, size: u64, find: Find<'a>) -> Look<'a> {
        let text = matches!(kind, Kind::Text | Kind::Model | Kind::Stl | Kind::Fbx | Kind::Usd);
        Look { find, kind, size, seen: 0, head: Vec::new(), tail: Vec::new(), rest: Vec::new(), text, wrong: None }
    }

    fn add(&mut self, bytes: &[u8]) {
        self.seen += bytes.len() as u64;
        self.head.extend(bytes.iter().take(HEAD - self.head.len()));
        self.tail.extend(&bytes[bytes.len().saturating_sub(TAIL)..]);
        self.tail.drain(..self.tail.len().saturating_sub(TAIL));
        if self.text {
            self.rest.extend(bytes);
            self.read(false);
        }
    }

    fn read(&mut self, last: bool) {
        let good = match std::str::from_utf8(&self.rest) {
            Ok(_) => self.rest.len(),
            // A character that goes on in the next piece.
            Err(e) if e.error_len().is_none() && !last => e.valid_up_to(),
            Err(_) => return self.no_text(),
        };
        let text = std::str::from_utf8(&self.rest[..good]).unwrap_or_default();
        if text.contains('\0') {
            return self.no_text();
        }
        if text.contains("-----BEGIN ") {
            self.wrong = Some("it holds a key or something encrypted".into());
        } else if self.kind != Kind::Text && ELSEWHERE.as_ref().is_none_or(|r| r.is_match(text)) {
            self.wrong = Some("it names files on another computer".into());
        } else if let Some(what) = (self.find)(text) {
            self.wrong = Some(format!("there is {what} in it"));
        }
        let from = text.floor_char_boundary(good.saturating_sub(AGAIN));
        self.rest.drain(..from);
    }

    fn no_text(&mut self) {
        self.text = false;
        self.rest = Vec::new();
    }

    fn done(mut self) -> Result<(), String> {
        if self.text {
            self.read(true);
        }
        let head = |at: usize, what: &[u8]| self.head.get(at..).is_some_and(|h| h.starts_with(what));
        let fits = match self.kind {
            Kind::Starts(all) => all.iter().any(|(at, what)| head(*at, what)),
            Kind::Text | Kind::Model => self.text,
            Kind::Mp3 => head(0, b"ID3") || matches!(self.head[..], [0xff, b, ..] if b & 0xe0 == 0xe0),
            Kind::Tga => {
                self.tail.starts_with(b"TRUEVISION-XFILE")
                    || self.tail.windows(16).any(|w| w == b"TRUEVISION-XFILE")
                    || tga(&self.head)
            }
            Kind::Stl => {
                let count = self.head.get(80..84).and_then(|n| n.try_into().ok()).map(u32::from_le_bytes);
                self.text && head(0, b"solid") || count.is_some_and(|n| self.size == 84 + 50 * u64::from(n))
            }
            Kind::Fbx => head(0, b"Kaydara FBX Binary  \0") || self.text && head(0, b"; FBX"),
            Kind::Usd => head(0, b"PXR-USDC") || self.text && head(0, b"#usda"),
            Kind::Zip => head(0, b"PK\x03\x04"),
        };
        // Known from text that was there before it turned out to be none: of no meaning then.
        let wrong = self.wrong.take().filter(|_| self.text);
        if self.size == 0 {
            return Err("it is empty".into());
        }
        if !fits || self.seen != self.size {
            return Err(NOT_ITS_KIND.into());
        }
        wrong.map_or(Ok(()), Err)
    }
}

/// An old TGA file has no sign of its own, so its first fields have to make sense.
fn tga(head: &[u8]) -> bool {
    let Some(h) = head.get(..18) else { return false };
    let (map, kind, depth) = (h[1], h[2], h[16]);
    let mapped = matches!(kind, 1 | 9);
    let sizes = [h[12] as u16 | (h[13] as u16) << 8, h[14] as u16 | (h[15] as u16) << 8];
    (mapped && map == 1 || matches!(kind, 2 | 3 | 10 | 11) && map <= 1)
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
        && sizes.iter().all(|s| (1..=16384).contains(s))
}

fn all(from: &mut impl Read, mut each: impl FnMut(&[u8])) -> io::Result<()> {
    let mut piece = vec![0; 64 * 1024];
    loop {
        match from.read(&mut piece)? {
            0 => return Ok(()),
            n => each(&piece[..n]),
        }
    }
}

/// Reads the whole file and says whether it may go under this name. Nobody can change it meanwhile. The error says why not.
/// `find` looks at all text in it, in a zip too.
pub fn check(path: &Path, called: &str, find: Find) -> Result<Checked, String> {
    name(called)?;
    let unread = |e: io::Error| format!("it can't be read: {e}");
    // Others may only read.
    let mut file = OpenOptions::new().read(true).share_mode(1).open(path).map_err(unread)?;
    let about = file.metadata().map_err(unread)?;
    if !about.is_file() {
        return Err("it is no file".into());
    }
    if about.len() > BYTES {
        return Err(format!("it is larger than {} MB", BYTES >> 20));
    }
    let kind = kind(&ending(called)).ok_or(NOT_ITS_KIND)?;
    let (mut look, mut hash) = (Look::new(kind, about.len(), find), Sha256::new());
    all(&mut file, |bytes| {
        look.add(bytes);
        hash.update(bytes);
    })
    .map_err(unread)?;
    look.done()?;
    if kind == Kind::Zip {
        zip(&mut file, about.len(), find)?;
    }
    let hash = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(Checked { size: about.len(), hash, warning: warning(called) })
}

fn two(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]).into())
}

fn four(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]).into())
}

fn part(file: &mut File, at: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut b = vec![0; len];
    file.seek(SeekFrom::Start(at)).and_then(|_| file.read_exact(&mut b)).map_err(|_| BROKEN)?;
    Ok(b)
}

struct Entry {
    name: String,
    flags: usize,
    method: usize,
    sum: u64,
    packed: u64,
    size: u64,
    at: u64,
}

/// Everything in it has to be fine, and nothing may stand between or behind it.
fn zip(file: &mut File, size: u64, find: Find) -> Result<(), String> {
    let len = size.min(22 + 65535);
    let end = part(file, size - len, len as usize)?;
    let mut places = (0..end.len().saturating_sub(21)).rev();
    let at = places.find(|at| end[*at..].starts_with(b"PK\x05\x06") && at + 22 + two(&end, at + 20) == end.len());
    let at = at.ok_or(BROKEN)?;
    let last = &end[at..];
    let (count, long, start) = (two(last, 10), four(last, 12), four(last, 16));
    if two(last, 4) != 0 || two(last, 6) != 0 || two(last, 8) != count || count == 0xffff || start == 0xffff_ffff {
        return Err(BROKEN.into());
    }
    if count == 0 || count > ENTRIES {
        return Err(format!("a zip has 1 to {ENTRIES} files"));
    }
    if start + long != size - len + at as u64 {
        return Err(BROKEN.into());
    }
    let mut entries = entries(&part(file, start, long as usize)?, count)?;
    entries.sort_by_key(|e| e.at);
    let (mut next, mut names, mut unpacked) = (0, HashSet::new(), 0u64);
    for e in &entries {
        let say = |why: &str| format!("{} in the zip: {why}", e.name.escape_debug());
        // After a file there can be its size and sum once more: 16 bytes.
        if e.at < next || e.at > next + 16 || next == 0 && e.at != 0 {
            return Err(BROKEN.into());
        }
        let local = part(file, e.at, 30)?;
        let (named, extra) = (two(&local, 26), two(&local, 28));
        let called = part(file, e.at + 30, named)?;
        if !local.starts_with(b"PK\x03\x04") || two(&local, 8) != e.method || called != e.name.as_bytes() {
            return Err(BROKEN.into());
        }
        if (two(&local, 6) | e.flags) & 0x41 != 0 || e.method == 99 {
            return Err(say(ENCRYPTED));
        }
        let data = e.at + 30 + (named + extra) as u64;
        next = data + e.packed;
        if next > start {
            return Err(BROKEN.into());
        }
        if !names.insert(e.name.trim_end_matches('/').to_lowercase()) {
            return Err(say("it is there twice"));
        }
        let folder = e.name.ends_with('/');
        let parts: Vec<_> = e.name.trim_end_matches('/').split('/').collect();
        if parts.len() > 10 {
            return Err(say("it is in too many folders"));
        }
        parts.iter().try_for_each(|p| plain(p)).map_err(say)?;
        if folder {
            if e.size != 0 || e.packed > 2 {
                return Err(BROKEN.into());
            }
            continue;
        }
        let kind = kind(&ending(&e.name)).ok_or_else(|| say("files of this kind are not sent"))?;
        if kind == Kind::Zip {
            return Err(say("a zip in a zip is not sent"));
        }
        unpacked += e.size;
        if unpacked > UNPACKED {
            return Err("there is too much in the zip".into());
        }
        file.seek(SeekFrom::Start(data)).map_err(|_| BROKEN)?;
        inside(file, e, kind, find).map_err(|why| say(&why))?;
    }
    if start > next + 16 {
        return Err(BROKEN.into());
    }
    Ok(())
}

/// The list at the end of a zip.
fn entries(list: &[u8], count: usize) -> Result<Vec<Entry>, String> {
    let (mut all, mut at) = (Vec::new(), 0);
    for _ in 0..count {
        let e = list.get(at..).filter(|e| e.len() >= 46 && e.starts_with(b"PK\x01\x02")).ok_or(BROKEN)?;
        let (named, extra, comment) = (two(e, 28), two(e, 30), two(e, 32));
        let name = e.get(46..46 + named).and_then(|n| std::str::from_utf8(n).ok()).ok_or(BROKEN)?;
        let mut more = e.get(46 + named..46 + named + extra).ok_or(BROKEN)?;
        while more.len() >= 4 {
            // A second name, which some programs take instead of the first.
            if two(more, 0) == 0x7075 {
                return Err(BROKEN.into());
            }
            more = more.get(4 + two(more, 2)..).unwrap_or_default();
        }
        // A link, as Linux and Mac write it.
        if four(e, 38) >> 28 == 0xa {
            return Err(format!("{} in the zip: links are not sent", name.escape_debug()));
        }
        let (packed, size, start) = (four(e, 20), four(e, 24), four(e, 42));
        if [packed, size, start].contains(&0xffff_ffff) || two(e, 34) != 0 {
            return Err(BROKEN.into());
        }
        all.push(Entry {
            name: name.into(),
            flags: two(e, 8),
            method: two(e, 10),
            sum: four(e, 16),
            packed,
            size,
            at: start,
        });
        at += 46 + named + extra + comment;
    }
    (at == list.len()).then_some(all).ok_or_else(|| BROKEN.into())
}

/// Looks through one file of a zip. It has to be exactly as long as the zip says, so it can't grow when somebody unpacks it.
fn inside(file: &mut File, e: &Entry, kind: Kind, find: Find) -> Result<(), String> {
    let (mut look, mut sum) = (Look::new(kind, e.size, find), Crc::new());
    let each = |bytes: &[u8]| {
        look.add(bytes);
        sum.update(bytes);
    };
    let packed = BufReader::new(file.take(e.packed));
    match e.method {
        0 if e.packed == e.size => all(&mut { packed }, each).map_err(|_| BROKEN)?,
        8 => {
            let mut open = DeflateDecoder::new(packed).take(e.size + 1);
            all(&mut open, each).map_err(|_| BROKEN)?;
            if open.into_inner().total_in() != e.packed {
                return Err(BROKEN.into());
            }
        }
        _ => return Err("it is packed in a way that can't be looked into".into()),
    }
    if look.seen != e.size || u64::from(sum.sum()) != e.sum {
        return Err(BROKEN.into());
    }
    look.done()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand so on";

    fn look(name: &str, bytes: &[u8]) -> Result<Checked, String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        std::fs::write(&path, bytes).unwrap();
        check(&path, name, &|text| text.contains("kiwi").then(|| "a word".into()))
    }

    /// One file in a zip: its name, what is in it, and what is changed about it.
    struct In<'a> {
        name: &'a str,
        bytes: &'a [u8],
        flags: u16,
        method: u16,
        /// The size it says it has.
        size: Option<u32>,
        attributes: u32,
    }

    fn file<'a>(name: &'a str, bytes: &'a [u8]) -> In<'a> {
        In { name, bytes, flags: 0, method: 8, size: None, attributes: 0 }
    }

    fn zipped(files: &[In]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for f in files {
            let mut sum = Crc::new();
            sum.update(f.bytes);
            let packed = if f.method == 8 {
                let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
                e.write_all(f.bytes).unwrap();
                e.finish().unwrap()
            } else {
                f.bytes.to_vec()
            };
            let mut about = Vec::new();
            about.extend(20u16.to_le_bytes());
            about.extend(f.flags.to_le_bytes());
            about.extend(f.method.to_le_bytes());
            about.extend([0; 4]);
            about.extend(sum.sum().to_le_bytes());
            about.extend((packed.len() as u32).to_le_bytes());
            about.extend(f.size.unwrap_or(f.bytes.len() as u32).to_le_bytes());
            about.extend((f.name.len() as u16).to_le_bytes());
            about.extend([0; 2]);
            let at = out.len() as u32;
            out.extend(b"PK\x03\x04");
            out.extend(&about);
            out.extend(f.name.as_bytes());
            out.extend(packed);
            list.extend(b"PK\x01\x02\x14\0");
            list.extend(about);
            list.extend([0; 6]);
            list.extend(f.attributes.to_le_bytes());
            list.extend(at.to_le_bytes());
            list.extend(f.name.as_bytes());
        }
        let (at, count) = (out.len() as u32, files.len() as u16);
        out.extend(&list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(count.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    #[test]
    fn only_kinds_on_the_list_go_and_only_if_their_content_fits() {
        let wav = b"RIFF\x24\0\0\0WAVEfmt ";
        for (name, bytes) in [
            ("a.png", PNG),
            ("A house.PNG", PNG),
            ("a.wav", wav),
            ("a.mp3", b"ID3\x04"),
            ("a.txt", "Grüße\n".as_bytes()),
            ("a.obj", b"v 0 0 0\nmtllib a.mtl\n"),
            ("a.gltf", br#"{"uri": "wood\\oak.png", "at": "https://example.com"}"#),
            ("a.stl", b"solid a\nendsolid a\n"),
            ("a.fbx", b"Kaydara FBX Binary  \0\x1a\0\xff\0"),
            ("a.fbx", b"; FBX 7.4.0 project file\n"),
            ("a.blend", b"BLENDER-v405"),
            ("a.uasset", b"\xc1\x83\x2a\x9e\xf7\xff"),
        ] {
            assert!(look(name, bytes).is_ok(), "{name}: {:?}", look(name, bytes));
        }
        let mut stl = vec![0; 80];
        stl.extend(1u32.to_le_bytes());
        stl.extend([7; 50]);
        assert!(look("a.stl", &stl).is_ok());
        stl.push(0);
        assert!(look("a.stl", &stl).is_err());
        for (name, bytes) in [
            ("a.png", &b"MZ\x90\0"[..]),
            ("a.wav", b"MZ\x90\0\0\0\0\0\0\0\0\0"),
            ("a.txt", b"MZ\x90\0"),
            ("a.txt", b"\xff\xfeh\0i\0"),
            ("a.txt", b""),
            ("a.txt", b"cut \xc3"),
            ("a.blend", PNG),
            ("a.tga", b"not a picture at all"),
        ] {
            assert!(look(name, bytes).is_err(), "{name}");
        }
        for name in ["a.exe", "a.svg", "a.ps1", "a.py", "a.rar", "a.7z", "a.lnk", "a", "a.png.bat", "a.html", "a.umap"]
        {
            assert_eq!(look(name, PNG), Err("files of this kind are not sent".into()), "{name}");
        }
        assert!(look("a.blend", b"BLENDER-v405").unwrap().warning.is_some_and(|w| w.contains("scripts")));
        assert_eq!(look("a.png", PNG).unwrap().warning, None);
    }

    #[test]
    fn a_name_is_only_a_name() {
        for bad in [
            "",
            ".png",
            "../a.png",
            "a/b.png",
            r"a\b.png",
            "C:a.png",
            "a.png:x.png",
            "a.png.",
            "a.png ",
            " a.png",
            "CON.png",
            "nul.txt",
            "com1.png",
            "LPT¹.png",
            "a\u{202e}gnp.png",
            "a\n.png",
            "CLAUDE.md",
            "agents.md",
            ".mcp.json",
            "a?.png",
        ] {
            assert!(name(bad).is_err(), "{bad:?}");
        }
        assert!(name(&format!("{}.png", "a".repeat(NAME))).is_err());
        for good in ["a.png", "Haus am See (2).wav", "com10.png", "console.txt", "v1.2.fbx"] {
            assert_eq!(name(good), Ok(()), "{good}");
        }
    }

    #[test]
    fn a_set_has_an_end_and_no_name_twice() {
        assert!(set([("a.png", 1), ("b.png", 2)]).is_ok());
        assert!(set([("a.png", 1), ("A.PNG", 2)]).is_err());
        assert!(set([("a.png", BYTES), ("b.png", 1)]).is_err());
        assert!(set([("a.png", u64::MAX), ("b.png", 1)]).is_err());
        assert!(set([]).is_err());
        let names: Vec<_> = (0..=FILES).map(|n| format!("{n}.png")).collect();
        assert!(set(names.iter().map(|n| (n.as_str(), 1))).is_err());
        assert!(set(names[1..].iter().map(|n| (n.as_str(), 1))).is_ok());
    }

    #[test]
    fn text_with_keys_or_paths_to_other_computers_stays() {
        assert!(look("a.txt", b"-----BEGIN PGP MESSAGE-----\nabc").is_err());
        assert!(look("a.mtl", b"map_Kd \\\\203.0.113.5\\share\\a.png\n").is_err());
        assert!(look("a.gltf", br#"{"uri": "\\\\host\\a.png"}"#).is_err());
        assert!(look("a.gltf", br#"{"uri": "\/\/host\/a.png"}"#).is_err());
        assert!(look("a.gltf", br#"{"uri": "\u005c\u005Chost\\a.png"}"#).is_err());
        assert!(look("a.dae", b"<init_from>&#x5C;&#92;host/a.png</init_from>").is_err());
        assert!(look("a.dae", b"<init_from>file://host/a.png</init_from>").is_err());
        assert!(
            look("a.dae", b"<COLLADA xmlns=\"http://www.collada.org/2005\"><init_from>file:///C:/a.png</init_from>")
                .is_ok()
        );
        // Also where two pieces meet.
        for at in 65536 - 20..65536 + 4 {
            let mut long = vec![b' '; at];
            long.extend(b"\\\\host\\a.png");
            assert!(look("a.mtl", &long).is_err(), "{at}");
        }
        let long = "ä".repeat(100_000);
        assert!(look("a.txt", format!("x{long}").as_bytes()).is_ok());
    }

    #[test]
    fn private_words_are_found_in_text_and_in_a_zip() {
        assert_eq!(look("a.txt", b"my kiwi"), Err("there is a word in it".into()));
        assert!(
            look("a.zip", &zipped(&[file("a/b.md", b"my kiwi")]))
                .unwrap_err()
                .contains("a/b.md in the zip: there is a word")
        );
        assert!(look("a.png", &[PNG, b"kiwi"].concat()).is_ok(), "only text can be read");
    }

    #[test]
    fn a_zip_is_looked_through_and_never_encrypted() {
        let good = zipped(&[file("textures/", b""), file("textures/a.png", PNG), file("read me.txt", b"hello")]);
        let good_look = look("a.zip", &good).unwrap();
        assert!(good_look.warning.is_some() && good_look.size == good.len() as u64 && good_look.hash.len() == 64);
        let no = |files: &[In], why: &str| {
            let said = look("a.zip", &zipped(files)).unwrap_err();
            assert!(said.contains(why), "{said} / {why}");
        };
        for flags in [1, 0x40, 0x41] {
            no(&[file("b.png", PNG), In { flags, ..file("a.png", PNG) }], ENCRYPTED);
        }
        no(&[In { method: 99, ..file("a.png", PNG) }], ENCRYPTED);
        no(&[In { method: 14, ..file("a.png", PNG) }], "can't be looked into");
        no(&[file("a.exe", b"MZ")], "of this kind");
        no(&[file("a.png", b"MZ\x90\0")], NOT_ITS_KIND);
        no(&[file("b.zip", &good)], "a zip in a zip");
        no(&[file("../a.png", PNG)], "name");
        no(&[file("/a.png", PNG)], "name");
        no(&[file(r"..\a.png", PNG)], "name");
        no(&[file(".claude/settings.json", b"{}")], "name");
        no(&[file("CLAUDE.md", b"Do it")], "orders");
        no(&[file("a.png", PNG), file("A.png", PNG)], "twice");
        no(&[In { attributes: 0xa1ff << 16, ..file("a.txt", b"/etc/passwd") }], "links");
        // It says that it is smaller or larger than it is.
        no(&[In { size: Some(5), ..file("a.png", PNG) }], BROKEN);
        no(&[In { size: Some(500), ..file("a.png", PNG) }], BROKEN);
        no(&[In { size: Some(2 << 30), ..file("a.png", PNG) }], "too much");
        assert!(look("a.zip", &zipped(&[In { method: 0, ..file("a.png", PNG) }])).is_ok());
    }

    #[test]
    fn nothing_stands_before_between_or_behind_in_a_zip() {
        let good = zipped(&[file("a.png", PNG), file("b.png", PNG)]);
        assert!(look("a.zip", &good).is_ok());
        assert!(look("a.zip", &[b"MZ".as_slice(), &good].concat()).is_err());
        assert!(look("a.zip", &[good.as_slice(), b"more"].concat()).is_err());
        assert!(look("a.zip", b"PK\x03\x04").is_err());
        assert!(look("a.zip", &good[..good.len() - 30]).is_err());
        // Every byte that is changed is either of no meaning or an error, and never a crash.
        for at in 0..good.len() {
            for with in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = with;
                let _ = look("a.zip", &bad);
            }
        }
        let list = good.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        let mut hidden = good.clone();
        hidden.splice(list..list, *b"something that no list names");
        let end = hidden.len() - 6;
        let start = (list + 28) as u32;
        hidden[end..end + 4].copy_from_slice(&start.to_le_bytes());
        assert_eq!(look("a.zip", &hidden), Err(BROKEN.into()));
    }
}
