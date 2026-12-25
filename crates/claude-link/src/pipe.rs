//! Named pipes between the app and the keeper: only for this Windows user, not over the network.

use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::io::FromRawHandle,
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_SEM_TIMEOUT, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
            PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
        },
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

const BUFFER: u32 = 64 * 1024;

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The id of the user we run as, `S-1-5-21-…`.
pub fn user() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: plain Win32 calls; every pointer is to something that outlives its call, and what Windows gives is freed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        // u64: the structure in it needs that alignment.
        let mut room = [0u64; 32];
        let mut len = 0;
        let ok =
            GetTokenInformation(token, TokenUser, room.as_mut_ptr().cast(), size_of_val(&room) as u32, &raw mut len);
        let failed = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(failed);
        }
        let sid = (*room.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut text = null_mut();
        if ConvertSidToStringSidW(sid, &raw mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let user = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(user)
    }
}

/// Waits for connections. Each is a file to read or write; one of them can't do both at once.
pub struct Listener {
    name: Vec<u16>,
    access: Vec<u16>,
    next: File,
}

impl Listener {
    /// Fails if another process has this name already.
    pub fn bind(name: &str) -> io::Result<Listener> {
        // Full access for the user, none for anybody else. The app without admin rights reaches a keeper that has them.
        let (name, access) = (wide(name), wide(&format!("D:P(A;;GA;;;{})S:(ML;;NW;;;ME)", user()?)));
        let next = instance(&name, &access, true)?;
        Ok(Listener { name, access, next })
    }

    pub fn accept(&mut self) -> io::Result<File> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the handle is open, and without OVERLAPPED the call waits.
        if unsafe { ConnectNamedPipe(self.next.as_raw_handle(), null_mut()) } == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                // This one is used up either way.
                self.next = instance(&self.name, &self.access, false)?;
                return Err(e);
            }
        }
        let next = instance(&self.name, &self.access, false)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

fn instance(name: &[u16], access: &[u16], first: bool) -> io::Result<File> {
    let mut descriptor = null_mut();
    // SAFETY: both strings end with 0; the descriptor lives until the pipe is made and is freed then.
    unsafe {
        let made = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            access.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor,
            null_mut(),
        );
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 },
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &raw const security,
        );
        let failed = io::Error::last_os_error();
        LocalFree(descriptor);
        if handle == INVALID_HANDLE_VALUE { Err(failed) } else { Ok(File::from_raw_handle(handle)) }
    }
}

/// Whether somebody listens there. Does not connect, so the other side notices nothing.
pub(crate) fn there(name: &str) -> bool {
    // SAFETY: the string outlives the call.
    unsafe { WaitNamedPipeW(wide(name).as_ptr(), 1) != 0 || GetLastError() == ERROR_SEM_TIMEOUT }
}

/// Fails at once if nobody listens there.
pub fn connect(name: &str) -> io::Result<File> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match OpenOptions::new().read(true).write(true).open(name) {
            // All instances are taken for a moment.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < end => {
                thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn two_talk_and_a_second_listener_is_refused() {
        let name = format!(r"\\.\pipe\claude-hud-test-{}", std::process::id());
        assert!(connect(&name).is_err(), "nobody there");
        let mut listener = Listener::bind(&name).unwrap();
        assert!(Listener::bind(&name).is_err(), "the name is taken");
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let mut to = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&to).read_line(&mut line).unwrap();
                write!(to, "got {line}").unwrap();
                to.flush().unwrap();
                // The other end reads until ours is closed.
                let _ = BufReader::new(&to).read_line(&mut line);
            }
        });
        for word in ["one", "two"] {
            let mut to = connect(&name).unwrap();
            writeln!(to, "{word}").unwrap();
            let mut line = String::new();
            BufReader::new(&to).read_line(&mut line).unwrap();
            assert_eq!(line, format!("got {word}\n"));
        }
        server.join().unwrap();
        assert!(user().unwrap().starts_with("S-1-"));
    }
}
