//! Floors under how full the houses' rooms are, so a room that would read
//! bare in a still fails here first.
//!
//! The figures are `integration_content::populated`'s, the ones `just
//! populated` prints, over the houses the content step builds. Each floor is
//! per household and room kind, and holds every room of that kind in that
//! household's house. They were set at what the rooms measured on
//! 2026-11-21 less a small margin, and the measured figure is written beside
//! each: things on the floor per square metre at 85 % of the measure, the
//! share of wall carrying something below 2 m less 5 points, the share of
//! furniture surfaces holding something less 10 points, and the longest
//! empty run of wall at most half a metre over the measure. Where two rooms
//! share a kind, the floor is the barer one's.
//!
//! A change that dresses a room more fully passes and may raise its floor; one
//! that leaves a room barer fails, and the floor comes down only with a
//! reason in the commit. A household and kind with no floor here fails too,
//! so a new room is measured before it is held.
//!
//! The station's rooms are held the same way, each by its section and room,
//! since every room of the station is the only one of its kind.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test over the settlement's own buildings, where a failure is the test failing"
)]
use integration_content::houses::SITES;
use integration_content::populated::{self, Fill};

/// The least a household's rooms of one kind may hold.
struct Floor {
    household: &'static str,
    kind: &'static str,
    /// Things on the floor per square metre, at least.
    per_m2: f64,
    /// The share of wall that carries something below 2 m, at least.
    wall: f64,
    /// The share of furniture surfaces that hold something, at least.
    surfaces: f64,
    /// The longest run of wall that carries nothing, at most, metres.
    empty: f64,
}

const fn floor(
    household: &'static str,
    kind: &'static str,
    per_m2: f64,
    wall: f64,
    surfaces: f64,
    empty: f64,
) -> Floor {
    Floor {
        household,
        kind,
        per_m2,
        wall,
        surfaces,
        empty,
    }
}

/// Measured on 2026-11-21, per room: things per square metre, wall share,
/// surfaces filled, longest empty run.
const FLOORS: [Floor; 20] = [
    // s0-hall: 0.201, 50.4 %, 0 of 2, 2.27 m.
    floor("baker", "hall", 0.17, 0.45, 0.0, 2.8),
    // s0-living: 0.281, 63.6 %, 9 of 10, 1.30 m.
    floor("baker", "living", 0.23, 0.58, 0.8, 1.8),
    // s0-kitchen: 0.401, 71.0 %, 2 of 2, 0.47 m.
    floor("baker", "kitchen", 0.34, 0.66, 0.9, 1.0),
    // s1-bed-1: 0.120, 52.5 %, 1 of 5, 2.24 m;
    // s1-bed-2: 0.080, 52.4 %, 0 of 5, 1.41 m.
    floor("baker", "bedroom", 0.06, 0.47, 0.0, 2.8),
    // s1-bath: 0.200, 37.4 %, 0 of 1, 1.32 m.
    floor("baker", "bath", 0.17, 0.32, 0.0, 1.9),
    // s0-hall: 0.159, 43.2 %, 1 of 2, 1.17 m.
    floor("weaver", "hall", 0.13, 0.38, 0.4, 1.7),
    // s0-living: 0.315, 61.5 %, 7 of 10, 1.43 m.
    floor("weaver", "living", 0.26, 0.56, 0.6, 2.0),
    // s0-kitchen: 0.439, 70.8 %, 8 of 10, 1.96 m.
    floor("weaver", "kitchen", 0.37, 0.65, 0.7, 2.5),
    // s0-store: 0.612, 77.0 %, 1 of 6, 0.86 m.
    floor("weaver", "store", 0.52, 0.72, 0.06, 1.4),
    // s1-bed-1: 0.045, 46.5 %, 0 of 5, 3.28 m;
    // s1-bed-2: 0.166, 57.2 %, 1 of 5, 1.96 m;
    // s1-bed-3: 0.065, 61.8 %, 1 of 5, 1.96 m.
    floor("weaver", "bedroom", 0.03, 0.41, 0.0, 3.8),
    // s1-bath: 0.367, 50.8 %, 1 of 1, 1.90 m.
    floor("weaver", "bath", 0.31, 0.45, 0.9, 2.4),
    // s0-hall: 0.515, 53.7 %, 1 of 2, 1.30 m.
    floor("smallholder", "hall", 0.43, 0.48, 0.4, 1.8),
    // s0-living: 0.180, 47.3 %, 4 of 6, 2.61 m.
    floor("smallholder", "living", 0.15, 0.42, 0.56, 3.2),
    // s0-kitchen: 0.682, 75.0 %, 4 of 8, 0.36 m.
    floor("smallholder", "kitchen", 0.57, 0.70, 0.4, 0.9),
    // s0-store: 1.011, 68.3 %, 0 of 3, 0.86 m.
    floor("smallholder", "store", 0.85, 0.63, 0.0, 1.4),
    // s0-living: 0.318, 47.2 %, 9 of 10, 2.49 m.
    floor("clerk", "living", 0.27, 0.42, 0.8, 3.0),
    // s0-hall: 0.282, 51.4 %, 1 of 2, 1.52 m.
    floor("clerk", "hall", 0.23, 0.46, 0.4, 2.1),
    // s0-kitchen: 0.304, 80.2 %, 7 of 8, 0.28 m.
    floor("clerk", "kitchen", 0.25, 0.75, 0.77, 0.8),
    // s1-bed-1: 0.129, 68.5 %, 2 of 5, 1.35 m;
    // s1-bed-2: 0.128, 47.2 %, 1 of 5, 1.45 m.
    floor("clerk", "bedroom", 0.10, 0.42, 0.1, 2.0),
    // s1-study: 0.456, 49.5 %, 5 of 5, 1.78 m.
    floor("clerk", "study", 0.38, 0.44, 0.9, 2.3),
];

