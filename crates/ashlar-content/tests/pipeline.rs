//! The content step's throughput options: cooking several buildings at once,
//! leaving out collision files, several copies of one bake (raw, BC and
//! ASTC), and a scene with props at every level.
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;

use ashlar::{
    Building, CookedBuilding, Element, FaceSource, Geometry, Instance, LodPolicy, MaterialLibrary,
    Part, Pose, Surface, TriangleMesh,
    glam::DVec3,
    prop::{Prop, PropLevel, PropPiece},
};
use ashlar_content::{Content, ContentError, LIBRARY_FILE, MaterialOutput, TextureEncoding};
use ashlar_material::stdlib;

/// A walled box with `windows` openings cut along its front and a chimney
/// unioned on, so a cook runs the kernel's booleans; `index` keeps every
/// building's id its own.
fn house(index: u32, windows: u32) -> Building {
    let width = 3.0 + f64::from(windows) * 1.5;
    let mut walls = Geometry::cuboid([width, 3.0, 4.0]);
    for window in 0..windows {
        walls = walls.subtract(Geometry::cuboid([0.8, 1.2, 1.0]).placed(Pose::at([
            -width / 2.0 + 1.5 + f64::from(window) * 1.5,
            1.5,
            -2.0,
        ])));
    }
    let walls = walls.union(Geometry::cylinder(0.3, 1.5, 16).placed(Pose::at([0.5, 3.0, 0.5])));
    let id = format!("game:house-{index}");
    Building::builder(id.clone())
        .part(
            Part::builder(id.clone())
                .element(Element::new("walls", walls, "wall"))
                .element(Element::new(
                    "step",
                    Geometry::chamfered_cuboid([1.2, 0.2, 0.6], 0.05)
                        .placed(Pose::at([0.0, 0.1, -2.4])),
                    "wall",
                ))
                .build()
                .expect("a house part"),
        )
        .instance(Instance::new("house", id))
        .material("wall", "library:plaster")
        .build()
        .expect("a house")
}

