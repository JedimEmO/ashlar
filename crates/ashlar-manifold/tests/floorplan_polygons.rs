//! Polygon floorplans through the kernel: every storey's merged walls close,
//! nothing in the plan shares a plane with anything else, and no corner,
//! mitred, slanted or reflex, leaves a gap a ray from inside could get out by.
//!
//! The plans have no exterior doors, so every ray from a room should end on
//! the building; their windows are glazed, and a pane stops a ray. A notch
//! inside a room lets no ray out, and a notch in the outside of a corner lets
//! none in, so each plan also names probes: a point and the spot on a wall a
//! ray from it must stop at.
#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "ray and triangle algebra in its textbook letters"
)]

use std::collections::BTreeMap;

use ashlar::glam::{DVec2, DVec3};
use ashlar::{
    Building, Cutout, DoorSpec, Floorplan, MeshedBuilding, RoomSpec, StoreyPlan, WindowSpec,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};

const CLEAR: f64 = 2.8;

fn room(id: &str, polygon: &[[f64; 2]]) -> RoomSpec {
    RoomSpec::polygon(id, polygon.iter().copied(), "plaster", "floor", "ceiling")
}

fn storey(id: &str, index: i32, rooms: Vec<RoomSpec>) -> StoreyPlan {
    let mut storey = StoreyPlan::new(id, index, f64::from(index) * 3.0, CLEAR);
    for room in rooms {
        storey = storey.room(room);
    }
    storey
}

fn plan(id: &str, storeys: Vec<StoreyPlan>) -> Building {
    let mut plan = Floorplan::new(id).wall_thicknesses(0.28, 0.14);
    for slot in [
        "facade",
        "structure",
        "trim",
        "sill",
        "reveal",
        "glass",
        "plaster",
        "floor",
        "ceiling",
    ] {
        plan = plan.material(slot, format!("test:{slot}"));
    }
    for storey in storeys {
        plan = plan.storey(storey);
    }
    plan.build()
        .unwrap_or_else(|e| panic!("{id} builds: {}: {}", e.path, e.reason))
}

/// A ray from the first point, which must first meet the building at the second.
type Probe = [DVec3; 2];

fn at(x: f64, z: f64) -> DVec3 {
    DVec3::new(x, 1.2, z)
}

fn midpoint(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0].midpoint(b[0]), a[1].midpoint(b[1])]
}

/// A 12 x 8 block with its north-east corner cut 3 m, in two rooms.
fn chamfered_corner() -> (Building, Vec<Probe>) {
    let east = [[6.0, 0.0], [12.0, 0.0], [12.0, 5.0], [9.0, 8.0], [6.0, 8.0]];
    let ground = storey(
        "g",
        0,
        vec![
            room("west", &[[0.0, 0.0], [6.0, 0.0], [6.0, 8.0], [0.0, 8.0]]),
            room("east", &east),
        ],
    )
    .door(DoorSpec::new("through", [6.0, 4.0]).size(0.9, 2.1))
    .window(WindowSpec::new("chamfer", midpoint(east[2], east[3])).dimensions(1.2, 1.4, 0.9))
    .window(WindowSpec::new("east", [12.0, 2.5]))
    .window(WindowSpec::new("south", [3.0, 0.0]));
    // Both mitred corners, at the room line where the exterior walls stand,
    // and from outside, the outer corner of the first mitre.
    let mitre = 5.0 + 0.28 * 22.5_f64.to_radians().tan();
    let probes = vec![
        [at(9.0, 4.0), at(12.0, 5.0)],
        [at(9.0, 4.0), at(9.0, 8.0)],
        [at(15.0, 8.0), at(12.28, mitre)],
    ];
    (plan("chamfered", vec![ground]), probes)
}