/// Every room of the four houses, measured.
fn measured() -> Vec<Fill> {
    let ids: Vec<String> = SITES.iter().map(|site| site.id.to_owned()).collect();
    let selected = integration_content::select(&ids).expect("the houses build");
    populated::measure(&selected)
        .into_iter()
        .filter(|fill| fill.room != "-")
        .collect()
}

#[test]
fn every_room_is_as_full_as_its_household_and_kind_were() {
    let rooms = measured();
    println!("{}", populated::table(&rooms));
    let mut bare = Vec::new();
    for room in &rooms {
        let at = format!(
            "{}/{} ({} {})",
            room.structure, room.room, room.household, room.kind
        );
        let Some(held) = FLOORS
            .iter()
            .find(|f| f.household == room.household && f.kind == room.kind)
        else {
            bare.push(format!("{at}: no floor; measure it and add one"));
            continue;
        };
        let per_m2 = room.density().unwrap_or(0.0);
        let wall = room.wall_share().unwrap_or(0.0);
        let surfaces = room.surface_share().unwrap_or(1.0);
        if per_m2 < held.per_m2 {
            bare.push(format!(
                "{at}: {per_m2:.3} things a square metre, under {}",
                held.per_m2
            ));
        }
        if wall < held.wall {
            bare.push(format!(
                "{at}: {:.1} % of its wall carries something, under {:.0} %",
                wall * 100.0,
                held.wall * 100.0
            ));
        }
        if surfaces < held.surfaces {
            bare.push(format!(
                "{at}: {} of {} surfaces hold something, under {:.0} %",
                room.filled,
                room.surfaces,
                held.surfaces * 100.0
            ));
        }
        if room.longest_empty > held.empty {
            bare.push(format!(
                "{at}: {:.2} m of wall in a row carries nothing, over {} m",
                room.longest_empty, held.empty
            ));
        }
    }
    // A household's rooms of a kind that are gone are as bare as rooms can
    // be, so a floor no room meets fails too.
    for held in &FLOORS {
        if !rooms
            .iter()
            .any(|room| room.household == held.household && room.kind == held.kind)
        {
            bare.push(format!(
                "{} {}: a floor, and no such room measured",
                held.household, held.kind
            ));
        }
    }
    assert!(
        bare.is_empty(),
        "rooms barer than their floors:\n{}",
        bare.join("\n")
    );
}

