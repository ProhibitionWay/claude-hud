//! The tools with which Claude makes assets in a project: one call each. They fill in a workflow, let ComfyUI run it, put the file into
//! the project and show Claude a small picture of it. Only there if the owner has set it up and switched it on for the project.

use super::{
    engine::{self, Engine, Watch},
    flows::{self, CUTS, Wish},
    mesh::Mesh,
    models::{Kind, MODELS, Model},
    patch::{Repair, repair},
    wave::Wave,
};
use crate::{Look, is_picture, look, picture};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use image::{DynamicImage, imageops::FilterType};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// In the folder of the setup: what is there, and which models were chosen.
pub const LIST: &str = "claude-hud-assets.json";
/// So long without work, then ComfyUI ends and gives the graphics card back.
const IDLE: Duration = Duration::from_secs(180);
/// The largest picture there is, by enlarging it.
const LARGEST: u32 = 4096;

pub(crate) const USE: &str = "This project may get assets made on this PC (free, offline): the `make_` tools, one call per asset, \
    into the folder where the project keeps such files. What the user asks for you make at once. If an asset is only missing, \
    suggest it in one line and wait for a yes. Describe what is to be seen or heard in English: subject, style, view, light, \
    background; keep the same style words for a set. Look at what comes back; if it is bad, change the words and try again, twice \
    at most (`replace`). The first one takes longest, as the models load; videos and 3D models take minutes.";

