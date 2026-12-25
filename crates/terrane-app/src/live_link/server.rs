//! Step 2 of the live link: a local socket that streams frames to the Blender add-on.
//!
//! Security (plan HL31, `docs/research/hesiod-review.md` L31): the listener binds only to a
//! loopback address (127.0.0.1 or ::1) or to a Unix socket; any other address is refused before
//! a socket exists ([`LinkError::NotLocal`]). A client must send the per-session token first:
//! one line `TERRANE-LIVE/1 <token>` within [`HANDSHAKE_TIMEOUT`]. A wrong or late token gets
//! `ERR ...` and the connection is closed; a right one gets `OK` and then every frame
//! ([`super::frame::Frame::stream_bytes`]), starting with the latest. The token is 32 random
//! bytes from the kernel, new for each start, and the connection file that tells the add-on
//! where to connect is readable only by the user (mode 0600). A Unix socket also gets mode 0600.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::frame::PROTOCOL_VERSION;

/// First word of the client's hello line.
pub const HELLO_PREFIX: &str = "TERRANE-LIVE/1 ";

/// Time a client has to send its hello line. Two seconds is long for a local process and short
/// enough that a silent client does not hold up the next one.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);

/// Longest hello line in bytes (the prefix and a 64-character token fit with room to spare).
const MAX_HELLO_BYTES: usize = 256;

/// Time a frame write may take before the client is dropped (a client that stopped reading).
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Pause of the accept loop when no client is waiting.
const ACCEPT_POLL: Duration = Duration::from_millis(50);

/// Random bytes in a token (64 hex characters).
const TOKEN_BYTES: usize = 32;

/// Name of the accept thread (docs/dev/threads.md).
const ACCEPT_THREAD: &str = "terrane-live-accept";

/// Where the listener binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// A TCP address; must be a loopback address. Port 0 takes a free port.
    Tcp(SocketAddr),
    /// A Unix socket at this path.
    Unix(PathBuf),
}

impl Endpoint {
    /// 127.0.0.1 with `port` (0 = a free port).
    pub fn loopback(port: u16) -> Self {
        Self::Tcp(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
    }
}

/// Why the listener did not start.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The address is not a loopback address; the live link never listens on a network.
    NotLocal(SocketAddr),
    /// Another program serves the Unix socket path.
    InUse(PathBuf),
    /// The operating system refused (bind, permissions, random bytes).
    Io(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotLocal(a) => write!(
                f,
                "{a} is not a local address; the live link listens only on 127.0.0.1 or a Unix socket"
            ),
            Self::InUse(p) => write!(f, "another program serves {}", p.display()),
            Self::Io(e) => f.write_str(e),
        }
    }
}

/// A per-session secret the client must send first.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

