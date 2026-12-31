//! Pictures and a video made here, so every colour and time is known.

use claude_media::{Look, Video, look, serve};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};
use std::path::Path;
use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [30, 200, 30];
const BLUE: [u8; 3] = [30, 30, 220];

fn near(a: &[u8], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40)
}

/// 320x180, 10 frames a second, one second each of red, green and blue; the upper quarter is always white.
fn make_video(path: &Path) {
    const W: u32 = 320;
    const H: u32 = 180;
    // SAFETY: COM calls with valid arguments; every result is checked.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None).unwrap();
        let kind = |format| {
            let t = MFCreateMediaType().unwrap();
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
            t.SetGUID(&MF_MT_SUBTYPE, format).unwrap();
            t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(W) << 32) | u64::from(H)).unwrap();
            t.SetUINT64(&MF_MT_FRAME_RATE, (10 << 32) | 1).unwrap();
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1).unwrap();
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).unwrap();
            t
        };
        let out = kind(&MFVideoFormat_H264);
        out.SetUINT32(&MF_MT_AVG_BITRATE, 800_000).unwrap();
        let stream = writer.AddStream(&out).unwrap();
        let from = kind(&MFVideoFormat_RGB32);
        from.SetUINT32(&MF_MT_DEFAULT_STRIDE, W * 4).unwrap();
        writer.SetInputMediaType(stream, &from, None).unwrap();
        writer.BeginWriting().unwrap();
        for i in 0..30u32 {
            let c = [RED, GREEN, BLUE][(i / 10) as usize];
            let buffer = MFCreateMemoryBuffer(W * H * 4).unwrap();
            let mut start = std::ptr::null_mut();
            buffer.Lock(&mut start, None, None).unwrap();
            for (n, p) in std::slice::from_raw_parts_mut(start, (W * H * 4) as usize).chunks_mut(4).enumerate() {
                let white = (n as u32) < W * H / 4;
                p.copy_from_slice(&if white { [255; 4] } else { [c[2], c[1], c[0], 255] });
            }
            buffer.Unlock().unwrap();
            buffer.SetCurrentLength(W * H * 4).unwrap();
            let sample = MFCreateSample().unwrap();
            sample.AddBuffer(&buffer).unwrap();
            sample.SetSampleTime(i64::from(i) * 1_000_000).unwrap();
            sample.SetSampleDuration(1_000_000).unwrap();
            writer.WriteSample(stream, &sample).unwrap();
        }
        writer.Finalize().unwrap();
    }
}

#[test]
fn frames_have_the_right_colour_time_and_side_up() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("v.mp4");
    make_video(&file);
    assert!(Video::open(&file.canonicalize().unwrap()).is_ok(), "the long form of a path too");
    let mut v = Video::open(&file).unwrap();
    assert_eq!(v.size, (320, 180));
    assert!((v.seconds - 3.0).abs() < 0.15, "{}", v.seconds);
    // Not in order, to test going back too.
    for (at, colour) in [(2.5, BLUE), (0.0, RED), (1.55, GREEN), (0.95, RED), (1.0, GREEN), (3.0, BLUE)] {
        let (time, f) = v.frame(at).unwrap();
        assert_eq!(f.dimensions(), (320, 180));
        assert!((time - at).abs() < 0.11, "{time} for {at}");
        assert!(near(&f[(160, 120)].0[..3], colour), "{at}: {:?}", f[(160, 120)]);
        assert!(near(&f[(160, 10)].0[..3], [255; 3]), "the white part is on top");
    }
    let sheet = look(&file, &Look { frames: Some(3), size: Some(320), ..Look::default() }).unwrap();
    assert_eq!(sheet.size, (320, 180), "two columns of 160x90, two rows");
    assert_eq!(sheet.about, "video of 0:03.0, 320x180. Frames, row by row: 0:00.5 0:01.5 | 0:02.5");
    let s = image::load_from_memory(&sheet.bytes).unwrap().into_rgb8();
    assert!(near(&s[(80, 60)].0, RED) && near(&s[(240, 60)].0, GREEN) && near(&s[(80, 150)].0, BLUE));
    let one = look(&file, &Look { at: Some(99.0), ..Look::default() }).unwrap();
    assert!(near(&image::load_from_memory(&one.bytes).unwrap().into_rgb8()[(160, 120)].0, BLUE));
}