/// What there is to say about it, and a small picture with its type.
type Made = (String, Option<(Vec<u8>, &'static str)>);

pub struct Studio {
    root: PathBuf,
    project: PathBuf,
    card: bool,
    models: Vec<&'static Model>,
    engine: Arc<Mutex<Running>>,
}

#[derive(Default)]
struct Running {
    engine: Option<Engine>,
    used: Option<Instant>,
}

fn open(engine: &Mutex<Running>) -> MutexGuard<'_, Running> {
    engine.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the engine after a while without work, or once another project waits for it.
fn watch_over(engine: &Weak<Mutex<Running>>, root: &Path) {
    while let Some(engine) = engine.upgrade() {
        // Locked: it works.
        if let Ok(mut now) = engine.try_lock()
            && now.engine.is_some()
            && (now.used.is_none_or(|t| t.elapsed() > IDLE) || engine::is_wanted(root))
        {
            now.engine = None;
        }
        drop(engine);
        thread::sleep(Duration::from_millis(500));
    }
}

/// What a tool wants to know, already checked.
struct Task {
    model: &'static Model,
    to: PathBuf,
    name: String,
    ending: String,
    wish: Wish,
    source: Option<PathBuf>,
    /// The size the picture is to have in the end.
    size: Option<(u32, u32)>,
}

impl Studio {
    /// `None`: it is not set up, or not finished.
    pub fn open(root: &Path, project: &Path) -> Option<Studio> {
        let list: Value = serde_json::from_slice(&fs::read(root.join(LIST)).ok()?).ok()?;
        let engine = root.join("ComfyUI").join("python_embeded").join("python.exe");
        if list["done"] != true || !engine.is_file() {
            return None;
        }
        let named = |m: &&Model| list["models"].as_array().is_some_and(|l| l.iter().any(|n| n == m.name));
        let models: Vec<_> = MODELS.iter().filter(named).collect();
        let engine = Arc::new(Mutex::new(Running::default()));
        let (weak, at) = (Arc::downgrade(&engine), root.to_owned());
        thread::spawn(move || watch_over(&weak, &at));
        let card = list["card"] == true;
        (!models.is_empty()).then(|| Studio {
            root: root.to_owned(),
            project: project.to_owned(),
            card,
            models,
            engine,
        })
    }

    fn of(&self, kind: Kind) -> Option<&'static Model> {
        self.models.iter().find(|m| m.kind == kind).copied()
    }

    fn can_cut(&self) -> bool {
        self.of(Kind::Model3d).is_some()
    }

    pub fn has(&self, tool: &str) -> bool {
        self.tools().iter().any(|t| t["name"] == tool)
    }

    /// Only those this PC has a model for: each costs tokens.
    pub fn tools(&self) -> Vec<Value> {
        let file =
            |ending: &str| json!({"type": "string", "description": format!("Where it goes in the project, {ending}")});
        let text = |about: &str| json!({"type": "string", "description": about});
        let number = |about: &str| json!({"type": "number", "description": about});
        let whole = |about: &str| json!({"type": "integer", "description": about});
        let tool = |name: &str, about: String, needed: Value, mut inputs: Value| {
            inputs["seed"] = whole("The same seed and words give the same result");
            inputs["replace"] = json!({"type": "boolean", "description": "Overwrite the file"});
            json!({"name": name, "description": about, "inputSchema": {"type": "object", "required": needed, "properties": inputs}})
        };
        let mut all = Vec::new();
        if let Some(m) = self.of(Kind::Image) {
            let mut inputs = json!({"prompt": text("What is to be seen"), "file": file(".png, .jpg or .webp"),
                "width": whole("Pixels of the file"), "height": whole("Pixels of the file")});
            if self.can_cut() {
                inputs["transparent"] =
                    json!({"type": "boolean", "description": "Only the subject, for sprites and icons (.png, .webp)"});
            }
            let about = format!("Make a picture, texture, icon or sprite with {} ({}).", m.name, m.makes);
            all.push(tool("make_picture", about, json!(["prompt", "file"]), inputs));
        }
        if let Some(m) = self.of(Kind::Video) {
            let mut inputs = json!({"prompt": text("What happens, and how the camera moves"), "file": file(".mp4"),
                "seconds": number("1 to 5. Default 5"), "shape": {"enum": ["landscape", "portrait", "square"]}});
            if m.starts_with_picture().is_some() {
                inputs["picture"] = text("Its first frame: a picture file");
            }
            let about = format!("Make a short video without sound with {} ({}).", m.name, m.makes);
            all.push(tool("make_video", about, json!(["prompt", "file"]), inputs));
        }
        if let Some(m) = self.of(Kind::Model3d) {
            let mut inputs = json!({"file": file(".glb"),
                "picture": text("A picture of the whole object, a little from the side"),
                "triangles": whole("At most. Default 20000. In games a prop often has 1000 to 8000, a character 4000 to 12000"),
                "texture": {"enum": [1024, 2048, 4096], "description": "Pixels. Default 2048"}});
            let needed = match self.of(Kind::Image) {
                Some(_) => {
                    inputs["prompt"] =
                        text("One object, without a picture: a picture is made first and kept beside the model");
                    json!(["file"])
                }
                None => json!(["file", "picture"]),
            };
            let about = format!("Make a 3D model with {} ({}). It has no bones.", m.name, m.makes);
            all.push(tool("make_3d_model", about, needed, inputs));
        }
        if let Some(m) = self.of(Kind::Effects) {
            let inputs = json!({"prompt": text("What is to be heard, how near, in what room"), "file": file(".wav, .flac or .mp3"),
                "seconds": number("At most, 1 to 120. Default 5. Silence at its ends is cut off")});
            let about = format!("Make a sound effect or ambience with {} ({}).", m.name, m.makes);
            all.push(tool("make_sound", about, json!(["prompt", "file"]), inputs));
        }
        if let Some(m) = self.of(Kind::Music) {
            let inputs = json!({"prompt": text("Genre, instruments, mood, voice"), "file": file(".wav, .flac or .mp3"),
                "lyrics": text("With [Verse], [Chorus]... Without: instrumental"),
                "seconds": number("10 to 600. Default 60"), "bpm": whole("Default 120"), "key": text("Such as \"A minor\"")});
            let about = format!("Make music with {} ({}).", m.name, m.makes);
            all.push(tool("make_music", about, json!(["prompt", "file"]), inputs));
        }
        all
    }

    pub fn call(&self, tool: &str, args: &Value, watch: &dyn Watch) -> Result<Value, String> {
        let kind = match tool {
            "make_picture" => Kind::Image,
            "make_video" => Kind::Video,
            "make_3d_model" => Kind::Model3d,
            "make_sound" => Kind::Effects,
            "make_music" => Kind::Music,
            _ => return Err("unknown tool".into()),
        };
        let model = self.of(kind).ok_or("There is no model for this on this PC.")?;
        // All that can be wrong is said before anything is started.
        let task = self.task(model, args)?;
        let mut now = loop {
            match self.engine.try_lock() {
                Ok(now) => break now,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    watch.go_on()?;
                    watch.say("Waiting for the one before it");
                    thread::sleep(Duration::from_millis(300));
                }
            }
        };
        let begun = Instant::now();
        let done = self.make(&mut now, task, watch);
        // Stopped halfway it may still work on it: the next one gets a new engine.
        if watch.go_on().is_err() {
            now.engine = None;
        }
        now.used = Some(Instant::now());
        drop(now);
        done.map(|(text, picture)| {
            let text = format!("{text}. Made in {} s", begun.elapsed().as_secs());
            let mut content = vec![json!({"type": "text", "text": text})];
            if let Some((bytes, kind)) = picture {
                content.insert(0, json!({"type": "image", "data": BASE64_STANDARD.encode(bytes), "mimeType": kind}));
            }
            json!({"content": content})
        })
    }

    fn task(&self, model: &'static Model, args: &Value) -> Result<Task, String> {
        let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let count = |key: &str| args[key].as_f64().filter(|n| *n >= 0.0).map(|n| n as u32);
        let name = text("file").ok_or("file is missing")?;
        let ending = Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let endings: &[&str] = match model.kind {
            Kind::Image => &["png", "jpg", "jpeg", "webp"],
            Kind::Video => &["mp4"],
            Kind::Model3d => &["glb"],
            Kind::Effects | Kind::Music => &["wav", "flac", "mp3"],
        };
        if !endings.contains(&ending.as_str()) {
            return Err(format!("file has to end with .{}", endings.join(", .")));
        }
        let to = inside(&self.project, &name)?;
        if to.exists() && args["replace"] != true {
            return Err(format!("{name} is there already. Take another name, or `replace`."));
        }
        let mut wish = Wish { seed: args["seed"].as_u64().unwrap_or_else(any), ..Wish::default() };
        wish.prompt = text("prompt").unwrap_or_default();
        let source = text("picture").map(|p| self.project.join(p));
        if let Some(p) = source.as_ref().filter(|p| !p.is_file() || !is_picture(p)) {
            return Err(format!("{} is not a picture", p.display()));
        }
        if wish.prompt.is_empty() && (model.kind != Kind::Model3d || source.is_none()) {
            return Err("prompt is missing".into());
        }
        let mut size = None;
        match model.kind {
            Kind::Image => {
                let (w, h) = (count("width"), count("height"));
                if w.or(h).is_some() {
                    let (w, h) = (w.or(h).unwrap_or(0), h.or(w).unwrap_or(0));
                    let good = 16..=LARGEST;
                    if !good.contains(&w) || !good.contains(&h) || w > h * 3 || h > w * 3 {
                        return Err(format!(
                            "width and height go from 16 to {LARGEST}, and one up to 3 times the other"
                        ));
                    }
                    size = Some((w, h));
                }
                wish.size = flows::fit(model, size.map_or(1.0, |(w, h)| f64::from(w) / f64::from(h)));
                wish.cut_out = args["transparent"] == true;
                if wish.cut_out && !self.can_cut() {
                    return Err("transparent needs the 3D models, which are not on this PC".into());
                }
                if wish.cut_out && !["png", "webp"].contains(&ending.as_str()) {
                    return Err("transparent needs .png or .webp".into());
                }
            }
            Kind::Video => {
                if source.is_some() && model.starts_with_picture().is_none() {
                    return Err(format!("{} makes videos from words only", model.name));
                }
                if source.is_none() && model.starts_with_picture() == Some(true) && self.of(Kind::Image).is_none() {
                    return Err(format!("{} needs a picture for the first frame", model.name));
                }
                let ratio = match (args["shape"].as_str(), &source) {
                    (Some("portrait"), _) => 9.0 / 16.0,
                    (Some("square"), _) => 1.0,
                    (None, Some(p)) => {
                        crate::size_of_file(p, LARGEST).map_or(16.0 / 9.0, |[w, h]| f64::from(w) / f64::from(h.max(1)))
                    }
                    _ => 16.0 / 9.0,
                };
                wish.size = flows::fit(model, ratio);
            }
            Kind::Model3d => {
                wish.triangles = count("triangles").unwrap_or(wish.triangles).clamp(100, 1_000_000);
                wish.texture = count("texture").unwrap_or(wish.texture).clamp(512, 4096) / 256 * 256;
                if source.is_none() && self.of(Kind::Image).is_none() {
                    return Err("picture is missing".into());
                }
            }
            Kind::Effects | Kind::Music => {
                wish.sound = if ending == "mp3" { "mp3" } else { "flac" };
                wish.lyrics = text("lyrics").unwrap_or_default();
                wish.bpm = count("bpm").unwrap_or(wish.bpm).clamp(30, 300);
                if let Some(key) = text("key") {
                    wish.key = tone(&key).ok_or("key is a note and major or minor, such as \"F# minor\"")?;
                }
            }
        }
        let least = if model.kind == Kind::Music { 10.0 } else { 1.0 };
        let usual = if model.kind == Kind::Music { 60.0 } else { 5.0 };
        wish.seconds = args["seconds"].as_f64().unwrap_or(usual).clamp(least, model.longest());
        Ok(Task { model, to, name, ending, wish, source, size })
    }

    /// What there is to say about it, and a small picture.
    fn make(&self, now: &mut Running, mut task: Task, watch: &dyn Watch) -> Result<Made, String> {
        if !now.engine.as_mut().is_some_and(Engine::is_alive) {
            now.engine = None;
            now.engine = Some(Engine::start(&self.root, self.card, watch)?);
        }
        let engine = now.engine.as_mut().expect("just started");
        let mut also = String::new();
        let mut input = None;
        if matches!(task.model.kind, Kind::Video | Kind::Model3d) {
            let must = task.model.kind == Kind::Model3d || task.model.starts_with_picture() == Some(true);
            let first = match (&task.source, self.of(Kind::Image)) {
                (Some(p), _) => Some(picture(p)?),
                (None, Some(m)) if must => {
                    let mut wish = Wish { prompt: task.wish.prompt.clone(), seed: task.wish.seed, ..Wish::default() };
                    let (w, h) = task.wish.size;
                    let mut ratio = f64::from(w) / f64::from(h);
                    if task.model.kind == Kind::Model3d {
                        ratio = 1.0;
                        wish.prompt += ". One single object, all of it in the picture, in the middle, seen a little from the side and \
                            from above, plain light gray background, soft even light, no shadow, no text";
                    }
                    wish.size = flows::fit(m, ratio);
                    let made = engine.run(&flows::flow(m, &wish), "Making the picture for it", watch)?;
                    let image = picture(&made[0]);
                    clean(&made);
                    let image = image?;
                    if task.model.kind == Kind::Model3d {
                        // Kept, so the same object can be made again, or with fewer triangles.
                        let beside = task.to.with_extension("png");
                        if !beside.exists() {
                            save(&beside, |to| image.save(to).map_err(|e| e.to_string()))?;
                            let name = Path::new(&task.name).with_extension("png");
                            also = format!(". Its picture is {}", name.display());
                        }
                    }
                    Some(image)
                }
                _ => None,
            };
            if let Some(image) = first {
                static NEXT: AtomicU64 = AtomicU64::new(0);
                let name = format!("claude-hud-{}-{}.png", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
                let file = engine.input().join(&name);
                save(&file, |to| image.save_with_format(to, image::ImageFormat::Png).map_err(|e| e.to_string()))?;
                task.wish.picture = Some(name);
                input = Some(file);
            }
        }
        let what = format!("{} works", task.model.name);
        let made = engine.run(&flows::flow(task.model, &task.wish), &what, watch);
        input.into_iter().for_each(|f| drop(fs::remove_file(f)));
        let flaw = if task.model.kind == Kind::Model3d { repair(&self.root).flaw() } else { None };
        let made = made.map_err(|why| flaw.map_or(why.clone(), |f| format!("{why}\n{f}")))?;
        let done = self.deliver(&task, &made[0]);
        clean(&made);
        done.map(|(about, seen)| {
            let model = if task.model.kind == Kind::Model3d { "" } else { task.model.name };
            let by = if model.is_empty() { String::new() } else { format!(", by {model}") };
            (format!("Saved {}: {about}{by}, seed {}{also}", task.name, task.wish.seed), seen)
        })
    }

    /// Puts what was made into the project.
    fn deliver(&self, task: &Task, made: &Path) -> Result<Made, String> {
        let read = || fs::read(made).map_err(|e| e.to_string());
        let write = |bytes: &[u8]| save(&task.to, |to| fs::write(to, bytes).map_err(|e| e.to_string()));
        let small = |image: DynamicImage| crate::look::encode(&crate::look::shrink(image, 512)).ok();
        match task.model.kind {
            Kind::Image => {
                let mut image = picture(made)?;
                let mut about = String::new();
                if let Some((w, h)) = task.size.filter(|s| *s != (image.width(), image.height())) {
                    if w > image.width() || h > image.height() {
                        about = format!(" (enlarged from {}x{})", image.width(), image.height());
                    }
                    image = image.resize_to_fill(w, h, FilterType::Lanczos3);
                }
                let about = format!("{}x{}{about}", image.width(), image.height());
                if ["jpg", "jpeg"].contains(&task.ending.as_str()) {
                    image = image.into_rgb8().into();
                }
                save(&task.to, |to| image.save(to).map_err(|e| e.to_string()))?;
                Ok((about, small(image)))
            }
            Kind::Video => {
                write(&read()?)?;
                let sheet = look(&task.to, &Look { frames: Some(4), size: Some(768), ..Look::default() });
                Ok(match sheet {
                    Ok(seen) => (seen.about, Some((seen.bytes, seen.media_type))),
                    Err(why) => (format!("a video that could not be looked at: {why}"), None),
                })
            }
            Kind::Model3d => {
                let bytes = read()?;
                let mesh = Mesh::read(&bytes)?;
                write(&bytes)?;
                let sides = "The picture shows the front, right, back, and from above";
                Ok((format!("{}. {sides}", mesh.about()), small(mesh.picture())))
            }
            Kind::Effects | Kind::Music => {
                let mut wave = Wave::read(made);
                if task.ending == "wav" {
                    let wave = wave.as_mut().map_err(|e| e.clone())?;
                    if task.model.kind == Kind::Effects {
                        wave.trim();
                    }
                    write(&wave.wav())?;
                } else {
                    write(&read()?)?;
                }
                let Ok(wave) = wave else { return Ok(("a sound".into(), None)) };
                let peak = wave.peak();
                let loud = match peak {
                    p if p < 0.01 => ", CHECK: it is nearly silent".to_owned(),
                    p => format!(", loudest place {:.0}%", p * 100.0),
                };
                let channels = if wave.channels == 1 { "mono" } else { "stereo" };
                Ok((
                    format!(
                        "{:.1} s, {channels}, {} Hz{loud}. You can't hear it: ask the user",
                        wave.seconds(),
                        wave.rate
                    ),
                    None,
                ))
            }
        }
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        open(&self.engine).engine = None;
    }
}

fn any() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| (t.as_nanos() >> 7) as u64 % 1_000_000_000)
}

