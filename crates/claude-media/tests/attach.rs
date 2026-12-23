use base64::{Engine, prelude::BASE64_STANDARD};
use claude_media::{attach_file, attach_pixels, is_picture};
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
