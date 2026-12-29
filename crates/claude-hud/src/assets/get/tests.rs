//! All with small files of our own from a local folder: no test loads ComfyUI or a model.

use super::*;

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn url(file: &Path) -> String {
    format!("file:///{}", file.to_string_lossy().replace('\\', "/"))
}

/// A folder with a small engine and two models to get, and the order for them.
fn shop() -> (tempfile::TempDir, Order) {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("from");
    let pack = from.join("ComfyUI_windows_portable");
    for (file, text) in [("python_embeded/python.exe", "no program"), ("ComfyUI/main.py", "print()")] {
        let file = pack.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let archive = from.join("engine.7z");
    let mut tar = Command::new(windows("tar.exe"));
    tar.args(["--format", "7zip", "-cf"]).arg(&archive).arg("-C").arg(&from).arg("ComfyUI_windows_portable");
    assert!(tar.status().unwrap().success());
    let packed = fs::read(&archive).unwrap();
    assert_eq!(packed[..6], *b"7z\xbc\xaf\x27\x1c", "the same kind of archive as the real one");
    let file = |name: &str, to: &str, bytes: Vec<u8>| {
        let path = from.join(name);
        fs::write(&path, &bytes).unwrap();
        Item { name: name.into(), url: url(&path), to: to.into(), bytes: bytes.len() as u64, sha256: hash(&bytes) }
    };
    let engine = file("engine.7z", ARCHIVE, packed);
    let large: Vec<u8> = (0..1_500_000_u32).map(|i| (i * 7 + i / 251) as u8).collect();
    let files = vec![
        file("small.safetensors", "models/vae/small.safetensors", b"small".to_vec()),
        file("large.safetensors", "models/diffusion_models/large.safetensors", large),
    ];
    let root = dir.path().join("to it's place");
    let order = Order {
        root,
        version: "v1".into(),
        engine,
        files,
        models: vec!["Z-Image Turbo".into()],
        card: true,
        room: 10_000_000,
        from: "=file,http",
    };
    (dir, order)
}

fn wait(setup: &Setup) -> Now {
    let end = Instant::now() + Duration::from_secs(60);
    while setup.works() {
        assert!(Instant::now() < end, "{:?}", setup.now());
        thread::sleep(Duration::from_millis(10));
    }
    setup.now()
}

fn run(order: &Order) -> Now {
    let setup = Setup::default();
    setup.start(order.clone(), || ());
    wait(&setup)
}

fn whole(order: &Order) {
    let list = read(&order.root).unwrap();
    assert_eq!((&list["models"][0], &list["card"]), (&json!("Z-Image Turbo"), &json!(true)));
    assert!(is_there(&order.root) && is_done(&order.root));
    for f in &order.files {
        assert_eq!(hash(&fs::read(order.root.join(&f.to)).unwrap()), f.sha256);
        assert!(!part(&order.root, f).exists());
    }
    for gone in [ARCHIVE, UNPACKING] {
        assert!(!order.root.join(gone).exists(), "{gone} is left");
    }
}

#[test]
fn all_is_set_up_and_taken_away_again_without_a_trace() {
    let (dir, order) = shop();
    assert_eq!(run(&order), Now::Done);
    whole(&order);
    let told = fs::read_to_string(order.root.join("ComfyUI/ComfyUI/extra_model_paths.yaml")).unwrap();
    assert!(told.contains("to it''s place/models'") && told.contains("  vae: vae/\n"), "{told}");
    // Once more: all is there, so nothing is loaded.
    fs::remove_dir_all(dir.path().join("from")).unwrap();
    assert_eq!(run(&order), Now::Done);
    whole(&order);
    let setup = Setup::default();
    setup.remove(order.root.clone(), || ());
    assert_eq!(wait(&setup), Now::Nothing);
    assert!(!order.root.exists());
}

/// As a virus scanner does with new files, or whoever counts how large a folder is.
#[test]
fn a_folder_in_which_somebody_reads_is_put_in_its_place_a_little_later() {
    let dir = tempfile::tempdir().unwrap();
    let work = Work { now: Arc::default(), stop: Arc::default(), tell: Box::new(|| ()) };
    let failed = |e: std::io::Error| format!("no: {e}");
    for (n, folder) in [false, true].into_iter().enumerate() {
        let (from, to) = (dir.path().join(format!("from{n}")), dir.path().join(format!("to{n}")));
        fs::create_dir_all(from.join("in it")).unwrap();
        fs::write(from.join("in it/file"), "x").unwrap();
        let open: Box<dyn std::any::Any + Send> = if folder {
            Box::new(fs::read_dir(from.join("in it")).unwrap())
        } else {
            Box::new(fs::File::open(from.join("in it/file")).unwrap())
        };
        assert_eq!(fs::rename(&from, &to).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
        let reader = thread::spawn(move || {
            thread::sleep(Duration::from_millis(600));
            drop(open);
        });
        assert!(work.put(&from, &to, failed).is_ok());
        assert!(to.join("in it/file").is_file() && !from.exists());
        reader.join().unwrap();
        // For ever it does not wait, and not after "Stop".
        let _open = fs::File::open(to.join("in it/file")).unwrap();
        assert!(matches!(work.put(&to, &from, failed), Err(End::Failed(why)) if why.starts_with("no: ")));
        work.stop.store(true, Ordering::Relaxed);
        assert!(matches!(work.put(&to, &from, failed), Err(End::Stopped)));
        work.stop.store(false, Ordering::Relaxed);
    }
}

/// Gives out one file, slowly if `slow`, and notes from which byte on it was asked for.
fn server(bytes: Vec<u8>, slow: Arc<AtomicBool>) -> (String, Arc<Mutex<Vec<usize>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/large.safetensors", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let note = asked.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let head: Vec<String> = lines.take_while(|l| !l.is_empty()).map(|l| l.to_lowercase()).collect();
            let range = head.iter().find_map(|l| l.strip_prefix("range: bytes=")?.strip_suffix('-')?.parse().ok());
            let at: usize = range.unwrap_or(0);
            note.lock().unwrap().push(at);
            let (code, all) = (if at > 0 { "206 Partial Content" } else { "200 OK" }, bytes.len());
            let span = if at > 0 { format!("Content-Range: bytes {at}-{}/{all}\r\n", all - 1) } else { String::new() };
            let head = format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\n{span}Connection: close\r\n\r\n", all - at);
            let mut going = stream.write_all(head.as_bytes()).is_ok();
            for piece in bytes[at..].chunks(20_000) {
                going = going && stream.write_all(piece).is_ok();
                if going && slow.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    });
    (url, asked)
}

#[test]
fn stopped_halfway_it_goes_on_where_it_was() {
    let (dir, mut order) = shop();
    let slow = Arc::new(AtomicBool::new(true));
    let bytes = fs::read(dir.path().join("from/large.safetensors")).unwrap();
    let (url, asked) = server(bytes, slow.clone());
    order.files[1].url = url;
    let half = part(&order.root, &order.files[1]);
    let stop = |least: u64| {
        let setup = Setup::default();
        setup.start(order.clone(), || ());
        let end = Instant::now() + Duration::from_secs(60);
        while size(&half).unwrap_or(0) < least {
            assert!(Instant::now() < end && setup.works(), "{:?}", setup.now());
            thread::sleep(Duration::from_millis(5));
        }
        setup.stop();
        assert_eq!(wait(&setup), Now::Stopped);
        size(&half).unwrap()
    };
    let first = stop(1);
    let second = stop(first + 1);
    assert!(first < second && second < order.files[1].bytes, "{first} {second}");
    assert!(is_there(&order.root) && !is_done(&order.root));
    slow.store(false, Ordering::Relaxed);
    assert_eq!(run(&order), Now::Done);
    whole(&order);
    assert_eq!(*asked.lock().unwrap(), [0, first as usize, second as usize], "only the rest is loaded");
}

#[test]
fn a_file_that_is_not_the_right_one_never_gets_its_name() {
    let (dir, order) = shop();
    // As long as the right one.
    fs::write(dir.path().join("from/small.safetensors"), "smalL").unwrap();
    assert!(matches!(run(&order), Now::Failed(why) if why.starts_with("small.safetensors is not")));
    let to = order.root.join(&order.files[0].to);
    assert!(!to.exists() && !part(&order.root, &order.files[0]).exists() && !is_done(&order.root));
    // The same for the engine: nothing of it is unpacked.
    let (dir, order) = shop();
    let archive = dir.path().join("from/engine.7z");
    let mut bytes = fs::read(&archive).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&archive, bytes).unwrap();
    assert!(matches!(run(&order), Now::Failed(_)));
    assert!(!order.root.join(ENGINE).exists());
}

