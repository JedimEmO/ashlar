//! Offline fracture through the kernel: shards that fill their element, wear
//! the fracture's slot on the faces the break exposes, and cook to the same
//! bytes every time.
#![allow(
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand; a tangent generator with the signature the cook asks for"
)]
use ashlar::fracture::{ElementFracture, Shard};
use ashlar::{
    Building, Collision, CookedBuilding, Element, Fracture, Geometry, Instance, Part, Pose,
    TangentInput,
};
use ashlar_manifold::{ManifoldMesher, bake, fracture};
use glam::DVec3;

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// A 3 × 1.2 × 0.5 m stone section that breaks into twelve.
fn wall() -> Building {
    Building::builder("test:breach")
        .part(
            Part::builder("test:wall")
                .element(
                    Element::new("wall", Geometry::cuboid([3.0, 1.2, 0.5]), "stone")
                        .collision(Collision::Bounds)
                        .fracture(Fracture::new(23, 12, "rubble_core")),
                )
                .build()
                .unwrap(),
        )
        .material("stone", "test:ashlar")
        .material("rubble_core", "test:rubble")
        .instance(Instance::new("wall", "test:wall"))
        .build()
        .unwrap()
}

/// A 0.9 m crate less a 0.82 m cavity, placed twice, that breaks into eight.
fn crates() -> Building {
    Building::builder("test:yard")
        .part(
            Part::builder("test:crate")
                .element(
                    Element::new(
                        "body",
                        Geometry::cuboid([0.9; 3])
                            .subtract(Geometry::cuboid([0.82; 3]).placed(Pose::at([0.04; 3]))),
                        "crate",
                    )
                    .collision(Collision::Bounds)
                    .fracture(Fracture::new(11, 8, "splinters")),
                )
                .build()
                .unwrap(),
        )
        .material("crate", "test:oak")
        .material("splinters", "test:varnished-oak")
        .instance(Instance::new("crate-1", "test:crate"))
        .instance(Instance::new("crate-2", "test:crate").placed(Pose::at([2.0, 0.0, 0.0])))
        .build()
        .unwrap()
}

fn only(building: &Building, part: &str) -> ElementFracture {
    let mut fractures = fracture(building, &ManifoldMesher::default()).unwrap();
    assert_eq!(fractures.len(), 1, "one fracturable part");
    let mut elements = fractures.remove(part).unwrap();
    assert_eq!(elements.len(), 1, "one fracturable element");
    elements.remove(0)
}

/// Every triangle of a shard, across its batches.
fn triangles(shard: &Shard) -> Vec<[DVec3; 3]> {
    shard
        .meshes
        .iter()
        .flat_map(|batch| batch.mesh.triangles())
        .collect()
}

fn area(triangle: [DVec3; 3]) -> f64 {
    (triangle[1] - triangle[0])
        .cross(triangle[2] - triangle[0])
        .length()
        * 0.5
}

/// Directed edges with no reverse partner, vertices matched within 10 µm so
/// two batches that welded a shared corner apart by a hair still meet.
fn open_edges(triangles: &[[DVec3; 3]]) -> usize {
    let mut points: Vec<DVec3> = Vec::new();
    let mut id = |p: DVec3| {
        points
            .iter()
            .position(|q| q.distance(p) < 1e-5)
            .unwrap_or_else(|| {
                points.push(p);
                points.len() - 1
            })
    };
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for &[a, b, c] in triangles {
        let [a, b, c] = [id(a), id(b), id(c)];
        edges.extend([(a, b), (b, c), (c, a)]);
    }
    let mut open = 0;
    let mut pending = edges.clone();
    for &(u, v) in &edges {
        if let Some(at) = pending.iter().position(|&edge| edge == (v, u)) {
            pending.swap_remove(at);
        } else {
            open += 1;
        }
    }
    open
}

/// Whether `point` lies in the convex hull of `vertices`, within `eps`: on the
/// inner side of every plane through three of them that has all of them on
/// one side.
fn hull_contains(vertices: &[DVec3], point: DVec3, eps: f64) -> bool {
    let n = vertices.len();
    let mut faces = 0;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let [a, b, c] = [vertices[i], vertices[j], vertices[k]];
                let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                    continue;
                };
                let sides: Vec<f64> = vertices.iter().map(|v| normal.dot(*v - a)).collect();
                let outward = if sides.iter().all(|d| *d <= eps) {
                    normal
                } else if sides.iter().all(|d| *d >= -eps) {
                    -normal
                } else {
                    continue;
                };
                faces += 1;
                if outward.dot(point - a) > eps {
                    return false;
                }
            }
        }
    }
    faces >= 4
}

/// How many times a closed surface winds about `point`: one inside, zero
/// outside, by the solid angle of each triangle.
fn winding(triangles: &[[DVec3; 3]], point: DVec3) -> f64 {
    let mut total = 0.0;
    for &[a, b, c] in triangles {
        let [a, b, c] = [a - point, b - point, c - point];
        let [la, lb, lc] = [a.length(), b.length(), c.length()];
        let numerator = a.dot(b.cross(c));
        let denominator = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
        total += 2.0 * numerator.atan2(denominator);
    }
    total / (4.0 * std::f64::consts::PI)
}

