//! Footprint roofs through the kernel: every element of every roof over every footprint family
//! meshes closed and nothing in it fights for depth, unfiltered; the tile courses run up every
//! slope and meet at the hips; the decks are thick across the slope; a gable stands on its wall
//! line.

use std::collections::BTreeMap;

use ashlar::footprint::Footprint;
use ashlar::roof::FootprintRoof;
use ashlar::{Building, Instance, MeshedBuilding, Part, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use glam::{DVec2, DVec3};

fn plan(points: &[[f64; 2]]) -> Footprint {
    Footprint::new(points.iter().copied()).expect("a valid footprint")
}

/// Every footprint family a roof meets, by name.
fn footprints() -> Vec<(&'static str, Footprint)> {
    let wedge = plan(&[
        [0.0, 0.0],
        [18.0, 0.0],
        [18.0 - 10.0 * 35_f64.to_radians().tan(), 10.0],
        [0.0, 10.0],
    ])
    .chamfered(60_f64.to_radians(), 1.2)
    .expect("a chamfered wedge");
    let court = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .expect("a courtyard");
    vec![
        (
            "rectangle",
            plan(&[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]]),
        ),
        (
            "near-square",
            plan(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.1], [0.0, 10.1]]),
        ),
        (
            "l",
            plan(&[
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 4.0],
                [4.0, 4.0],
                [4.0, 10.0],
                [0.0, 10.0],
            ]),
        ),
        ("t", t_plan()),
        (
            "u",
            plan(&[
                [0.0, 0.0],
                [12.0, 0.0],
                [12.0, 10.0],
                [8.0, 10.0],
                [8.0, 4.0],
                [4.0, 4.0],
                [4.0, 10.0],
                [0.0, 10.0],
            ]),
        ),
        (
            "plus",
            plan(&[
                [4.0, 0.0],
                [8.0, 0.0],
                [8.0, 4.0],
                [12.0, 4.0],
                [12.0, 8.0],
                [8.0, 8.0],
                [8.0, 12.0],
                [4.0, 12.0],
                [4.0, 8.0],
                [0.0, 8.0],
                [0.0, 4.0],
                [4.0, 4.0],
            ]),
        ),
        (
            "chamfered-corner",
            plan(&[
                [0.0, 0.0],
                [13.0, 0.0],
                [16.0, 3.0],
                [16.0, 10.0],
                [0.0, 10.0],
            ]),
        ),
        ("wedge", wedge),
        ("courtyard", court),
    ]
}

/// A 14 x 6 bar with a 4 m stem standing 6 m off its back.
fn t_plan() -> Footprint {
    plan(&[
        [0.0, 0.0],
        [14.0, 0.0],
        [14.0, 6.0],
        [9.0, 6.0],
        [9.0, 12.0],
        [5.0, 12.0],
        [5.0, 6.0],
        [0.0, 6.0],
    ])
}

const PITCH: f64 = 40.0;

/// Every roof the test builds: each footprint hipped and as a mansard, the rectangle and the T
/// gable-ended, and the seeded wedges hipped.
fn roofs() -> Vec<(String, Part)> {
    let pitch = PITCH.to_radians();
    let mut out = Vec::new();
    for (name, footprint) in footprints() {
        let id = format!("fixture:{name}-hip");
        let hip = FootprintRoof::hip(&id, footprint.clone(), pitch).build();
        out.push((id, hip.unwrap_or_else(|e| panic!("{name} hip: {e:?}"))));
        let id = format!("fixture:{name}-mansard");
        let mansard = FootprintRoof::mansard(
            &id,
            footprint,
            65_f64.to_radians(),
            1.2,
            20_f64.to_radians(),
        )
        .build();
        out.push((
            id,
            mansard.unwrap_or_else(|e| panic!("{name} mansard: {e:?}")),
        ));
    }
    let gabled = [
        ("rectangle", footprints()[0].1.clone(), vec![1, 3]),
        ("t", t_plan(), vec![1, 4, 7]),
    ];
    for (name, footprint, ends) in gabled {
        let id = format!("fixture:{name}-gable");
        let roof = ends
            .iter()
            .fold(FootprintRoof::hip(&id, footprint, pitch), |roof, &e| {
                roof.gable(e)
            });
        out.push((
            id,
            roof.build()
                .unwrap_or_else(|e| panic!("{name} gable: {e:?}")),
        ));
    }
    for (name, footprint, pitch) in seeded_wedges() {
        let id = format!("fixture:{name}-hip");
        let roof = FootprintRoof::hip(&id, footprint, pitch).build();
        out.push((id, roof.unwrap_or_else(|e| panic!("{name} hip: {e:?}"))));
    }
    out
}