/// Each yard's floors, as the rooms' are set: things on its ground per
/// square metre, the share of its house's outer wall that carries
/// something, and the longest empty run of that wall. Measured on
/// 2026-11-21 beside each.
const YARD_FLOORS: [(&str, f64, f64, f64); 5] = [
    // 0.0577 a square metre, 18.0 %, 5.46 m.
    ("house-baker-yard", 0.049, 0.12, 6.0),
    // 0.0834, 15.8 %, 11.09 m.
    ("house-stone-yard", 0.070, 0.10, 11.6),
    // 0.1089, 17.4 %, 6.84 m.
    ("house-cottage-yard", 0.092, 0.12, 7.4),
    // 0.0484, 9.5 %, 10.82 m.
    ("house-brick-yard", 0.041, 0.04, 11.4),
    // 0.0549, 8.8 %, 18.41 m.
    ("cottage-yard", 0.046, 0.03, 19.0),
];

#[test]
fn every_yard_is_as_full_as_it_was() {
    let ids: Vec<String> = YARD_FLOORS
        .iter()
        .map(|(id, ..)| (*id).to_owned())
        .collect();
    let selected = integration_content::select(&ids).expect("the yards build");
    let yards = populated::measure(&selected);
    println!("{}", populated::table(&yards));
    let mut bare = Vec::new();
    for (id, per_m2, wall, empty) in YARD_FLOORS {
        let yard = yards
            .iter()
            .find(|fill| fill.structure == id)
            .expect("each yard is measured");
        let (found, share) = (
            yard.density().unwrap_or(0.0),
            yard.wall_share().unwrap_or(0.0),
        );
        if found < per_m2 {
            bare.push(format!(
                "{id}: {found:.4} things a square metre, under {per_m2}"
            ));
        }
        if share < wall {
            bare.push(format!(
                "{id}: {:.1} % of its house's wall carries something, under {:.0} %",
                share * 100.0,
                wall * 100.0
            ));
        }
        if yard.longest_empty > empty {
            bare.push(format!(
                "{id}: {:.2} m of its house's wall in a row carries nothing, over {empty} m",
                yard.longest_empty
            ));
        }
    }
    assert!(
        bare.is_empty(),
        "yards barer than their floors:\n{}",
        bare.join("\n")
    );
}

/// The least each room of the station may hold, by section and room, as the
/// houses' floors are set: things on the floor per square metre at 85 % of
/// the measure, the wall's share less 5 points, the surfaces' share less 10
/// and the longest empty run at most half a metre over the measure. Where a
/// section's own test holds a room to a higher floor, this one is that floor
/// too, so the two never disagree: hydroponics at 0.35 a square metre,
/// engineering at 0.25 and the galley at 0.30.
///
/// A corridor is a way through, and `populated` leaves its wall unmeasured;
/// its floor holds what stands on it and nothing else.
struct StationFloor {
    structure: &'static str,
    room: &'static str,
    per_m2: f64,
    /// `None` for a corridor, whose wall is not measured.
    wall: Option<f64>,
    surfaces: f64,
    /// `None` for a corridor.
    empty: Option<f64>,
}

const fn station_floor(
    (structure, room): (&'static str, &'static str),
    per_m2: f64,
    wall: f64,
    surfaces: f64,
    empty: f64,
) -> StationFloor {
    StationFloor {
        structure,
        room,
        per_m2,
        wall: Some(wall),
        surfaces,
        empty: Some(empty),
    }
}

const fn station_corridor(
    structure: &'static str,
    room: &'static str,
    per_m2: f64,
) -> StationFloor {
    StationFloor {
        structure,
        room,
        per_m2,
        wall: None,
        surfaces: 0.0,
        empty: None,
    }
}

