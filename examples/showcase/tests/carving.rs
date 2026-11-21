//! The keep's gargoyles: a sculpted field meshed into a closed solid, bored
//! by its spout, fused into the parapet by the roof's merge group, and kept
//! closed down the level-of-detail ladder.
#![allow(
    clippy::cast_possible_truncation,
    reason = "test fixtures: quantised micrometres"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar::{GeometryMesher, LodPolicy, MeshedBuilding, Side, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};
use ashlar_showcase::{carving, keep};
use glam::DVec3;

/// The instances `keep::carved` adds to the keep.
const GARGOYLES: [&str; 2] = ["gargoyle_front", "gargoyle_back"];

/// Positions welded at 1e-5 m: each triangle's corners as weld indices, with
/// the welded positions.
fn welded<'a>(triangles: impl Iterator<Item = [DVec3; 3]> + 'a) -> (Vec<DVec3>, Vec<[usize; 3]>) {
    let mut seen: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let mut positions = Vec::new();
    let mut weld = |p: DVec3| {
        let key = [
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        ];
        *seen.entry(key).or_insert_with(|| {
            positions.push(p);
            positions.len() - 1
        })
    };
    let triangles = triangles.map(|triangle| triangle.map(&mut weld)).collect();
    (positions, triangles)
}

/// A two-manifold as the kernel tests define it: positions welded at 1e-5 m,
/// no triangle collapses, and every directed edge is used once and its
/// reverse once. The kernel tests also hand the welded mesh back to the
/// kernel; this crate does not link it, so that half is theirs.
#[track_caller]
fn assert_two_manifold(mesh: &TriangleMesh, what: &str) {
    let (positions, triangles) = welded(mesh.triangles());
    assert!(!triangles.is_empty(), "{what}: no triangles");
    let mut edges: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for triangle in &triangles {
        assert!(
            triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0],
            "{what}: a triangle collapses at {:?} when welded at 1e-5 m",
            positions[triangle[0]]
        );
        for k in 0..3 {
            *edges
                .entry((triangle[k], triangle[(k + 1) % 3]))
                .or_default() += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        assert_eq!(count, 1, "{what}: edge {a}->{b} is used {count} times");
        assert_eq!(
            edges.get(&(b, a)),
            Some(&1),
            "{what}: edge {a}->{b} has no single reverse"
        );
    }
}

