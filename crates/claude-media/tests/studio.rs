//! Making assets, with a stand-in for ComfyUI. The nodes it tells of are those of the real one: `fixtures/comfy_nodes.json`, taken from
//! the source of v0.50.0.

use claude_media::assets::{MODELS, Studio, Watch, check, hold};
use claude_media::serve;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

struct Place {
    root: tempfile::TempDir,
    project: tempfile::TempDir,
}

/// A folder as the setup leaves it, with these models.
fn place(models: &[&str]) -> Place {
    let p = Place { root: tempfile::tempdir().unwrap(), project: tempfile::tempdir().unwrap() };
    let at = p.engine();
    for folder in ["python_embeded", "ComfyUI/input", "ComfyUI/output"] {
        fs::create_dir_all(at.join(folder)).unwrap();
    }
    fs::copy(env!("CARGO_BIN_EXE_engine-fixture"), at.join("python_embeded/python.exe")).unwrap();
    fs::write(at.join("nodes.json"), include_str!("fixtures/comfy_nodes.json")).unwrap();
    let files = MODELS.iter().flat_map(|m| m.files).map(|f| f.path.rsplit('/').next().unwrap());
    fs::write(at.join("files.json"), json!(files.collect::<Vec<_>>()).to_string()).unwrap();
    fs::write(at.join("sound.flac"), flac(4410, 44100, 8820)).unwrap();
    fs::write(at.join("one.glb"), glb(&[0.0])).unwrap();
    fs::write(at.join("two.glb"), glb(&[0.0, 5.0])).unwrap();
    let list = json!({"done": true, "card": true, "files": [], "models": models});
    fs::write(p.root.path().join("claude-hud-assets.json"), list.to_string()).unwrap();
    p
}

impl Place {
    fn engine(&self) -> PathBuf {
        self.root.path().join("ComfyUI")
    }

    fn studio(&self) -> Studio {
        Studio::open(self.root.path(), self.project.path()).unwrap()
    }

    fn starts(&self) -> usize {
        fs::read_to_string(self.engine().join("starts.txt")).unwrap_or_default().lines().count()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.project.path().join(name)
    }
}

const SMALL: [&str; 5] =
    ["Z-Image Turbo (int8)", "Wan 2.2 5B", "Pixal3D (int8)", "Stable Audio 3 small (effects)", "ACE-Step 1.5 Turbo"];

#[derive(Default)]
struct Quiet {
    stop: AtomicBool,
    said: Mutex<Vec<String>>,
}

impl Watch for Quiet {
    fn go_on(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) { Err("Stopped.".into()) } else { Ok(()) }
    }
    fn say(&self, what: &str) {
        self.said.lock().unwrap().push(what.into());
    }
}

