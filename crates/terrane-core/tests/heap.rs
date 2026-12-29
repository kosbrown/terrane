//! The memory setting of a build (`eval/heap.rs`). A test program of its own, because the setting
//! holds for the whole process and other tests would change the memory at the same time.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::unwrap_used)] // test helpers

use terrane_core::eval::heap::give_back_large_blocks;

fn resident_mib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = s.lines().find(|l| l.starts_with("RssAnon")).unwrap();
    let kib: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kib >> 10
}

/// Unused memory that stays when some of 32 fields of 8 MiB are freed. Every fourth field stays
/// in use, as in a build, so no heap of the allocator is empty.
fn unused_after_free() -> u64 {
    let before = resident_mib();
    let mut fields: Vec<Option<Vec<u8>>> = (0..32).map(|_| Some(vec![1u8; 8 << 20])).collect();
    for (i, f) in fields.iter_mut().enumerate() {
        if i % 4 != 0 {
            *f = None;
        }
    }
    let in_use = fields.iter().flatten().count() as u64 * 8;
    resident_mib().saturating_sub(before + in_use)
}

#[test]
fn freed_fields_go_back_to_the_system() {
    // One free block of 16 MiB teaches glibc to keep blocks up to this size.
    drop(std::hint::black_box(vec![1u8; 16 << 20]));
    let unused = unused_after_free();
    assert!(unused > 100, "without the setting they stay: {unused} MiB");
    assert!(give_back_large_blocks());
    let unused = unused_after_free();
    assert!(unused < 16, "{unused} MiB");
}
