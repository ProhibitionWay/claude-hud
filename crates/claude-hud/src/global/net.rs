//! The line of Global Chat: into the hall at the relay, and again whenever it breaks off (`docs/GLOBAL-CHAT.md`).

use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce, aead::Aead};
use claude_line::relay::{EVERYBODY, enter_hall, frame, read_frame};
use std::{
    io::Write,
    net::{Shutdown, TcpStream},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

/// Part of the program, which is public: it keeps out only who has not looked.
const KEY: [u8; 32] = *b"claude-hud global chat key no. 1";
const PING: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

pub enum News {
    /// In the hall. What is sent here goes out: whom it is for, and what.
    Joined(Sender<(u32, Vec<u8>)>),
    /// How many others are there.
    Others(u32),
    /// From one of them.
    Said(u32, Vec<u8>),
    Lost(&'static str),
}

fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).ok()?;
    let sealed = ChaCha20Poly1305::new(&KEY.into()).encrypt(&Nonce::from(nonce), plain).ok()?;
    Some([nonce.as_slice(), &sealed].concat())
}

fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = sealed.split_first_chunk::<12>()?;
    ChaCha20Poly1305::new(&KEY.into()).decrypt(&Nonce::from(*nonce), sealed).ok()
}

/// Goes on until what it gives is dropped, and the sender that came with it.
pub fn start(relay: String, wake: impl Fn() + Send + 'static) -> Receiver<News> {
    let (tell, news) = channel();
    thread::spawn(move || {
        let tell = |n: News| {
            let heard = tell.send(n).is_ok();
            wake();
            heard
        };
        let mut wait = AGAIN;
        loop {
            let why = match enter_hall(&relay) {
                Ok(stream) => {
                    wait = AGAIN;
                    if !hear(&stream, &tell) {
                        return;
                    }
                    "The connection to the relay broke off."
                }
                Err(why) => why,
            };
            if !tell(News::Lost(why)) {
                return;
            }
            thread::sleep(wait);
            wait = (wait * 2).min(AGAIN * 6);
        }
    });
    news
}

/// Until the line breaks off. `false`: nobody listens any more.
fn hear(stream: &TcpStream, tell: &impl Fn(News) -> bool) -> bool {
    let (say, said) = channel();
    let Ok(other) = stream.try_clone() else { return true };
    if stream.set_read_timeout(Some(SILENCE)).is_err() || stream.set_write_timeout(Some(SILENCE)).is_err() {
        return true;
    }
    thread::spawn(move || speak(other, said));
    if !tell(News::Joined(say)) {
        return false;
    }
    let mut from = stream;
    while let Ok((number, what)) = read_frame(&mut from) {
        let news = match number {
            EVERYBODY => match what.try_into() {
                Ok(count) => News::Others(u32::from_be_bytes(count)),
                Err(_) => continue,
            },
            _ => match unseal(&what) {
                Some(what) => News::Said(number, what),
                None => continue,
            },
        };
        if !tell(news) {
            return false;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    true
}

fn speak(mut stream: TcpStream, said: Receiver<(u32, Vec<u8>)>) {
    let mut pinged = Instant::now();
    loop {
        match said.recv_timeout(PING.saturating_sub(pinged.elapsed())) {
            Ok((to, plain)) => {
                if seal(&plain).is_none_or(|s| stream.write_all(&frame(to, &s)).is_err()) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if pinged.elapsed() >= PING {
            if stream.write_all(&frame(EVERYBODY, &[])).is_err() {
                break;
            }
            pinged = Instant::now();
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_sealed_comes_back_and_a_changed_one_does_not() {
        let mut sealed = super::seal(b"hello all").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert_eq!(super::unseal(&sealed).unwrap(), b"hello all");
        sealed[20] ^= 1;
        assert!(super::unseal(&sealed).is_none());
    }
}