impl Token {
    /// A new token from the kernel's random source.
    pub fn generate() -> Result<Self, LinkError> {
        let mut bytes = [0u8; TOKEN_BYTES];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| LinkError::Io(format!("cannot read random bytes: {e}")))?;
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// The token text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True when `given` is the token; the time does not depend on where they differ.
    pub fn matches(&self, given: &str) -> bool {
        let (a, b) = (self.0.as_bytes(), given.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

/// A listening live-link socket. Dropping it stops the listener, closes every client and
/// removes the Unix socket file.
pub struct Server {
    address: String,
    kind: &'static str,
    token: Token,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
    unix_path: Option<PathBuf>,
}

/// State the accept thread and the sender share.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    clients: Mutex<Vec<Stream>>,
    /// The last frame sent, for clients that connect later.
    latest: Mutex<Option<Arc<Vec<u8>>>>,
    refused: AtomicU64,
}

impl Shared {
    fn clients(&self) -> MutexGuard<'_, Vec<Stream>> {
        self.clients.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn latest(&self) -> MutexGuard<'_, Option<Arc<Vec<u8>>>> {
        self.latest.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Server {
    /// Bind `endpoint` and start the accept thread with a new token.
    pub fn start(endpoint: &Endpoint) -> Result<Self, LinkError> {
        let token = Token::generate()?;
        let (listener, address, kind, unix_path) = match endpoint {
            Endpoint::Tcp(addr) => {
                let l = bind_loopback(*addr)?;
                let local = l.local_addr().map_err(io_error)?;
                (Listener::Tcp(l), local.to_string(), "tcp", None)
            }
            Endpoint::Unix(path) => {
                let l = bind_unix(path)?;
                (
                    Listener::Unix(l),
                    path.display().to_string(),
                    "unix",
                    Some(path.clone()),
                )
            }
        };
        listener.set_nonblocking().map_err(io_error)?;
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        let thread_token = token.clone();
        let accept = std::thread::Builder::new()
            .name(ACCEPT_THREAD.into())
            .spawn(move || accept_loop(&listener, &thread_shared, &thread_token))
            .map_err(io_error)?;
        Ok(Self {
            address,
            kind,
            token,
            shared,
            accept: Some(accept),
            unix_path,
        })
    }

    /// The address clients connect to: `127.0.0.1:PORT` or the socket path.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// `tcp` or `unix`.
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    /// The session's token.
    pub fn token(&self) -> &Token {
        &self.token
    }

    /// Number of clients that passed the handshake and are still connected.
    pub fn clients(&self) -> usize {
        self.shared.clients().len()
    }

    /// Number of connections refused (wrong token, no hello in time, not local).
    pub fn refused(&self) -> u64 {
        self.shared.refused.load(Ordering::Relaxed)
    }

    /// Send one stream message to every client and keep it for clients that connect later.
    /// A client whose write fails or times out is dropped.
    pub fn broadcast(&self, message: Arc<Vec<u8>>) {
        *self.shared.latest() = Some(message.clone());
        self.shared
            .clients()
            .retain_mut(|c| c.write_all(&message).and_then(|()| c.flush()).is_ok());
    }

    /// The JSON of the connection file (see [`write_connection_file`]).
    pub fn connection_info(&self) -> ConnectionInfo<'_> {
        ConnectionInfo {
            protocol: PROTOCOL_VERSION,
            kind: self.kind,
            address: &self.address,
            token: self.token.as_str(),
            pid: std::process::id(),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        for c in self.shared.clients().drain(..) {
            c.shutdown();
        }
        if let Some(p) = &self.unix_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// What the add-on reads to connect: kind, address and token.
#[derive(Debug, Serialize)]
pub struct ConnectionInfo<'a> {
    pub protocol: u32,
    pub kind: &'static str,
    pub address: &'a str,
    pub token: &'a str,
    pub pid: u32,
}

/// Write the connection file through a temporary file and a rename; both have mode 0600 from
/// the start, so the token is never readable by other users. The temporary file is always a
/// new file (`create_new`): a file or a symbolic link already at its name is removed first and
/// never followed, so the token cannot go into a file that another user prepared.
pub fn write_connection_file(path: &Path, info: &ConnectionInfo<'_>) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(info).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    // removing a symbolic link removes the link, not its target
    let _ = std::fs::remove_file(&tmp);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(&json).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path));
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot write {}: {e}", path.display())
    })
}

fn io_error(e: std::io::Error) -> LinkError {
    LinkError::Io(e.to_string())
}

/// Bind a TCP listener, but only on a loopback address.
fn bind_loopback(addr: SocketAddr) -> Result<TcpListener, LinkError> {
    if !addr.ip().is_loopback() {
        return Err(LinkError::NotLocal(addr));
    }
    let l = TcpListener::bind(addr).map_err(io_error)?;
    // the address the kernel bound must be local too
    match l.local_addr() {
        Ok(a) if a.ip().is_loopback() => Ok(l),
        Ok(a) => Err(LinkError::NotLocal(a)),
        Err(e) => Err(io_error(e)),
    }
}

/// Bind a Unix socket at `path` with mode 0600. A socket file left by a run that crashed is
/// replaced; a socket another process serves, or a file that is not a socket, is not touched.
fn bind_unix(path: &Path) -> Result<UnixListener, LinkError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io_error)?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() || UnixStream::connect(path).is_ok() {
            return Err(LinkError::InUse(path.to_path_buf()));
        }
        std::fs::remove_file(path).map_err(io_error)?;
    }
    let l = UnixListener::bind(path).map_err(io_error)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io_error)?;
    Ok(l)
}

enum Listener {
    Tcp(TcpListener),
    Unix(UnixListener),
}

impl Listener {
    fn set_nonblocking(&self) -> std::io::Result<()> {
        match self {
            Self::Tcp(l) => l.set_nonblocking(true),
            Self::Unix(l) => l.set_nonblocking(true),
        }
    }

