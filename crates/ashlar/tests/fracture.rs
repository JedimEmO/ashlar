//! Offline fracture without a kernel: the Voronoi cells, the subtraction a
//! shard is described as, the volume of a closed mesh, the binding of the
//! fracture's slot, and the shards' way through the full file.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    reason = "fixtures built by hand, and bit-for-bit comparisons that are the point"
)]
use std::collections::BTreeMap;

use ashlar::fracture::{
    ElementFracture, FractureCell, Shard, cells, shard_geometry, site_spacing, volume_and_centroid,
};
use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, ConvexSolid, Element, ElementMesh, FaceSource,
    Fracture, Geometry, Instance, Part, Pose, Shape, Side, TriangleMesh, ZoneId,
};
use glam::DVec3;

const WALL: [DVec3; 2] = [DVec3::ZERO, DVec3::new(3.0, 1.2, 0.5)];
const CRATE: [DVec3; 2] = [DVec3::ZERO, DVec3::new(0.9, 0.9, 0.9)];

fn bits(cells: &[FractureCell]) -> Vec<u64> {
    cells
        .iter()
        .flat_map(|cell| {
            cell.site.to_array().into_iter().chain(
                cell.planes
                    .iter()
                    .flat_map(|plane| plane.normal.to_array().into_iter().chain([plane.offset])),
            )
        })
        .map(f64::to_bits)
        .collect()
}

#[test]
fn fracture_cells_are_deterministic() {
    let fracture = Fracture::new(23, 12, "rubble_core");
    let first = cells(WALL, &fracture);
    let second = cells(WALL, &fracture);
    assert_eq!(first.len(), 12);
    assert!(first.iter().all(|cell| !cell.planes.is_empty()));
    assert_eq!(bits(&first), bits(&second));
    let other = cells(WALL, &Fracture::new(24, 12, "rubble_core"));
    for (a, b) in first.iter().zip(&other) {
        assert_ne!(a.site, b.site);
    }
}

#[test]
fn fracture_cells_partition_their_bounds() {
    let cells = cells(WALL, &Fracture::new(23, 12, "rubble_core"));
    let size = WALL[1] - WALL[0];
    let (mut tested, mut skipped) = (0, 0);
    // 20 by 10 by 10 points, at the centres of a lattice over the box.
    for i in 0..20 {
        for j in 0..10 {
            for k in 0..10 {
                let point = WALL[0]
                    + size
                        * DVec3::new(
                            (f64::from(i) + 0.5) / 20.0,
                            (f64::from(j) + 0.5) / 10.0,
                            (f64::from(k) + 0.5) / 10.0,
                        );
                let on_a_plane = cells.iter().any(|cell| {
                    cell.planes
                        .iter()
                        .any(|plane| plane.distance(point).abs() < 1e-9)
                });
                if on_a_plane {
                    skipped += 1;
                    continue;
                }
                let inside = cells.iter().filter(|cell| cell.contains(point)).count();
                assert_eq!(inside, 1, "{point} is in {inside} cells");
                tested += 1;
            }
        }
    }
    assert_eq!(tested + skipped, 2000);
    assert!(tested > 1990, "only {tested} points tested");
}

#[test]
fn sites_keep_their_spacing() {
    for (bounds, fracture) in [
        (CRATE, Fracture::new(11, 8, "splinters")),
        (CRATE, Fracture::new(5, 8, "splinters")),
        (WALL, Fracture::new(23, 12, "rubble_core")),
        (WALL, Fracture::new(2, 12, "rubble_core")),
    ] {
        let spacing = site_spacing(bounds, &fracture);
        let volume = (bounds[1] - bounds[0]).element_product();
        assert!(
            (spacing - 0.6 * (volume / f64::from(fracture.cells)).cbrt()).abs() < 1e-12,
            "{spacing}"
        );
        let cells = cells(bounds, &fracture);
        assert_eq!(cells.len(), fracture.cells as usize);
        let extent = bounds[1] - bounds[0];
        for (index, cell) in cells.iter().enumerate() {
            // Inside the bounds shrunk by a tenth on every side.
            assert!(
                cell.site.cmpge(bounds[0] + extent * 0.1 - 1e-12).all()
                    && cell.site.cmple(bounds[1] - extent * 0.1 + 1e-12).all(),
                "{}",
                cell.site
            );
            for other in &cells[..index] {
                let apart = cell.site.distance(other.site);
                assert!(
                    apart >= spacing,
                    "{apart} under {spacing} with seed {}",
                    fracture.seed
                );
            }
        }
    }
}

