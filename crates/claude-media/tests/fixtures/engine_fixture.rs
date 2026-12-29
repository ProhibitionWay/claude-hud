//! Stands in for the Python of ComfyUI: answers like its server, and "makes" tiny files. What it does depends on the words asked for:
//! `slow` never ends, `full` runs out of memory, `crash` ends the program.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).expect("a port");
    fs::write("args.txt", args.join(" ")).unwrap();
    let mut starts = fs::OpenOptions::new().create(true).append(true).open("starts.txt").unwrap();
    writeln!(starts, "{}", std::process::id()).unwrap();
    eprintln!("the stand-in runs");
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    let mut history: HashMap<String, Value> = HashMap::new();
    for line in listener.incoming() {
        let Ok(mut line) = line else { continue };
        let (first, body) = read(&mut line);
        let mut first = first.split(' ');
        let (how, path) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
        let mut status = 200;
        let answer = match (how, path) {
            ("GET", "/system_stats") => json!({"system": {}}),
            ("GET", "/object_info") => nodes(),
            ("POST", "/interrupt") => {
                fs::write("interrupted.txt", body.to_string()).unwrap();
                json!({})
            }
            ("POST", "/prompt") => {
                fs::write("prompt.json", body["prompt"].to_string()).unwrap();
                let id = format!("job-{}", history.len());
                let words = body["prompt"].to_string();
                if words.contains("crash") {
                    eprintln!("the stand-in falls over");
                    std::process::exit(3);
                }
                if words.contains("refuse") {
                    status = 400;
                    let error =
                        json!({"class_type": "KSampler", "errors": [{"message": "Bad value", "details": "steps"}]});
                    json!({"error": {"message": "Prompt has errors"}, "node_errors": {"sample": error}})
                } else {
                    let done = if words.contains("slow") { Value::Null } else { make(&body["prompt"], &words) };
                    history.insert(id.clone(), done);
                    json!({"prompt_id": id})
                }
            }
            ("GET", path) if path.starts_with("/history/") => {
                let id = path.trim_start_matches("/history/");
                match history.get(id) {
                    Some(done) if done.is_object() => json!({id: done}),
                    _ => json!({}),
                }
            }
            _ => {
                status = 404;
                json!({})
            }
        };
        let answer = answer.to_string();
        let _ = write!(line, "HTTP/1.0 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
    }
}

fn read(line: &mut impl Read) -> (String, Value) {
    let (mut all, mut buffer) = (Vec::new(), [0; 65536]);
    loop {
        let n = line.read(&mut buffer).unwrap_or(0);
        all.extend(&buffer[..n]);
        let text = String::from_utf8_lossy(&all).into_owned();
        if let Some((head, _)) = text.split_once("\r\n\r\n") {
            let size =
                head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|n| n.parse().ok()).unwrap_or(0);
            let body = head.len() + 4;
            if all.len() >= body + size {
                let first = head.lines().next().unwrap_or_default().to_owned();
                return (first, serde_json::from_slice(&all[body..]).unwrap_or_default());
            }
        }
        if n == 0 {
            return (String::new(), Value::Null);
        }
    }
}

/// The real nodes, with the files that are "there".
fn nodes() -> Value {
    let mut files: Vec<Value> = serde_json::from_slice(&fs::read("files.json").unwrap()).unwrap();
    files.extend(
        fs::read_dir("ComfyUI/input").unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned().into()),
    );
    let files = files.iter().map(Value::to_string).collect::<Vec<_>>().join(",");
    let text = fs::read_to_string("nodes.json").unwrap();
    serde_json::from_str(&text.replace("\"*FILES*\"", &files)).unwrap()
}

fn make(flow: &Value, words: &str) -> Value {
    if words.contains("full") {
        let error = json!({"node_type": "KSampler", "exception_type": "torch.OutOfMemoryError", "exception_message": "Allocation failed"});
        return json!({"outputs": {}, "status": {"status_str": "error", "messages": [["execution_start", {}], ["execution_error", error]]}});
    }
    let folder = Path::new("ComfyUI/output/claude-hud");
    fs::create_dir_all(folder).unwrap();
    let (key, name) = match flow["save"]["class_type"].as_str().unwrap() {
        "SaveImage" => {
            let size = &flow["empty"]["inputs"];
            let (w, h) = (size["width"].as_u64().unwrap() as u32, size["height"].as_u64().unwrap() as u32);
            image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30])).save(folder.join("made.png")).unwrap();
            ("images", "made.png")
        }
        "SaveVideo" => {
            fs::write(folder.join("made.mp4"), "no real video").unwrap();
            ("images", "made.mp4")
        }
        "SaveGLB" => {
            let file = if words.contains("\"triangles in two\"") { "two" } else { "one" };
            fs::copy(format!("{file}.glb"), folder.join("made.glb")).unwrap();
            ("3d", "made.glb")
        }
        "SaveAudioAdvanced" => {
            fs::copy("sound.flac", folder.join("made.flac")).unwrap();
            ("audio", "made.flac")
        }
        other => panic!("{other}"),
    };
    let saved = json!({"filename": name, "subfolder": "claude-hud", "type": "output"});
    json!({"outputs": {"save": {key: [saved]}, "other": {"text": ["words"]}}, "status": {"status_str": "success", "messages": []}})
}