/// A 16 x 8 wedge whose east end leans 35 degrees, its 55 degree corner cut
/// 1.2 m, and a partition across its east half meeting the leaning end.
fn wedge() -> (Building, Vec<Probe>) {
    let lean = 35_f64.to_radians();
    let top = DVec2::new(16.0 - 8.0 * lean.tan(), 8.0);
    let up = (top - DVec2::new(16.0, 0.0)).normalize();
    let cut = DVec2::new(16.0, 0.0) + up * 1.2;
    let on_end = |z: f64| cut + (top - cut) * ((z - cut.y) / (top.y - cut.y));
    let meet = on_end(4.0).to_array();
    let south = [[6.0, 0.0], [14.8, 0.0], cut.to_array(), meet, [6.0, 4.0]];
    let north = [[6.0, 4.0], meet, top.to_array(), [6.0, 8.0]];
    let ground = storey(
        "g",
        0,
        vec![
            room("west", &[[0.0, 0.0], [6.0, 0.0], [6.0, 8.0], [0.0, 8.0]]),
            room("south", &south),
            room("north", &north),
        ],
    )
    .door(DoorSpec::new("west-south", [6.0, 2.0]).size(0.9, 2.1))
    .door(DoorSpec::new("west-north", [6.0, 6.0]).size(0.9, 2.1))
    .door(DoorSpec::new("south-north", [9.0, 4.0]).size(0.9, 2.1))
    .window(WindowSpec::new("end", midpoint(south[2], south[3])).dimensions(1.2, 1.4, 0.9))
    .window(WindowSpec::new("top", [9.0, 8.0]));
    // Where the partition's faces meet the leaning end. On the south side the
    // partition's square end would leave a wedge open between it and the
    // wall, so one ray is aimed up into where that wedge would be.
    let face = on_end(4.0 - 0.07);
    let wedge = DVec2::new(meet[0].midpoint(face.x), 3.93);
    let probes = vec![
        [
            at(face.x, face.y) + DVec3::new(-0.5, 0.0, -2.0),
            at(face.x, face.y),
        ],
        [at(14.0, 1.0), at(wedge.x, wedge.y)],
        [at(10.0, 6.0), {
            let p = on_end(4.0 + 0.07);
            at(p.x, p.y)
        }],
        [at(11.0, 2.0), at(cut.x, cut.y)],
    ];
    (plan("wedge", vec![ground]), probes)
}

/// An L-shaped building: an L room round a small corner room, and a room
/// across the foot of the L's upright.
fn ell() -> (Building, Vec<Probe>) {
    let ell = [
        [3.0, 0.0],
        [12.0, 0.0],
        [12.0, 5.0],
        [5.0, 5.0],
        [5.0, 8.0],
        [0.0, 8.0],
        [0.0, 3.0],
        [3.0, 3.0],
    ];
    let ground = storey(
        "g",
        0,
        vec![
            room("corner", &[[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]]),
            room("ell", &ell),
            room("end", &[[0.0, 8.0], [5.0, 8.0], [5.0, 12.0], [0.0, 12.0]]),
        ],
    )
    .door(DoorSpec::new("corner-door", [1.5, 3.0]).size(0.9, 2.1))
    .door(DoorSpec::new("end-door", [2.5, 8.0]).size(0.9, 2.1))
    .window(WindowSpec::new("inner", [8.5, 5.0]))
    .window(WindowSpec::new("riser", [5.0, 10.0]));
    // The outside of the corner the two partitions round `corner` turn.
    let probes = vec![[at(4.0, 4.0), at(3.07, 3.07)], [at(8.0, 2.5), at(5.0, 5.0)]];
    (plan("ell", vec![ground]), probes)
}

/// Two storeys of a rectangle and a pentagon, a stair well through the
/// upper rectangle.
fn two_storey_pentagon() -> (Building, Vec<Probe>) {
    let rooms = |s: &str| {
        vec![
            room(
                &format!("{s}-rect"),
                &[[0.0, 0.0], [4.0, 0.0], [4.0, 6.0], [0.0, 6.0]],
            ),
            room(
                &format!("{s}-pent"),
                &[[4.0, 0.0], [10.0, 0.0], [10.0, 4.0], [8.0, 6.0], [4.0, 6.0]],
            ),
        ]
    };
    let ground = storey("g", 0, rooms("g"))
        .door(DoorSpec::new("g-through", [4.0, 3.0]).size(0.9, 2.1))
        .window(WindowSpec::new("g-slant", [9.0, 5.0]).dimensions(1.0, 1.3, 0.9));
    let upper = storey("u", 1, rooms("u"))
        .door(DoorSpec::new("u-through", [4.0, 3.0]).size(0.9, 2.1))
        .window(WindowSpec::new("u-slant", [9.0, 5.0]).dimensions(1.0, 1.3, 0.9))
        .cutout(Cutout::rect("well", [1.0, 1.0], [2.0, 3.0]));
    let up = DVec3::Y * 3.0;
    let probes = vec![
        [at(7.0, 3.0), at(10.0, 4.0)],
        [at(7.0, 3.0), at(8.0, 6.0)],
        [at(7.0, 3.0) + up, at(8.0, 6.0) + up],
    ];
    (plan("pentagons", vec![ground, upper]), probes)
}