/// As ComfyUI names a key: "a minor" is "A minor".
fn tone(key: &str) -> Option<String> {
    let (root, kind) = key.trim().split_once(' ')?;
    let mut letters = root.chars();
    let root = format!("{}{}", letters.next()?.to_uppercase(), letters.as_str().to_lowercase());
    let roots = ["C", "C#", "Db", "D", "D#", "Eb", "E", "F", "F#", "Gb", "G", "G#", "Ab", "A", "A#", "Bb", "B"];
    let kind = kind.trim().to_lowercase();
    (roots.contains(&root.as_str()) && ["major", "minor"].contains(&kind.as_str())).then(|| format!("{root} {kind}"))
}

/// The full path, if it is in the project: not beside it, and not through a link that leads out of it.
fn inside(project: &Path, name: &str) -> Result<PathBuf, String> {
    let out = || format!("{name} is not in the project");
    let project = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
    let given = Path::new(name);
    let full = std::path::absolute(if given.is_absolute() { given.to_owned() } else { project.join(given) })
        .map_err(|_| out())?;
    if full.components().any(|c| c == Component::ParentDir) {
        return Err(out());
    }
    // The part of it that is there already tells where it really is.
    let there = full.ancestors().find(|a| a.exists()).ok_or_else(out)?;
    let real = there.canonicalize().map_err(|_| out())?;
    if !real.starts_with(&project) || full.file_name().is_none() {
        return Err(out());
    }
    // A name with a colon would be a hidden stream of another file.
    let rest = full.strip_prefix(there).map_err(|_| out())?;
    if rest.to_string_lossy().contains(':') {
        Err(out())
    } else {
        Ok(if rest == Path::new("") { real } else { real.join(rest) })
    }
}

