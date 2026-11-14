//! The thread budget is a ceiling: no more threads work at once than
//! `Content::threads` allows, however many jobs are asked for.
//!
//! One test in its own binary, because it counts the threads of the whole
//! process and a neighbouring test would be counted with it.
#![cfg(target_os = "linux")]

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ashlar::{Building, Element, Geometry, Instance, LodPolicy, Part, Pose};
use ashlar_content::Content;
use ashlar_material::stdlib;

/// The process's thread count, from the kernel.
fn threads() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .expect("the process status")
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))
        .and_then(|count| count.trim().parse().ok())
        .expect("a thread count")
}

/// The most threads `work` ran beside the ones already there, sampled by a
/// watcher that is itself already there.
fn peak_extra(work: impl FnOnce()) -> usize {
    /// Stops the watcher however `work` ends, so a panic fails the test
    /// instead of leaving the scope waiting on the watcher.
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let done = AtomicBool::new(false);
    let peak = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                peak.fetch_max(threads(), Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        // The watcher has started once it has counted itself.
        while peak.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        let before = threads();
        let stop = Done(&done);
        work();
        drop(stop);
        peak.load(Ordering::Relaxed).saturating_sub(before)
    })
}

fn house(index: u32) -> Building {
    let mut walls = Geometry::cuboid([6.0, 3.0, 4.0]);
    walls = walls.subtract(Geometry::cuboid([0.8, 1.2, 1.0]).placed(Pose::at([0.0, 1.5, -2.0])));
    let id = format!("game:house-{index}");
    Building::builder(id.clone())
        .part(
            Part::builder(id.clone())
                .element(Element::new("walls", walls, "wall"))
                .build()
                .expect("a house part"),
        )
        .instance(Instance::new("house", id))
        .material("wall", "library:plaster")
        .build()
        .expect("a house")
}

#[test]
fn no_more_threads_work_than_the_budget() {
    let two = NonZeroUsize::new(2).expect("two");
    let eight = NonZeroUsize::new(8).expect("eight");

    let houses: Vec<(String, Building)> = (0..6)
        .map(|index| (format!("buildings/house-{index}.ashlar"), house(index)))
        .collect();
    let root = tempfile::tempdir().expect("a temp dir");
    let cooking = peak_extra(|| {
        Content::new(root.path())
            .threads(Some(two))
            .jobs(eight)
            .write_buildings(&houses, &LodPolicy::ladder())
            .expect("the houses write");
    });
    assert!(
        cooking <= 2,
        "cooking on {cooking} threads at a budget of two"
    );

    let mut definitions = stdlib::materials();
    definitions.materials.retain(|key, _| {
        [
            "library:paving-slabs",
            "library:formed-concrete",
            "library:varnished-oak",
            "library:office-window",
        ]
        .contains(&key.as_str())
    });
    let root = tempfile::tempdir().expect("a temp dir");
    let baking = peak_extra(|| {
        Content::new(root.path())
            .resolution(Some(256))
            .threads(Some(two))
            .jobs(eight)
            .write_materials(&stdlib::graphs(), &definitions, "materials")
            .expect("the materials write");
    });
    assert!(baking <= 2, "baking on {baking} threads at a budget of two");

    // The ASTC encoder runs inside the same jobs, on the same budget.
    #[cfg(feature = "astc")]
    {
        let root = tempfile::tempdir().expect("a temp dir");
        let encoding = peak_extra(|| {
            Content::new(root.path())
                .resolution(Some(256))
                .threads(Some(two))
                .jobs(eight)
                .write_materials_as(
                    &stdlib::graphs(),
                    &definitions,
                    &[ashlar_content::MaterialOutput {
                        directory: "materials-astc",
                        encoding: ashlar_content::TextureEncoding::Astc,
                    }],
                )
                .expect("the ASTC copy writes");
        });
        assert!(
            encoding <= 2,
            "baking and encoding ASTC on {encoding} threads at a budget of two"
        );
    }
}
