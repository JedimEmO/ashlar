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

/// A populated village house: its name, rooms, furnishing, building, household and
/// placements.
struct Populated {
    name: String,
    rooms: Vec<ashlar::furnish::FurnishRoom>,
    furnished: ashlar::furnish::Furnished,
    building: ashlar::Building,
    household: ashlar_things::Household,
    placements: Vec<ashlar_things::Placement>,
}

/// The four village houses, each populated for the household its seed draws, made once for
/// every test here.
fn populated() -> &'static [Populated] {
    use ashlar_showcase::parametric::{
        VILLAGE, furnished_house, populate, village_household, village_spec,
    };
    static HOUSES: std::sync::OnceLock<Vec<Populated>> = std::sync::OnceLock::new();
    HOUSES.get_or_init(|| {
        VILLAGE
            .iter()
            .map(|(name, size, seed)| {
                let spec = village_spec(name, *size, *seed);
                let household = village_household(&spec).expect("a household");
                let (generated, furnished, building) =
                    furnished_house(&spec).expect("the house furnishes");
                let rooms = ashlar::layout::rooms_of(&generated);
                let placements = populate(&rooms, &furnished, &household)
                    .unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
                Populated {
                    name: (*name).to_owned(),
                    rooms,
                    furnished,
                    building,
                    household,
                    placements,
                }
            })
            .collect()
    })
}

/// The kit a populated house was dressed with.
fn kit_of(house: &Populated) -> ashlar_things::Kit {
    ashlar_showcase::things::rules::household_kit(
        ashlar_showcase::things::Style::Village,
        &house.household,
    )
}