/// Two hipped wedges from `layout::seeded_spec`, in the building's frame and at their own
/// pitch, where a hip leaves its inner node square in 3D to the fold it meets there. Seed 743's
/// two folds meet at one node; seed 5603's meet at two nodes 1.4 mm apart.
fn seeded_wedges() -> Vec<(&'static str, Footprint, f64)> {
    vec![
        (
            "wedge-743",
            plan(&[
                [0.0, 13.350_000_000_000_001],
                [0.0, 0.0],
                [11.55, 6.286_034_713_684_579],
                [11.55, 13.350_000_000_000_001],
            ]),
            0.695_539_130_314_325_1,
        ),
        (
            "wedge-5603",
            plan(&[
                [0.0, 16.749_999_999_999_996],
                [0.0, 6.324_890_447_544_778],
                [12.850_000_000_000_001, 0.0],
                [12.850_000_000_000_001, 16.749_999_999_999_996],
            ]),
            0.658_307_147_829_744_2,
        ),
    ]
}

fn mesh(part: Part) -> MeshedBuilding {
    let id = part.id.clone();
    let building = Building::builder("fixture:roof-alone")
        .part(part)
        .material("roof", "fixture:pantiles")
        .material("facade", "fixture:render")
        .material("trim", "fixture:timber")
        .instance(Instance::new("roof", &id))
        .build()
        .expect("a building");
    mesh_building(&building, &ManifoldMesher::default()).expect("meshes")
}

/// Every undirected edge of an unwelded mesh appears exactly twice, in opposite directions,
/// once its end points are quantised to micrometres.
fn closed(mesh: &TriangleMesh) -> bool {
    let mut mesh = mesh.clone();
    mesh.unweld();
    let key = |p: DVec3| {
        #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
        let q = |v: f64| (v * 1e6).round() as i64;
        [q(p.x), q(p.y), q(p.z)]
    };
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for corners in mesh.corners() {
        let points = corners.map(|index| key(mesh.positions[index]));
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (from, to) = (points[a], points[b]);
            if from == to {
                continue;
            }
            if from < to {
                *edges.entry((from, to)).or_default() += 1;
            } else {
                *edges.entry((to, from)).or_default() -= 1;
            }
        }
    }
    edges.values().all(|count| *count == 0)
}

