//! Thing files: each written once however often it is named, as a cooked version 5 file
//! with its metadata and its levels' shadows, and replayed from the cache on a second run.

use std::collections::BTreeMap;

use ashlar::{
    Building, CookedBuilding, Element, Geometry, Instance, LodPolicy, Part, Pose, ThingFile,
    ThingMeta,
};
use ashlar_content::{Content, ContentError};

fn cup(height: f64) -> Building {
    Building::builder("test:cup/0011")
        .part(
            Part::builder("thing:test:cup")
                .element(Element::new(
                    "body",
                    Geometry::cylinder(0.04, height, 24).placed(Pose::at([0.0, 0.0, 0.04])),
                    "clay",
                ))
                .build()
                .expect("a part"),
        )
        .instance(Instance::new("thing", "thing:test:cup"))
        .material("clay", "library:plaster")
        .build()
        .expect("a building")
}

fn ladder() -> Vec<LodPolicy> {
    [3.0, 10.0, 20.0]
        .into_iter()
        .zip([1.0, 0.5, 0.25])
        .map(|(until, segment_scale)| LodPolicy {
            until: Some(until),
            segment_scale,
            ..LodPolicy::default()
        })
        .collect()
}

fn file(path: &str, height: f64) -> ThingFile {
    ThingFile {
        path: path.into(),
        building: cup(height),
        ladder: ladder(),
        shadows: vec![true, false, false],
        meta: ThingMeta {
            family: "test:cup".into(),
            kind: "cup".into(),
            tags: vec!["tableware".into()],
            class: "small".into(),
            bounds: [[-0.04, 0.0, 0.0], [0.04, height, 0.08]],
            holds: Vec::new(),
            state: BTreeMap::new(),
        },
    }
}

/// Every file under `root`, by path.
fn written(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).expect("reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                out.push(
                    path.strip_prefix(root)
                        .expect("under the root")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    out.sort();
    out
}

#[test]
fn each_thing_file_is_written_once_as_a_cooked_thing_and_cached() {
    let root = tempfile::tempdir().expect("a temp dir");
    let cache = tempfile::tempdir().expect("a temp dir");
    let content = || Content::new(root.path()).cache(Some(cache.path()));
    // Each named twice, so a file's place in the list and among distinct files differ.
    let files = vec![
        file("things/test-cup/b.ashlar", 0.11),
        file("things/test-cup/b.ashlar", 0.11),
        file("things/test-cup/a.ashlar", 0.09),
        file("things/test-cup/a.ashlar", 0.09),
    ];

    let first = content().write_things(&files).expect("writes");
    assert_eq!(first.len(), 4, "one answer a file named");
    assert_eq!(first[0], first[1], "a path named twice is one file");
    assert_eq!(first[2], first[3], "a path named twice is one file");
    assert_ne!(first[2].bytes, 0);
    assert!(first.iter().all(|w| !w.cached));
    assert_eq!(
        written(root.path()),
        [
            "things/test-cup/a.ashlar",
            "things/test-cup/a.collision",
            "things/test-cup/b.ashlar",
            "things/test-cup/b.collision",
        ]
    );

    let bytes = std::fs::read(root.path().join("things/test-cup/a.ashlar")).expect("reads");
    assert!(CookedBuilding::is_cooked(&bytes));
    assert_eq!(
        u32::from_le_bytes(bytes[12..16].try_into().expect("four bytes")),
        5
    );
    let cooked = CookedBuilding::read(&bytes).expect("reads");
    assert_eq!(cooked.thing, Some(file("", 0.09).meta));
    let casting: Vec<bool> = cooked.levels.iter().map(|l| l.cast_shadows).collect();
    assert_eq!(casting, [true, false, false]);
    let reach: Vec<Option<f32>> = cooked.levels.iter().map(|l| l.until).collect();
    assert_eq!(reach, [Some(3.0), Some(10.0), Some(20.0)]);
    assert_eq!(first[2].path, "things/test-cup/a.ashlar");
    assert_eq!(first[2].triangles.len(), 3);
    assert!(
        first[2].triangles[0] > first[2].triangles[2],
        "{:?}",
        first[2].triangles
    );

    // A second run replays every file from the cache, the same bytes.
    let again = content().write_things(&files).expect("writes");
    assert!(again.iter().all(|w| w.cached));
    for (a, b) in first.iter().zip(&again) {
        assert_eq!(
            (&a.path, &a.triangles, a.bytes),
            (&b.path, &b.triangles, b.bytes)
        );
    }
    let replayed = std::fs::read(root.path().join("things/test-cup/a.ashlar")).expect("reads");
    assert_eq!(replayed, bytes);

    // Other shadows are another file.
    let mut shaded = file("things/test-cup/c.ashlar", 0.09);
    shaded.shadows = vec![true, true, false];
    let answer = content().write_things(&[shaded]).expect("writes");
    assert!(!answer[0].cached);
}

#[test]
fn two_things_at_one_path_are_refused_by_that_path() {
    let root = tempfile::tempdir().expect("a temp dir");
    // The clash is with the second distinct file, so the first one compared is the right one.
    let files = vec![
        file("things/test-cup/b.ashlar", 0.11),
        file("things/test-cup/a.ashlar", 0.09),
        file("things/test-cup/b.ashlar", 0.11),
        file("things/test-cup/a.ashlar", 0.12),
    ];
    let error = Content::new(root.path())
        .write_things(&files)
        .expect_err("two cups at one path");
    assert!(
        matches!(&error, ContentError::Building { path, .. } if path == "things/test-cup/a.ashlar"),
        "{error}"
    );
    assert!(written(root.path()).is_empty(), "nothing is written");

    let mut short = file("things/test-cup/d.ashlar", 0.09);
    short.shadows = vec![true];
    let error = Content::new(root.path())
        .write_things(&[short])
        .expect_err("one flag for three levels");
    assert!(error.to_string().contains("shadows"), "{error}");
}
