//! Room in the memory for a build: what happens before the build child starts.
//!
//! The child gets the memory that the app does not use. So the app first gives back what it can:
//! [`Room::start`] waits on a thread of its own until the stopped work has ended (at most
//! [`ROOM_TIME`]), makes the cache smaller, gives the free blocks back to the system, and reads
//! the memory of the app only then. The window asks [`Room::ready`] in each frame and never waits.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use terrane_core::eval::request::CancelToken;

use crate::memory::rss_of;

/// The longest wait for the stopped work. A node that does not stop in this time keeps its
/// memory, and the build gets less.
pub const ROOM_TIME: Duration = Duration::from_secs(10);
/// Name of the thread (at most 15 bytes).
pub const ROOM_THREAD: &str = "terrane-build-r";
/// Time between two looks at the stopped work.
const LOOK: Duration = Duration::from_millis(5);

/// Reads the bytes that the app holds.
pub type MemoryReader = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The [`MemoryReader`] of this process.
pub fn app_memory() -> MemoryReader {
    Arc::new(|| rss_of("self").unwrap_or(0))
}

/// The app makes room for a build. Dropping it stops the wait.
pub struct Room {
    ready: Receiver<u64>,
    cancel: CancelToken,
}

impl Room {
    /// Wait while `busy` says so, at most `limit`; then run `free`, and `read` the memory.
    pub fn start(
        busy: impl Fn() -> bool + Send + 'static,
        free: impl FnOnce() + Send + 'static,
        read: MemoryReader,
        limit: Duration,
    ) -> Result<Self, String> {
        let (tx, ready) = channel();
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name(ROOM_THREAD.into())
            .spawn(move || {
                let end = Instant::now() + limit;
                while busy() && Instant::now() < end {
                    if stop.is_cancelled() {
                        return;
                    }
                    std::thread::sleep(LOOK);
                }
                if !stop.is_cancelled() {
                    free();
                    let _ = tx.send(read());
                }
            })
            .map_err(|e| format!("The build thread could not start: {e}"))?;
        Ok(Self { ready, cancel })
    }

    /// The memory of the app in bytes, when the room is made. Never waits.
    pub fn ready(&self) -> Option<u64> {
        match self.ready.try_recv() {
            Ok(bytes) => Some(bytes),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(app_memory()()),
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const LONG: Duration = Duration::from_secs(20);

    /// A room of which the work ends when `busy` is false, and the list of its steps.
    fn room(busy: &Arc<AtomicBool>, limit: Duration) -> (Room, Arc<Mutex<Vec<&'static str>>>) {
        let steps = Arc::new(Mutex::new(Vec::new()));
        let (b, s, t) = (busy.clone(), steps.clone(), steps.clone());
        let room = Room::start(
            move || b.load(Ordering::SeqCst),
            move || s.lock().unwrap().push("free"),
            Arc::new(move || {
                t.lock().unwrap().push("read");
                7
            }),
            limit,
        );
        (room.unwrap(), steps)
    }

    fn wait(room: &Room) -> Option<u64> {
        let end = Instant::now() + LONG;
        loop {
            let r = room.ready();
            if r.is_some() || Instant::now() > end {
                return r;
            }
            std::thread::sleep(LOOK);
        }
    }

    #[test]
    fn the_memory_is_read_after_the_work_ended_and_the_cache_is_small() {
        let busy = Arc::new(AtomicBool::new(true));
        let (room, steps) = room(&busy, LONG);
        std::thread::sleep(6 * LOOK);
        assert_eq!(room.ready(), None);
        assert!(steps.lock().unwrap().is_empty(), "the work still runs");
        busy.store(false, Ordering::SeqCst);
        assert_eq!(wait(&room), Some(7));
        assert_eq!(*steps.lock().unwrap(), ["free", "read"]);
    }

    #[test]
    fn work_that_does_not_end_stops_no_build() {
        let busy = Arc::new(AtomicBool::new(true));
        let (room, steps) = room(&busy, 4 * LOOK);
        assert_eq!(wait(&room), Some(7));
        assert_eq!(*steps.lock().unwrap(), ["free", "read"]);
    }

    #[test]
    fn a_dropped_room_does_nothing_more() {
        let busy = Arc::new(AtomicBool::new(true));
        let (room, steps) = room(&busy, LONG);
        drop(room);
        let end = Instant::now() + LONG;
        // the thread is gone when it dropped its clone
        while Arc::strong_count(&busy) > 1 && Instant::now() < end {
            std::thread::sleep(LOOK);
        }
        assert_eq!(Arc::strong_count(&busy), 1);
        assert!(steps.lock().unwrap().is_empty());
    }
}