/// Written beside its place first, so a half file never stands there. The ending stays: the format is told by it.
fn save(to: &Path, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let failed = |e: String| format!("{name} could not be saved: {e}");
    let folder = to.parent().ok_or_else(|| failed("no folder".into()))?;
    fs::create_dir_all(folder).map_err(|e| failed(e.to_string()))?;
    let new = folder.join(format!("~claude-hud-{name}"));
    let done = write(&new).and_then(|()| fs::rename(&new, to).map_err(|e| e.to_string()));
    done.map_err(|e| {
        let _ = fs::remove_file(&new);
        failed(e)
    })
}

/// ComfyUI keeps nothing of it.
fn clean(files: &[PathBuf]) {
    files.iter().for_each(|f| drop(fs::remove_file(f)));
}

/// Starts ComfyUI and compares every workflow with it. Makes nothing.
pub fn check(root: &Path, watch: &dyn Watch) -> Result<Vec<(String, Vec<String>)>, String> {
    let studio =
        Studio::open(root, root).ok_or_else(|| format!("{} is not set up, or not finished.", root.display()))?;
    let engine = Engine::start(root, studio.card, watch)?;
    let name = "claude-hud-check.png";
    let file = engine.input().join(name);
    save(&file, |to| image::RgbImage::new(8, 8).save(to).map_err(|e| e.to_string()))?;
    let nodes = engine.nodes();
    let _ = fs::remove_file(file);
    let nodes = nodes?;
    let one = |m: &'static Model| {
        let there = studio.models.iter().any(|n| std::ptr::eq(*n, m));
        let cut_out = m.kind == Kind::Image;
        let wish = Wish {
            prompt: "test".into(),
            picture: Some(name.into()),
            size: flows::fit(m, 1.0),
            seconds: 10.0,
            cut_out,
            ..Wish::default()
        };
        let wrong = flows::check(&flows::flow(m, &wish), &nodes, there);
        let lacks = |w: &String| cut_out && !studio.can_cut() && w.contains(CUTS);
        let wrong = wrong.into_iter().filter(|w| !lacks(w)).collect();
        (format!("{}{}", m.name, if there { "" } else { " (not set up here)" }), wrong)
    };
    let mut found: Vec<_> = MODELS.iter().map(one).collect();
    let mended = repair(root);
    if mended != Repair::NotNeeded {
        found.push(("The repair for AMD".into(), mended.flaw().map(str::to_owned).into_iter().collect()));
    }
    Ok(found)
}
