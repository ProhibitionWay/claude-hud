//! The setup of asset generation: gets ComfyUI and the models into one folder, and takes them away again. It starts only from the
//! button that names size and licenses, never by itself. All is downloaded by Windows' own `curl.exe` and unpacked by its `tar.exe`;
//! each file counts only once its SHA-256 is the one in our table. Stopped halfway, it goes on where it was.

use claude_link::Job;
use claude_media::assets::{File, LEFT, LIST, Package, Plan, SPARE, claim};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const ENGINE: &str = "ComfyUI";
const ARCHIVE: &str = "engine.7z";
const UNPACKING: &str = "engine.new";
const BUSY: &str = "Claude is making something with it right now. Try again when that is done.";
const NO_WINDOW: u32 = 0x0800_0000;
/// So long it waits for others who read what was just unpacked.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

/// One file to get.
#[derive(Debug, Clone)]
pub struct Item {
    pub name: String,
    pub url: String,
    /// Below the folder, with `/`.
    pub to: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct Order {
    pub root: PathBuf,
    pub version: String,
    pub engine: Item,
    pub files: Vec<Item>,
    /// By name, for the tools that Claude gets.
    pub models: Vec<String>,
    /// They run on the graphics card.
    pub card: bool,
    /// Room for all of it, the unpacked engine too.
    pub room: u64,
    /// What `curl` may talk to: `=https`; in the tests files and a server of their own.
    pub from: &'static str,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Now {
    #[default]
    Nothing,
    Works {
        what: String,
        done: u64,
        all: u64,
    },
    Stopped,
    Failed(String),
    Done,
}

/// Why it ended before it was done.
enum End {
    Stopped,
    Failed(String),
}

impl From<String> for End {
    fn from(why: String) -> End {
        End::Failed(why)
    }
}

#[derive(Default)]
pub struct Setup {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
}

impl Order {
    pub fn new(plan: &Plan, engine: &Package, root: PathBuf) -> Order {
        let mut files: Vec<Item> = plan.files().into_iter().map(item).collect();
        // The small ones first: a fault shows early.
        files.sort_by_key(|f| f.bytes);
        let engine = Item {
            name: format!("ComfyUI {}", engine.version),
            url: engine.url.into(),
            to: ARCHIVE.into(),
            bytes: engine.bytes,
            sha256: engine.sha256.into(),
        };
        let version = claude_media::assets::ENGINE_VERSION.to_owned();
        let models = plan.choices.iter().filter_map(|c| c.model).map(|m| m.name.to_owned()).collect();
        let card = plan.gpu.is_some();
        Order { root, version, engine, files, models, card, room: plan.bytes, from: "=https" }
    }
}

/// Into the folder of its kind, as ComfyUI wants it: `split_files/vae/ae.safetensors` to `models/vae/ae.safetensors`.
fn item(f: &'static File) -> Item {
    let path = f.path.strip_prefix("split_files/").unwrap_or(f.path);
    let to = if path.contains('/') { format!("models/{path}") } else { format!("models/checkpoints/{path}") };
    let url = format!("https://huggingface.co/Comfy-Org/{}/resolve/main/{}", f.repo, f.path);
    let name = path.rsplit('/').next().unwrap_or(path).to_owned();
    Item { name, url, to, bytes: f.bytes, sha256: f.sha256.into() }
}

/// Where it goes: beside the app's own files if that is the drive, else in a folder with a clear name.
pub fn folder(letter: char) -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let same = |d: &PathBuf| d.to_string_lossy().starts_with(letter);
    match local.filter(same) {
        Some(local) => local.join("claude-hud").join("assets"),
        None => PathBuf::from(format!("{letter}:\\Claude HUD assets")),
    }
}

fn read(root: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(root.join(LIST)).ok()?).ok()
}