/// Measured on 2026-11-22 with every section dressed, per room: things per
/// square metre, wall share, surfaces filled, longest empty run. The dock's
/// collar and the works' corridor hold no things by design, a ring and a
/// passage lined by the kit's ribs; their floor of 0.0 holds nothing and is
/// listed only so that no room of the station goes unmeasured.
const STATION_FLOORS: [StationFloor; 15] = [
    // 0 things on 5.9 m².
    station_corridor("station-dock", "collar", 0.0),
    // 0.164, 70.7 %, none, 0.56 m.
    station_floor(("station-dock", "airlock"), 0.13, 0.65, 0.0, 1.1),
    // 0.355, 61.3 %, none, 3.38 m.
    station_floor(("station-dock", "dock"), 0.30, 0.56, 0.0, 3.9),
    // 0.095 on 31.5 m².
    station_corridor("station-hab", "corridor", 0.08),
    // 0.578, 77.3 %, 2 of 2, 1.38 m.
    station_floor(("station-hab", "cabin-1"), 0.49, 0.72, 0.9, 1.9),
    // 0.665, 76.8 %, 2 of 2, 1.30 m.
    station_floor(("station-hab", "cabin-2"), 0.56, 0.71, 0.9, 1.8),
    // 0.340, 39.1 %, 0 of 1, 3.67 m.
    station_floor(("station-hab", "head"), 0.28, 0.34, 0.0, 4.2),
    // 0.471, 63.7 %, none, 1.81 m.
    station_floor(("station-hab", "stores"), 0.40, 0.58, 0.0, 2.3),
    // 0.263, 57.8 %, 4 of 4, 2.81 m.
    station_floor(("station-hab", "mess"), 0.22, 0.52, 0.9, 3.3),
    // 0.323, 72.9 %, 2 of 3, 1.70 m; 0.30 a square metre is station_hab's.
    station_floor(("station-hab", "galley"), 0.30, 0.67, 0.56, 2.2),
    // 0 things on 30.2 m².
    station_corridor("station-works", "corridor", 0.0),
    // 0.356, 76.8 %, 4 of 4, 1.61 m; 0.35 a square metre is station_works'.
    station_floor(("station-works", "hydro"), 0.35, 0.71, 0.9, 2.1),
    // 0.254, 61.8 %, 1 of 1, 2.79 m; 0.25 a square metre is station_works'.
    station_floor(("station-works", "engineering"), 0.25, 0.56, 0.9, 3.3),
    // 0.075, 58.2 %, 6 of 7, 1.25 m.
    station_floor(("station-bridge", "bridge"), 0.06, 0.53, 0.75, 1.8),
    // 0 things on 17.3 m²: a passage from the mess to the dome's walkway.
    station_corridor("station-arboretum", "lobby", 0.0),
];

/// Every room of every built section of the station, measured.
fn station_measured() -> Vec<Fill> {
    integration_content::station::sections()
        .expect("the station builds")
        .iter()
        .flat_map(populated::station)
        .filter(|fill| fill.room != "-")
        .collect()
}

/// Where `room` falls short of `held`, a line each.
fn station_shortfalls(room: &Fill, held: &StationFloor) -> Vec<String> {
    let at = format!("{}/{}", room.structure, room.room);
    let mut bare = Vec::new();
    let per_m2 = room.density().unwrap_or(0.0);
    if per_m2 < held.per_m2 {
        bare.push(format!(
            "{at}: {per_m2:.3} things a square metre, under {}",
            held.per_m2
        ));
    }
    if let Some(wall) = held.wall {
        let found = room.wall_share().unwrap_or(0.0);
        if found < wall {
            bare.push(format!(
                "{at}: {:.1} % of its wall carries something, under {:.0} %",
                found * 100.0,
                wall * 100.0
            ));
        }
    }
    let surfaces = room.surface_share().unwrap_or(1.0);
    if surfaces < held.surfaces {
        bare.push(format!(
            "{at}: {} of {} surfaces hold something, under {:.0} %",
            room.filled,
            room.surfaces,
            held.surfaces * 100.0
        ));
    }
    if let Some(empty) = held.empty
        && room.longest_empty > empty
    {
        bare.push(format!(
            "{at}: {:.2} m of wall in a row carries nothing, over {empty} m",
            room.longest_empty
        ));
    }
    bare
}

