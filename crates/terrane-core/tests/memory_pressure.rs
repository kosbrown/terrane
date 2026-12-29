//! A session of many previews on a real computer: the old results together are larger than the
//! free memory, and the memory watch must leave room for the system. Run by hand and alone:
//! `cargo test -p terrane-core --test memory_pressure -- --ignored --nocapture`.

use std::sync::Arc;
use std::time::Duration;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::cache::{Cache, CacheValue, KeyHasher, Outputs};
use terrane_core::eval::memory::{Memory, MemoryWatch};
use terrane_core::field::{Field, FieldKind};
use terrane_core::region::Region;

#[test]
#[ignore = "fills the free memory of the computer down to the reserve"]
fn old_results_leave_room_for_the_system() {
    let start = Memory::read().unwrap();
    let reserve = start.reserve();
    // The limit is no help: it is larger than the memory, as on a computer in use.
    let cache = Arc::new(Cache::new(Budget::new(start.total * 2)));
    let _watch = MemoryWatch::start(&cache).unwrap();
    // Results of 4 MiB (1024 x 1024 pixels), 4 GiB more in all than is free.
    let count = (start.available + (4 << 30)) >> 22;
    let mut lowest = u64::MAX;
    for i in 0..count {
        let mut f = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 1024, 1024));
        f.data_mut().fill(i as f32);
        let mut o = Outputs::new();
        o.insert("out".into(), Data::from(f));
        let key = KeyHasher::new("t").u64("i", i).finish();
        cache.insert(key, CacheValue::Outputs(Arc::new(o)));
        let free = Memory::read().unwrap().available;
        lowest = lowest.min(free);
        // never go on when the watch does not work
        assert!(free > reserve / 4, "only {} MiB are free", free >> 20);
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "made {} MiB, held {} MiB, free at the start {} MiB, lowest {} MiB, reserve {} MiB",
        count * 4,
        cache.bytes() >> 20,
        start.available >> 20,
        lowest >> 20,
        reserve >> 20
    );
    assert!(cache.stats().evictions > 0);
    assert!(lowest > reserve / 2);
}
