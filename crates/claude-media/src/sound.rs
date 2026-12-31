//! Plays a sound file, with the player of Windows. One at a time: a new one ends the one before, in whatever window it was.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};
use windows::{
    Foundation::TypedEventHandler,
    Media::{Core::MediaSource, Playback::MediaPlayer},
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    core::{HSTRING, IInspectable, Ref},
};

/// The endings that Windows plays by itself, with what it wants to hear about them.
const KINDS: &[(&str, &str)] = &[
    ("wav", "audio/wav"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("flac", "audio/flac"),
    ("wma", "audio/x-ms-wma"),
    ("ogg", "audio/ogg"),
    ("opus", "audio/ogg"),
];
/// It is held in memory while it plays.
pub(crate) const MOST: u64 = 256 << 20;

/// The one that was started last.
static LATEST: AtomicU64 = AtomicU64::new(0);
/// Of all sounds, also of the one that plays. The bits of a number from 0 to 1.
static VOLUME: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

pub fn volume() -> f32 {
    f32::from_bits(VOLUME.load(Ordering::Relaxed))
}

/// 0 to 1.
pub fn set_volume(to: f32) {
    VOLUME.store(to.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

/// What the player gets: an ear hears a tenth of the strength as about half as loud, so half the way is a quarter.
pub(crate) fn strength() -> f64 {
    f64::from(volume()).powi(2)
}

/// A sign of the app itself, from a wave file in memory, with a volume of its own from 0 to 1. What else plays goes on.
pub fn signal(wave: Vec<u8>, volume: f32) {
    thread::spawn(move || {
        let (done, over) = channel();
        let strength = f64::from(volume.clamp(0.0, 1.0)).powi(2);
        if let Ok(player) = player(&wave, "audio/wav", strength, done) {
            let _ = over.recv_timeout(Duration::from_secs(15));
            let _ = player.Close();
        }
    });
}

/// Told by the name, like Windows does.
pub fn is_sound(path: &Path) -> bool {
    kind(path).is_some()
}

fn kind(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_lowercase();
    KINDS.iter().find(|k| k.0 == ending).map(|k| k.1)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Playing {
    /// How much of it is over, 0 to 1.
    At(f32),
    /// To its end, or it was stopped.
    Over,
    Failed(String),
}

pub(crate) enum Step {
    Stop,
    Ended,
    Failed,
}

/// Ends the sound that plays: what calls this is the latest one now.
pub(crate) fn claim() -> u64 {
    LATEST.fetch_add(1, Ordering::Relaxed) + 1
}

/// Whether nothing has started since.
pub(crate) fn claimed(mine: u64) -> bool {
    LATEST.load(Ordering::Relaxed) == mine
}

/// Dropping it stops it.
pub struct Sound {
    now: Arc<Mutex<Playing>>,
    steps: Sender<Step>,
}

impl Sound {
    /// `tell` is called from another thread whenever `now` has something new.
    pub fn play(path: &Path, tell: impl Fn() + Send + 'static) -> Sound {
        Sound::start(path, strength, tell)
    }

    fn start(path: &Path, volume: fn() -> f64, tell: impl Fn() + Send + 'static) -> Sound {
        let mine = claim();
        let (steps, rx) = channel();
        let now = Arc::new(Mutex::new(Playing::At(0.0)));
        let (set, done, path) = (now.clone(), steps.clone(), path.to_owned());
        thread::spawn(move || {
            let put = |p| {
                *set.lock().unwrap_or_else(PoisonError::into_inner) = p;
                tell();
            };
            put(match run(path, volume, mine, done, &rx, |at| put(Playing::At(at))) {
                Ok(()) => Playing::Over,
                Err(why) => Playing::Failed(why),
            });
        });
        Sound { now, steps }
    }

    pub fn stop(&self) {
        let _ = self.steps.send(Step::Stop);
    }

    pub fn now(&self) -> Playing {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    path: PathBuf,
    volume: fn() -> f64,
    mine: u64,
    done: Sender<Step>,
    steps: &Receiver<Step>,
    at: impl Fn(f32),
) -> Result<(), String> {
    let no = |e: std::io::Error| format!("It can't be read: {e}");
    if std::fs::metadata(&path).map_err(no)?.len() > MOST {
        return Err(format!("It is larger than {} MB", MOST >> 20));
    }
    // From memory: a file that is played can't be written anew, and Claude may just make a better one.
    let bytes = std::fs::read(&path).map_err(no)?;
    let player = player(&bytes, kind(&path).unwrap_or_default(), volume(), done)
        .map_err(|e| format!("Windows can't play it: {}", e.message()))?;
    let mut set = volume();
    let result = loop {
        match steps.recv_timeout(Duration::from_millis(50)) {
            Ok(Step::Stop | Step::Ended) | Err(RecvTimeoutError::Disconnected) => break Ok(()),
            Ok(Step::Failed) => break Err("Windows can't play this file".into()),
            Err(RecvTimeoutError::Timeout) if LATEST.load(Ordering::Relaxed) != mine => break Ok(()),
            Err(RecvTimeoutError::Timeout) => {
                if set != volume() {
                    set = volume();
                    let _ = player.SetVolume(set);
                }
                at(share(&player).unwrap_or(0.0));
            }
        }
    };
    let _ = player.Close();
    result
}

pub(crate) fn player(bytes: &[u8], kind: &str, volume: f64, done: Sender<Step>) -> windows::core::Result<MediaPlayer> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let player = MediaPlayer::new()?;
    // Else the media keys of the keyboard and the volume display of Windows are about it.
    player.CommandManager()?.SetIsEnabled(false)?;
    player.SetVolume(volume)?;
    let ended = done.clone();
    player.MediaEnded(&TypedEventHandler::new(move |_: Ref<MediaPlayer>, _: Ref<IInspectable>| {
        let _ = ended.send(Step::Ended);
        Ok(())
    }))?;
    player.MediaFailed(&TypedEventHandler::new(move |_: Ref<MediaPlayer>, _| {
        let _ = done.send(Step::Failed);
        Ok(())
    }))?;
    player.SetSource(&MediaSource::CreateFromStream(&stream, &HSTRING::from(kind))?)?;
    player.Play()?;
    Ok(player)
}

fn share(player: &MediaPlayer) -> windows::core::Result<f32> {
    let session = player.PlaybackSession()?;
    let (at, all) = (session.Position()?.Duration, session.NaturalDuration()?.Duration);
    Ok(if all > 0 { (at as f32 / all as f32).clamp(0.0, 1.0) } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_sound_is_told_by_its_name() {
        for (name, is) in [("a.wav", true), ("b.MP3", true), ("c.png", false), ("wav", false), ("d.wav.txt", false)] {
            assert_eq!(is_sound(Path::new(name)), is, "{name}");
        }
    }

    /// A wave file of silence, as our own sounds are: 48 kHz, stereo, 24 bit.
    fn silence(seconds: f32) -> Vec<u8> {
        let data = (48_000.0 * seconds) as u32 * 6;
        let mut all = Vec::new();
        all.extend(b"RIFF");
        all.extend((36 + data).to_le_bytes());
        all.extend(b"WAVEfmt ");
        all.extend(16_u32.to_le_bytes());
        for short in [1_u16, 2] {
            all.extend(short.to_le_bytes());
        }
        all.extend(48_000_u32.to_le_bytes());
        all.extend((48_000_u32 * 6).to_le_bytes());
        for short in [6_u16, 24] {
            all.extend(short.to_le_bytes());
        }
        all.extend(b"data");
        all.extend(data.to_le_bytes());
        all.resize(all.len() + data as usize, 0);
        all
    }

    fn until(s: &Sound, what: impl Fn(&Playing) -> bool) -> Playing {
        let end = Instant::now() + Duration::from_secs(15);
        while !what(&s.now()) {
            assert!(Instant::now() < end, "{:?}", s.now());
            thread::sleep(Duration::from_millis(10));
        }
        s.now()
    }

    /// `SOUND`: a file of one's own, played without being heard.
    #[test]
    #[ignore = "needs a sound card"]
    fn it_plays_to_its_end_or_until_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, silence(1.0)).unwrap();
        let play = |p: &Path| Sound::start(p, || 0.0, || ());
        let half = |p: &Playing| matches!(p, Playing::At(at) if *at > 0.3);
        let s = play(&path);
        until(&s, half);
        std::fs::write(&path, silence(1.0)).expect("it can be made anew while it plays");
        assert_eq!(until(&s, |p| !matches!(p, Playing::At(_))), Playing::Over);

        std::fs::write(&path, silence(60.0)).unwrap();
        let (one, began) = (play(&path), Instant::now());
        until(&one, |p| matches!(p, Playing::At(at) if *at > 0.0));
        let two = play(&path);
        assert_eq!(until(&one, |p| !matches!(p, Playing::At(_))), Playing::Over);
        assert!(began.elapsed() < Duration::from_secs(10));
        until(&two, |p| matches!(p, Playing::At(at) if *at > 0.0));

        std::fs::write(&path, "no sound").unwrap();
        for p in [path, dir.path().join("gone.wav")] {
            assert!(matches!(until(&play(&p), |p| !matches!(p, Playing::At(_))), Playing::Failed(_)));
        }
        if let Some(own) = std::env::var_os("SOUND") {
            let s = play(Path::new(&own));
            until(&s, |p| matches!(p, Playing::At(at) if *at > 0.0));
        }
    }
}
