//! Single-instance launch: a second copy forwards the folder it was started
//! with to the running window and then quits, instead of opening a second
//! window. Windows Explorer behaves the same way when you double-click folder
//! after folder.
//!
//! The transport is a loopback TCP listener with a fixed port and a small
//! magic handshake. Using the standard library keeps this cross-platform and
//! dependency-free, and the OS releases the port automatically if the process
//! crashes. The handshake means an unrelated program that happens to own the
//! port is never mistaken for another Directory File window: in that case we
//! allow a second instance instead of blocking the launch.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// Fixed loopback port. High enough to avoid the well-known ranges; the magic
/// handshake protects against collisions with unrelated software.
pub const PORT: u16 = 47_831;
const MAGIC: &[u8] = b"DirectoryFile/1\n";
const MAX_PATH_BYTES: usize = 32 * 1024;
const ACK: &[u8] = b"DF-OK";

/// Outcome of trying to become the single instance of the program.
pub enum Startup {
    /// This process owns the listener; poll the guard for forwarded requests.
    Primary(Guard),
    /// Another Directory File confirmed receipt of our folder (or focus
    /// request), so this process should exit without opening a window.
    Forwarded,
    /// The port is held by something else. Launch normally rather than
    /// preventing the person from running the program at all.
    Unavailable,
}

/// Hands requests from other instances to the UI thread. The accept loop owns
/// the listener, so the loopback port stays reserved for the process lifetime.
pub struct Guard {
    rx: Receiver<Option<PathBuf>>,
}

impl Guard {
    /// Drain every request that arrived since the last frame. `None` means
    /// "bring the window forward"; `Some(path)` means "open this folder".
    pub fn take_requests(&mut self) -> Vec<Option<PathBuf>> {
        let mut out = Vec::new();
        while let Ok(req) = self.rx.try_recv() {
            out.push(req);
        }
        out
    }
}

/// Bind the listener and start accepting requests. Call once before creating
/// the eframe window. `start` is the folder from this process's command line,
/// forwarded to the existing window if there already is one.
pub fn acquire(start: Option<&Path>) -> Startup {
    match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || serve(listener, tx));
            Startup::Primary(Guard { rx })
        }
        Err(_) => {
            if forward(start) {
                Startup::Forwarded
            } else {
                Startup::Unavailable
            }
        }
    }
}

/// Send `path` (or no path, meaning "just focus the existing window") to the
/// running instance. Returns true only when a Directory File peer answered
/// with our ACK — which doubles as the probe for a port owned by someone else.
fn forward(path: Option<&Path>) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", PORT)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    if stream.write_all(&encode(path)).is_err() {
        return false;
    }
    // The server uses read_to_end, so it needs EOF before it will answer.
    // Half-closing our write side gives it that without giving up the read
    // side we need for the ACK.
    if stream.shutdown(std::net::Shutdown::Write).is_err() {
        return false;
    }
    let mut ack = [0u8; ACK.len()];
    matches!(stream.read_exact(&mut ack), Ok(()) if ack == ACK)
}

fn serve(listener: TcpListener, tx: Sender<Option<PathBuf>>) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut buf = Vec::new();
        if stream.read_to_end(&mut buf).is_err() {
            continue;
        }
        match decode(&buf) {
            Some(request) => {
                let _ = tx.send(request);
                let _ = stream.write_all(ACK);
                let _ = stream.flush();
            }
            None => {
                // A foreign probe: answer nothing so it does not mistake us
                // for a peer (and never let it queue a bogus navigation).
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

/// Wire format: MAGIC followed by the raw UTF-8 path. An empty body means
/// "no folder, just bring the window forward".
fn encode(path: Option<&Path>) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    if let Some(path) = path {
        out.extend_from_slice(path.to_string_lossy().as_bytes());
    }
    out
}

/// Decode a message, rejecting anything that is not our own protocol or is
/// implausibly large. `Some(None)` is a valid "focus only" request.
fn decode(bytes: &[u8]) -> Option<Option<PathBuf>> {
    if bytes.len() > MAGIC.len() + MAX_PATH_BYTES {
        return None;
    }
    let body = bytes.strip_prefix(MAGIC)?;
    if body.is_empty() {
        return Some(None);
    }
    // Paths from the command line are UTF-8 on all modern platforms; a lossy
    // fallback keeps the handshake alive on the rare odd byte sequence.
    Some(Some(PathBuf::from(String::from_utf8_lossy(body).into_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_round_trips_through_the_wire_format() {
        let path = PathBuf::from(r"C:\Users\anan\Books\三体");
        let wire = encode(Some(&path));
        assert!(wire.starts_with(MAGIC));
        assert_eq!(decode(&wire), Some(Some(path)));
    }

    #[test]
    fn an_empty_message_is_a_valid_focus_only_request() {
        assert_eq!(decode(&encode(None)), Some(None));
    }

    #[test]
    fn foreign_or_truncated_messages_are_rejected() {
        assert_eq!(decode(b"GET / HTTP/1.1\r\n"), None);
        assert_eq!(decode(&MAGIC[..4]), None);
        let mut huge = MAGIC.to_vec();
        huge.resize(MAGIC.len() + MAX_PATH_BYTES + 1, b'x');
        assert_eq!(decode(&huge), None);
    }

    #[test]
    fn a_unix_absolute_path_round_trips_too() {
        let path = PathBuf::from("/home/anan/Documents/notes");
        assert_eq!(decode(&encode(Some(&path))), Some(Some(path)));
    }
}
