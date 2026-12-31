//! Single frames of a video, read with Windows' own decoders (Media Foundation).

use image::{RgbaImage, imageops};
use std::path::Path;
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
    },
    core::{GUID, HSTRING},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SECOND: f64 = 10_000_000.0;

pub struct Video {
    reader: IMFSourceReader,
    pub seconds: f64,
    /// As it is shown.
    pub size: (u32, u32),
    turned: u32,
    /// Left, top, width, height of what is meant to be seen: decoders add lines at the bottom.
    visible: Option<[u32; 4]>,
}

/// Makes Media Foundation ready for this thread. Needed once per thread, more often does no harm.
pub(crate) fn start() -> windows::core::Result<()> {
    // SAFETY: plain start calls. "Already started another way" is fine: Media Foundation works in both kinds of threads.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)
    }
}

fn pair(t: &IMFMediaType, key: &GUID) -> Option<(u32, u32)> {
    // SAFETY: reads a number.
    let v = unsafe { t.GetUINT64(key) }.ok()?;
    Some(((v >> 32) as u32, v as u32))
}

impl Video {
    pub fn open(path: &Path) -> Result<Video, String> {
        Video::try_open(path).map_err(|e| format!("Windows can't play {}: {}", path.display(), e.message()))
    }

    fn try_open(path: &Path) -> windows::core::Result<Video> {
        start()?;
        let full = std::path::absolute(path)?;
        // `canonicalize` gives `\\?\C:\...`, which Windows' player takes for a place in the network.
        let full = match full.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
            Some(plain) if plain.as_bytes().get(1) == Some(&b':') => plain.into(),
            _ => full,
        };
        // SAFETY: COM calls with valid arguments; every result is checked.
        unsafe {
            let mut options = None;
            MFCreateAttributes(&mut options, 1)?;
            let options = options.ok_or_else(windows::core::Error::empty)?;
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(full.as_os_str()), &options)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let native = reader.GetNativeMediaType(VIDEO, 0)?;
            let turned = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            let mut area = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            let visible = native.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).ok().map(|()| {
                let at = |o: MFOffset| u32::try_from(o.value).unwrap_or(0);
                [at(area.OffsetX), at(area.OffsetY), area.Area.cx as u32, area.Area.cy as u32]
            });
            // Without that note, the size in the file is the one to show.
            let visible = visible.or_else(|| pair(&native, &MF_MT_FRAME_SIZE).map(|(w, h)| [0, 0, w, h]));
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
            let whole = pair(&reader.GetCurrentMediaType(VIDEO)?, &MF_MT_FRAME_SIZE).unwrap_or_default();
            let (w, h) = visible.map_or(whole, |v| (v[2], v[3]));
            let size = if turned % 180 == 90 { (h, w) } else { (w, h) };
            let length = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION);
            let seconds = length.ok().and_then(|v| u64::try_from(&v).ok()).map_or(0.0, |v| v as f64 / SECOND);
            Ok(Video { reader, seconds, size, turned, visible })
        }
    }

    /// The frame on screen at `at` seconds, with its own time.
    pub fn frame(&mut self, at: f64) -> Result<(f64, RgbaImage), String> {
        match self.try_frame(at) {
            Ok(Some(f)) => Ok(f),
            Ok(None) => Err(format!("no picture at {at:.1} s")),
            Err(e) => Err(format!("no picture at {at:.1} s: {}", e.message())),
        }
    }

    fn try_frame(&mut self, at: f64) -> windows::core::Result<Option<(f64, RgbaImage)>> {
        let goal = (at * SECOND) as i64;
        let mut last: Option<(i64, IMFSample)> = None;
        // SAFETY: COM calls with valid arguments; every result is checked.
        unsafe {
            // Goes to a full picture before the goal; from there we read on.
            self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(goal))?;
            loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
                if let Some(s) = sample {
                    if time > goal && last.is_some() {
                        break;
                    }
                    let enough = time + s.GetSampleDuration().unwrap_or(0) > goal;
                    last = Some((time, s));
                    if enough {
                        break;
                    }
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
        last.map(|(time, s)| Ok((time as f64 / SECOND, self.pixels(&s)?))).transpose()
    }

    /// To a full picture at or before `to`, in seconds: `read` goes on from there.
    pub(crate) fn seek(&mut self, to: f64) -> windows::core::Result<()> {
        let goal = (to * SECOND) as i64;
        // SAFETY: a COM call with valid arguments.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(goal)) }
    }

    /// The next picture and its time. `None`: there are no more.
    pub(crate) fn read(&mut self) -> windows::core::Result<Option<(f64, IMFSample)>> {
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: COM calls with valid arguments; the result is checked.
            unsafe { self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
            if let Some(sample) = sample {
                return Ok(Some((time as f64 / SECOND, sample)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
    }

    pub(crate) fn pixels(&self, sample: &IMFSample) -> windows::core::Result<RgbaImage> {
        // SAFETY: the buffer stays locked while its bytes are read, and only `len` of them are.
        let (w, h, stride, data) = unsafe {
            // The size can change in the middle of a video.
            let t = self.reader.GetCurrentMediaType(VIDEO)?;
            let (w, h) = pair(&t, &MF_MT_FRAME_SIZE).unwrap_or_default();
            let stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w as i32 * 4, |s| s as i32);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut start, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut start, None, Some(&mut len))?;
            let data = std::slice::from_raw_parts(start, len as usize).to_vec();
            buffer.Unlock()?;
            (w, h, stride, data)
        };
        let row = stride.unsigned_abs() as usize;
        let image = RgbaImage::from_fn(w, h, |x, y| {
            // A negative stride means the lowest row comes first.
            let y = if stride < 0 { h - 1 - y } else { y } as usize;
            let i = y * row + x as usize * 4;
            data.get(i..i + 3).map_or(image::Rgba([0, 0, 0, 255]), |p| image::Rgba([p[2], p[1], p[0], 255]))
        });
        let image = match self.visible {
            Some([x, y, vw, vh]) if x + vw <= w && y + vh <= h && (vw, vh) != (w, h) => {
                imageops::crop_imm(&image, x, y, vw, vh).to_image()
            }
            _ => image,
        };
        Ok(match self.turned {
            90 => imageops::rotate90(&image),
            180 => imageops::rotate180(&image),
            270 => imageops::rotate270(&image),
            _ => image,
        })
    }
}
