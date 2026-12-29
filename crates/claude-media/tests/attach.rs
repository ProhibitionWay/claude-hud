use base64::{Engine, prelude::BASE64_STANDARD};
use claude_media::{attach_file, attach_pixels, is_picture, thumbnail};
use std::path::Path;

#[test]
fn a_screenshot_gets_smaller_and_a_small_picture_stays() {
    let a = attach_pixels(3840, 2160, [20, 40, 230, 255].repeat(3840 * 2160)).unwrap();
    assert_eq!((a.size, a.media_type), ((1568, 882), "image/png"));
    let sent = image::load_from_memory(&BASE64_STANDARD.decode(&a.base64).unwrap()).unwrap().into_rgb8();
    assert_eq!((sent.dimensions(), sent[(700, 400)].0), ((1568, 882), [20, 40, 230]));
    assert_eq!((a.preview.0, a.preview.1.len()), ([160, 90], 160 * 90 * 4));
    assert_eq!(attach_pixels(30, 20, vec![255; 30 * 20 * 4]).unwrap().size, (30, 20));
}

#[test]
fn what_is_no_picture_is_refused() {
    assert!(attach_pixels(30, 20, vec![0; 7]).is_err());
    assert!(attach_pixels(0, 0, Vec::new()).is_err());
    assert!(attach_file(Path::new("Cargo.toml")).is_err());
    assert!(is_picture(Path::new("a/B.PNG")) && !is_picture(Path::new("a/png")));
}

#[test]
fn a_thumbnail_is_a_few_kilobytes() {
    let file = |alpha: u8| {
        let mut out = std::io::Cursor::new(Vec::new());
        let dot = |x: u32, y: u32| image::Rgba([((x * 7) ^ (y * 3)) as u8, (x / 9) as u8, (y / 5) as u8, alpha]);
        image::RgbaImage::from_fn(1600, 900, dot).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let (whole, small) = (file(255), thumbnail(&file(255)).unwrap());
    assert!(small.len() < 60_000 && whole.len() > 5 * small.len(), "{} of {}", small.len(), whole.len());
    let seen = image::load_from_memory(&small).unwrap();
    assert_eq!((seen.width(), seen.height()), (400, 225));
    // One can still see through it.
    assert_eq!(image::load_from_memory(&thumbnail(&file(90)).unwrap()).unwrap().into_rgba8()[(9, 9)].0[3], 90);
    assert!(thumbnail(b"no picture").is_err());
}