/// Every undirected edge of an unwelded mesh appears exactly twice, in
/// opposite directions, once its end points are quantised. The keep test's
/// helper, copied.
fn closed(mesh: &TriangleMesh) -> bool {
    let mut mesh = mesh.clone();
    mesh.unweld();
    let key = |p: DVec3| {
        let q = |v: f64| (v * 1e5).round() as i64;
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

/// Connected components of the roof group's exterior surface, every batch
/// together, positions welded at 1e-5 m. Also answers the group's operands.
fn roof_components(meshed: &MeshedBuilding) -> (usize, Vec<String>) {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let roof = meshed
        .groups
        .iter()
        .find(|group| group.id == "roof")
        .expect("the keep's roof group");
    let (positions, triangles) = welded(
        roof.batches
            .iter()
            .filter(|batch| batch.side == Side::Exterior)
            .flat_map(|batch| batch.mesh.triangles()),
    );
    let mut parent: Vec<usize> = (0..positions.len()).collect();
    for triangle in &triangles {
        for k in 1..3 {
            let a = root(&mut parent, triangle[0]);
            let b = root(&mut parent, triangle[k]);
            parent[a] = b;
        }
    }
    let used: BTreeSet<usize> = triangles.iter().flatten().copied().collect();
    let count = used
        .into_iter()
        .map(|i| root(&mut parent, i))
        .collect::<BTreeSet<_>>()
        .len();
    let operands = roof
        .operands
        .iter()
        .map(|operand| operand.instance.clone())
        .collect();
    (count, operands)
}

fn drawn(meshed: &MeshedBuilding) -> usize {
    meshed
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum()
}

#[test]
fn the_gargoyle_is_a_two_manifold_bored_by_its_spout() {
    let part = carving::gargoyle("test:gargoyle").expect("the gargoyle validates");
    assert_eq!(part.elements.len(), 1, "one element");
    let element = &part.elements[0];
    let mesh = ManifoldMesher::default()
        .mesh(&element.geometry)
        .expect("the gargoyle meshes");
    assert_two_manifold(&mesh, "gargoyle");
    assert!(
        mesh.cut_faces().any(|cut| cut),
        "the spout's bore is marked as cut faces"
    );
    let triangles = mesh.triangle_count();
    println!(
        "gargoyle: {triangles} triangles at edge {}",
        carving::GARGOYLE_EDGE
    );
    assert!(
        (3_000..=10_000).contains(&triangles),
        "{triangles} triangles"
    );
    // The bore runs out of the snout's tip: some cut face reaches past 0.7 m.
    let reach = mesh
        .triangles()
        .zip(mesh.cut_faces())
        .filter(|(_, cut)| *cut)
        .flat_map(|(triangle, _)| triangle)
        .map(|p| p.z)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(reach > 0.7, "the bore stops at z = {reach:.3}");
}

#[test]
fn each_gargoyle_is_fused_into_the_parapet() {
    let mesher = ManifoldMesher::default();
    let plain = mesh_building(&keep::building().expect("the keep builds"), &mesher)
        .expect("the keep meshes");
    let carved = mesh_building(&keep::carved().expect("the carved keep builds"), &mesher)
        .expect("the carved keep meshes");
    let (plain_count, _) = roof_components(&plain);
    let (carved_count, operands) = roof_components(&carved);
    println!("roof group components: plain {plain_count}, carved {carved_count}");
    // A gargoyle left out of the group would pass the count trivially.
    for id in GARGOYLES {
        assert!(
            operands.iter().any(|operand| operand == id),
            "{id} is not in the roof group: {operands:?}"
        );
    }
    assert_eq!(
        carved_count, plain_count,
        "a gargoyle floats free of the breastwork"
    );
}

#[test]
fn the_carved_keep_bakes_down_the_ladder_with_closed_solids() {
    let carved = keep::carved().expect("the carved keep builds");
    let mesher = ManifoldMesher::default();
    let ladder = LodPolicy::ladder();
    let baked = bake(&carved, &ladder, &mesher).expect("the carved keep bakes");
    assert_eq!(baked.levels.len(), 3);
    let drawn: Vec<usize> = (0..baked.levels.len())
        .map(|level| drawn(&baked.level(level).expect("a level")))
        .collect();
    println!("carved keep levels: {drawn:?} triangles drawn");
    // The populate pass dressed the keep: the plain keep is about 96,300 and the gargoyles add
    // about 11,600. Measured 107,914.
    assert!(drawn[0] < 112_000, "{drawn:?}");
    assert!(drawn.windows(2).all(|pair| pair[1] < pair[0]), "{drawn:?}");

    for (level, policy) in ladder.iter().enumerate() {
        let simplified = if level == 0 {
            carved.clone()
        } else {
            carved
                .simplified(policy)
                .expect("simplifies")
                .expect("the keep survives")
        };
        for part in &simplified.recipe().parts {
            for element in &part.elements {
                let mesh = mesher
                    .mesh(&element.geometry)
                    .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
                assert!(
                    closed(&mesh),
                    "level {level}: {}/{} is not closed",
                    part.id,
                    element.id
                );
            }
        }
        let in_recipe = simplified.recipe().parts.iter().any(|part| {
            part.id == "keep:gargoyle" && part.elements.iter().any(|e| e.id == "gargoyle")
        });
        let (_, operands) = roof_components(&baked.level(level).expect("a level"));
        let in_bake = GARGOYLES
            .iter()
            .all(|id| operands.iter().any(|operand| operand == id));
        let expected = level < 2;
        assert_eq!(in_recipe, expected, "level {level}: gargoyle in the recipe");
        assert_eq!(
            in_bake, expected,
            "level {level}: gargoyles in the roof group"
        );
    }
}