fn text(v: &Value) -> String {
    v["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect()
}

fn until(what: &str, done: impl Fn() -> bool) {
    let begun = Instant::now();
    while !done() {
        assert!(begun.elapsed() < Duration::from_secs(20), "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Sound without compression, as FLAC allows it: silence, then a tone, then silence.
fn flac(before: usize, tone: usize, after: usize) -> Vec<u8> {
    let crc = |bytes: &[u8], poly: u16, bits: u32| {
        bytes.iter().fold(0_u16, |mut crc, b| {
            crc ^= u16::from(*b) << (bits - 8);
            for _ in 0..8 {
                let top = crc >> (bits - 1) & 1 == 1;
                crc = (crc << 1) ^ if top { poly } else { 0 };
            }
            if bits == 8 { crc & 0xff } else { crc }
        })
    };
    let samples: Vec<i16> = (0..before + tone + after)
        .map(|i| if (before..before + tone).contains(&i) { if i / 50 % 2 == 0 { 16384 } else { -16384 } } else { 0 })
        .collect();
    const BLOCK: usize = 4096;
    let mut out = b"fLaC\x80\x00\x00\x22".to_vec();
    out.extend([0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0]);
    // 20 bits of rate, 3 of channels - 1, 5 of bits - 1, 36 of length.
    let head = 44100_u64 << 44 | 1 << 41 | 15 << 36 | samples.len() as u64;
    out.extend(head.to_be_bytes());
    out.extend([0; 16]);
    for (n, block) in samples.chunks(BLOCK).enumerate() {
        let mut frame = vec![0xff, 0xf8, 0x79, 0x18, n as u8];
        frame.extend((block.len() as u16 - 1).to_be_bytes());
        frame.push(crc(&frame, 0x07, 8) as u8);
        for _ in 0..2 {
            frame.push(0x02);
            frame.extend(block.iter().flat_map(|s| s.to_be_bytes()));
        }
        frame.extend(crc(&frame, 0x8005, 16).to_be_bytes());
        out.extend(frame);
    }
    out
}

/// A cube of side 1 at each of these places, with a texture that is green.
fn glb(places: &[f32]) -> Vec<u8> {
    let (mut points, mut order) = (Vec::new(), Vec::<u32>::new());
    for (n, x) in places.iter().enumerate() {
        points.extend((0..8).map(|i| [x + (i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32]));
        let sides = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        order.extend(sides.iter().flat_map(|s| [s[0], s[1], s[2], s[0], s[2], s[3]]).map(|i| i + n as u32 * 8));
    }
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(2, 2, image::Rgb([0, 220, 0])).write_to(&mut picture, image::ImageFormat::Png).unwrap();
    let mut data: Vec<u8> = points.iter().flatten().flat_map(|f: &f32| f.to_le_bytes()).collect();
    let (uvs, indices) = (data.len(), data.len() + points.len() * 8);
    data.resize(indices, 0);
    data.extend(order.iter().flat_map(|i| i.to_le_bytes()));
    let image = data.len();
    data.extend(picture.into_inner());
    data.resize(data.len().next_multiple_of(4), 0);
    let view = |from: usize, to: usize| json!({"buffer": 0, "byteOffset": from, "byteLength": to - from});
    let json = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": points.len(), "type": "VEC3"},
            {"bufferView": 1, "componentType": 5126, "count": points.len(), "type": "VEC2"},
            {"bufferView": 2, "componentType": 5125, "count": order.len(), "type": "SCALAR"}
        ],
        "bufferViews": [view(0, uvs), view(uvs, indices), view(indices, image), view(image, data.len())],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}], "images": [{"bufferView": 3, "mimeType": "image/png"}]
    });
    let mut json = json.to_string().into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut out = b"glTF\x02\x00\x00\x00".to_vec();
    out.extend((28 + json.len() as u32 + data.len() as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(data);
    out
}

#[test]
fn every_workflow_fits_the_real_nodes() {
    let all: Vec<&str> = MODELS.iter().map(|m| m.name).collect();
    let p = place(&all);
    let found = check(p.root.path(), &Quiet::default()).unwrap();
    assert_eq!(found.len(), MODELS.len());
    for (name, wrong) in &found {
        assert!(wrong.is_empty(), "{name}: {wrong:#?}");
    }
    let args = fs::read_to_string(p.engine().join("args.txt")).unwrap();
    assert!(args.contains("--listen 127.0.0.1 ") && args.contains("--disable-auto-launch"), "{args}");
    assert!(!args.contains("--cpu"), "{args}");

    // It finds what is wrong: a node that is gone, an input with another name, a value that is no longer there.
    let file = p.engine().join("nodes.json");
    let mut nodes: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    nodes.as_object_mut().unwrap().remove("RemeshMesh");
    let inputs = nodes["KSampler"]["input"]["required"].as_object_mut().unwrap();
    let steps = inputs.remove("steps").unwrap();
    inputs.insert("rounds".into(), steps);
    nodes["CLIPLoader"]["input"]["required"]["type"][1]["options"] = json!(["wan"]);
    fs::write(&file, nodes.to_string()).unwrap();
    let found = check(p.root.path(), &Quiet::default()).unwrap();
    let of = |name: &str| found.iter().find(|f| f.0 == name).unwrap().1.join("\n");
    assert!(of("Pixal3D").contains("RemeshMesh: ComfyUI has no such node"), "{}", of("Pixal3D"));
    let image = of("Z-Image Turbo");
    for part in ["rounds is missing", "it has no steps", "type can't be \"lumina2\""] {
        assert!(image.contains(part), "{part} in {image}");
    }
    assert!(!of("Wan 2.2 5B").contains("type can't be"));
}

#[test]
fn makes_each_kind_and_keeps_the_engine() {
    let p = place(&SMALL);
    let (s, w) = (p.studio(), Quiet::default());
    let names: Vec<_> = s.tools().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["make_picture", "make_video", "make_3d_model", "make_sound", "make_music"]);

    let args = json!({"prompt": "a red door", "file": "art/door.png", "width": 256, "height": 128, "transparent": true, "seed": 7});
    let made = s.call("make_picture", &args, &w).unwrap();
    assert_eq!(made["content"][0]["type"], "image");
    assert!(text(&made).contains("Saved art/door.png: 256x128") && text(&made).contains("seed 7"), "{made}");
    assert_eq!(image::image_dimensions(p.file("art/door.png")).unwrap(), (256, 128));
    let flow: Value = serde_json::from_slice(&fs::read(p.engine().join("prompt.json")).unwrap()).unwrap();
    assert_eq!((&flow["empty"]["inputs"]["width"], &flow["empty"]["inputs"]["height"]), (&json!(1456), &json!(720)));
    assert_eq!(flow["save"]["inputs"]["images"], json!(["cut", 0]));
    // Never over a file that is there, unless that is wanted.
    assert!(s.call("make_picture", &args, &w).unwrap_err().contains("is there already"));
    let again = json!({"prompt": "a red door", "file": "art/door.png", "replace": true});
    assert!(text(&s.call("make_picture", &again, &w).unwrap()).contains("1024x1024"));

    let made =
        s.call("make_3d_model", &json!({"prompt": "a crate", "file": "crate.glb", "triangles": 3000}), &w).unwrap();
    let said = text(&made);
    assert!(said.contains("12 triangles, 1.00 x 1.00 x 1.00") && said.contains("with textures"), "{said}");
    assert!(said.contains("Its picture is crate.png") && !said.contains("CHECK"), "{said}");
    assert!(p.file("crate.glb").is_file() && p.file("crate.png").is_file());
    let flow: Value = serde_json::from_slice(&fs::read(p.engine().join("prompt.json")).unwrap()).unwrap();
    assert_eq!(flow["fewer"]["inputs"]["target_face_count"], 3000);
    assert_eq!(flow["detail"]["inputs"]["target_resolution"], 1024);
    // The picture shows the cube, green, on its gray ground.
    let bytes = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, made["content"][0]["data"].as_str().unwrap())
        .unwrap();
    let seen = image::load_from_memory(&bytes).unwrap().into_rgb8();
    let green = seen.pixels().filter(|p| p.0[1] > 60 && p.0[0] < 20).count() * 100 / seen.pixels().len();
    assert!((20..80).contains(&green), "{green}% green");
    let made = s
        .call("make_3d_model", &json!({"prompt": "triangles in two", "picture": "crate.png", "file": "two.glb"}), &w)
        .unwrap();
    assert!(!text(&made).contains("loose pieces"), "words do not reach the 3D model: {}", text(&made));
    fs::copy(p.engine().join("two.glb"), p.engine().join("one.glb")).unwrap();
    let made = s.call("make_3d_model", &json!({"picture": "crate.png", "file": "pair.glb"}), &w).unwrap();
    assert!(text(&made).contains("CHECK: it is in 2 loose pieces, 50%"), "{}", text(&made));

    let made = s.call("make_sound", &json!({"prompt": "a click", "file": "click.wav"}), &w).unwrap();
    // 1 second of tone; the silence around it is cut off but for a twentieth.
    assert!(text(&made).contains("1.1 s, stereo, 44100 Hz, loudest place 50%"), "{}", text(&made));
    let wav = fs::read(p.file("click.wav")).unwrap();
    assert_eq!((&wav[..4], wav.len()), (&b"RIFF"[..], 44 + (44100 + 2205) * 4));
    let made = s
        .call("make_music", &json!({"prompt": "calm", "file": "calm.flac", "key": "f# Minor", "seconds": 20}), &w)
        .unwrap();
    assert!(text(&made).contains("1.3 s"), "{}", text(&made));
    let flow: Value = serde_json::from_slice(&fs::read(p.engine().join("prompt.json")).unwrap()).unwrap();
    assert_eq!(flow["yes"]["inputs"]["keyscale"], "F# minor");
    assert_eq!(flow["yes"]["inputs"]["generate_audio_codes"], false);

    let made =
        s.call("make_video", &json!({"prompt": "it opens", "picture": "crate.png", "file": "open.mp4"}), &w).unwrap();
    assert!(text(&made).contains("Saved open.mp4"), "{made}");
    let flow: Value = serde_json::from_slice(&fs::read(p.engine().join("prompt.json")).unwrap()).unwrap();
    assert_eq!((&flow["empty"]["inputs"]["width"], &flow["empty"]["inputs"]["height"]), (&json!(960), &json!(960)));
    assert_eq!(flow["empty"]["inputs"]["length"], 121);
    assert_eq!(p.starts(), 1, "one engine for all of it");
    // Nothing of it stays with ComfyUI.
    let left = |f: &str| fs::read_dir(p.engine().join("ComfyUI").join(f)).unwrap().count();
    assert_eq!((left("input"), left("output/claude-hud")), (0, 0));

    assert!(hold(p.root.path()).is_none(), "it runs");
    drop(s);
    until("it ends with the tools", || hold(p.root.path()).is_some());
}