#[test]
fn shards_fill_the_element_they_came_from() {
    let broken = only(&wall(), "test:wall");
    assert_eq!(broken.element, "wall");
    assert_eq!(broken.shards.len(), 12);
    let total: f64 = broken.shards.iter().map(|shard| shard.volume).sum();
    assert!(
        (total / 1.8 - 1.0).abs() < 0.005,
        "the shards hold {total} m³ of the wall's 1.8"
    );
    for (index, shard) in broken.shards.iter().enumerate() {
        let surface = triangles(shard);
        assert!(!surface.is_empty(), "shard {index} has faces");
        assert_eq!(open_edges(&surface), 0, "shard {index} is closed");
        assert!(
            (winding(&surface, shard.centroid) - 1.0).abs() < 1e-6,
            "shard {index} wraps its own centroid"
        );
        assert!(
            hull_contains(&shard.hull.vertices, shard.centroid, 1e-9),
            "shard {index}'s hull holds its centroid {}",
            shard.centroid
        );
        assert!(
            shard.hull.vertices.iter().all(|corner| surface
                .iter()
                .flatten()
                .any(|point| point.distance(*corner) < 1e-6)),
            "shard {index}'s hull is drawn round its own surface"
        );
    }
}

#[test]
fn the_faces_a_break_exposes_wear_the_fracture_slot() {
    let broken = only(&wall(), "test:wall");
    let mut body = 0.0;
    for (index, shard) in broken.shards.iter().enumerate() {
        assert!(
            shard
                .meshes
                .iter()
                .any(|batch| batch.material_slot == "rubble_core"
                    && batch.is_cut
                    && batch.mesh.triangle_count() > 0),
            "shard {index} has broken faces"
        );
        for batch in &shard.meshes {
            assert_eq!(batch.id, "wall", "a shard batch names its element");
            assert!(
                ["stone", "rubble_core"].contains(&batch.material_slot.as_str()),
                "slot {}",
                batch.material_slot
            );
            if batch.material_slot == "stone" {
                assert!(!batch.is_cut, "the wall's own faces are not cut");
                body += batch.mesh.triangles().map(area).sum::<f64>();
            }
        }
    }
    let outside = 2.0 * (3.0 * 1.2 + 3.0 * 0.5 + 1.2 * 0.5);
    assert!(
        (body / outside - 1.0).abs() < 0.01,
        "the shards' stone faces cover {body} m² of the wall's {outside}"
    );
}

#[test]
fn a_hollow_crate_breaks_into_shell_pieces() {
    let broken = only(&crates(), "test:crate");
    assert!(!broken.shards.is_empty() && broken.shards.len() <= 8);
    let shell = 0.9_f64.powi(3) - 0.82_f64.powi(3);
    let total: f64 = broken.shards.iter().map(|shard| shard.volume).sum();
    assert!(
        (total / shell - 1.0).abs() < 0.01,
        "the shards hold {total} m³ of the crate's {shell}"
    );
    let centre = DVec3::splat(0.45);
    for (index, shard) in broken.shards.iter().enumerate() {
        let surface = triangles(shard);
        assert_eq!(open_edges(&surface), 0, "shard {index} is closed");
        let around = winding(&surface, centre);
        assert!(
            around.abs() < 1e-6,
            "shard {index} winds {around} times about the cavity's centre"
        );
    }
}

#[test]
fn the_same_fracture_bakes_the_same_bytes() {
    let mesher = ManifoldMesher::default();
    for building in [wall(), crates()] {
        let first = bake(&building, &[], &mesher).unwrap();
        assert!(!first.fractures.is_empty(), "the bake carries the shards");
        let first = first.write_cooked(&tangents).unwrap();
        let second = bake(&building, &[], &mesher)
            .unwrap()
            .write_cooked(&tangents)
            .unwrap();
        assert!(
            first == second,
            "{} cooks the same bytes twice",
            building.recipe().id
        );
        assert_ne!(CookedBuilding::read(&first).unwrap().fractures.len(), 0);
    }
}

#[test]
fn a_fractured_element_keeps_its_static_proxy() {
    let baked = bake(&wall(), &[], &ManifoldMesher::default()).unwrap();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let colliders = cooked.colliders();
    assert!(
        colliders
            .iter()
            .any(|collider| collider.instance == "wall" && collider.element == "wall"),
        "the intact wall still collides: {colliders:?}"
    );
    let shards = &cooked.fracture_of("test:wall", "wall").unwrap().shards;
    assert_eq!(shards.len(), 12);
    for (index, shard) in shards.iter().enumerate() {
        let hull = &cooked.hulls[shard.hull as usize];
        assert!(
            hull.len() >= 4,
            "shard {index}'s hull has {} points",
            hull.len()
        );
        assert!(
            hull_contains(hull, DVec3::from_array(shard.centroid), 1e-9),
            "shard {index}'s cooked hull holds its centroid"
        );
        assert_ne!(shard.batches.len(), 0, "shard {index} is drawn");
    }
}
