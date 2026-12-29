//! Sounds as games take them: reads what ComfyUI made with Windows' own decoders, and writes a plain `.wav`.

use crate::video::start;
use std::path::Path;
use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
/// Quieter than this is silence: -60 dB.
const SILENCE: i32 = 33;

/// 16 bits, the channels one after the other.
pub struct Wave {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl Wave {
    pub fn read(file: &Path) -> Result<Wave, String> {
        Wave::try_read(file).map_err(|e| format!("The sound can't be read: {}", e.message()))
    }

    fn try_read(file: &Path) -> windows::core::Result<Wave> {
        start()?;
        let full = std::path::absolute(file)?;
        let mut samples = Vec::new();
        let (rate, channels);
        // SAFETY: COM calls with valid arguments; every result is checked. A buffer stays locked while its bytes are copied.
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(full.as_os_str()), None)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(AUDIO, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            reader.SetCurrentMediaType(AUDIO, None, &wanted)?;
            let now = reader.GetCurrentMediaType(AUDIO)?;
            rate = now.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            channels = now.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
            loop {
                let (mut flags, mut sample) = (0, None);
                reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if let Some(s) = sample {
                    let buffer = s.ConvertToContiguousBuffer()?;
                    let (mut from, mut len) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut from, None, Some(&mut len))?;
                    let bytes = std::slice::from_raw_parts(from, len as usize);
                    samples.extend(bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)));
                    buffer.Unlock()?;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
        Ok(Wave { rate: rate.max(1), channels: (channels as u16).max(1), samples })
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.channels) / f64::from(self.rate)
    }

    /// The loudest place, 0 to 1.
    pub fn peak(&self) -> f64 {
        f64::from(self.samples.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0)) / 32768.0
    }

    /// Without the silence before and after it; a short tail stays. All silent: as it is.
    pub fn trim(&mut self) {
        let loud = |s: &i16| i32::from(*s).abs() > SILENCE;
        let (Some(first), Some(last)) = (self.samples.iter().position(loud), self.samples.iter().rposition(loud))
        else {
            return;
        };
        let step = usize::from(self.channels);
        let tail = self.rate as usize / 20;
        let end = ((last / step + 1 + tail) * step).min(self.samples.len());
        self.samples = self.samples[first / step * step..end].to_vec();
    }

    pub fn wav(&self) -> Vec<u8> {
        let size = self.samples.len() as u32 * 2;
        let block = self.channels * 2;
        let mut out = Vec::with_capacity(44 + size as usize);
        out.extend(b"RIFF");
        out.extend((36 + size).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16_u32.to_le_bytes());
        out.extend(1_u16.to_le_bytes());
        out.extend(self.channels.to_le_bytes());
        out.extend(self.rate.to_le_bytes());
        out.extend((self.rate * u32::from(block)).to_le_bytes());
        out.extend(block.to_le_bytes());
        out.extend(16_u16.to_le_bytes());
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        out.extend(self.samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }
}
