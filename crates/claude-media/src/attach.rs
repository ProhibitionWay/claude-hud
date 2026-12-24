//! A picture the user gives to Claude: small enough to be cheap, large enough to read a screenshot.

use crate::{
    look::{encode, shrink},
    picture,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use image::{DynamicImage, RgbaImage};
use std::path::Path;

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