#[test]
fn every_roof_closes_and_fights_nothing() {
    let mut faults = Vec::new();
    for (id, part) in roofs() {
        let meshed = mesh(part);
        for element in &meshed.parts[&id] {
            if !closed(&element.mesh) {
                faults.push(format!("{id}: {} is open", element.id));
            }
        }
        for overlap in meshed.coplanar_overlaps() {
            faults.push(format!(
                "{id}: {} and {} share {:.5} m² at {:.3?}",
                overlap.first, overlap.second, overlap.area, overlap.point
            ));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// The gradient of V over one triangle, in its plane.
fn v_gradient(p: [DVec3; 3], uv: [[f64; 2]; 3]) -> DVec3 {
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let (dv1, dv2) = (uv[1][1] - uv[0][1], uv[2][1] - uv[0][1]);
    let (g11, g12, g22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
    let det = g11 * g22 - g12 * g12;
    let alpha = (dv1 * g22 - dv2 * g12) / det;
    let beta = (dv2 * g11 - dv1 * g12) / det;
    e1 * alpha + e2 * beta
}

/// Each triangle of a mesh, with its points, UVs and unit normal.
fn triangles(mesh: &TriangleMesh) -> Vec<([DVec3; 3], [[f64; 2]; 3], DVec3)> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|face| {
            let [a, b, c] = face.map(|i| i as usize);
            let p = [a, b, c].map(|i| mesh.positions[i]);
            let uv = [a, b, c].map(|i| mesh.uvs[i]);
            let normal = (p[1] - p[0]).cross(p[2] - p[0]).try_normalize()?;
            Some((p, uv, normal))
        })
        .collect()
}

#[test]
fn courses_run_up_every_slope() {
    let mut worst = 0.0_f64;
    let mut read = 0;
    for (id, part) in roofs() {
        let meshed = mesh(part);
        for element in meshed.parts[&id]
            .iter()
            .filter(|e| e.id.starts_with("slab_"))
        {
            for (p, uv, normal) in triangles(&element.mesh) {
                // The slab's top: up-facing and not near flat, where `Slope` gives way.
                if normal.y < 0.3 || normal.y > 0.999 {
                    continue;
                }
                let gradient = v_gradient(p, uv);
                let fall = (DVec3::Y - normal * normal.y).normalize();
                let level = DVec3::Y.cross(normal).normalize();
                let miss = (gradient.dot(fall) - 1.0)
                    .abs()
                    .max(gradient.dot(level).abs());
                assert!(miss < 1e-6, "{id} {}: off by {miss}", element.id);
                worst = worst.max(miss);
                read += 1;
            }
        }
    }
    assert!(read > 500, "{read} sloped triangles read");
    assert!(worst < 1e-6);
}

/// The roof of the 10 x 6 rectangle, its faces' planes and its hips' lines, worked by hand.
struct Rectangle {
    pitch: f64,
    deck: f64,
    overhang: f64,
}

impl Rectangle {
    const DEFAULT: Self = Self {
        pitch: PITCH * std::f64::consts::PI / 180.0,
        deck: 0.16,
        overhang: 0.35,
    };

    /// The upward normal of the face whose eave faces `outward` (horizontal, unit).
    fn normal(&self, outward: DVec2) -> DVec3 {
        let (s, c) = self.pitch.sin_cos();
        DVec3::new(s * outward.x, c, s * outward.y)
    }

    /// A point on the hip's line, in plan at `p`, on the faces' common height.
    fn lifted(&self, p: DVec2, depth: f64) -> DVec3 {
        DVec3::new(p.x, depth * self.pitch.tan(), p.y)
    }
}

#[test]
fn courses_meet_at_the_hips() {
    let r = Rectangle::DEFAULT;
    let footprint = footprints()[0].1.clone();
    let part = FootprintRoof::hip("fixture:hips", footprint, r.pitch)
        .build()
        .expect("a hip roof");
    let meshed = mesh(part);
    let slabs = &meshed.parts["fixture:hips"];
    let top = |id: &str, normal: DVec3| {
        let element = slabs.iter().find(|e| e.id == id).expect("a slab");
        triangles(&element.mesh)
            .into_iter()
            .find(|t| t.2.dot(normal) > 1.0 - 1e-9)
            .expect("a top triangle")
    };
    // V on a triangle's plane, carried to any point of that plane.
    let v_at = |t: &([DVec3; 3], [[f64; 2]; 3], DVec3), q: DVec3| {
        t.1[0][1] + v_gradient(t.0, t.1).dot(q - t.0[0])
    };
    // Each hip: its eave corner and ridge end in plan, at their depths, and the two faces it
    // parts, by slab id and by the way their eaves face.
    let oh = r.overhang;
    let hips = [
        (
            [-oh, -oh],
            [3.0, 3.0],
            ("slab_0_3_0_0", [-1.0, 0.0]),
            ("slab_0_0_0_0", [0.0, -1.0]),
        ),
        (
            [10.0 + oh, -oh],
            [7.0, 3.0],
            ("slab_0_0_0_0", [0.0, -1.0]),
            ("slab_0_1_0_0", [1.0, 0.0]),
        ),
        (
            [10.0 + oh, 6.0 + oh],
            [7.0, 3.0],
            ("slab_0_1_0_0", [1.0, 0.0]),
            ("slab_0_2_0_0", [0.0, 1.0]),
        ),
        (
            [-oh, 6.0 + oh],
            [3.0, 3.0],
            ("slab_0_2_0_0", [0.0, 1.0]),
            ("slab_0_3_0_0", [-1.0, 0.0]),
        ),
    ];
    let mut read = 0;
    for (from, to, (a, out_a), (b, out_b)) in hips {
        let (na, nb) = (r.normal(DVec2::from(out_a)), r.normal(DVec2::from(out_b)));
        let (ta, tb) = (top(a, na), top(b, nb));
        // Where the two slabs' top surfaces meet: the hip line lifted along the normals'
        // bisector until it is one deck from each plane.
        let half = na.angle_between(nb) * 0.5;
        let lift = (na + nb).normalize() * (r.deck / half.cos());
        for s in [0.0, 0.3, 0.7, 1.0] {
            let plan = DVec2::from(from).lerp(DVec2::from(to), s);
            let depth = -oh + (3.0 + oh) * s;
            let q = r.lifted(plan, depth) + lift;
            let (va, vb) = (v_at(&ta, q), v_at(&tb, q));
            assert!(
                (va - vb).abs() < 1e-6,
                "{a} and {b} differ by {} at {q:?}",
                va - vb
            );
            read += 1;
        }
    }
    assert_eq!(read, 16);
}

#[test]
fn the_deck_is_thick_across_the_slope() {
    let mut read = 0;
    for (id, part) in roofs() {
        let deck = 0.16;
        let meshed = mesh(part);
        for element in meshed.parts[&id]
            .iter()
            .filter(|e| e.id.starts_with("slab_"))
        {
            let faces = triangles(&element.mesh);
            // The face's plane: the normal of its largest up-facing triangle.
            let area = |t: &([DVec3; 3], [[f64; 2]; 3], DVec3)| {
                (t.0[1] - t.0[0]).cross(t.0[2] - t.0[0]).length()
            };
            let up = faces
                .iter()
                .filter(|t| t.2.y > 0.2)
                .max_by(|a, b| area(a).total_cmp(&area(b)))
                .expect("a top");
            let n = up.2;
            let tops: Vec<f64> = faces
                .iter()
                .filter(|t| t.2.dot(n) > 1.0 - 1e-9)
                .flat_map(|t| t.0.map(|p| p.dot(n)))
                .collect();
            let bottoms: Vec<f64> = faces
                .iter()
                .filter(|t| t.2.dot(n) < -1.0 + 1e-9)
                .flat_map(|t| t.0.map(|p| p.dot(n)))
                .collect();
            assert!(!bottoms.is_empty(), "{id} {} has no underside", element.id);
            for (top, bottom) in tops.iter().zip(bottoms.iter().cycle()) {
                assert!(
                    (top - bottom - deck).abs() < 1e-6,
                    "{id} {}: {} across the slope",
                    element.id,
                    top - bottom
                );
            }
            read += 1;
        }
    }
    assert!(read > 100, "{read} slabs read");
}

fn bounds(mesh: &TriangleMesh) -> [DVec3; 2] {
    mesh.positions.iter().fold(
        [DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)],
        |[lo, hi], p| [lo.min(*p), hi.max(*p)],
    )
}

#[test]
fn a_gable_end_stands_on_the_wall_line() {
    let r = Rectangle::DEFAULT;
    let footprint = footprints()[0].1.clone();
    let part = FootprintRoof::hip("fixture:gables", footprint, r.pitch)
        .gable(1)
        .gable(3)
        .build()
        .expect("a gable-ended roof");
    let meshed = mesh(part);
    let elements = &meshed.parts["fixture:gables"];
    let element = |id: &str| {
        &elements
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
            .mesh
    };
    let apex = 3.0 * r.pitch.tan();
    // Edge 1 is the end at x = 10, edge 3 the end at x = 0.
    let [lo, hi] = bounds(element("gable_1"));
    assert!((hi.x - 10.0).abs() < 1e-9 && (lo.x - (10.0 - 0.28)).abs() < 1e-9);
    assert!((hi.y - apex).abs() < 1e-9 && lo.y.abs() < 1e-9);
    let [lo, hi] = bounds(element("gable_3"));
    assert!(lo.x.abs() < 1e-9 && (hi.x - 0.28).abs() < 1e-9);
    assert!((hi.y - apex).abs() < 1e-9);
    // The ridge cap runs from rake to rake: the whole 10 m, the overhang at either end, and
    // 16 mm on into the middle of each barge board, so its end is in no slab's plane.
    let ridge = elements
        .iter()
        .filter(|e| e.id.starts_with("cap_"))
        .map(|e| bounds(&e.mesh))
        .find(|[lo, hi]| (hi.z - lo.z) < 1.0)
        .expect("a cap along the ridge");
    let length = ridge[1].x - ridge[0].x;
    assert!(
        (length - (10.0 + 2.0 * r.overhang + 2.0 * 0.016)).abs() < 1e-9,
        "{length}"
    );
    // No hip cap is left at a gabled end.
    let caps = elements.iter().filter(|e| e.id.starts_with("cap_")).count();
    assert_eq!(caps, 1);
}
