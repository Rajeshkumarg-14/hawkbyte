//! Server end of the collector pipe.
//!
//! Security properties:
//! * The name is random (128 bits) and validated; the server is the first and only instance
//!   (`FILE_FLAG_FIRST_PIPE_INSTANCE`), so nobody can squat the name beforehand.
//! * Inbound-only and remote clients are rejected.
//! * The default pipe ACL gives write access only to the creator, Administrators and SYSTEM,
//!   so ordinary local users cannot inject data.
//! * The caller must compare [`PipeServer::client_pid`] with the process it launched.

use std::ffi::c_void;
use std::io::{self, Read};
use std::sync::{Arc, Mutex, PoisonError};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_BROKEN_PIPE, ERROR_PIPE_CONNECTED, HANDLE,
};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Storage::FileSystem::{
    ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::IO::CancelIoEx;

use crate::error::WinError;

const PREFIX: &str = "hawkbyte-";

/// `hawkbyte-` followed by 32 lowercase hex digits.
pub fn is_valid_name(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|h| {
        h.len() == 32
            && h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// A fresh unguessable pipe name from the system RNG.
pub fn random_name() -> Result<String, WinError> {
    let mut bytes = [0u8; 16];
    // SAFETY: `bytes` is a valid writable buffer of the stated length; no algorithm handle is
    // used because the system-preferred RNG flag is set.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(WinError::api(
            "BCryptGenRandom",
            u32::try_from(status.0).unwrap_or(0),
        ));
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{PREFIX}{hex}"))
}

/// Full path form used by clients: `\\.\pipe\<name>`.
pub fn client_path(name: &str) -> Result<String, WinError> {
    if is_valid_name(name) {
        Ok(format!(r"\\.\pipe\{name}"))
    } else {
        Err(WinError::Invalid(
            "pipe name must be hawkbyte- plus 32 hex digits",
        ))
    }
}

pub struct PipeServer {
    handle: HANDLE,
    name: String,
    connected: bool,
    /// Set (under the lock) just before the handle is closed, so a [`Canceller`] never touches a
    /// closed or reused handle value.
    closed: Arc<Mutex<bool>>,
}

/// Lets another thread abort a blocked `accept` or `read` on the pipe, so stopping capture and
/// quitting can never hang on a silent collector. Cheap to clone; safe after the pipe is gone.
#[derive(Clone)]
pub struct Canceller {
    handle: usize,
    closed: Arc<Mutex<bool>>,
}

impl Canceller {
    /// Cancel any blocked I/O on the pipe. The blocked call returns an error.
    pub fn cancel(&self) {
        let closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        if !*closed {
            // SAFETY: the handle is still open (checked under the same lock `Drop` takes before
            // closing it); a null OVERLAPPED cancels all pending I/O on it.
            let _ = unsafe { CancelIoEx(HANDLE(self.handle as *mut c_void), None) };
        }
    }
}

// SAFETY: a pipe HANDLE may be used from one thread at a time; the type is moved, not shared.
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// Create the pipe (inbound, byte mode, one instance).
    pub fn create(name: &str) -> Result<Self, WinError> {
        let path = client_path(name)?;
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                64 * 1024,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            // SAFETY: reads the last error right after the failed call.
            let code = unsafe { GetLastError() }.0;
            return Err(WinError::api("CreateNamedPipeW", code));
        }
        Ok(Self {
            handle,
            name: name.to_owned(),
            connected: false,
            closed: Arc::new(Mutex::new(false)),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// A handle for aborting blocked I/O from another thread.
    pub fn canceller(&self) -> Canceller {
        Canceller {
            handle: self.handle.0 as usize,
            closed: Arc::clone(&self.closed),
        }
    }

    /// Block until a client connects.
    pub fn accept(&mut self) -> Result<(), WinError> {
        // SAFETY: valid pipe handle, synchronous mode (no OVERLAPPED).
        let r = unsafe { ConnectNamedPipe(self.handle, None) };
        if let Err(e) = r {
            // A client that connected between create and accept is reported as an error.
            // SAFETY: reads the last error right after the failed call.
            let code = unsafe { GetLastError() };
            if code != ERROR_PIPE_CONNECTED {
                return Err(WinError::api(
                    "ConnectNamedPipe",
                    u32::try_from(e.code().0 & 0xffff).unwrap_or(code.0),
                ));
            }
        }
        self.connected = true;
        Ok(())
    }

    /// Process id of the connected client.
    pub fn client_pid(&self) -> Result<u32, WinError> {
        let mut pid = 0u32;
        // SAFETY: valid handle and a valid out pointer.
        unsafe { GetNamedPipeClientProcessId(self.handle, &mut pid) }.map_err(|e| {
            WinError::api(
                "GetNamedPipeClientProcessId",
                u32::try_from(e.code().0 & 0xffff).unwrap_or(0),
            )
        })?;
        Ok(pid)
    }

    /// Wake a thread blocked in [`accept`](Self::accept) by connecting a throw-away client.
    pub fn unblock(name: &str) {
        if let Ok(path) = client_path(name) {
            let _ = std::fs::OpenOptions::new().write(true).open(path);
        }
    }
}

impl Read for PipeServer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.connected || buf.is_empty() {
            return Ok(0);
        }
        let mut got = 0u32;
        // SAFETY: `buf` is valid for writes of its length; `got` is a valid out pointer.
        let r = unsafe { ReadFile(self.handle, Some(buf), Some(&mut got), None) };
        match r {
            Ok(()) => Ok(got as usize),
            Err(_) => {
                // SAFETY: reads the last error right after the failed call.
                if unsafe { GetLastError() } == ERROR_BROKEN_PIPE {
                    Ok(0) // client closed: end of stream
                } else {
                    Err(io::Error::last_os_error())
                }
            }
        }
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        // Held until the handle is closed: a Canceller cannot race with the close.
        let mut closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        *closed = true;
        if self.connected {
            // SAFETY: valid handle owned by us.
            let _ = unsafe { DisconnectNamedPipe(self.handle) };
        }
        // SAFETY: the handle is closed exactly once.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn name_validation() {
        assert!(is_valid_name("hawkbyte-0123456789abcdef0123456789abcdef"));
        assert!(
            !is_valid_name("hawkbyte-0123456789ABCDEF0123456789abcdef"),
            "uppercase"
        );
        assert!(!is_valid_name("hawkbyte-0123"));
        assert!(!is_valid_name("evil-0123456789abcdef0123456789abcdef"));
        assert!(!is_valid_name(r"hawkbyte-..\..\0123456789abcdef01234567"));
        assert!(!is_valid_name(""));
        assert!(client_path("nope").is_err());
    }

    #[test]
    fn random_names_are_valid_and_unique() {
        let a = random_name().unwrap();
        let b = random_name().unwrap();
        assert!(is_valid_name(&a) && is_valid_name(&b));
        assert_ne!(a, b);
    }

    #[test]
    fn first_instance_flag_blocks_squatting() {
        let n = random_name().unwrap();
        let first = PipeServer::create(&n).unwrap();
        assert!(
            PipeServer::create(&n).is_err(),
            "second server with the same name must fail"
        );
        drop(first);
    }

    #[test]
    fn client_lines_arrive_and_pid_matches() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let path = client_path(&n).unwrap();
        let t = std::thread::spawn(move || {
            let mut f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            f.write_all(b"line one\nline two\n").unwrap();
        });
        server.accept().unwrap();
        assert_eq!(server.client_pid().unwrap(), std::process::id());
        let lines: Vec<String> = BufReader::new(&mut server)
            .lines()
            .map(|l| l.unwrap())
            .collect();
        t.join().unwrap();
        assert_eq!(lines, vec!["line one", "line two"]);
    }

    #[test]
    fn closed_client_means_eof_not_error() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let path = client_path(&n).unwrap();
        let t = std::thread::spawn(move || {
            drop(std::fs::OpenOptions::new().write(true).open(path).unwrap())
        });
        server.accept().unwrap();
        t.join().unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(server.read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn unblock_releases_a_waiting_accept() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let name = n.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            PipeServer::unblock(&name);
        });
        server.accept().unwrap();
        t.join().unwrap();
    }

    #[test]
    fn canceller_unblocks_a_waiting_accept() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let c = server.canceller();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            c.cancel();
        });
        let started = std::time::Instant::now();
        assert!(
            server.accept().is_err(),
            "a cancelled accept must report failure"
        );
        t.join().unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn canceller_unblocks_a_read_from_a_silent_client() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let path = client_path(&n).unwrap();
        // A client that connects and then says nothing, like a hung collector.
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let _f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            let _ = stop_rx.recv_timeout(std::time::Duration::from_secs(10));
        });
        server.accept().unwrap();
        let c = server.canceller();
        let killer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            c.cancel();
        });
        let started = std::time::Instant::now();
        let mut buf = [0u8; 16];
        assert!(
            server.read(&mut buf).is_err(),
            "cancelled read is an error, not data"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "must not wait for the client"
        );
        killer.join().unwrap();
        let _ = stop_tx.send(());
        client.join().unwrap();
    }

    #[test]
    fn cancelling_after_the_pipe_is_gone_is_harmless() {
        let n = random_name().unwrap();
        let server = PipeServer::create(&n).unwrap();
        let c = server.canceller();
        drop(server);
        c.cancel();
        c.cancel();
    }

    #[test]
    fn reading_before_accept_returns_zero() {
        let n = random_name().unwrap();
        let mut server = PipeServer::create(&n).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(server.read(&mut buf).unwrap(), 0);
    }
}