#[test]
fn what_is_not_there_or_not_ours_is_told_and_left_alone() {
    let (dir, order) = shop();
    fs::remove_file(dir.path().join("from/small.safetensors")).unwrap();
    assert!(matches!(run(&order), Now::Failed(why) if why.contains("could not be downloaded")));
    // Files of somebody else in the folder.
    let (_dir, order) = shop();
    fs::create_dir_all(&order.root).unwrap();
    fs::write(order.root.join("mine.txt"), "mine").unwrap();
    assert!(matches!(run(&order), Now::Failed(why) if why.contains("other files")));
    let setup = Setup::default();
    setup.remove(order.root.clone(), || ());
    assert!(matches!(wait(&setup), Now::Failed(why) if why.contains("was not made by the setup")));
    assert_eq!(fs::read_dir(&order.root).unwrap().count(), 1);
    // Added later: ours goes, the other stays.
    fs::remove_file(order.root.join("mine.txt")).unwrap();
    assert_eq!(run(&order), Now::Done);
    let mine = order.root.join("models/vae/mine.safetensors");
    fs::write(&mine, "mine").unwrap();
    setup.remove(order.root.clone(), || ());
    assert_eq!(wait(&setup), Now::Nothing);
    assert!(mine.is_file() && !order.root.join(&order.files[0].to).exists() && !is_there(&order.root));
}

