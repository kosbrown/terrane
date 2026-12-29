//! Memory that a build has freed goes back to the system.
//!
//! The evaluation allocates and frees fields of some megabytes from many threads. After the
//! first of them, the allocator of glibc takes such blocks from one heap per thread, and keeps
//! them there when they are free. In a long build these heaps grew to more than 2 GiB of unused
//! memory, on top of the memory budget. With a fixed limit, each large block comes from the
//! system and goes back to it at once.
//!
//! Only a process that builds does this: new pages cost some time (about 7 % in a build), and
//! the app is not near its budget for long. Other systems than Linux with glibc need no help.

/// Blocks of this size and more go back to the system when they are free (a field of
/// 1024 x 1024 pixels has 4 MiB).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const LARGE_BLOCK: libc::c_int = 4 << 20;

/// From now on this process gives large freed blocks back to the system at once. True if the
/// allocator took the setting.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
pub fn give_back_large_blocks() -> bool {
    // SAFETY: mallopt takes two integers and changes only a setting of the allocator, under the
    // lock of the allocator.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE_BLOCK) == 1 }
}

/// Other allocators need no setting.
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn give_back_large_blocks() -> bool {
    true
}
