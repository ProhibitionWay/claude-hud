//! A picture the user gives to Claude: small enough to be cheap, large enough to read a screenshot.

use crate::{
    look::{encode, shrink},
    picture,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage, codecs::jpeg::JpegEncoder};
use std::{io::Cursor, path::Path};

/// Longest side in pixels.
const SIZE: u32 = 1568;
const PREVIEW: u32 = 160;

pub struct Attachment {
    pub base64: String,
    pub media_type: &'static str,
    pub size: (u32, u32),
    /// For the window: width, height, RGBA.
    pub preview: ([usize; 2], Vec<u8>),
}

pub fn attach_file(path: &Path) -> Result<Attachment, String> {
    attach(picture(path)?)
}

/// From the clipboard.
pub fn attach_pixels(width: u32, height: u32, rgba: Vec<u8>) -> Result<Attachment, String> {
    let image = RgbaImage::from_raw(width, height, rgba).filter(|i| !i.is_empty());
    attach(image.ok_or("the picture is broken")?.into())
}

/// A picture as it stands in a conversation, no larger than `side`: width, height, RGBA.
pub fn preview(base64: &str, side: u32) -> Result<([usize; 2], Vec<u8>), String> {
    let bytes = BASE64_STANDARD.decode(base64).map_err(|e| e.to_string())?;
    Ok(raw(image::load_from_memory(&bytes).map_err(|e| e.to_string())?, side))
}

/// As [`preview`], of a file.
pub fn preview_file(path: &std::path::Path, side: u32) -> Result<([usize; 2], Vec<u8>), String> {
    Ok(raw(crate::picture(path)?, side))
}

/// As [`preview_file`], of what was read from such a file.
pub fn preview_bytes(bytes: &[u8], side: u32) -> Result<([usize; 2], Vec<u8>), String> {
    let upright = || {
        let mut from = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?.into_decoder()?;
        let turned = from.orientation()?;
        let mut image = DynamicImage::from_decoder(from)?;
        image.apply_orientation(turned);
        Ok(image)
    };
    Ok(raw(upright().map_err(|e: image::ImageError| e.to_string())?, side))
}

/// A picture file as a small one, for a phone: a JPEG of a few kilobytes, or a PNG if one can see through it.
pub fn thumbnail(bytes: &[u8]) -> Result<Vec<u8>, String> {
    const SIDE: u32 = 400;
    let mut from = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    from.limits(Limits::default());
    let mut from = from.into_decoder().map_err(|e| e.to_string())?;
    let turned = from.orientation().map_err(|e| e.to_string())?;
    let mut image = DynamicImage::from_decoder(from).map_err(|e| e.to_string())?;
    image.apply_orientation(turned);
    let small = shrink(image, SIDE).into_rgba8();
    let mut out = Vec::new();
    if small.pixels().any(|p| p.0[3] < 255) {
        small.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|e| e.to_string())?;
    } else {
        let rgb = DynamicImage::from(small).into_rgb8();
        JpegEncoder::new_with_quality(&mut out, 78).encode_image(&rgb).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// A picture to know a video file by: a tenth into it, as the very first one is often black.
fn still(path: &std::path::Path) -> Result<DynamicImage, String> {
    let mut video = crate::Video::open(path)?;
    let at = (video.seconds / 10.0).min(2.0);
    Ok(video.frame(at)?.1.into())
}

/// As [`preview_file`], of a video.
pub fn video_preview(path: &std::path::Path, side: u32) -> Result<([usize; 2], Vec<u8>), String> {
    Ok(raw(still(path)?, side))
}

/// As [`thumbnail`], of a video: a JPEG.
pub fn video_thumbnail(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let small = shrink(still(path)?, 400).into_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 78).encode_image(&small).map_err(|e| e.to_string())?;
    Ok(out)
}

/// How large [`preview`] will make it, without making it.
pub fn size(base64: &str, side: u32) -> Option<[u32; 2]> {
    let bytes = BASE64_STANDARD.decode(base64).ok()?;
    let from = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    Some(within(from.into_dimensions().ok()?, side))
}

/// As [`size`], for [`preview_file`].
pub fn size_of_file(path: &Path, side: u32) -> Option<[u32; 2]> {
    let mut from = ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let (width, height) = from.dimensions();
    let turned = from.orientation().ok()?.to_exif() >= 5;
    Some(within(if turned { (height, width) } else { (width, height) }, side))
}

fn within((width, height): (u32, u32), side: u32) -> [u32; 2] {
    let less = (f64::from(side) / f64::from(width.max(height).max(1))).min(1.0);
    [width, height].map(|n| ((f64::from(n) * less).round() as u32).max(1))
}

fn raw(image: DynamicImage, side: u32) -> ([usize; 2], Vec<u8>) {
    let small = shrink(image, side).into_rgba8();
    ([small.width() as usize, small.height() as usize], small.into_raw())
}

fn attach(image: DynamicImage) -> Result<Attachment, String> {
    let image = shrink(image, SIZE);
    let (bytes, media_type) = encode(&image)?;
    let size = (image.width(), image.height());
    let preview = shrink(image, PREVIEW).into_rgba8();
    let preview = ([preview.width() as usize, preview.height() as usize], preview.into_raw());
    Ok(Attachment { base64: BASE64_STANDARD.encode(bytes), media_type, size, preview })
}