    /// The next waiting client, `Ok(None)` when none waits. A TCP peer that is not local is
    /// refused here (it cannot reach a loopback socket; this is a second check).
    fn accept(&self) -> std::io::Result<Option<Stream>> {
        let accepted = match self {
            Self::Tcp(l) => l
                .accept()
                .map(|(s, peer)| (Stream::Tcp(s), peer.ip().is_loopback())),
            Self::Unix(l) => l.accept().map(|(s, _)| (Stream::Unix(s), true)),
        };
        match accepted {
            Ok((stream, true)) => Ok(Some(stream)),
            Ok((stream, false)) => {
                stream.shutdown();
                Err(std::io::Error::new(
                    ErrorKind::PermissionDenied,
                    "not local",
                ))
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}

enum Stream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl Stream {
    fn prepare(&self) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => {
                s.set_nonblocking(false)?;
                s.set_nodelay(true)?;
                s.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
                s.set_write_timeout(Some(WRITE_TIMEOUT))
            }
            Self::Unix(s) => {
                s.set_nonblocking(false)?;
                s.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
                s.set_write_timeout(Some(WRITE_TIMEOUT))
            }
        }
    }

    fn set_read_timeout(&self, timeout: Duration) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_read_timeout(Some(timeout)),
            Self::Unix(s) => s.set_read_timeout(Some(timeout)),
        }
    }

    fn shutdown(&self) {
        let _ = match self {
            Self::Tcp(s) => s.shutdown(Shutdown::Both),
            Self::Unix(s) => s.shutdown(Shutdown::Both),
        };
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(buf),
            Self::Unix(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.flush(),
            Self::Unix(s) => s.flush(),
        }
    }
}

fn accept_loop(listener: &Listener, shared: &Shared, token: &Token) {
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok(Some(stream)) => admit(stream, shared, token),
            Ok(None) => std::thread::sleep(ACCEPT_POLL),
            Err(_) => {
                shared.refused.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(ACCEPT_POLL);
            }
        }
    }
}

/// Run the handshake; a client with the right token gets `OK`, the latest frame, and joins the
/// clients.
fn admit(mut stream: Stream, shared: &Shared, token: &Token) {
    let verdict = stream
        .prepare()
        .map_err(|e| e.to_string())
        .and_then(|()| read_hello(&mut stream))
        .and_then(|given| {
            if token.matches(&given) {
                Ok(())
            } else {
                Err("wrong token".to_string())
            }
        });
    if let Err(reason) = verdict {
        shared.refused.fetch_add(1, Ordering::Relaxed);
        let _ = stream.write_all(format!("ERR {reason}\n").as_bytes());
        stream.shutdown();
        return;
    }
    if stream.write_all(b"OK\n").is_err() {
        return;
    }
    let latest = shared.latest().clone();
    if let Some(m) = latest
        && stream.write_all(&m).is_err()
    {
        return;
    }
    shared.clients().push(stream);
}