#[test]
fn a_shard_is_its_element_less_the_outside_of_its_cell() {
    let window = Geometry::cuboid([0.6, 0.4, 0.7])
        .placed(Pose::at([1.2, 0.4, -0.1]))
        .cut_material("reveal")
        .portal("loop");
    let geometry = Geometry::cuboid([3.0, 1.2, 0.5]).subtract(window.clone());
    let cells = cells(WALL, &Fracture::new(23, 12, "rubble_core"));
    for cell in &cells {
        let shard = shard_geometry(&geometry, WALL, cell, "rubble_core");
        shard.check().unwrap();
        let Shape::Difference { solid, cutters } = &shard.shape else {
            panic!("not a difference: {:?}", shard.shape);
        };
        assert_eq!(**solid, geometry);
        assert_eq!(cutters.len(), cell.planes.len());
        let roots = shard.cutters();
        assert_eq!(roots.len(), cell.planes.len() + 1);
        assert_eq!(*roots[0], window, "the element's own cutter keeps index 0");
        let d = (WALL[1] - WALL[0]).length() + 1.0;
        for (cutter, plane) in roots[1..].iter().zip(&cell.planes) {
            assert_eq!(cutter.cut_slot.as_deref(), Some("rubble_core"));
            assert!(cutter.portal.is_none());
            assert!(matches!(
                cutter.shape,
                Shape::Cuboid { size } if size == [4.0 * d, 4.0 * d, 2.0 * d]
            ));
            // Its z = 0 face lies on the plane and it runs outward along the
            // normal, centred on the plane's point nearest the site.
            let pose = cutter.pose;
            let at = |x: f64, y: f64, z: f64| pose.transform_point(DVec3::new(x, y, z));
            for corner in [
                at(0.0, 0.0, 0.0),
                at(4.0 * d, 0.0, 0.0),
                at(0.0, 4.0 * d, 0.0),
            ] {
                assert!(plane.distance(corner).abs() < 1e-9);
            }
            assert!((plane.distance(at(0.0, 0.0, 2.0 * d)) - 2.0 * d).abs() < 1e-9);
            let foot = cell.site - plane.normal * plane.distance(cell.site);
            assert!(at(2.0 * d, 2.0 * d, 0.0).abs_diff_eq(foot, 1e-9));
            // The site is never inside a cutter.
            assert!(plane.distance(cell.site) < 0.0);
        }
    }
}

