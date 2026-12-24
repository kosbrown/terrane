//! The live-link thread (`terrane-live-link`): turns snapshots into frames, writes the watched
//! folder and sends to the socket's clients, so the UI thread never waits on a disk or a client.
//!
//! The UI sends [`Job`]s on a channel. Snapshots that arrive while a frame is being written are
//! merged: only the newest is sent. The thread reports what it did in a shared [`LinkStatus`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};

use super::folder;
use super::frame::{Frame, Snapshot};
use super::server::{Endpoint, Server, write_connection_file};

/// Name of the thread (docs/dev/threads.md).
const THREAD_NAME: &str = "terrane-live-link";

/// How often the thread refreshes the client count while no job arrives.
const STATUS_INTERVAL: Duration = Duration::from_millis(500);

/// Where frames go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    /// The watched folder, when the folder export is on.
    pub folder: Option<PathBuf>,
    /// The socket, when it is on.
    pub socket: Option<Endpoint>,
    /// Where the connection file (address and token) is written while the socket is on.
    pub connection_file: Option<PathBuf>,
}

/// A request to the thread.
#[derive(Debug)]
pub enum Job {
    /// Start, stop or move the folder export and the socket.
    Targets(Targets),
    /// A new picture.
    Snapshot(Snapshot),
}

/// What the thread last did, for the window and the script probe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStatus {
    /// Generation, width and height of the last frame sent.
    pub last_frame: Option<(u64, u32, u32)>,
    /// The last frame had a colour.
    pub last_with_color: bool,
    /// Frames sent since the start.
    pub frames: u64,
    /// Milliseconds the last frame took (convert, write, send).
    pub last_ms: f64,
    /// The manifest of the last folder export.
    pub manifest: Option<PathBuf>,
    /// The last folder error.
    pub folder_error: Option<String>,
    /// Kind (`unix`, `tcp`), address and token of the running socket.
    pub socket: Option<(String, String, String)>,
    /// Why the socket did not start.
    pub socket_error: Option<String>,
    /// Connected clients.
    pub clients: usize,
    /// Connections refused (wrong token, no hello, not local).
    pub refused: u64,
}

/// The thread and its channel. Dropping it stops the thread (and the socket).
pub struct Worker {
    tx: Option<Sender<Job>>,
    status: Arc<Mutex<LinkStatus>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Start the thread.
    pub fn start() -> Result<Self, String> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let status = Arc::new(Mutex::new(LinkStatus::default()));
        let thread_status = status.clone();
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || run(&rx, &thread_status))
            .map_err(|e| format!("cannot start the live-link thread: {e}"))?;
        Ok(Self {
            tx: Some(tx),
            status,
            thread: Some(thread),
        })
    }

    /// Queue a job; never blocks.
    pub fn send(&self, job: Job) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }

    /// The thread's latest status.
    pub fn status(&self) -> LinkStatus {
        lock(&self.status).clone()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // closing the channel ends the loop
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn lock(status: &Mutex<LinkStatus>) -> MutexGuard<'_, LinkStatus> {
    status.lock().unwrap_or_else(|p| p.into_inner())
}

/// The thread's state.
#[derive(Default)]
struct Link {
    targets: Targets,
    server: Option<Server>,
}

fn run(rx: &Receiver<Job>, status: &Mutex<LinkStatus>) {
    let mut link = Link::default();
    loop {
        let first = match rx.recv_timeout(STATUS_INTERVAL) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                link.refresh_clients(status);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // merge what is waiting: every target change in order, and only the newest snapshot
        let mut snapshot = None;
        for job in std::iter::once(first).chain(rx.try_iter()) {
            match job {
                Job::Targets(t) => link.retarget(t, status),
                Job::Snapshot(s) => snapshot = Some(s),
            }
        }
        if let Some(s) = snapshot {
            link.send(&s, status);
        }
        link.refresh_clients(status);
    }
    link.stop_socket();
}

impl Link {
    fn retarget(&mut self, targets: Targets, status: &Mutex<LinkStatus>) {
        let socket_changed = targets.socket != self.targets.socket
            || targets.connection_file != self.targets.connection_file;
        if socket_changed {
            self.stop_socket();
            let mut st = lock(status);
            st.socket = None;
            st.socket_error = None;
            drop(st);
            if let Some(endpoint) = &targets.socket {
                self.start_socket(endpoint, targets.connection_file.as_ref(), status);
            }
        }
        if targets.folder != self.targets.folder {
            let mut st = lock(status);
            st.folder_error = None;
            st.manifest = None;
        }
        self.targets = targets;
    }