/// Every file under `root`, by path relative to it, with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("a readable directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).expect("under the root");
                out.insert(
                    relative.to_string_lossy().into_owned(),
                    std::fs::read(&path).expect("a readable file"),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn houses() -> Vec<(String, Building)> {
    (0..5)
        .map(|index| {
            (
                format!("buildings/house-{index}.ashlar"),
                house(index, index % 4),
            )
        })
        .collect()
}

#[test]
fn cooking_on_several_threads_writes_the_bytes_of_one() {
    let houses = houses();
    let serial = tempfile::tempdir().expect("a temp dir");
    let parallel = tempfile::tempdir().expect("a temp dir");
    let one = Content::new(serial.path())
        .jobs(NonZeroUsize::MIN)
        .write_buildings(&houses, &LodPolicy::ladder())
        .expect("the houses write");
    // Run twice on three threads, so the kernel's identifiers are handed out
    // in a different interleaving each time.
    for _ in 0..2 {
        let three = Content::new(parallel.path())
            .jobs(NonZeroUsize::new(3).expect("three"))
            .write_buildings(&houses, &LodPolicy::ladder())
            .expect("the houses write");
        let paths = |written: &[(String, ashlar_content::BuildingWritten)]| {
            written
                .iter()
                .map(|(path, building)| (path.clone(), building.triangles.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&three), paths(&one), "answered in the order given");
        let (serial_tree, parallel_tree) = (tree(serial.path()), tree(parallel.path()));
        assert_eq!(
            serial_tree.len(),
            houses.len() * 2,
            "a file and a collision file each"
        );
        assert!(serial_tree == parallel_tree, "the same bytes");
    }
}

#[test]
fn baking_several_sets_at_once_writes_the_bytes_of_one_at_a_time() {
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
    let roots = [(); 2].map(|()| tempfile::tempdir().expect("a temp dir"));
    let mut sets = Vec::new();
    for (root, jobs) in roots.iter().zip([1, 3]) {
        let written = Content::new(root.path())
            .resolution(Some(256))
            .threads(NonZeroUsize::new(3))
            .jobs(NonZeroUsize::new(jobs).expect("not zero"))
            .write_materials(&stdlib::graphs(), &definitions, "materials")
            .expect("the materials write");
        sets.push(
            written
                .sets
                .iter()
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(sets[0].len(), 4);
    assert_eq!(sets[0], sets[1], "reported in the library's order");
    assert!(
        tree(roots[0].path()) == tree(roots[1].path()),
        "the same bytes"
    );
}

#[test]
fn a_failed_cook_is_named_by_its_path() {
    let mut houses = houses();
    // A ladder level with a negative cell is refused by every cook; the
    // first building given is the one reported.
    let ladder = [LodPolicy {
        cell: Some(ashlar::LodCell::Side(-1.0)),
        ..LodPolicy::default()
    }];
    houses.truncate(3);
    let root = tempfile::tempdir().expect("a temp dir");
    let error = Content::new(root.path())
        .jobs(NonZeroUsize::new(3).expect("three"))
        .write_buildings(&houses, &ladder)
        .expect_err("a refused ladder fails the batch");
    let ContentError::Building { path, .. } = error else {
        panic!("a failed cook names its building, not {error:?}");
    };
    assert_eq!(path, houses[0].0);
}

#[test]
fn collision_files_can_be_left_out() {
    let root = tempfile::tempdir().expect("a temp dir");
    Content::new(root.path())
        .collision_files(false)
        .write_building("buildings/house.ashlar", &house(0, 2), &LodPolicy::ladder())
        .expect("the house writes");
    let files: Vec<String> = tree(root.path()).into_keys().collect();
    assert_eq!(files, ["buildings/house.ashlar"]);
}

fn paving() -> MaterialLibrary {
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|key, _| key == "library:paving-slabs");
    definitions
}

#[test]
fn every_copy_is_what_a_single_copy_step_writes() {
    let both = tempfile::tempdir().expect("a temp dir");
    let alone = tempfile::tempdir().expect("a temp dir");
    let cache = tempfile::tempdir().expect("a temp dir");
    let content = |root: &Path| Content::new(root).resolution(Some(256));
    let outputs = [
        MaterialOutput {
            directory: "materials",
            encoding: TextureEncoding::Raw,
        },
        MaterialOutput {
            directory: "copy/",
            encoding: TextureEncoding::Raw,
        },
    ];
    let written = content(both.path())
        .cache(Some(cache.path()))
        .write_materials_as(&stdlib::graphs(), &paving(), &outputs)
        .expect("both copies write");
    assert_eq!(written.len(), 2);
    assert_eq!(written[0].sets.len(), 1);
    for directory in ["materials", "copy"] {
        content(alone.path())
            .write_materials(&stdlib::graphs(), &paving(), directory)
            .expect("one copy writes");
    }
    assert!(tree(both.path()) == tree(alone.path()), "the same bytes");
    let text = std::fs::read_to_string(both.path().join("copy").join(LIBRARY_FILE))
        .expect("the copy's library");
    let library: MaterialLibrary = ron::from_str(&text).expect("the library parses");
    let Surface::Files { base_color, .. } = &library.materials["library:paving-slabs"].surface
    else {
        panic!("a baked definition names files");
    };
    assert_eq!(
        base_color.as_deref(),
        Some("copy/library/paving-slabs/base.ktx2")
    );

    // A warm run replays both copies and bakes nothing.
    let warm = tempfile::tempdir().expect("a temp dir");
    let replayed = content(warm.path())
        .cache(Some(cache.path()))
        .write_materials_as(&stdlib::graphs(), &paving(), &outputs)
        .expect("both copies replay");
    assert!(replayed.iter().all(|copy| copy.sets.is_empty()));
    assert!(tree(warm.path()) == tree(both.path()), "the same bytes");

    let error = content(both.path())
        .write_materials_as(
            &stdlib::graphs(),
            &paving(),
            &[
                outputs[0],
                MaterialOutput {
                    directory: "materials/",
                    encoding: TextureEncoding::BlockCompressed,
                },
            ],
        )
        .expect_err("two copies in one directory");
    assert!(matches!(&error, ContentError::SharedOutput(directory) if directory == "materials"));
    let none = content(both.path())
        .write_materials_as(&stdlib::graphs(), &paving(), &[])
        .expect("no copies is nothing to write");
    assert!(none.is_empty());
}

/// Two definitions of one graph that differ only in a colour, which reaches
/// the base colour map and no other.
fn two_limes() -> MaterialLibrary {
    let plaster = stdlib::materials().materials["library:plaster"].clone();
    let lime = |color: [f32; 3]| {
        let mut definition = plaster.clone();
        definition.surface = Surface::Graph(ashlar::Bake {
            graph: "substances:lime-render".into(),
            params: [("color".to_owned(), ashlar::ParamValue::Color(color))].into(),
            // The graph's finest lattice.
            resolution: 512,
        });
        definition
    };
    MaterialLibrary {
        materials: [
            ("game:lime-white".to_owned(), lime([0.8, 0.79, 0.76])),
            ("game:lime-ochre".to_owned(), lime([0.7, 0.5, 0.25])),
        ]
        .into(),
    }
}

/// Each slot's path in a written library, by key.
fn slots(library: &MaterialLibrary, key: &str) -> [Option<String>; 5] {
    let Surface::Files {
        base_color,
        normal,
        orm,
        height,
        emissive,
        ..
    } = &library.materials[key].surface
    else {
        panic!("{key} is baked to files");
    };
    [base_color, normal, orm, height, emissive].map(Clone::clone)
}

#[test]
fn identical_maps_of_two_sets_are_one_file() {
    let root = tempfile::tempdir().expect("a temp dir");
    let cache = tempfile::tempdir().expect("a temp dir");
    let content = || Content::new(root.path()).cache(Some(cache.path()));
    let written = content()
        .write_materials(&stdlib::graphs(), &two_limes(), "materials")
        .expect("the limes write");
    assert_eq!(written.sets.len(), 2, "two bakes");
    let [ochre, white] =
        ["game:lime-ochre", "game:lime-white"].map(|key| slots(&written.library, key));
    assert_ne!(ochre[0], white[0], "the colours differ");
    for slot in 1..4 {
        assert!(ochre[slot].is_some());
        // The library's first key keeps its file and the second names it.
        assert_eq!(white[slot], ochre[slot], "slot {slot} is shared");
    }
    let files = tree(root.path());
    let named: Vec<&String> = ochre.iter().chain(&white).flatten().collect();
    for path in &named {
        assert!(files.contains_key(path.as_str()), "{path} is written");
    }
    let maps = files
        .keys()
        .filter(|path| {
            Path::new(path)
                .extension()
                .is_some_and(|extension| extension == "ktx2")
        })
        .count();
    assert_eq!(maps, 5, "two base colours and one of each other map");
    assert_eq!(
        written.bytes,
        files.values().map(Vec::len).sum::<usize>(),
        "the bytes reported are the bytes on disk"
    );
    let on_disk: MaterialLibrary = ron::from_str(
        &std::fs::read_to_string(root.path().join("materials").join(LIBRARY_FILE))
            .expect("the library"),
    )
    .expect("the library parses");
    assert_eq!(on_disk, written.library);

    // Replayed from the cache into the same root, the files and the library
    // are what the cold run left.
    let replayed = content()
        .write_materials(&stdlib::graphs(), &two_limes(), "materials")
        .expect("the limes replay");
    assert_eq!(
        replayed.sets,
        [] as [(std::string::String, ashlar_material::bake::BakeReport); 0]
    );
    assert_eq!(replayed.library, written.library);
    assert!(tree(root.path()) == files, "the same files");
}

#[test]
fn a_strand_set_the_caller_named_stays_where_it_is_in_every_copy() {
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|key, _| key == "library:moss-carpet");
    let strands = definitions
        .materials
        .get_mut("library:moss-carpet")
        .expect("the library has moss")
        .strands
        .as_mut()
        .expect("moss grows strands");
    strands.baked_set = Some("materials/pre/set.strands".into());
    let root = tempfile::tempdir().expect("a temp dir");
    let written = Content::new(root.path())
        .resolution(Some(512))
        .write_materials_as(
            &stdlib::graphs(),
            &definitions,
            &[
                MaterialOutput {
                    directory: "materials",
                    encoding: TextureEncoding::Raw,
                },
                MaterialOutput {
                    directory: "copy",
                    encoding: TextureEncoding::Raw,
                },
            ],
        )
        .expect("both copies write");
    for copy in &written {
        let set = copy.library.materials["library:moss-carpet"]
            .strands
            .as_ref()
            .and_then(|strands| strands.baked_set.as_deref());
        assert_eq!(set, Some("materials/pre/set.strands"));
    }
    let Surface::Files { base_color, .. } =
        &written[1].library.materials["library:moss-carpet"].surface
    else {
        panic!("moss is baked to files");
    };
    assert!(
        base_color
            .as_deref()
            .is_some_and(|path| path.starts_with("copy/"))
    );
}

#[cfg(feature = "bc")]
#[test]
fn a_block_compressed_copy_is_what_a_block_compressed_step_writes() {
    let both = tempfile::tempdir().expect("a temp dir");
    let alone = tempfile::tempdir().expect("a temp dir");
    let content = |root: &Path| Content::new(root).resolution(Some(256));
    content(both.path())
        .write_materials_as(
            &stdlib::graphs(),
            &paving(),
            &[
                MaterialOutput {
                    directory: "materials",
                    encoding: TextureEncoding::Raw,
                },
                MaterialOutput {
                    directory: "materials-bc",
                    encoding: TextureEncoding::BlockCompressed,
                },
            ],
        )
        .expect("both copies write");
    content(alone.path())
        .write_materials(&stdlib::graphs(), &paving(), "materials")
        .expect("the raw copy writes");
    content(alone.path())
        .block_compressed(true)
        .write_materials(&stdlib::graphs(), &paving(), "materials-bc")
        .expect("the compressed copy writes");
    let written = tree(both.path());
    assert!(written == tree(alone.path()), "the same bytes");
    assert!(written.contains_key("materials/library/paving-slabs/height.ktx2"));
    assert!(!written.contains_key("materials-bc/library/paving-slabs/height.ktx2"));
}

#[cfg(feature = "astc")]
#[test]
fn an_astc_copy_is_what_an_astc_step_writes() {
    let both = tempfile::tempdir().expect("a temp dir");
    let alone = tempfile::tempdir().expect("a temp dir");
    let content = |root: &Path| Content::new(root).resolution(Some(256));
    content(both.path())
        .write_materials_as(
            &stdlib::graphs(),
            &paving(),
            &[
                MaterialOutput {
                    directory: "materials",
                    encoding: TextureEncoding::Raw,
                },
                MaterialOutput {
                    directory: "materials-astc",
                    encoding: TextureEncoding::Astc,
                },
            ],
        )
        .expect("both copies write");
    content(alone.path())
        .write_materials(&stdlib::graphs(), &paving(), "materials")
        .expect("the raw copy writes");
    content(alone.path())
        .encoding(TextureEncoding::Astc)
        .write_materials(&stdlib::graphs(), &paving(), "materials-astc")
        .expect("the ASTC copy writes");
    let written = tree(both.path());
    assert!(written == tree(alone.path()), "the same bytes");
    assert!(written.contains_key("materials/library/paving-slabs/height.ktx2"));
    assert!(!written.contains_key("materials-astc/library/paving-slabs/height.ktx2"));
    for (map, vk_format) in [("base", 158), ("normal", 157), ("orm", 157)] {
        let file = &written[&format!("materials-astc/library/paving-slabs/{map}.ktx2")];
        let info = ashlar_material::ktx2::inspect(file).expect("a KTX2 file");
        assert_eq!(info.vk_format, vk_format, "{map}");
        assert_eq!(info.levels, 9, "{map} keeps its mip chain");
    }
    let text = std::fs::read_to_string(both.path().join("materials-astc").join(LIBRARY_FILE))
        .expect("the copy's library");
    let library: MaterialLibrary = ron::from_str(&text).expect("the library parses");
    let Surface::Files { height, normal, .. } = &library.materials["library:paving-slabs"].surface
    else {
        panic!("a baked definition names files");
    };
    assert_eq!(*height, None);
    assert_eq!(
        normal.as_deref(),
        Some("materials-astc/library/paving-slabs/normal.ktx2")
    );
}

/// ASTC copies are the same bytes however many sets encode at once and
/// however many threads each divides its levels across, and on a second run.
#[cfg(feature = "astc")]
#[test]
fn an_astc_copy_is_the_same_bytes_under_any_budget() {
    let mut definitions = stdlib::materials();
    definitions.materials.retain(|key, _| {
        [
            "library:paving-slabs",
            "library:formed-concrete",
            "library:varnished-oak",
        ]
        .contains(&key.as_str())
    });
    let outputs = [MaterialOutput {
        directory: "materials-astc",
        encoding: TextureEncoding::Astc,
    }];
    let trees: Vec<_> = [(1, 1), (3, 3), (3, 1), (1, 1)]
        .into_iter()
        .map(|(threads, jobs)| {
            let root = tempfile::tempdir().expect("a temp dir");
            Content::new(root.path())
                .resolution(Some(256))
                .threads(NonZeroUsize::new(threads))
                .jobs(NonZeroUsize::new(jobs).expect("not zero"))
                .write_materials_as(&stdlib::graphs(), &definitions, &outputs)
                .expect("the copy writes");
            tree(root.path())
        })
        .collect();
    assert!(trees[0].len() > 9);
    for (index, other) in trees.iter().enumerate().skip(1) {
        assert!(*other == trees[0], "budget {index} wrote other bytes");
    }
}

/// One triangle in `material`, `size` metres across.
fn sheet(material: &str, size: f64) -> PropPiece {
    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X * size, DVec3::Z * size];
    mesh.push_triangle(
        points,
        [DVec3::Y; 3],
        points.map(|p| [p.x, p.z]),
        FaceSource::BODY,
    );
    PropPiece {
        mesh,
        material: material.into(),
    }
}

#[test]
fn a_scene_with_props_draws_each_level_with_the_props_of_its_distance() {
    // Three triangles near, one up to 100 m, nothing beyond: the ladder's
    // levels start at 0, 60 and 250 m.
    let near = PropLevel {
        until: Some(40.0),
        pieces: vec![
            sheet("library:plaster", 1.0),
            sheet("library:plaster", 2.0),
            sheet("library:plaster", 3.0),
        ],
        ..PropLevel::default()
    };
    let far = PropLevel {
        until: Some(100.0),
        pieces: vec![sheet("library:plaster", 3.0)],
        ..PropLevel::default()
    };
    let shrub = Prop::new("game:shrub", vec![near, far], Vec::new());
    let props = [(shrub, Pose::at([6.0, 0.0, 0.0]), 1.0)];

    let root = tempfile::tempdir().expect("a temp dir");
    let cache = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path()).cache(Some(cache.path()));
    let bare = content
        .write_building("bare.ashlar", &house(0, 2), &LodPolicy::ladder())
        .expect("the bare house writes");
    let dressed = content
        .write_building_with_props("dressed.ashlar", &house(0, 2), &LodPolicy::ladder(), &props)
        .expect("the dressed house writes");
    assert!(!dressed.cached);
    let added: Vec<usize> = dressed
        .triangles
        .iter()
        .zip(&bare.triangles)
        .map(|(dressed, bare)| dressed - bare)
        .collect();
    assert_eq!(added, [3, 1, 0]);
    let cooked =
        CookedBuilding::read(&std::fs::read(root.path().join("dressed.ashlar")).expect("written"))
            .expect("reads back");
    assert_eq!(cooked.levels.len(), 3);
    assert!(root.path().join("dressed.collision").is_file());

    let replayed = content
        .write_building_with_props("dressed.ashlar", &house(0, 2), &LodPolicy::ladder(), &props)
        .expect("the dressed house replays");
    assert!(replayed.cached);
    assert_eq!(replayed.triangles, dressed.triangles);
}