#[test]
fn every_village_room_is_walkable_after_dressing() {
    use ashlar_showcase::parametric::WALKER;
    let mut wrong = Vec::new();
    for house in populated() {
        let kit = kit_of(house);
        ashlar_things::check(
            &house.placements,
            &kit,
            &house.building,
            &house.furnished.rooms,
        )
        .unwrap_or_else(|e| panic!("{}: {}: {}", house.name, e.path, e.reason));
        let mut walked = 0;
        for room in &house.rooms {
            let Some(furnished) = house.furnished.rooms.iter().find(|r| r.id == room.id) else {
                continue;
            };
            walked += 1;
            if let Err(e) = ashlar_things::walkable(
                room,
                furnished,
                &house.furnished.parts,
                &house.placements,
                &kit,
                WALKER[0],
                WALKER[1],
            ) {
                wrong.push(format!("{}: {}: {}", house.name, e.path, e.reason));
            }
        }
        println!(
            "{} ({}, wealth {:.2}, tidiness {:.2}): {} things, {walked} rooms walkable",
            house.name,
            house.household.occupation,
            house.household.wealth,
            house.household.tidiness,
            house.placements.len()
        );
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn no_dressed_thing_overlaps_another_past_two_millimetres() {
    use ashlar_showcase::parametric::OVERLAP;
    let mut wrong = Vec::new();
    for house in populated() {
        let found = ashlar_things::overlaps(&house.placements, &kit_of(house), OVERLAP);
        println!("{}: {} overlapping pairs", house.name, found.len());
        for (a, b, depth) in found {
            wrong.push(format!("{}: {a} and {b}, {depth:.4} m", house.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn no_dressed_thing_passes_into_a_wall_past_five_millimetres() {
    use ashlar_showcase::parametric::INTO_WALL;
    let mut wrong = Vec::new();
    for house in populated() {
        let found = ashlar_things::outside_rooms(
            &house.placements,
            &house.rooms,
            &kit_of(house),
            INTO_WALL,
        );
        println!("{}: {} things in a wall", house.name, found.len());
        for (id, depth) in found {
            wrong.push(format!("{}: {id}, {depth:.4} m", house.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn dressing_a_house_twice_gives_the_same_placements() {
    use ashlar_showcase::parametric::{furnished_house, populate};
    let house = &populated()[1];
    let spec = ashlar_showcase::parametric::village_spec(
        &house.name,
        ashlar_showcase::parametric::VILLAGE[1].1,
        ashlar_showcase::parametric::VILLAGE[1].2,
    );
    let (generated, furnished, _) = furnished_house(&spec).expect("the house furnishes");
    let again = populate(
        &ashlar::layout::rooms_of(&generated),
        &furnished,
        &house.household,
    )
    .expect("the house dresses");
    assert!(again.len() > 40, "{} things", again.len());
    assert_eq!(again, house.placements);
}

/// The weaver's living room has its spinning wheel and the smallholder's untidy rooms their
/// clutter; the tidy clerk has neither, and the baker's kitchen corner has more flour sacks.
/// Each household is set by hand on each of the four houses.
#[test]
fn a_households_occupation_shows_in_its_rooms() {
    use ashlar_showcase::parametric::{VILLAGE, furnished_house, populate, village_spec};
    use ashlar_things::{Household, Placement, Source};
    let count = |placements: &[Placement], keep: &dyn Fn(&Placement) -> bool| {
        placements.iter().filter(|p| keep(p)).count()
    };
    let rule = |name: &'static str| move |p: &Placement| p.source == Source::Rule(name.into());
    let wheel = |p: &Placement| p.family == "village:spinning-wheel";
    let mut totals = std::collections::BTreeMap::<(&str, &str), usize>::new();
    for (name, size, seed) in VILLAGE {
        let spec = village_spec(name, size, seed);
        let (generated, furnished, _) = furnished_house(&spec).expect("the house furnishes");
        let rooms = ashlar::layout::rooms_of(&generated);
        for household in [
            Household::new("weaver", 0.5, 0.5, seed),
            Household::new("smallholder", 0.2, 0.3, seed),
            Household::new("clerk", 0.8, 0.9, seed),
            Household::new("baker", 0.6, 0.7, seed),
        ] {
            let placements = populate(&rooms, &furnished, &household)
                .unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
            let occupation: &str = match household.occupation.as_str() {
                "weaver" => "weaver",
                "smallholder" => "smallholder",
                "clerk" => "clerk",
                _ => "baker",
            };
            *totals.entry((occupation, "wheel")).or_default() += count(&placements, &wheel);
            *totals.entry((occupation, "untidy")).or_default() +=
                count(&placements, &rule("untidy"));
            *totals.entry((occupation, "sacks")).or_default() +=
                count(&placements, &rule("kitchen-sacks"));
        }
    }
    println!("{totals:?}");
    // A rule's chance is scaled by the household's density, so a weaver's wheel stands in
    // three living rooms in four, not every one.
    assert!(
        totals[&("weaver", "wheel")] >= 2,
        "the weavers have no wheels"
    );
    assert_eq!(totals[&("clerk", "wheel")], 0, "a clerk has a wheel");
    assert!(
        totals[&("smallholder", "untidy")] >= 2,
        "the smallholders are tidy"
    );
    assert_eq!(totals[&("clerk", "untidy")], 0, "a clerk is untidy");
    assert_eq!(totals[&("baker", "untidy")], 0, "a baker is untidy");
    assert!(
        totals[&("baker", "sacks")] > totals[&("clerk", "sacks")],
        "the bakers' kitchens have {} sacks, the clerks' {}",
        totals[&("baker", "sacks")],
        totals[&("clerk", "sacks")]
    );
}

/// The four populated houses, every thing merged, mesh with no two faces of different
/// materials fighting for depth.
#[test]
fn the_populated_village_houses_mesh_with_no_coplanar_overlap() {
    use ashlar::ThingMeta;
    use ashlar_things::{Disposition, Placement};
    let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
    for house in populated() {
        let kit = kit_of(house);
        let mut placements = house.placements.clone();
        ashlar_showcase::things::rules::merged_detail(&mut placements, &kit, &|_, _| true);
        let dressed = ashlar_things::apply(
            house.building.clone(),
            &placements,
            &kit,
            &house.rooms,
            "things",
            &merged,
        )
        .unwrap_or_else(|e| panic!("{}: {}: {}", house.name, e.path, e.reason));
        let meshed = mesh_building(&dressed.building, &ManifoldMesher::default())
            .unwrap_or_else(|e| panic!("{}: {e}", house.name));
        let overlaps: Vec<String> = meshed
            .coplanar_overlaps()
            .iter()
            .filter(|o| !o.same_binding())
            .map(|o| format!("{} and {} at {:.3}", o.first, o.second, o.point))
            .collect();
        assert!(
            overlaps.is_empty(),
            "{}:\n{}",
            house.name,
            overlaps.join("\n")
        );
    }
}