#[test]
fn every_station_room_is_as_full_as_it_was() {
    let rooms = station_measured();
    println!("{}", populated::table(&rooms));
    let mut bare = Vec::new();
    for room in &rooms {
        match STATION_FLOORS
            .iter()
            .find(|f| f.structure == room.structure && f.room == room.room)
        {
            Some(held) => bare.extend(station_shortfalls(room, held)),
            None => bare.push(format!(
                "{}/{}: no floor; measure it and add one",
                room.structure, room.room
            )),
        }
    }
    for held in &STATION_FLOORS {
        if !rooms
            .iter()
            .any(|room| room.structure == held.structure && room.room == held.room)
        {
            bare.push(format!(
                "{}/{}: a floor, and no such room measured",
                held.structure, held.room
            ));
        }
    }
    assert!(
        bare.is_empty(),
        "station rooms barer than their floors:\n{}",
        bare.join("\n")
    );
}

/// The floors bite: a cabin with its floor things and its wall gone, as a
/// room left undressed would measure, falls short on every count, and a
/// corridor is held only by what stands on it.
#[test]
fn a_bare_station_room_falls_short_of_its_floor() {
    let held = STATION_FLOORS
        .iter()
        .find(|f| f.structure == "station-hab" && f.room == "cabin-1")
        .expect("cabin-1 has a floor");
    let bare = Fill {
        structure: "station-hab".into(),
        room: "cabin-1".into(),
        kind: "bedroom".into(),
        household: "engineer".into(),
        area: 13.8,
        floor_things: 0,
        wall: 12.5,
        covered: 0.0,
        longest_empty: 6.0,
        surfaces: 2,
        filled: 0,
        loose: 0,
        merged: 0,
        cost: None,
    };
    assert_eq!(station_shortfalls(&bare, held).len(), 4);
    let corridor = STATION_FLOORS
        .iter()
        .find(|f| f.structure == "station-hab" && f.room == "corridor")
        .expect("the hab corridor has a floor");
    let empty_corridor = Fill {
        room: "corridor".into(),
        kind: "hall".into(),
        wall: 0.0,
        surfaces: 0,
        ..bare
    };
    assert_eq!(station_shortfalls(&empty_corridor, corridor).len(), 1);
}

#[test]
fn the_wall_measure_counts_what_stands_against_it() {
    // A 4 by 3 m room, counter-clockwise, a 1 m door in the middle of its
    // south wall and a 1 m chest against the middle of its north wall.
    let ring = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]];
    let door = ([2.0, 0.0], 1.0);
    let chest = [[1.5, 2.9], [2.5, 2.9], [2.5, 2.5], [1.5, 2.5]];
    let (wall, covered, longest) = populated::wall_cover(&ring, &[door], &[chest]);
    assert!((wall - 13.0).abs() < 0.02, "{wall}");
    assert!((covered - 1.0).abs() < 0.02, "{covered}");
    // From the chest round two corners to the door, either way: 1.5 + 3 +
    // 1.5 metres.
    assert!((longest - 6.0).abs() < 0.02, "{longest}");
    // Wound the other way, the same.
    let mut reversed = ring;
    reversed.reverse();
    let (wall, covered, longest) = populated::wall_cover(&reversed, &[door], &[chest]);
    assert!((wall - 13.0).abs() < 0.02 && (covered - 1.0).abs() < 0.02);
    assert!((longest - 6.0).abs() < 0.02, "{longest}");
    // A chest standing a metre out from the wall carries none of it.
    let out = chest.map(|[x, z]| [x, z - 1.0]);
    let (_, covered, _) = populated::wall_cover(&ring, &[door], &[out]);
    assert!(covered.abs() < 1e-9, "{covered}");
}