#[test]
fn says_what_is_wrong_before_it_starts() {
    let p = place(&["Wan 2.1 1.3B", "Stable Diffusion 1.5"]);
    let (s, w) = (p.studio(), Quiet::default());
    assert!(!s.has("make_3d_model") && !s.has("look"));
    fs::write(p.file("a.png"), "x").unwrap();
    let up = p.project.path().parent().unwrap().join("x.png");
    for (tool, args, why) in [
        ("make_picture", json!({"prompt": "x"}), "file is missing"),
        ("make_picture", json!({"file": "x.png"}), "prompt is missing"),
        ("make_picture", json!({"prompt": "x", "file": "x.exe"}), "has to end with"),
        ("make_picture", json!({"prompt": "x", "file": "../x.png"}), "is not in the project"),
        ("make_picture", json!({"prompt": "x", "file": "no/../../x.png"}), "is not in the project"),
        ("make_picture", json!({"prompt": "x", "file": up}), "is not in the project"),
        ("make_picture", json!({"prompt": "x", "file": "a.txt:b.png"}), "is not in the project"),
        ("make_picture", json!({"prompt": "x", "file": "x.png", "width": 5000}), "width and height"),
        ("make_picture", json!({"prompt": "x", "file": "x.png", "transparent": true}), "needs the 3D models"),
        ("make_video", json!({"prompt": "x", "file": "x.mp4", "picture": "a.png"}), "from words only"),
        ("make_video", json!({"prompt": "x", "file": "x.mp4", "picture": "b.png"}), "is not a picture"),
        ("make_music", json!({"prompt": "x", "file": "x.wav"}), "no model for this"),
    ] {
        let said = s.call(tool, &args, &w).unwrap_err();
        assert!(said.contains(why), "{args}: {said}");
    }
    assert_eq!(p.starts(), 0);

    // Not set up to the end: no tools at all.
    let list = p.root.path().join("claude-hud-assets.json");
    let mut half: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    half["done"] = false.into();
    fs::write(&list, half.to_string()).unwrap();
    assert!(Studio::open(p.root.path(), p.project.path()).is_none());
}

