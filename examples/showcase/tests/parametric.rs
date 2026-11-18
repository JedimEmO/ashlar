//! The parametric street: generated buildings on every kind of lot and a courtyard block, as one
//! recipe. Nothing in it fights for depth, every room can be walked to from the street, every
//! level of detail is closed, and it stays inside its triangle budget.
#![allow(
    clippy::cast_possible_truncation,
    reason = "positions on a micrometre grid"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar::layout::{RoomEnd, room_graph};
use ashlar::roof::RoofSpec;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::parametric::street;

#[test]
fn the_parametric_street_fights_nothing_and_reaches_every_room() {
    let street = street().expect("the street builds");
    assert_eq!(street.lots.len(), 8, "eight generated buildings");
    // The mansard and the gabled L are what they say, not hips they fell back to.
    for lot in &street.lots {
        assert!(
            lot.report.roof_fallback.is_none(),
            "{}: the roof fell back: {:?}",
            lot.name,
            lot.report.roof_fallback
        );
    }
    assert!(matches!(street.lots[6].spec.roof, RoofSpec::Mansard { .. }));
    assert!(matches!(street.lots[7].spec.roof, RoofSpec::Gable { .. }));

    let meshed =
        mesh_building(&street.building, &ManifoldMesher::default()).expect("the street meshes");
    let fights = meshed.coplanar_overlaps();
    for overlap in &fights {
        println!(
            "{} ({}) / {} ({}): {:.5} m^2 at {:.3} facing {:.3}, covered {}",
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
    assert!(fights.is_empty(), "{} coplanar pairs", fights.len());

    let graph = room_graph(&street.building, &meshed.portals(), &street.stairs)
        .unwrap_or_else(|why| panic!("the street's room graph: {why}"));
    let every: BTreeSet<String> = street
        .building
        .rooms()
        .iter()
        .map(|r| r.id.clone())
        .collect();
    let reached = graph.reachable_from_exterior();
    let missed: Vec<&String> = every.difference(&reached).collect();
    assert!(missed.is_empty(), "rooms nobody can reach: {missed:?}");
    // One street door a building, courtyard included.
    let street_doors = graph
        .links
        .iter()
        .filter(|l| l.a == RoomEnd::Exterior || l.b == RoomEnd::Exterior)
        .count();
    assert_eq!(street_doors, street.lots.len() + 1);
}

/// Every edge of a closed mesh is used once in each direction, once its vertices are matched by
/// position.
fn open_edges(mesh: &ashlar::TriangleMesh) -> usize {
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    let key = |i: usize| {
        let p = mesh.positions[i] * 1e6;
        [p.x.round() as i64, p.y.round() as i64, p.z.round() as i64]
    };
    for [a, b, c] in mesh.corners() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let (ku, kv) = (key(u), key(v));
            if ku == kv {
                continue;
            }
            *edges.entry((ku, kv)).or_insert(0) += 1;
            *edges.entry((kv, ku)).or_insert(0) -= 1;
        }
    }
    edges.values().filter(|&&n| n != 0).count()
}

#[test]
fn every_level_of_the_street_is_closed() {
    use ashlar::GeometryMesher;
    let street = street().expect("the street builds").building;
    let mesher = ManifoldMesher::default();
    for policy in &ashlar::LodPolicy::ladder() {
        let simplified = street
            .simplified(policy)
            .expect("the street simplifies")
            .expect("the street survives the level");
        for part in &simplified.recipe().parts {
            for element in &part.elements {
                let mesh = mesher
                    .mesh(&element.geometry)
                    .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
                let open = open_edges(&mesh);
                assert_eq!(
                    open, 0,
                    "{}/{} at {policy:?}: {open} open edges",
                    part.id, element.id
                );
            }
        }
    }
}

/// The street's level-0 triangles stay within this many. Measured at 83 426 when the scene was
/// written; the ceiling is that plus a quarter.
const STREET_TRIANGLE_BUDGET: usize = 104_300;

#[test]
fn the_street_stays_within_its_triangle_budget() {
    let street = street().expect("the street builds").building;
    let meshed = mesh_building(&street, &ManifoldMesher::default()).expect("the street meshes");
    let triangles: usize = meshed
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum();
    println!("street level 0: {triangles} triangles");
    assert!(
        triangles <= STREET_TRIANGLE_BUDGET,
        "the street has {triangles} triangles at level 0, over its budget of {STREET_TRIANGLE_BUDGET}"
    );
}