    fn start_socket(
        &mut self,
        endpoint: &Endpoint,
        connection_file: Option<&PathBuf>,
        status: &Mutex<LinkStatus>,
    ) {
        match Server::start(endpoint) {
            Ok(server) => {
                let written = connection_file
                    .map(|p| write_connection_file(p, &server.connection_info()))
                    .transpose();
                let mut st = lock(status);
                st.socket = Some((
                    server.kind().into(),
                    server.address().into(),
                    server.token().as_str().into(),
                ));
                st.socket_error = written.err();
                self.server = Some(server);
            }
            Err(e) => lock(status).socket_error = Some(e.to_string()),
        }
    }

    /// Stop the socket and remove the connection file if it is still this process's.
    fn stop_socket(&mut self) {
        if self.server.take().is_none() {
            return;
        }
        let Some(path) = &self.targets.connection_file else {
            return;
        };
        let ours = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["pid"].as_u64())
            == Some(u64::from(std::process::id()));
        if ours {
            let _ = std::fs::remove_file(path);
        }
    }

    fn send(&mut self, snapshot: &Snapshot, status: &Mutex<LinkStatus>) {
        if self.targets.folder.is_none() && self.server.is_none() {
            return;
        }
        let started = Instant::now();
        let frame = match Frame::from_snapshot(snapshot) {
            Ok(f) => f,
            Err(e) => {
                lock(status).folder_error = Some(e);
                return;
            }
        };
        let exported = self
            .targets
            .folder
            .as_ref()
            .map(|dir| folder::export(dir, &frame));
        if let Some(server) = &self.server {
            server.broadcast(Arc::new(frame.stream_bytes()));
        }
        let mut st = lock(status);
        match exported {
            Some(Ok(manifest)) => {
                st.manifest = Some(manifest);
                st.folder_error = None;
            }
            Some(Err(e)) => st.folder_error = Some(e),
            None => {}
        }
        st.last_frame = Some((
            frame.header.generation,
            frame.header.width,
            frame.header.height,
        ));
        st.last_with_color = frame.color.is_some();
        st.frames += 1;
        st.last_ms = started.elapsed().as_secs_f64() * 1000.0;
    }

    fn refresh_clients(&self, status: &Mutex<LinkStatus>) {
        let (clients, refused) = self
            .server
            .as_ref()
            .map_or((0, 0), |s| (s.clients(), s.refused()));
        let mut st = lock(status);
        st.clients = clients;
        st.refused = refused;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_link::frame::tests::snapshot;

    fn wait_until(worker: &Worker, cond: impl Fn(&LinkStatus) -> bool) -> LinkStatus {
        let start = Instant::now();
        loop {
            let st = worker.status();
            if cond(&st) {
                return st;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out: {st:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_snapshot_reaches_the_folder_and_the_socket_starts_and_stops() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = dir.path().join("conn/live-link.json");
        let worker = Worker::start().expect("start");
        worker.send(Job::Targets(Targets {
            folder: Some(dir.path().join("out")),
            socket: Some(Endpoint::loopback(0)),
            connection_file: Some(conn.clone()),
        }));
        worker.send(Job::Snapshot(snapshot(true)));
        let st = wait_until(&worker, |s| s.frames == 1);
        assert_eq!(st.last_frame, Some((7, 3, 2)));
        assert!(st.last_with_color);
        assert!(dir.path().join("out/terrane-live.json").exists());
        let (kind, address, _) = st.socket.expect("socket");
        assert_eq!(kind, "tcp");
        assert!(address.starts_with("127.0.0.1:"), "{address}");
        assert!(conn.exists());
        // socket off: the connection file goes
        worker.send(Job::Targets(Targets {
            folder: None,
            socket: None,
            connection_file: Some(conn.clone()),
        }));
        wait_until(&worker, |s| s.socket.is_none());
        assert!(!conn.exists());
    }

    #[test]
    fn nothing_is_written_while_every_target_is_off() {
        let worker = Worker::start().expect("start");
        worker.send(Job::Snapshot(snapshot(false)));
        std::thread::sleep(STATUS_INTERVAL);
        assert_eq!(worker.status().frames, 0);
    }

    #[test]
    fn a_refused_address_is_reported_not_fatal() {
        let worker = Worker::start().expect("start");
        worker.send(Job::Targets(Targets {
            socket: Some(Endpoint::Tcp("0.0.0.0:0".parse().expect("addr"))),
            ..Targets::default()
        }));
        let st = wait_until(&worker, |s| s.socket_error.is_some());
        assert!(st.socket.is_none());
        assert!(
            st.socket_error
                .expect("error")
                .contains("not a local address")
        );
    }
}