#[test]
fn a_failure_is_told_and_the_next_one_works() {
    let p = place(&SMALL);
    let (s, w) = (p.studio(), Quiet::default());
    let ask = |words: &str| s.call("make_picture", &json!({"prompt": words, "file": "x.png", "replace": true}), &w);
    let why = ask("full").unwrap_err();
    assert!(why.contains("failed at KSampler") && why.contains("out of memory"), "{why}");
    assert!(ask("refuse").unwrap_err().contains("sample KSampler: Bad value steps"));
    assert_eq!(p.starts(), 1);
    let why = ask("crash").unwrap_err();
    assert!(why.contains("ended by itself") && why.contains("the stand-in falls over"), "{why}");
    ask("a tree").unwrap();
    assert_eq!(p.starts(), 2);
}

#[test]
fn two_projects_take_turns() {
    let p = place(&SMALL);
    let (one, two) = (p.studio(), p.studio());
    let w = Quiet::default();
    one.call("make_picture", &json!({"prompt": "a", "file": "a.png"}), &w).unwrap();
    // The first one has nothing to do, so it makes room at once and not after minutes.
    let begun = Instant::now();
    two.call("make_picture", &json!({"prompt": "b", "file": "b.png"}), &w).unwrap();
    assert!(begun.elapsed() < Duration::from_secs(20));
    assert!(w.said.lock().unwrap().iter().any(|s| s.contains("Another project")));
    one.call("make_picture", &json!({"prompt": "c", "file": "c.png"}), &w).unwrap();
    assert_eq!(p.starts(), 3);
}