/// Four trapezoid rooms round a 10 x 8 court in a 20 x 16 block.
fn courtyard() -> (Building, Vec<Probe>) {
    let south = [[0.0, 0.0], [20.0, 0.0], [15.0, 4.0], [5.0, 4.0]];
    let east = [[20.0, 0.0], [20.0, 16.0], [15.0, 12.0], [15.0, 4.0]];
    let north = [[20.0, 16.0], [0.0, 16.0], [5.0, 12.0], [15.0, 12.0]];
    let west = [[0.0, 16.0], [0.0, 0.0], [5.0, 4.0], [5.0, 12.0]];
    let ground = storey(
        "g",
        0,
        vec![
            room("south", &south),
            room("east", &east),
            room("north", &north),
            room("west", &west),
        ],
    )
    .door(DoorSpec::new("se", midpoint(south[1], south[2])).size(0.9, 2.1))
    .door(DoorSpec::new("ne", midpoint(east[1], east[2])).size(0.9, 2.1))
    .door(DoorSpec::new("nw", midpoint(north[1], north[2])).size(0.9, 2.1))
    .window(WindowSpec::new("court-s", [10.0, 4.0]))
    .window(WindowSpec::new("court-e", [15.0, 8.0]))
    .window(WindowSpec::new("street", [10.0, 0.0]));
    // The south room's two acute corners, where a slanted partition's face
    // meets the street wall, and a corner on the court.
    let slant = (4.0_f64).atan2(5.0);
    let probes = vec![
        [at(10.0, 2.0), at(0.07 / slant.sin(), 0.0)],
        [at(10.0, 2.0), at(20.0 - 0.07 / slant.sin(), 0.0)],
        [at(10.0, 2.0), at(5.0 + 0.07 / slant.sin(), 4.0)],
    ];
    (plan("courtyard", vec![ground]), probes)
}

/// Every triangle of the meshed building, in the building frame.
fn all_triangles(meshed: &MeshedBuilding) -> Vec<[DVec3; 3]> {
    meshed
        .pieces()
        .flat_map(|piece| {
            let pose = piece.pose;
            piece
                .mesh
                .triangles()
                .map(move |t| t.map(|p| pose.transform_point(p)))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Directed edges of a group's surface, over all its batches, with no
/// reverse partner; vertices matched on a micrometre grid.
fn open_edges(meshed: &MeshedBuilding, group: &str) -> usize {
    let key = |p: DVec3| {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "metres on a micrometre grid"
        )]
        let q = |v: f64| (v * 1e6).round() as i64;
        [q(p.x), q(p.y), q(p.z)]
    };
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for g in meshed.groups.iter().filter(|g| g.id == group) {
        for batch in &g.batches {
            for [a, b, c] in batch.mesh.triangles() {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let (u, v) = (key(u), key(v));
                    if u == v {
                        continue;
                    }
                    *edges.entry((u, v)).or_default() += 1;
                    *edges.entry((v, u)).or_default() -= 1;
                }
            }
        }
    }
    edges.values().filter(|&&n| n != 0).count()
}

/// Distance along `dir` from `from` to the nearest triangle, if any.
fn ray_hit(triangles: &[[DVec3; 3]], from: DVec3, dir: DVec3) -> Option<f64> {
    triangles
        .iter()
        .filter_map(|&[a, b, c]| {
            let (e1, e2) = (b - a, c - a);
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-12 {
                return None;
            }
            let s = from - a;
            let u = s.dot(p) / det;
            let q = s.cross(e1);
            let v = dir.dot(q) / det;
            let t = e2.dot(q) / det;
            (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && t > 1e-9).then_some(t)
        })
        .min_by(f64::total_cmp)
}

