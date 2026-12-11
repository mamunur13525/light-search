//! Cross-platform local IPC and single-instance handling.
//!
//! Linux and macOS use Unix-domain sockets in the temp directory. Windows does
//! not expose Unix sockets through `std`, so the same logical channels are
//! mapped to fixed loopback TCP ports. Callers only see `bind`, `connect` and
//! `acquire_single_instance`.

use std::io::{self, Read, Write};

/// A bidirectional byte stream used for one command message.
pub trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub struct Listener(UnixListener);

    /// Held for the lifetime of a process; the flock is released on drop.
    pub struct SingleInstance(#[allow(dead_code)] std::fs::File);

    pub fn connect(path: &str) -> io::Result<Box<dyn Conn>> {
        Ok(Box::new(UnixStream::connect(path)?))
    }

    pub fn bind(path: &str) -> io::Result<Listener> {
        let _ = std::fs::remove_file(path);
        Ok(Listener(UnixListener::bind(path)?))
    }

    impl Listener {
        pub fn accept(&self) -> io::Result<Box<dyn Conn>> {
            let (stream, _) = self.0.accept()?;
            Ok(Box::new(stream))
        }
    }

    pub fn cleanup(path: &str) {
        let _ = std::fs::remove_file(path);
    }

    pub fn acquire_single_instance(path: &str) -> Option<SingleInstance> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .ok()?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            Some(SingleInstance(file))
        } else {
            None
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    /// Fixed loopback ports keep the wire protocol identical to Unix sockets
    /// while remaining inside the per-user loopback interface. The port is
    /// offset by a hash of the user name so two logged-in users do not fight
    /// over the same numbers.
    fn user_offset() -> u16 {
        let mut hash: u32 = 2_166_136_261;
        let identity = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap_or_default(),
            std::env::var("USERNAME").unwrap_or_default()
        );
        for byte in identity.bytes() {
            hash ^= byte as u32;
            hash = hash.wrapping_mul(16_777_619);
        }
        ((hash % 900) * 3) as u16
    }

    fn port_for(path: &str) -> u16 {
        let base = if path.contains("lock") {
            0
        } else if path.contains("window") || path.contains("spotlight") {
            1
        } else {
            2
        };
        41_000 + user_offset() + base
    }

    pub struct Listener(TcpListener);

    pub struct SingleInstance(#[allow(dead_code)] TcpListener);

    pub fn connect(path: &str) -> io::Result<Box<dyn Conn>> {
        Ok(Box::new(TcpStream::connect(("127.0.0.1", port_for(path)))?))
    }

    pub fn bind(path: &str) -> io::Result<Listener> {
        Ok(Listener(TcpListener::bind(("127.0.0.1", port_for(path)))?))
    }

    impl Listener {
        pub fn accept(&self) -> io::Result<Box<dyn Conn>> {
            let (stream, _) = self.0.accept()?;
            Ok(Box::new(stream))
        }
    }

    pub fn cleanup(_path: &str) {}

    pub fn acquire_single_instance(path: &str) -> Option<SingleInstance> {
        TcpListener::bind(("127.0.0.1", port_for(path)))
            .ok()
            .map(SingleInstance)
    }
}

pub use imp::{acquire_single_instance, bind, cleanup, connect, SingleInstance};
