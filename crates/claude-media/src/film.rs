//! Plays a video file: the pictures are read one after the other with Windows' decoders (`video`), its sound goes to the player
//! of Windows (`sound`), and a clock holds them together. It counts as a sound: what starts later ends its sound and halts it.

use crate::{Video, sound};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{Foundation::TimeSpan, Media::Playback::MediaPlayer};

/// Where it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reel {
    /// Seconds.
    pub at: f64,
    /// 0 until the file is open.
    pub seconds: f64,
    pub playing: bool,
    pub failed: Option<String>,
}

#[derive(Default)]
struct Now {
    reel: Reel,
    /// The picture that has not been taken yet.
    picture: Option<RgbaImage>,
}

enum Step {
    Halt,
    Go,
    Seek(f64),
    Stop,
}

/// Dropping it stops it.
pub struct Film {
    now: Arc<Mutex<Now>>,
    steps: Sender<Step>,
}

impl Film {
    /// Starts at once. `tell` is called from another thread whenever there is something new.
    pub fn play(path: &Path, tell: impl Fn() + Send + 'static) -> Film {
        let (steps, rx) = channel();
        let now = Arc::new(Mutex::new(Now { reel: Reel { playing: true, ..Reel::default() }, picture: None }));
        let (set, path) = (now.clone(), path.to_owned());
        thread::spawn(move || {
            if let Err(why) = run(path, &set, &rx, &tell) {
                let mut now = set.lock().unwrap_or_else(PoisonError::into_inner);
                (now.reel.playing, now.reel.failed) = (false, Some(why));
                drop(now);
                tell();
            }
        });
        Film { now, steps }
    }

    pub fn reel(&self) -> Reel {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).reel.clone()
    }

    /// The newest picture, once.
    pub fn picture(&self) -> Option<RgbaImage> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).picture.take()
    }

    /// Goes on, from the start if it is over; or halts.
    pub fn set_playing(&self, go: bool) {
        let _ = self.steps.send(if go { Step::Go } else { Step::Halt });
    }

    pub fn seek(&self, to: f64) {
        let _ = self.steps.send(Step::Seek(to));
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.steps.send(Step::Stop);
    }
}

/// The sound of the file. `None`: it can't be played, and the pictures run without it.
struct Ear {
    player: MediaPlayer,
    /// The player tells its end here, which the clock knows better.
    _told: Receiver<sound::Step>,
}

impl Ear {
    fn open(path: &Path) -> Option<Ear> {
        if std::fs::metadata(path).ok()?.len() > sound::MOST {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let kind = match path.extension()?.to_str()?.to_lowercase().as_str() {
            "webm" => "video/webm",
            "mkv" => "video/x-matroska",
            "avi" => "video/avi",
            "wmv" => "video/x-ms-wmv",
            _ => "video/mp4",
        };
        let (done, told) = channel();
        let player = sound::player(&bytes, kind, sound::strength(), done).ok()?;
        Some(Ear { player, _told: told })
    }

    fn seek(&self, to: f64) {
        let to = TimeSpan { Duration: (to * 10_000_000.0) as i64 };
        let _ = self.player.PlaybackSession().and_then(|s| s.SetPosition(to));
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.player.Close();
    }
}

fn run(path: PathBuf, now: &Mutex<Now>, steps: &Receiver<Step>, tell: &dyn Fn()) -> Result<(), String> {
    let mut video = Video::open(&path)?;
    let seconds = video.seconds;
    let no = |e: windows::core::Error| format!("No picture: {}", e.message());
    let mut mine = sound::claim();
    let ear = Ear::open(&path);
    let mut volume = sound::strength();
    // The clock: it stood at `from` at the time `since`, and stands there while halted.
    let (mut from, mut since, mut playing) = (0.0_f64, Instant::now(), true);
    // The next picture, read and not yet due. `first`: the one to show whatever its time, after a start or a jump.
    let (mut next, mut over, mut first) = (None, false, true);
    loop {
        let at = if playing { from + since.elapsed().as_secs_f64() } else { from };
        let at = if seconds > 0.0 { at.min(seconds) } else { at };
        let mut due = None;
        loop {
            if next.is_none() && !over {
                next = video.read().map_err(no)?;
                over = next.is_none();
            }
            if !next.as_ref().is_some_and(|n: &(f64, _)| first || n.0 <= at) {
                break;
            }
            (due, first) = (next.take(), false);
        }
        let picture = due.map(|d| video.pixels(&d.1).map_err(no)).transpose()?;
        let ended = playing && (seconds > 0.0 && at >= seconds || over && next.is_none());
        if ended {
            (playing, from) = (false, if seconds > 0.0 { seconds } else { at });
            if let Some(ear) = &ear {
                let _ = ear.player.Pause();
            }
        }
        let changed = {
            let mut now = now.lock().unwrap_or_else(PoisonError::into_inner);
            let reel = Reel { at: if ended { from } else { at }, seconds, playing, failed: None };
            let changed = picture.is_some() || reel != now.reel;
            now.reel = reel;
            if picture.is_some() {
                now.picture = picture;
            }
            changed
        };
        if changed {
            tell();
        }
        let wait = match &next {
            Some(n) if playing => (n.0 - at).clamp(0.005, 0.05),
            _ if playing => 0.02,
            _ => 0.2,
        };
        let step = match steps.recv_timeout(Duration::from_secs_f64(wait)) {
            Ok(Step::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(step) => Some(step),
            Err(RecvTimeoutError::Timeout) => (playing && !sound::claimed(mine)).then_some(Step::Halt),
        };
        if volume != sound::strength() {
            volume = sound::strength();
            if let Some(ear) = &ear {
                let _ = ear.player.SetVolume(volume);
            }
        }
        let at = if playing { from + since.elapsed().as_secs_f64() } else { from };
        let jump = match step {
            Some(Step::Halt) if playing => {
                (from, playing) = (at, false);
                if let Some(ear) = &ear {
                    let _ = ear.player.Pause();
                }
                None
            }
            Some(Step::Go) if !playing => {
                (since, playing, mine) = (Instant::now(), true, sound::claim());
                let again = seconds > 0.0 && from >= seconds - 0.05;
                if let Some(ear) = &ear {
                    let _ = ear.player.Play();
                }
                again.then_some(0.0)
            }
            Some(Step::Seek(to)) => Some(to.clamp(0.0, seconds.max(0.0))),
            _ => None,
        };
        if let Some(to) = jump {
            video.seek(to).map_err(no)?;
            (from, since, next, over, first) = (to, Instant::now(), None, false, true);
            if let Some(ear) = &ear {
                ear.seek(to);
            }
        }
    }
}