/// A point well inside a room: the centroid of the largest triangle a fan
/// from the outline's convex pieces gives, found by a fine grid instead.
fn inside_point(outline: &[[f64; 2]]) -> DVec2 {
    let ring: Vec<DVec2> = outline.iter().copied().map(DVec2::from_array).collect();
    let (lo, hi) = ring.iter().fold((DVec2::MAX, DVec2::MIN), |(lo, hi), &p| {
        (lo.min(p), hi.max(p))
    });
    let edge_distance = |p: DVec2| {
        (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                p.distance(a + (b - a) * t)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let inside = |p: DVec2| {
        let mut crossings = false;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
                crossings = !crossings;
            }
        }
        crossings
    };
    let mut best = (f64::NEG_INFINITY, lo);
    for i in 1..40 {
        for j in 1..40 {
            let p = lo + (hi - lo) * DVec2::new(f64::from(i) / 40.0, f64::from(j) / 40.0);
            if inside(p) {
                let d = edge_distance(p);
                if d > best.0 {
                    best = (d, p);
                }
            }
        }
    }
    best.1
}

#[test]
fn every_polygon_plan_closes_and_fights_nothing() {
    let mesher = ManifoldMesher::default();
    for (name, (building, probes)) in [
        ("chamfered corner", chamfered_corner()),
        ("wedge", wedge()),
        ("ell", ell()),
        ("two-storey pentagon", two_storey_pentagon()),
        ("courtyard", courtyard()),
    ] {
        let meshed =
            mesh_building(&building, &mesher).unwrap_or_else(|e| panic!("{name} meshes: {e}"));

        for group in &meshed.groups {
            assert_ne!(
                group.batches.len(),
                0,
                "{name}: group {} is drawn",
                group.id
            );
            let open = open_edges(&meshed, &group.id);
            assert_eq!(open, 0, "{name}: group {} has {open} open edges", group.id);
        }

        let fights = meshed.coplanar_overlaps();
        for overlap in &fights {
            println!(
                "{name}: {} ({}) / {} ({}): {:.5} m^2 at {:?} facing {:?}, covered {}",
                overlap.first,
                overlap.first_binding.material,
                overlap.second,
                overlap.second_binding.material,
                overlap.area,
                overlap.point,
                overlap.normal,
                overlap.covered
            );
        }
        assert!(fights.is_empty(), "{name}: {} coplanar pairs", fights.len());

        // From inside every room, toward 64 points of the compass and toward
        // each of its corners: something stops the ray before it is past the
        // building.
        let triangles = all_triangles(&meshed);
        let [lo, hi] = meshed
            .groups
            .iter()
            .filter_map(|g| g.bounds)
            .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])
            .expect("bounds");
        let reach = (hi - lo).length();
        for [from, to] in probes {
            let hit = ray_hit(&triangles, from, (to - from).normalize());
            let want = from.distance(to);
            assert!(
                hit.is_some_and(|t| (t - want).abs() < 1e-6),
                "{name}: a ray from {from} stops at {hit:?}, not at the corner {to} {want} away"
            );
        }
        for room in building.rooms() {
            let outline: Vec<[f64; 2]> = if room.outline.is_empty() {
                vec![
                    [0.0, 0.0],
                    [room.size[0], 0.0],
                    [room.size[0], room.size[2]],
                    [0.0, room.size[2]],
                ]
            } else {
                room.outline.clone()
            };
            let local = inside_point(&outline);
            let origin = room.pose.transform_point(DVec3::new(local.x, 1.2, local.y));
            let mut directions: Vec<DVec3> = (0..64)
                .map(|k| {
                    let a = f64::from(k) * std::f64::consts::TAU / 64.0;
                    DVec3::new(a.cos(), 0.0, a.sin())
                })
                .collect();
            directions.extend(outline.iter().map(|&[x, z]| {
                let corner = room.pose.transform_point(DVec3::new(x, 1.2, z));
                (corner - origin).normalize()
            }));
            for dir in directions {
                let hit = ray_hit(&triangles, origin, dir);
                assert!(
                    hit.is_some_and(|t| t < reach),
                    "{name}: a ray from {origin} in room {} toward {dir} gets out",
                    room.id
                );
            }
        }
    }
}
