//! Pictures and videos. `look` makes the small images Claude asks for, `desk` runs programs where nobody sees them,
//! `code` finds C++ in Unreal projects, `assets` tells which models this PC could make assets with, `server` offers the tools to Claude over MCP.

pub mod assets;
mod attach;
mod code;
mod desk;
mod film;
mod look;
mod server;
mod sound;
pub mod spell;
mod video;
mod voice;
mod whisper;

pub use attach::{
    Attachment, attach_file, attach_pixels, preview, preview_bytes, preview_file, size, size_of_file, thumbnail,
    video_preview, video_thumbnail,
};
pub use code::Code;
pub use desk::{Desk, helper as desk_helper};
pub use film::{Film, Reel};
pub use look::{Look, Seen, look};
pub use server::serve;
pub use sound::{Playing, Sound, is_sound, set_volume, signal, volume};
pub use video::Video;
pub use voice::{Heard, Problem, Voice};
pub use whisper::{Take, Whisper};

use image::{DynamicImage, ImageDecoder, ImageReader};
use std::path::Path;

/// Told by the name, like Windows does.
pub fn is_video(path: &Path) -> bool {
    has_ending(path, &["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "ts", "m2ts", "3gp"])
}

/// A picture Claude can get. The same formats as the `image` features in Cargo.toml.
pub fn is_picture(path: &Path) -> bool {
    has_ending(path, &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "ico"])
}

fn has_ending(path: &Path, list: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| list.contains(&e.to_lowercase().as_str()))
}

/// The upright picture: cameras only note which way they were held.
pub fn picture(path: &Path) -> Result<DynamicImage, String> {
    let open = || {
        let mut from = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let turned = from.orientation()?;
        let mut image = DynamicImage::from_decoder(from)?;
        image.apply_orientation(turned);
        Ok(image)
    };
    open().map_err(|e: image::ImageError| format!("{}: {e}", path.display()))
}