fn finished(list: &Value) -> impl Iterator<Item = &str> {
    list["files"].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// Something of ours is there, finished or not.
pub fn is_there(root: &Path) -> bool {
    read(root).is_some()
}

/// All was finished once, and the engine is still there.
pub fn is_done(root: &Path) -> bool {
    read(root).is_some_and(|l| l["done"] == true) && has_engine(&root.join(ENGINE))
}

fn has_engine(at: &Path) -> bool {
    at.join("python_embeded/python.exe").is_file() && at.join("ComfyUI/main.py").is_file()
}

/// Written beside and then put in its place, so a power cut leaves the old one or the new one.
fn write(root: &Path, list: &Value) -> Result<(), String> {
    let new = root.join(format!("{LIST}.new"));
    let done = fs::write(&new, list.to_string()).and_then(|()| fs::rename(&new, root.join(LIST)));
    done.map_err(|e| format!("{}: {e}", root.display()))
}

impl Setup {
    fn state(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn now(&self) -> Now {
        self.state().clone()
    }

    pub fn works(&self) -> bool {
        matches!(*self.state(), Now::Works { .. })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn start(&self, order: Order, tell: impl Fn() + Send + 'static) {
        let what = "Looking at what is there".to_owned();
        {
            let mut now = self.state();
            if matches!(*now, Now::Works { .. }) {
                return;
            }
            *now = Now::Works { what, done: 0, all: 0 };
        }
        self.stop.store(false, Ordering::Relaxed);
        self.spawn(tell, move |work| work.all(&order).map(|()| Now::Done));
    }

    pub fn remove(&self, root: PathBuf, tell: impl Fn() + Send + 'static) {
        {
            let mut now = self.state();
            if matches!(*now, Now::Works { .. }) {
                return;
            }
            *now = Now::Works { what: "Removing".into(), done: 0, all: 0 };
        }
        self.spawn(tell, move |_| remove(&root).map(|()| Now::Nothing).map_err(End::Failed));
    }

    fn spawn(&self, tell: impl Fn() + Send + 'static, job: impl FnOnce(&Work) -> Result<Now, End> + Send + 'static) {
        let work = Work { now: self.now.clone(), stop: self.stop.clone(), tell: Box::new(tell) };
        thread::spawn(move || {
            let end = job(&work).unwrap_or_else(|e| match e {
                End::Stopped => Now::Stopped,
                End::Failed(why) => Now::Failed(why),
            });
            *work.now.lock().unwrap_or_else(PoisonError::into_inner) = end;
            (work.tell)();
        });
    }
}

struct Work {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
    tell: Box<dyn Fn() + Send>,
}

impl Work {
    fn say(&self, what: String, done: u64, all: u64) {
        let new = Now::Works { what, done, all };
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if *now != new {
            *now = new;
            drop(now);
            (self.tell)();
        }
    }

    fn go_on(&self) -> Result<(), End> {
        if self.stop.load(Ordering::Relaxed) { Err(End::Stopped) } else { Ok(()) }
    }

    fn all(&self, order: &Order) -> Result<(), End> {
        let root = &order.root;
        let failed = |e: std::io::Error| format!("{}: {e}", root.display());
        // A folder that is there and not ours stays as it is.
        let used = fs::read_dir(root).is_ok_and(|mut d| d.next().is_some());
        if used && !is_there(root) {
            return Err(format!("{} is there already and has other files in it.", root.display()).into());
        }
        fs::create_dir_all(root).map_err(failed)?;
        let mut list = read(root).unwrap_or_else(|| json!({"files": []}));
        list["done"] = false.into();
        write(root, &list)?;
        // Another window of the app may be at it.
        let _lock = lock(root)?;
        let _engine = claim(root).ok_or(BUSY.to_owned())?;

        let engine = list["engine"] == order.version.as_str() && has_engine(&root.join(ENGINE));
        let have: Vec<String> = finished(&list).map(str::to_owned).collect();
        let is_ready = |f: &Item| have.contains(&f.to) && size(&root.join(&f.to)) == Some(f.bytes);
        let all = order.engine.bytes + order.files.iter().map(|f| f.bytes).sum::<u64>();
        let mut done = if engine { order.engine.bytes } else { 0 };
        done += order.files.iter().filter(|f| is_ready(f)).map(|f| f.bytes).sum::<u64>();
        let begun: u64 = order.files.iter().filter(|f| !is_ready(f)).filter_map(|f| size(&part(root, f))).sum();
        let need = order.room.saturating_sub(done + begun);
        let free =
            free(root).ok_or_else(|| format!("{}: Windows does not say how much room there is.", root.display()))?;
        if free < need.saturating_add(SPARE) {
            let gb = |n: u64| n.div_ceil(1_000_000_000);
            let text = format!("It needs {} GB free on this drive, and there are {}.", gb(need + SPARE), gb(free));
            return Err(text.into());
        }

        if !engine {
            let file = root.join(ARCHIVE);
            if size(&file) != Some(order.engine.bytes) || !list["archive"].eq(&order.engine.sha256.as_str()) {
                self.get(order, &order.engine, done, all)?;
                list["archive"] = order.engine.sha256.as_str().into();
                write(root, &list)?;
            }
            self.say("Unpacking ComfyUI".into(), done + order.engine.bytes, all);
            self.unpack(root)?;
            list["engine"] = order.version.as_str().into();
            write(root, &list)?;
            let _ = fs::remove_file(&file);
            done += order.engine.bytes;
        }
        tell_engine(root)?;
        for f in &order.files {
            if is_ready(f) {
                continue;
            }
            self.get(order, f, done, all)?;
            if let Some(files) = list["files"].as_array_mut().filter(|a| !a.iter().any(|v| *v == f.to.as_str())) {
                files.push(f.to.as_str().into());
            }
            write(root, &list)?;
            done += f.bytes;
        }
        list["models"] = order.models.clone().into();
        list["card"] = order.card.into();
        list["done"] = true.into();
        write(root, &list)?;
        Ok(())
    }

    /// Downloads one file, checks it, and only then gives it its name.
    fn get(&self, order: &Order, f: &Item, before: u64, all: u64) -> Result<(), End> {
        let (to, part) = (order.root.join(&f.to), part(&order.root, f));
        let failed = |e: std::io::Error| format!("{}: {e}", f.name);
        fs::create_dir_all(to.parent().unwrap_or(&order.root)).map_err(failed)?;
        if size(&part).is_some_and(|n| n > f.bytes) {
            fs::remove_file(&part).map_err(failed)?;
        }
        if size(&part) != Some(f.bytes) {
            let mut c = Command::new(windows("curl.exe"));
            c.args(["--silent", "--show-error", "--fail", "--location", "--proto", order.from]);
            c.args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"]);
            c.args(["--retry", "5", "--retry-delay", "5", "--continue-at", "-", "--output"]).arg(&part);
            c.arg(&f.url);
            self.run(c, |work| {
                let here = size(&part).unwrap_or(0);
                work.say(format!("Downloading {}", f.name), before + here, all);
            })
            .map_err(|e| match e {
                End::Failed(why) => End::Failed(format!("{} could not be downloaded: {why}", f.name)),
                stopped => stopped,
            })?;
        }
        self.say(format!("Checking {}", f.name), before + f.bytes, all);
        if size(&part) != Some(f.bytes) || self.sum(&part)? != f.sha256 {
            let _ = fs::remove_file(&part);
            return Err(format!("{} is not the file it should be, so it was deleted.", f.name).into());
        }
        fs::rename(&part, &to).map_err(failed)?;
        Ok(())
    }

    fn sum(&self, file: &Path) -> Result<String, End> {
        let failed = |e: std::io::Error| format!("{}: {e}", file.display());
        let mut from = fs::File::open(file).map_err(failed)?;
        let (mut hash, mut buffer) = (Sha256::new(), vec![0_u8; 1 << 20]);
        loop {
            self.go_on()?;
            match from.read(&mut buffer).map_err(failed)? {
                0 => break,
                n => hash.update(&buffer[..n]),
            }
        }
        Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Beside its place first: half an engine must never look like a whole one.
    fn unpack(&self, root: &Path) -> Result<(), End> {
        let (new, to) = (root.join(UNPACKING), root.join(ENGINE));
        let failed = |e: std::io::Error| format!("ComfyUI could not be put in its place: {e}");
        clear(&new).map_err(failed)?;
        fs::create_dir_all(&new).map_err(failed)?;
        let mut c = Command::new(windows("tar.exe"));
        c.arg("-xf").arg(root.join(ARCHIVE)).arg("-C").arg(&new);
        if let Err(e) = self.run(c, |_| ()) {
            let _ = clear(&new);
            return Err(match e {
                End::Failed(why) => End::Failed(format!("ComfyUI could not be unpacked: {why}")),
                stopped => stopped,
            });
        }
        // All is in one folder of the archive.
        let inside = fs::read_dir(&new).map_err(failed)?.flatten().map(|d| d.path()).find(|p| has_engine(p));
        let Some(inside) = inside else {
            let _ = clear(&new);
            return Err("In the package of ComfyUI is not what it should have.".to_owned().into());
        };
        clear(&to).map_err(failed)?;
        self.put(&inside, &to, failed)?;
        clear(&new).map_err(failed)?;
        Ok(())
    }

    /// Windows does not move a folder while a program reads in it, as a virus scanner does with new files. So again for a while.
    fn put(&self, from: &Path, to: &Path, failed: impl Fn(std::io::Error) -> String) -> Result<(), End> {
        let end = Instant::now() + PATIENCE;
        loop {
            match fs::rename(from, to) {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && Instant::now() < end => self.go_on()?,
                done => return Ok(done.map_err(failed)?),
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    /// Until it ends or the owner stops it. It ends with the app at the latest.
    fn run(&self, mut c: Command, each: impl Fn(&Work)) -> Result<(), End> {
        c.creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        let _job = Job::around(&child).inspect_err(|_| drop(child.kill())).map_err(|e| e.to_string())?;
        let errors = child.stderr.take();
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = errors.map(|e| e.take(20_000).read_to_end(&mut text));
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        let status = loop {
            if self.go_on().is_err() {
                end(&mut child);
                return Err(End::Stopped);
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            each(self);
            thread::sleep(Duration::from_millis(200));
        };
        let text = errors.join().unwrap_or_default();
        if status.success() {
            Ok(())
        } else {
            Err(End::Failed(if text.is_empty() { status.to_string() } else { text }))
        }
    }
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn part(root: &Path, f: &Item) -> PathBuf {
    root.join(format!("{}.part", f.to))
}

fn size(file: &Path) -> Option<u64> {
    fs::metadata(file).ok().filter(fs::Metadata::is_file).map(|m| m.len())
}

fn free(root: &Path) -> Option<u64> {
    claude_media::assets::free_on(root)
}

fn clear(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Held while something is done there. Windows lets go of it when the app ends, however it does.
fn lock(root: &Path) -> Result<fs::File, String> {
    let open =
        fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(root.join("setup.lock"));
    open.map_err(|_| "Another window of Claude HUD is at it already.".to_owned())
}

/// A program that comes with Windows, and no other of that name.
fn windows(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join(name)
}

/// Tells ComfyUI where the models are: beside it, so another version of it does not need them again.
fn tell_engine(root: &Path) -> Result<(), String> {
    const KINDS: [&str; 8] = [
        "background_removal",
        "checkpoints",
        "clip_vision",
        "diffusion_models",
        "geometry_estimation",
        "loras",
        "text_encoders",
        "vae",
    ];
    let base = root.join("models").to_string_lossy().replace('\\', "/").replace('\'', "''");
    let mut text = format!("claude_hud:\n  base_path: '{base}'\n");
    for kind in KINDS {
        text += &format!("  {kind}: {kind}/\n");
    }
    let to = root.join(ENGINE).join("ComfyUI/extra_model_paths.yaml");
    fs::write(&to, text).map_err(|e| format!("{}: {e}", to.display()))
}

/// Only what the setup made, and only in a folder with its list. What somebody else put there stays, and so does the folder then.
fn remove(root: &Path) -> Result<(), String> {
    let list = read(root).ok_or_else(|| format!("{} was not made by the setup.", root.display()))?;
    drop(lock(root)?);
    drop(claim(root).ok_or(BUSY)?);
    let failed = |e: std::io::Error| format!("Not all could be removed: {e}");
    for name in [ENGINE, UNPACKING] {
        clear(&root.join(name)).map_err(failed)?;
    }
    let gone = |file: PathBuf| match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
        _ => Ok(()),
    };
    LEFT.iter().try_for_each(|f| gone(root.join(f)))?;
    for file in [ARCHIVE.to_owned(), format!("{ARCHIVE}.part"), "setup.lock".into(), format!("{LIST}.new")] {
        gone(root.join(file))?;
    }
    for file in finished(&list).filter(|f| Path::new(f).components().all(|c| matches!(c, Component::Normal(_)))) {
        gone(root.join(file))?;
    }
    // Those that were not finished, then the folders that are empty now.
    let models = root.join("models");
    for folder in fs::read_dir(&models).into_iter().flatten().flatten().map(|d| d.path()) {
        for file in fs::read_dir(&folder).into_iter().flatten().flatten().map(|d| d.path()) {
            if file.to_string_lossy().ends_with(".safetensors.part") {
                gone(file)?;
            }
        }
        let _ = fs::remove_dir(&folder);
    }
    let _ = fs::remove_dir(&models);
    gone(root.join(LIST))?;
    let _ = fs::remove_dir(root);
    Ok(())
}

#[cfg(test)]
mod tests;