#[test]
fn a_look_is_small_and_a_region_is_sharp() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("p.png");
    RgbImage::from_fn(2000, 1000, |x, y| Rgb(if x >= 1500 && y >= 500 { BLUE } else { RED })).save(&file).unwrap();
    let all = look(&file, &Look::default()).unwrap();
    assert_eq!((all.size, all.about.as_str()), ((768, 384), "2000x1000 original, shown 2.6x smaller"));
    let part = look(&file, &Look { region: Some([0.75, 0.5, 0.25, 0.5]), ..Look::default() }).unwrap();
    assert_eq!(
        (part.size, part.about.as_str()),
        ((500, 500), "2000x1000 original, region of 500x500, shown in full detail")
    );
    let s = image::load_from_memory(&part.bytes).unwrap().into_rgb8();
    assert!(near(&s[(0, 0)].0, BLUE));
    for bad in [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.5, 0.5], [0.0, 0.0, 500.0, 500.0], [f64::NAN, 0.0, 1.0, 1.0]] {
        assert!(look(&file, &Look { region: Some(bad), ..Look::default() }).is_err());
    }
}

#[test]
fn server_answers_and_survives_nonsense() {
    let dir = tempfile::tempdir().unwrap();
    let (good, bad) = (dir.path().join("p.png"), dir.path().join("bad.mp4"));
    RgbImage::from_pixel(10, 10, Rgb(RED)).save(&good).unwrap();
    std::fs::write(&bad, "no video").unwrap();
    let call = |id: u32, args: Value| {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"look","arguments":args}}).to_string()
    };
    let lines = [
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"x"}}).to_string(),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
        "nonsense".into(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string(),
        call(2, json!({"path": good})),
        call(3, json!({"path": bad})),
        call(4, json!({"path": "nowhere.png"})),
        call(5, json!({"path": good, "region": [1]})),
        json!({"jsonrpc":"2.0","id":6,"method":"other"}).to_string(),
    ];
    let mut out = Vec::new();
    serve(lines.join("\n").as_bytes(), &mut out, Path::new("unused"), None, None).unwrap();
    let out: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(out.iter().map(|v| v["id"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(out[0]["result"]["protocolVersion"], "x");
    assert_eq!(out[1]["result"]["tools"][0]["name"], "look");
    assert_eq!(out[2]["result"]["content"][0]["mimeType"], "image/png");
    for v in &out[3..6] {
        assert_eq!(v["result"]["isError"], true, "{v}");
    }
    assert_eq!(out[6]["error"]["code"], -32601);
}

#[test]
fn a_film_shows_its_pictures_in_order_and_can_jump_and_halt() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("v.mp4");
    make_video(&file);
    let film = claude_media::Film::play(&file, || {});
    let next = |colour: [u8; 3]| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if film.picture().is_some_and(|p| near(&p.get_pixel(10, 150).0[..3], colour)) {
                return;
            }
            assert!(std::time::Instant::now() < end, "{colour:?}: {:?}", film.reel());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let settles = |playing: bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while film.reel().playing != playing {
            assert!(std::time::Instant::now() < end, "{:?}", film.reel());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    next(RED);
    film.set_playing(false);
    settles(false);
    // Jumped to, not waited for: on a busy PC the film skips what is over, also a whole second of it.
    film.seek(1.5);
    next(GREEN);
    film.seek(2.5);
    next(BLUE);
    assert!((film.reel().at - 2.5).abs() < 0.01, "{:?}", film.reel());
    film.set_playing(true);
    settles(true);
    settles(false);
    assert!((film.reel().at - film.reel().seconds).abs() < 0.01, "it halts at the end: {:?}", film.reel());
    // Once more from the start.
    film.set_playing(true);
    next(RED);
}
