//! Speech to text by whisper.cpp on this PC, for whoever has put it there: recorded while a key is held, written down after.
//! Nothing leaves the PC.

use crate::voice::{Heard, Problem};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{Win32::Media::Multimedia::mciSendStringW, core::PCWSTR};

/// As long as the terminal of Claude listens in one go.
const LONGEST: Duration = Duration::from_secs(600);
/// A chat that is no longer drawn hears no key any more: so long without a sign of it ends the recording.
const SILENT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct Whisper(Engine);

#[derive(Debug, Clone)]
enum Engine {
    Local {
        cli: PathBuf,
        model: PathBuf,
    },
    /// For tests, which open no microphone: these words were "said".
    Said(String),
}

impl Whisper {
    /// In `folder`: `bin` (or `bin\Release`) with `whisper-cli.exe`, and `models` with an English model.
    pub fn find(folder: &Path) -> Option<Whisper> {
        let bin = folder.join("bin");
        let cli = [bin.join("whisper-cli.exe"), bin.join("Release").join("whisper-cli.exe")];
        let models = ["ggml-small.en.bin", "ggml-base.en.bin"].map(|m| folder.join("models").join(m));
        let cli = cli.into_iter().find(|p| p.is_file())?;
        let model = models.into_iter().find(|p| p.is_file())?;
        Some(Whisper(Engine::Local { cli, model }))
    }

    pub fn pretend(words: &str) -> Whisper {
        Whisper(Engine::Said(words.into()))
    }

    /// The microphone is open from now on. `tell` is called from another thread.
    pub fn record(&self, tell: impl Fn(Heard) + Send + 'static) -> Take {
        let (tx, rx) = channel();
        let engine = self.0.clone();
        thread::spawn(move || {
            let problem = match run(&engine, &rx) {
                Ok(Some(text)) => {
                    tell(Heard::Text(text));
                    None
                }
                Ok(None) => None,
                Err(why) => Some(Problem::Whisper(why)),
            };
            tell(Heard::Ended(problem));
        });
        Take(tx)
    }
}

/// A recording. Dropping it throws it away.
#[derive(Debug)]
pub struct Take(Sender<Step>);

#[derive(Debug)]
enum Step {
    GoOn,
    Finish,
}

impl Take {
    /// The key is still held. Without this every other second the recording ends.
    pub fn go_on(&self) {
        let _ = self.0.send(Step::GoOn);
    }

    /// Writes down what was said until now.
    pub fn finish(self) {
        let _ = self.0.send(Step::Finish);
    }
}

/// `None`: thrown away.
fn run(engine: &Engine, end: &Receiver<Step>) -> Result<Option<String>, String> {
    let (cli, model) = match engine {
        Engine::Said(words) => return Ok(end.iter().any(|s| matches!(s, Step::Finish)).then(|| words.clone())),
        Engine::Local { cli, model } => (cli, model),
    };
    static TAKES: AtomicU64 = AtomicU64::new(0);
    let n = TAKES.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("claude-hud-voice-{}-{n}.wav", std::process::id()));
    let alias = format!("hud{n}");
    // The device of Windows belongs to the thread that opened it.
    mci(&format!("open new type waveaudio alias {alias}"))?;
    let saved = (|| {
        mci(&format!(
            "set {alias} time format ms bitspersample 16 channels 1 samplespersec 16000 bytespersec 32000 alignment 2"
        ))?;
        mci(&format!("record {alias}"))?;
        // Also ends after the longest time, and without a sign; what was said until then counts.
        let begun = Instant::now();
        loop {
            match end.recv_timeout(SILENT) {
                Ok(Step::GoOn) if begun.elapsed() < LONGEST => {}
                Ok(_) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
        }
        mci(&format!("stop {alias}"))?;
        mci(&format!("save {alias} \"{}\"", file.display()))?;
        Ok::<_, String>(true)
    })();
    let _ = mci(&format!("close {alias}"));
    let text = match saved {
        Ok(true) => write_down(cli, model, &file).map(Some),
        Ok(false) => Ok(None),
        Err(why) => Err(why),
    };
    let _ = std::fs::remove_file(&file);
    text
}

fn mci(command: &str) -> Result<(), String> {
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    // SAFETY: the text ends with a zero and lives over the call, and nothing is asked back.
    match unsafe { mciSendStringW(PCWSTR(wide.as_ptr()), None, None) } {
        0 => Ok(()),
        code => Err(format!("the microphone did not work (Windows error {code})")),
    }
}

fn write_down(cli: &Path, model: &Path, file: &Path) -> Result<String, String> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut run = Command::new(cli);
    run.arg("-m").arg(model).arg("-f").arg(file).args(["-nt", "-np", "-t", "8"]).creation_flags(NO_WINDOW);
    let out = run.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("it ended with {}", out.status));
    }
    Ok(words(&String::from_utf8_lossy(&out.stdout)))
}

/// Without what it writes for sounds that are no words, like `[BLANK_AUDIO]` or `(keyboard clicking)`.
fn words(out: &str) -> String {
    let sound = |l: &str| l.starts_with('[') && l.ends_with(']') || l.starts_with('(') && l.ends_with(')');
    let lines = out.lines().map(str::trim).filter(|l| !l.is_empty() && !sound(l));
    lines.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_no_words() {
        assert_eq!(
            words("\n Hello there.\n [BLANK_AUDIO]\n (typing)\n And (this) too.\n"),
            "Hello there. And (this) too."
        );
    }

    #[test]
    fn whisper_is_there_with_its_program_and_a_model() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Whisper::find(dir.path()).is_none());
        for file in ["bin/Release/whisper-cli.exe", "models/ggml-base.en.bin"] {
            let file = dir.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        assert!(Whisper::find(dir.path()).is_some());
    }
}
