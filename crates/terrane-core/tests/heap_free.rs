//! The app empties the heaps when a preview is complete (`eval/heap.rs`). A test program of its
//! own, because other tests would change the memory at the same time.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::unwrap_used)] // test helpers

use terrane_core::eval::heap::give_back_free_blocks;

fn resident_mib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"));
    let kib: u64 = line
        .unwrap()
        .trim()
        .trim_end_matches(" kB")
        .parse()
        .unwrap();
    kib >> 10
}

#[test]
fn the_free_blocks_of_a_session_go_back_to_the_system() {
    // One free block of 16 MiB teaches glibc to keep blocks up to this size.
    drop(std::hint::black_box(vec![1u8; 16 << 20]));
    let mut fields: Vec<Option<Vec<u8>>> = (0..32).map(|_| Some(vec![1u8; 8 << 20])).collect();
    // Every fourth field stays in use, so no heap of the allocator is empty.
    for (i, f) in fields.iter_mut().enumerate() {
        if i % 4 != 0 {
            *f = None;
        }
    }
    let held = resident_mib();
    give_back_free_blocks();
    let after = resident_mib();
    assert!(after + 100 < held, "{held} MiB before, {after} MiB after");
    assert!(fields.iter().flatten().all(|f| f.iter().all(|b| *b == 1)));
}