#[test]
fn a_list_that_was_changed_can_not_delete_elsewhere() {
    let (dir, order) = shop();
    assert_eq!(run(&order), Now::Done);
    let other = dir.path().join("other.txt");
    fs::write(&other, "other").unwrap();
    let files = json!(["../other.txt", other.to_string_lossy(), "models/vae/small.safetensors"]);
    write(&order.root, &json!({"files": files, "done": true})).unwrap();
    remove(&order.root).unwrap();
    assert!(other.is_file() && !order.root.join("models/vae/small.safetensors").exists());
}

#[test]
fn without_room_or_beside_another_window_nothing_is_loaded() {
    let (_dir, mut order) = shop();
    order.room = u64::MAX / 2;
    assert!(matches!(run(&order), Now::Failed(why) if why.contains("GB free on this drive")));
    assert!(!order.root.join(ENGINE).exists() && !order.root.join("models").exists());
    order.room = 10_000_000;
    let other = lock(&order.root).unwrap();
    assert!(matches!(run(&order), Now::Failed(why) if why.starts_with("Another window")));
    drop(other);
    assert_eq!(run(&order), Now::Done);
}

#[test]
fn the_real_order_is_only_https_and_every_file_has_its_folder() {
    use claude_media::assets::{MODELS, engine};
    for f in MODELS.iter().flat_map(|m| m.files) {
        let i = item(f);
        assert!(i.url.starts_with("https://huggingface.co/Comfy-Org/") && i.url.ends_with(f.path), "{}", i.url);
        let folders: Vec<&str> = i.to.split('/').collect();
        assert!(folders.len() == 3 && folders[0] == "models" && folders[2] == i.name, "{}", i.to);
        assert!(!["split_files", "models"].contains(&folders[1]), "{}", i.to);
    }
    let plan = claude_media::assets::pick(&claude_media::assets::look());
    let order = Order::new(&plan, engine(None), PathBuf::from("X:\\no such"));
    assert!(order.from == "=https" && order.engine.url.starts_with("https://github.com/Comfy-Org/ComfyUI/"));
}
