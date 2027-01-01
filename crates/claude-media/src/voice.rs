//! Speech to text, by the dictation that comes with Windows. The microphone is open only between `start` and the end.

use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::Duration,
};
use windows::{
    Foundation::TypedEventHandler,
    Media::SpeechRecognition::{SpeechRecognitionResultStatus as Status, SpeechRecognizer},
    core::{Error, HRESULT, Result},
};

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The microphone is open.
    Listening,
    /// What it may become, while somebody speaks.
    Guess(String),
    Text(String),
    /// The last one. Also after a longer silence.
    Ended(Option<Problem>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// "Online speech recognition" is off in the Windows settings.
    SpeechOff,
    Microphone,
    Other(String),
    /// whisper.cpp, or the recording for it.
    Whisper(String),
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Problem::SpeechOff => "Windows needs \"Online speech recognition\" turned on to write what you say.".into(),
            Problem::Microphone => "Windows does not let the app use a microphone, or there is none.".into(),
            Problem::Other(e) => format!("Windows could not listen: {e}"),
            Problem::Whisper(e) => format!("whisper.cpp could not write it down: {e}"),
        }
    }

    /// The page of the Windows settings that helps.
    pub fn page(&self) -> Option<&'static str> {
        match self {
            Problem::SpeechOff => Some("ms-settings:privacy-speech"),
            Problem::Microphone => Some("ms-settings:privacy-microphone"),
            Problem::Other(_) | Problem::Whisper(_) => None,
        }
    }

    fn of(e: &Error) -> Problem {
        // The speech privacy policy was not accepted.
        const POLICY: HRESULT = HRESULT(0x8004_5509_u32 as i32);
        const DENIED: HRESULT = HRESULT(0x8007_0005_u32 as i32);
        match e.code() {
            POLICY => Problem::SpeechOff,
            DENIED => Problem::Microphone,
            _ => Problem::Other(e.to_string()),
        }
    }

    fn after(status: Status) -> Option<Problem> {
        match status {
            Status::Success | Status::UserCanceled | Status::TimeoutExceeded | Status::PauseLimitExceeded => None,
            Status::MicrophoneUnavailable => Some(Problem::Microphone),
            Status::NetworkFailure => Some(Problem::Other("no connection to the speech service".into())),
            Status::TopicLanguageNotSupported => Some(Problem::Other("it has no dictation for your language".into())),
            Status::AudioQualityFailure => Some(Problem::Other("the sound is too poor".into())),
            Status(n) => Some(Problem::Other(format!("reason {n}"))),
        }
    }
}

enum Step {
    Stop,
    Completed(Status),
}

/// Dropping it closes the microphone too.
pub struct Voice(Sender<Step>);

impl Voice {
    /// `tell` is called from other threads.
    pub fn start(tell: impl Fn(Heard) + Send + Sync + Clone + 'static) -> Voice {
        let (tx, rx) = channel();
        let done = tx.clone();
        thread::spawn(move || {
            let problem = listen(&tell, done, &rx).unwrap_or_else(|e| Some(Problem::of(&e)));
            tell(Heard::Ended(problem));
        });
        Voice(tx)
    }

    /// What was said until now still comes, then the end.
    pub fn stop(&self) {
        let _ = self.0.send(Step::Stop);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Without rules of our own Windows takes down free text.
fn recognizer(tell: &(impl Fn(Heard) + Send + Sync + Clone + 'static)) -> Result<(SpeechRecognizer, Option<Problem>)> {
    let r = SpeechRecognizer::new()?;
    let guess = tell.clone();
    r.HypothesisGenerated(&TypedEventHandler::new(
        move |_,
              e: windows::core::Ref<
            '_,
            windows::Media::SpeechRecognition::SpeechRecognitionHypothesisGeneratedEventArgs,
        >| {
            guess(Heard::Guess(e.ok()?.Hypothesis()?.Text()?.to_string()));
            Ok(())
        },
    ))?;
    let text = tell.clone();
    r.ContinuousRecognitionSession()?.ResultGenerated(&TypedEventHandler::new(
        move |_,
              e: windows::core::Ref<
            '_,
            windows::Media::SpeechRecognition::SpeechContinuousRecognitionResultGeneratedEventArgs,
        >| {
            text(Heard::Text(e.ok()?.Result()?.Text()?.to_string()));
            Ok(())
        },
    ))?;
    let ready = r.CompileConstraintsAsync()?.join()?.Status()?;
    Ok((r, Problem::after(ready)))
}

fn listen(
    tell: &(impl Fn(Heard) + Send + Sync + Clone + 'static),
    done: Sender<Step>,
    steps: &Receiver<Step>,
) -> Result<Option<Problem>> {
    let (r, problem) = recognizer(tell)?;
    if problem.is_some() {
        return Ok(problem);
    }
    let session = r.ContinuousRecognitionSession()?;
    session.Completed(&TypedEventHandler::new(
        move |_,
              e: windows::core::Ref<
            '_,
            windows::Media::SpeechRecognition::SpeechContinuousRecognitionCompletedEventArgs,
        >| {
            let _ = done.send(Step::Completed(e.ok()?.Status()?));
            Ok(())
        },
    ))?;
    // Stopped before it began.
    if steps.try_recv().is_ok() {
        return Ok(None);
    }
    session.StartAsync()?.join()?;
    tell(Heard::Listening);
    let status = match steps.recv() {
        Ok(Step::Completed(status)) => status,
        _ => {
            session.StopAsync()?.join()?;
            loop {
                match steps.recv_timeout(Duration::from_secs(3)) {
                    Ok(Step::Completed(status)) => break status,
                    Ok(Step::Stop) => {}
                    Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break Status::Success,
                }
            }
        }
    };
    Ok(Problem::after(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_of_windows_names_the_page_that_helps() {
        let of = |code: u32| Problem::of(&Error::from_hresult(HRESULT(code as i32)));
        assert_eq!(of(0x8004_5509).page(), Some("ms-settings:privacy-speech"));
        assert_eq!(of(0x8007_0005), Problem::Microphone);
        assert!(matches!(of(0x8000_4005), Problem::Other(_)));
        assert_eq!(Problem::after(Status::TimeoutExceeded), None, "silence is no problem");
        assert_eq!(Problem::after(Status::MicrophoneUnavailable), Some(Problem::Microphone));
    }

    /// Everything but the microphone.
    #[test]
    #[ignore = "needs a Windows with dictation"]
    fn windows_is_ready_to_listen() {
        assert_eq!(recognizer(&|_| {}).unwrap().1, None);
    }
}