/// Read the hello line and return the token in it. The whole line must come within
/// [`HANDSHAKE_TIMEOUT`]: a client that sends one byte at a time cannot hold the accept thread
/// longer than that.
fn read_hello(stream: &mut Stream) -> Result<String, String> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() < MAX_HELLO_BYTES {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("no hello in time".into());
        }
        stream.set_read_timeout(left).map_err(|e| e.to_string())?;
        match stream.read(&mut byte) {
            Ok(0) => return Err("closed before the hello line".into()),
            Ok(_) if byte[0] == b'\n' => {
                let text = String::from_utf8(line).map_err(|_| "hello is not text".to_string())?;
                return text
                    .strip_prefix(HELLO_PREFIX)
                    .map(|t| t.trim_end_matches('\r').to_string())
                    .ok_or_else(|| "not a live-link hello".to_string());
            }
            Ok(_) => line.push(byte[0]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err("no hello in time".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("hello line too long".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    /// Connect, send `hello`, and return the first answer line and the reader.
    fn hello_tcp(address: &str, hello: &str) -> (String, std::io::BufReader<TcpStream>) {
        let mut s = TcpStream::connect(address).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        s.write_all(hello.as_bytes()).expect("write");
        let mut r = std::io::BufReader::new(s);
        let mut line = String::new();
        let _ = r.read_line(&mut line);
        (line, r)
    }

    fn wait_for(cond: impl Fn() -> bool) {
        let start = Instant::now();
        while !cond() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_non_local_address_is_refused_before_any_socket_exists() {
        for addr in [
            "0.0.0.0:0",
            "[::]:0",
            "192.168.1.10:0",
            "10.0.0.1:7777",
            "8.8.8.8:80",
        ] {
            let addr: SocketAddr = addr.parse().expect("address");
            let err = Server::start(&Endpoint::Tcp(addr)).err();
            assert_eq!(err, Some(LinkError::NotLocal(addr)), "{addr}");
        }
    }

    #[test]
    fn the_listener_binds_only_the_loopback_address() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let addr: SocketAddr = server.address().parse().expect("address");
        assert!(addr.ip().is_loopback(), "{addr}");
        assert_eq!(addr.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(server.token().as_str().len(), TOKEN_BYTES * 2);
    }

    #[test]
    fn a_wrong_token_is_refused_and_the_connection_closed() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let wrong = format!("{HELLO_PREFIX}{}\n", "0".repeat(64));
        let (line, mut r) = hello_tcp(server.address(), &wrong);
        assert_eq!(line, "ERR wrong token\n");
        let mut rest = Vec::new();
        assert_eq!(r.read_to_end(&mut rest).unwrap_or(0), 0, "closed");
        wait_for(|| server.refused() == 1);
        assert_eq!(server.clients(), 0);
        // no hello at all, and another protocol, are refused too
        let (line, _) = hello_tcp(server.address(), "GET / HTTP/1.1\r\n");
        assert_eq!(line, "ERR not a live-link hello\n");
        assert_eq!(server.clients(), 0);
    }

    #[test]
    fn a_silent_client_is_dropped_after_the_handshake_time() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let (line, _) = hello_tcp(server.address(), "");
        assert_eq!(line, "ERR no hello in time\n");
        assert_eq!(server.clients(), 0);
    }

    #[test]
    fn the_right_token_gets_ok_the_latest_frame_and_then_every_frame() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        server.broadcast(Arc::new(b"first".to_vec()));
        let hello = format!("{HELLO_PREFIX}{}\n", server.token().as_str());
        let (line, mut r) = hello_tcp(server.address(), &hello);
        assert_eq!(line, "OK\n");
        let mut got = [0u8; 5];
        r.read_exact(&mut got).expect("latest");
        assert_eq!(&got, b"first");
        wait_for(|| server.clients() == 1);
        server.broadcast(Arc::new(b"second".to_vec()));
        let mut got = [0u8; 6];
        r.read_exact(&mut got).expect("next");
        assert_eq!(&got, b"second");
        drop(r);
        // a client that went away is dropped at the next frames
        for _ in 0..3 {
            server.broadcast(Arc::new(vec![0u8; 1 << 16]));
        }
        assert_eq!(server.clients(), 0);
    }

    #[test]
    fn a_unix_socket_has_mode_0600_and_checks_the_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("live.sock");
        let server = Server::start(&Endpoint::Unix(path.clone())).expect("start");
        let mode = std::fs::metadata(&path)
            .expect("socket")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let ask = |token: &str| {
            let mut s = UnixStream::connect(&path).expect("connect");
            s.set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout");
            s.write_all(format!("{HELLO_PREFIX}{token}\n").as_bytes())
                .expect("write");
            let mut line = String::new();
            let _ = std::io::BufReader::new(s).read_line(&mut line);
            line
        };
        assert_eq!(ask("not-the-token"), "ERR wrong token\n");
        assert_eq!(ask(server.token().as_str()), "OK\n");
        drop(server);
        assert!(!path.exists(), "the socket file is removed at stop");
    }

    #[test]
    fn a_unix_path_in_use_or_not_a_socket_is_left_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("plain");
        std::fs::write(&file, b"keep").expect("write");
        assert_eq!(
            Server::start(&Endpoint::Unix(file.clone())).err(),
            Some(LinkError::InUse(file.clone()))
        );
        assert_eq!(std::fs::read(&file).expect("kept"), b"keep");
        let path = dir.path().join("live.sock");
        let first = Server::start(&Endpoint::Unix(path.clone())).expect("start");
        assert_eq!(
            Server::start(&Endpoint::Unix(path.clone())).err(),
            Some(LinkError::InUse(path.clone()))
        );
        drop(first);
        // a stale socket file (no server) is replaced
        let stale = UnixListener::bind(&path).expect("bind");
        drop(stale);
        assert!(path.exists());
        assert!(Server::start(&Endpoint::Unix(path)).is_ok());
    }

    #[test]
    fn tokens_are_new_each_time_and_compare_exactly() {
        let a = Token::generate().expect("token");
        let b = Token::generate().expect("token");
        assert_ne!(a, b);
        assert!(a.matches(a.as_str()));
        assert!(!a.matches(b.as_str()));
        assert!(!a.matches(&a.as_str()[1..]));
        assert!(!a.matches(""));
        assert_eq!(format!("{a:?}"), "Token(..)", "never printed");
    }

    #[test]
    fn a_hello_sent_one_byte_at_a_time_cannot_hold_the_accept_thread() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let mut slow = TcpStream::connect(server.address()).expect("connect");
        slow.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let started = Instant::now();
        // one byte every 300 ms: each read is quick, but the whole line is late
        let mut answer = Vec::new();
        for b in HELLO_PREFIX.bytes() {
            if slow.write_all(&[b]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
            if started.elapsed() > HANDSHAKE_TIMEOUT + Duration::from_millis(500) {
                break;
            }
        }
        let _ = slow.read_to_end(&mut answer);
        assert_eq!(String::from_utf8_lossy(&answer), "ERR no hello in time\n");
        assert!(
            started.elapsed() < HANDSHAKE_TIMEOUT * 2,
            "dropped after {:?}",
            started.elapsed()
        );
        // the next client is served
        let hello = format!("{HELLO_PREFIX}{}\n", server.token().as_str());
        let (line, _) = hello_tcp(server.address(), &hello);
        assert_eq!(line, "OK\n");
    }

    #[test]
    fn an_oversize_or_binary_hello_is_refused() {
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let long = format!("{HELLO_PREFIX}{}\n", "a".repeat(4 * MAX_HELLO_BYTES));
        let (line, _) = hello_tcp(server.address(), &long);
        assert_eq!(line, "ERR hello line too long\n");
        let mut binary = HELLO_PREFIX.as_bytes().to_vec();
        binary.extend_from_slice(&[0xff, 0xfe, b'\n']);
        let mut s = TcpStream::connect(server.address()).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        s.write_all(&binary).expect("write");
        let mut answer = String::new();
        let _ = std::io::BufReader::new(s).read_line(&mut answer);
        assert_eq!(answer, "ERR hello is not text\n");
        // the right token with extra text after it is not the token
        let padded = format!("{HELLO_PREFIX}{} \n", server.token().as_str());
        let (line, _) = hello_tcp(server.address(), &padded);
        assert_eq!(line, "ERR wrong token\n");
        assert_eq!(server.clients(), 0);
        assert_eq!(server.refused(), 3);
    }

    #[test]
    fn mapped_and_link_local_addresses_are_not_local() {
        for addr in [
            "[::ffff:127.0.0.1]:0",
            "[::ffff:192.168.1.10]:0",
            "[::ffff:0.0.0.0]:0",
            "[fe80::1]:0",
            "255.255.255.255:0",
            "169.254.1.1:0",
        ] {
            let addr: SocketAddr = addr.parse().expect("address");
            assert_eq!(
                Server::start(&Endpoint::Tcp(addr)).err(),
                Some(LinkError::NotLocal(addr)),
                "{addr}"
            );
        }
    }

    /// The address this computer uses on its network (found by routing a UDP socket; no packet
    /// is sent) must be refused. Skipped when the computer has no route.
    #[test]
    fn the_computers_own_network_address_is_refused() {
        let own = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|u| u.connect("192.0.2.1:9").map(|()| u))
            .and_then(|u| u.local_addr());
        let Ok(own) = own else {
            eprintln!("no network route; the check is skipped");
            return;
        };
        let addr = SocketAddr::new(own.ip(), 0);
        assert!(!addr.ip().is_loopback(), "{addr}");
        assert_eq!(
            Server::start(&Endpoint::Tcp(addr)).err(),
            Some(LinkError::NotLocal(addr))
        );
    }

    #[test]
    fn the_connection_file_never_follows_a_prepared_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim");
        std::fs::write(&victim, b"keep").expect("write");
        let path = dir.path().join("live-link.json");
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        std::os::unix::fs::symlink(&victim, &tmp).expect("symlink");
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        write_connection_file(&path, &server.connection_info()).expect("write");
        assert_eq!(std::fs::read(&victim).expect("victim"), b"keep");
        let meta = std::fs::symlink_metadata(&path).expect("file");
        assert!(meta.file_type().is_file());
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(!tmp.exists());
    }

    #[test]
    fn the_connection_file_is_private_from_the_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = Server::start(&Endpoint::loopback(0)).expect("start");
        let path = dir.path().join("live-link.json");
        write_connection_file(&path, &server.connection_info()).expect("write");
        let mode = std::fs::metadata(&path).expect("file").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        assert_eq!(json["kind"], "tcp");
        assert_eq!(json["address"], server.address());
        assert_eq!(json["token"], server.token().as_str());
    }
}