/// What the server writes, line by line.
struct Lines(Sender<Value>, Vec<u8>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.1.extend(bytes);
        while let Some(end) = self.1.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.1.drain(..=end).collect();
            let _ = self.0.send(serde_json::from_slice(&line).unwrap());
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What it reads: ends when the sender is dropped.
struct Asked(Receiver<String>, Vec<u8>);

impl Read for Asked {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            let Ok(line) = self.0.recv() else { return Ok(0) };
            self.1 = format!("{line}\n").into_bytes();
        }
        let n = self.1.len().min(to.len());
        to[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

#[test]
fn claude_can_work_on_and_stop_it() {
    let p = place(&SMALL);
    let studio = p.studio();
    let (ask, asked) = channel::<String>();
    let ask = std::cell::RefCell::new(Some(ask));
    let (tell, told) = channel();
    let send = |v: Value| ask.borrow().as_ref().unwrap().send(v.to_string()).unwrap();
    let next = || told.recv_timeout(Duration::from_secs(20)).expect("an answer");
    let call = |id: u32, name: &str, args: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": args, "_meta": {"progressToken": format!("t{id}")}}})
    };
    thread::scope(|scope| {
        let studio = &studio;
        let server = scope.spawn(move || {
            serve(
                BufReader::new(Asked(asked, Vec::new())),
                Lines(tell, Vec::new()),
                Path::new("unused"),
                None,
                Some(studio),
            )
        });
        send(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}}));
        let said = next();
        assert!(said["result"]["instructions"].as_str().unwrap().contains("wait for a yes"), "{said}");
        send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        let tools = next()["result"]["tools"].as_array().unwrap().clone();
        assert!(tools.iter().any(|t| t["name"] == "make_sound") && tools.iter().any(|t| t["name"] == "look"));

        send(call(2, "make_picture", json!({"prompt": "slow", "file": "slow.png"})));
        let far = next();
        assert_eq!((&far["method"], &far["params"]["progressToken"]), (&json!("notifications/progress"), &json!("t2")));
        until("it works", || p.engine().join("prompt.json").exists());
        // Meanwhile the other tools answer.
        send(call(3, "look", json!({"path": "nowhere.png"})));
        let mut answer = next();
        while answer["id"].is_null() {
            answer = next();
        }
        assert_eq!(answer["id"], 3);
        send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 2}}));
        until("it is stopped", || p.engine().join("interrupted.txt").exists());
        send(call(4, "make_picture", json!({"prompt": "a tree", "file": "tree.png"})));
        let mut answer = next();
        while answer["id"].is_null() {
            answer = next();
        }
        assert_eq!(answer["id"], 4, "the one that was stopped does not answer: {answer}");
        assert!(p.file("tree.png").is_file() && !p.file("slow.png").exists());
        // Claude ends while one is made.
        send(call(5, "make_picture", json!({"prompt": "slow", "file": "slow.png"})));
        thread::sleep(Duration::from_millis(500));
        drop(ask.take());
        assert!(server.join().unwrap().is_ok());
    });
    drop(studio);
    until("no engine is left", || hold(p.root.path()).is_some());
}