/// A closed unit cube from `min`, wound outward.
fn cube(min: DVec3) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let c = |x: f64, y: f64, z: f64| min + DVec3::new(x, y, z);
    let quads = [
        (
            [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
            DVec3::Z,
        ),
        (
            [c(1., 0., 0.), c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.)],
            -DVec3::Z,
        ),
        (
            [c(1., 0., 1.), c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.)],
            DVec3::X,
        ),
        (
            [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
            -DVec3::X,
        ),
        (
            [c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.), c(0., 1., 0.)],
            DVec3::Y,
        ),
        (
            [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
            -DVec3::Y,
        ),
    ];
    for (corners, normal) in quads {
        for face in [[0, 1, 2], [0, 2, 3]] {
            let points = face.map(|k| corners[k]);
            mesh.push_triangle(
                points,
                [normal; 3],
                points.map(|p| [p.x, p.y]),
                FaceSource::BODY,
            );
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

#[test]
fn the_volume_and_centroid_of_a_box() {
    let (volume, centroid) = volume_and_centroid(&cube(DVec3::new(1.0, 2.0, 3.0)));
    assert!((volume - 1.0).abs() < 1e-12, "{volume}");
    assert!(
        centroid.abs_diff_eq(DVec3::new(1.5, 2.5, 3.5), 1e-12),
        "{centroid}"
    );
    // Turned inside out, the volume is negative and the centroid the same.
    let mut inside_out = cube(DVec3::new(1.0, 2.0, 3.0));
    for face in inside_out.indices.chunks_mut(3) {
        face.swap(1, 2);
    }
    let (volume, centroid) = volume_and_centroid(&inside_out);
    assert!((volume + 1.0).abs() < 1e-12, "{volume}");
    assert!(
        centroid.abs_diff_eq(DVec3::new(1.5, 2.5, 3.5), 1e-12),
        "{centroid}"
    );
}

fn crate_part() -> Part {
    Part::builder("fixture:crate")
        .element(
            Element::new("body", Geometry::cuboid([0.9; 3]), "crate")
                .collision(Collision::Bounds)
                .fracture(Fracture::new(11, 8, "splinters")),
        )
        .build()
        .unwrap()
}

#[test]
fn a_fracture_slot_needs_a_binding() {
    let error = Building::builder("fixture:yard")
        .part(crate_part())
        .instance(Instance::new("crate-1", "fixture:crate"))
        .material("crate", "fixture:oak")
        .build()
        .unwrap_err();
    assert_eq!(error.path, "instances[crate-1].materials[splinters]");
    let building = Building::builder("fixture:yard")
        .part(crate_part())
        .instance(Instance::new("crate-1", "fixture:crate"))
        .material("crate", "fixture:oak")
        .material("splinters", "fixture:varnished-oak")
        .build()
        .unwrap();
    assert_eq!(
        building.material("crate-1", "splinters"),
        Some("fixture:varnished-oak")
    );
}

fn batch(slot: &str, is_cut: bool, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: "body".into(),
        material_slot: slot.into(),
        is_cut,
        side: Side::Exterior,
        zone: ZoneId::Exterior,
        mesh,
    }
}

#[test]
fn fractures_survive_the_full_file() {
    let building = Building::builder("fixture:yard")
        .part(crate_part())
        .instance(Instance::new("crate-1", "fixture:crate"))
        .instance(Instance::new("crate-2", "fixture:crate").placed(Pose::at([2.0, 0.0, 0.0])))
        .material("crate", "fixture:oak")
        .material("splinters", "fixture:varnished-oak")
        .build()
        .unwrap();
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:crate".to_owned(),
            vec![batch("crate", false, cube(DVec3::ZERO))],
        )]),
        groups: Vec::new(),
    };
    let shard = |x: f64| {
        let mesh = cube(DVec3::new(x, 0.0, 0.0));
        let (volume, centroid) = volume_and_centroid(&mesh);
        let mut cut = cube(DVec3::new(x, 0.0, 0.0));
        for source in &mut cut.sources {
            *source = FaceSource::cutter(0);
        }
        Shard {
            meshes: vec![batch("crate", false, mesh), batch("splinters", true, cut)],
            hull: ConvexSolid::from_bounds(DVec3::new(x, 0.0, 0.0), DVec3::new(x + 1.0, 1.0, 1.0)),
            centroid,
            volume,
        }
    };
    let fractures = BTreeMap::from([(
        "fixture:crate".to_owned(),
        vec![ElementFracture {
            element: "body".into(),
            shards: vec![shard(0.0), shard(-1.5), shard(4.25)],
        }],
    )]);
    let baked = BakedBuilding::new(
        building.clone(),
        vec![level.clone()],
        BTreeMap::new(),
        BTreeMap::new(),
    )
    .with_fractures(fractures.clone());
    let bytes = baked.write().unwrap();
    let back = BakedBuilding::read(&bytes).unwrap();
    assert_eq!(back.fractures, fractures);
    assert_eq!(
        back.write().unwrap(),
        bytes,
        "and writes the same bytes again"
    );

    // A building that breaks nowhere writes no fractures at all.
    let plain = BakedBuilding::new(building, vec![level], BTreeMap::new(), BTreeMap::new());
    let text = String::from_utf8_lossy(&plain.write().unwrap()).into_owned();
    assert!(!text.contains("fractures"));
    assert!(
        BakedBuilding::read(&plain.write().unwrap())
            .unwrap()
            .fractures
            .is_empty()
    );

    // Shards of an element that does not break are refused on the way out.
    let wrong = BakedBuilding::new(
        baked.building().clone(),
        baked.levels.clone(),
        BTreeMap::new(),
        BTreeMap::new(),
    )
    .with_fractures(BTreeMap::from([(
        "fixture:crate".to_owned(),
        vec![ElementFracture {
            element: "lid".into(),
            shards: vec![shard(0.0)],
        }],
    )]));
    assert!(wrong.write().is_err());
}
