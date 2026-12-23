//! One look at a picture or video, as small as the question allows.

use crate::{Video, is_video, picture};
use image::{DynamicImage, ImageFormat, RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::{io::Cursor, path::Path};

/// A picture up to this many bytes is sent without loss.
const LOSSLESS: usize = 500_000;

#[derive(Debug, Clone, Default)]
pub struct Look {
    /// Left, top, width, height as shares (0 to 1) of the whole.
    pub region: Option<[f64; 4]>,
    /// Longest side of the result in pixels. Nothing is ever enlarged.
    pub size: Option<u32>,
    /// One frame of a video, in seconds.
    pub at: Option<f64>,
    /// So many frames between `from` and `to`, on one sheet.
    pub frames: Option<u32>,
    pub from: Option<f64>,
    pub to: Option<f64>,
}

pub struct Seen {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    /// What Claude has to know about it, in one or two lines.
    pub about: String,
    pub size: (u32, u32),
}

pub fn look(path: &Path, l: &Look) -> Result<Seen, String> {
    if !path.is_file() {
        return Err(format!("no such file: {}", path.display()));
    }
    let (image, about) = if is_video(path) { video(path, l)? } else { still(picture(path)?, l, 768)? };
    let (bytes, media_type) = encode(&image)?;
    Ok(Seen { bytes, media_type, about, size: (image.width(), image.height()) })
}

pub(crate) fn still(image: DynamicImage, l: &Look, size: u32) -> Result<(DynamicImage, String), String> {
    let whole = (image.width(), image.height());
    let part = crop(image, l.region)?;
    let cut = (part.width(), part.height());
    let small = shrink(part, l.size.unwrap_or(size));
    let mut about = format!("{}x{} original", whole.0, whole.1);
    if cut != whole {
        about += &format!(", region of {}x{}", cut.0, cut.1);
    }
    let factor = f64::from(cut.0) / f64::from(small.width());
    about += &if factor > 1.01 { format!(", shown {factor:.1}x smaller") } else { ", shown in full detail".into() };
    Ok((small, about))
}

fn crop(image: DynamicImage, region: Option<[f64; 4]>) -> Result<DynamicImage, String> {
    let Some([x, y, w, h]) = region else { return Ok(image) };
    if ![x, y, w, h].iter().all(|v| (0.0..=1.0).contains(v)) || w == 0.0 || h == 0.0 || x >= 1.0 || y >= 1.0 {
        return Err("region is [left, top, width, height], each a share from 0 to 1".into());
    }
    let (iw, ih) = (f64::from(image.width()), f64::from(image.height()));
    let (left, top) = ((x * iw) as u32, (y * ih) as u32);
    let width = ((w * iw).round() as u32).clamp(1, image.width() - left);
    let height = ((h * ih).round() as u32).clamp(1, image.height() - top);
    Ok(image.crop_imm(left, top, width, height))
}

pub(crate) fn shrink(image: DynamicImage, size: u32) -> DynamicImage {
    let size = size.clamp(16, 2576);
    if image.width().max(image.height()) <= size { image } else { image.resize(size, size, FilterType::CatmullRom) }
}

fn video(path: &Path, l: &Look) -> Result<(DynamicImage, String), String> {
    let mut v = Video::open(path)?;
    let length = v.seconds;
    let head = format!("video of {}, {}x{}", clock(length), v.size.0, v.size.1);
    if let Some(at) = l.at {
        let (time, frame) = v.frame(at.clamp(0.0, length))?;
        let (image, about) = still(frame.into(), l, 768)?;
        return Ok((image, format!("{head}. Frame at {}: {about}", clock(time))));
    }
    let from = l.from.unwrap_or(0.0).clamp(0.0, length);
    let to = l.to.unwrap_or(length).clamp(from, length);
    let count = l.frames.unwrap_or(9).clamp(1, 36);
    let columns = f64::from(count).sqrt().ceil() as u32;
    let rows = count.div_ceil(columns);
    let cell = l.size.unwrap_or(1024).clamp(64, 2576) / columns;
    let (mut sheet, mut times) = (RgbaImage::new(0, 0), Vec::new());
    for i in 0..count {
        // The middle of each part: the first and last frame are often black.
        let at = from + (to - from) * (f64::from(i) + 0.5) / f64::from(count);
        let (time, frame) = v.frame(at)?;
        let small = shrink(crop(frame.into(), l.region)?, cell).into_rgba8();
        if i == 0 {
            let back = image::Rgba([0, 0, 0, 255]);
            sheet = RgbaImage::from_pixel(small.width() * columns, small.height() * rows, back);
        }
        let (x, y) = (small.width() * (i % columns), small.height() * (i / columns));
        image::imageops::replace(&mut sheet, &small, x.into(), y.into());
        times.push(clock(time));
    }
    let rows: Vec<String> = times.chunks(columns as usize).map(|r| r.join(" ")).collect();
    Ok((sheet.into(), format!("{head}. Frames, row by row: {}", rows.join(" | "))))
}

/// 75.25 -> "1:15.2"
fn clock(seconds: f64) -> String {
    let tenths = (seconds * 10.0).floor() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

pub(crate) fn encode(image: &DynamicImage) -> Result<(Vec<u8>, &'static str), String> {
    let mut png = Vec::new();
    image.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).map_err(|e| e.to_string())?;
    if png.len() <= LOSSLESS {
        return Ok((png, "image/png"));
    }
    let mut jpeg = Vec::new();
    let rgb = image.to_rgb8();
    JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok((jpeg, "image/jpeg"))
}
