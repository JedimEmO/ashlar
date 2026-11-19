//! Village houses: the four sizes `seeded_house` draws, generated with the village dress, and
//! what the dress decides: leaves on the doors, windows that slide within their bay, closed
//! shutters on a bay that takes none, and finishes chosen by the kind of room.
//!
//! The kernel's half, that a dressed and furnished house meshes clean and every room can be
//! walked to, is `ashlar-manifold`'s `generated_buildings` test.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "seed, bay and storey counts are small"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "plan geometry reads best in its own letters"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar::facade::FacadeEdge;
use ashlar::furnish::RoomKind;
use ashlar::glam::DVec2;
use ashlar::layout::{GeneratedBuilding, HouseSize, LotSpec, generate, seeded_house};

/// Every size at seeds `0..48`, generated.
fn houses() -> Vec<(HouseSize, u64, LotSpec, GeneratedBuilding)> {
    let mut out = Vec::new();
    for size in HouseSize::ALL {
        for seed in 0..48 {
            let spec = seeded_house(size, seed);
            let generated = generate(&spec).unwrap_or_else(|e| {
                panic!(
                    "{size:?} seed {seed} is refused at {}: {}",
                    e.path, e.reason
                )
            });
            out.push((size, seed, spec, generated));
        }
    }
    out
}

#[test]
fn every_house_size_builds_for_48_seeds() {
    for (size, seed, spec, generated) in houses() {
        let frame = generated.frame;
        assert!(
            frame.translation.length() < 1e-9
                && frame.rotation.angle_between(ashlar::glam::DQuat::IDENTITY) < 1e-9,
            "{size:?} seed {seed}: the frame is {frame:?}, not the identity"
        );
        let street = &generated.report.doors[0];
        assert_eq!(street.id, "entrance");
        let outer = spec.footprint.outer();
        assert!(
            (street.at[1] - 0.28).abs() < 1e-9
                && street.at[0] > outer[0].x
                && street.at[0] < outer[1].x
                && (DVec2::from_array(street.normal) - DVec2::Y).length() < 1e-9,
            "{size:?} seed {seed}: the street door at {:?} facing {:?} is not on edge 0 facing -Z",
            street.at,
            street.normal
        );
        let storeys = generated
            .report
            .rooms
            .iter()
            .map(|r| r.storey)
            .max()
            .expect("rooms")
            + 1;
        let wanted = if size == HouseSize::Cottage { 1 } else { 2 };
        assert_eq!(storeys, wanted, "{size:?} seed {seed}");
    }
}

#[test]
fn dressed_generation_is_deterministic() {
    for size in HouseSize::ALL {
        for seed in [0, 7, 31] {
            let once = generate(&seeded_house(size, seed)).expect("generates");
            let twice = generate(&seeded_house(size, seed)).expect("generates");
            let ron =
                |g: &GeneratedBuilding| ron::to_string(g.building.recipe()).expect("serialises");
            assert_eq!(ron(&once), ron(&twice), "{size:?} seed {seed}");
            assert_eq!(once.report, twice.report, "{size:?} seed {seed}");
        }
    }
}

/// The doorstep is drawn and carries no proxy. A box round the stone is sunk into the wall with
/// it, so its back edge lies over the floor slab's front edge and holds a walker on the
/// threshold. The template's walk over the library's own houses is `slice_walk`'s
/// `the_walker_enters_every_room_of_every_house`.
#[test]
fn the_doorstep_has_no_proxy_to_hold_a_walker_on_the_threshold() {
    for size in HouseSize::ALL {
        let generated = generate(&seeded_house(size, 1)).expect("generates");
        let recipe = generated.building.recipe();
        let doorstep = recipe
            .parts
            .iter()
            .find(|part| part.id.ends_with(":doorstep"))
            .unwrap_or_else(|| panic!("{size:?}: the village dress lays a doorstep"));
        assert!(
            recipe.instances.iter().any(|i| i.part == doorstep.id),
            "{size:?}: the doorstep is placed"
        );
        for element in &doorstep.elements {
            assert_eq!(
                element.collision,
                ashlar::Collision::None,
                "{size:?}: the doorstep's {} has a proxy",
                element.id
            );
        }
    }
}

/// A dressed house's trim joins its storey's merged batches, so it costs a batch per storey,
/// room and slot and not a piece each: some 170 of a farmhouse's 290 pieces at level 0 were
/// trim on its own. The glass stays on its own, since it is drawn blended, and so do the
/// stand-ins and the leaves.
#[test]
fn a_dressed_houses_trim_joins_its_storey() {
    let trim = [
        "ceiling",
        "cornice",
        "baseboard_",
        "door_casing_",
        "win_sill_",
        "win_stool_",
        "curtains_",
        "shutters_",
    ];
    for size in HouseSize::ALL {
        let generated = generate(&seeded_house(size, 1)).expect("generates");
        let (mut merged, mut glass) = (0, 0);
        for part in &generated.building.recipe().parts {
            for element in &part.elements {
                if trim.iter().any(|t| element.id.starts_with(t)) {
                    assert!(
                        !element.standalone,
                        "{size:?}: {}'s {} is a piece of its own",
                        part.id, element.id
                    );
                    merged += 1;
                }
                if element.id.starts_with("win_glass_") {
                    assert!(element.standalone, "{size:?}: {}'s pane is merged", part.id);
                    glass += 1;
                }
            }
        }
        assert!(
            merged > 40 && glass > 4,
            "{size:?}: {merged} trim elements, {glass} panes"
        );
    }
}

#[test]
fn every_bay_has_a_window_or_a_blind() {
    let (mut bays, mut windows, mut neither) = (0, 0, 0);
    for (_, _, _, generated) in houses() {
        let report = &generated.report;
        bays += report.windows.len() + report.dropped_windows.len();
        windows += report.windows.len();
        let blind: BTreeSet<&String> = report.blind_bays.iter().collect();
        neither += report
            .dropped_windows
            .iter()
            .filter(|id| !blind.contains(id))
            .count();
    }
    println!("{bays} bays: {windows} windows, {neither} with neither");
    assert!(
        neither * 100 <= bays,
        "{neither} of {bays} bays have neither a window nor closed shutters"
    );
    assert!(
        windows * 100 >= bays * 85,
        "only {windows} of {bays} bays have a window"
    );
}

/// Every bay's centre on the room line, by window id, from the lot's own facade.
fn bay_centres(spec: &LotSpec) -> BTreeMap<String, (DVec2, f64)> {
    let outer = spec.footprint.outer();
    let n = outer.len();
    let edges: Vec<FacadeEdge> = (0..n)
        .map(|i| {
            FacadeEdge::along(
                format!("e{i}"),
                outer[i].to_array(),
                outer[(i + 1) % n].to_array(),
                0.0,
            )
        })
        .collect();
    let facade = spec.facade.as_ref().expect("a house names its facade");
    let by_tier: BTreeMap<String, Vec<FacadeEdge>> = facade
        .tiers
        .iter()
        .map(|t| (t.id.clone(), edges.clone()))
        .collect();
    let placements = facade
        .place(&by_tier, (spec.storeys.len() - 1) as u32)
        .expect("the facade fits");
    placements
        .iter()
        .filter(|p| p.slot.module == "bay")
        .map(|p| {
            let e: usize = p.edge[1..].parse().expect("edge ids are e{index}");
            let (a, b) = (outer[e], outer[(e + 1) % n]);
            let d = (b - a).normalize();
            let centre = a + d * (p.slot.start + p.slot.width * 0.5) + DVec2::new(-d.y, d.x) * 0.28;
            (
                format!("w-{}-{}-{}", p.tier.band, p.edge, p.slot.index),
                (centre, p.slot.width),
            )
        })
        .collect()
}

#[test]
fn a_window_slides_within_its_bay_and_no_further() {
    let mut slid = 0;
    for (size, seed, spec, generated) in houses() {
        let centres = bay_centres(&spec);
        let moved: BTreeMap<&str, f64> = generated
            .report
            .slid_windows
            .iter()
            .map(|(id, by)| (id.as_str(), *by))
            .collect();
        for window in &generated.report.windows {
            let (centre, bay) = centres[&window.id];
            let off = DVec2::from_array(window.at).distance(centre);
            let limit = (bay - window.width) * 0.5 - 0.05;
            let reported = moved.get(window.id.as_str()).copied().unwrap_or(0.0);
            assert!(
                off <= limit + 1e-9 && (off - reported.abs()).abs() < 1e-9,
                "{size:?} seed {seed}: window {} is {off:.3} m off its bay's centre, reported \
                 {reported:.3}, and may move {limit:.3}",
                window.id
            );
            slid += usize::from(off > 1e-9);
        }
    }
    println!("{slid} windows slid");
    assert!(
        slid > 0,
        "no window had to slide, so the rule was not tried"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one house after another, each leaf checked against its own door"
)]
fn leaves_swing_away_from_the_root_and_the_bath_stays_shut() {
    let mut leaves = 0;
    let mut inner_doors = 0;
    for (size, seed, _, generated) in houses() {
        let report = &generated.report;
        let kinds: BTreeMap<&str, RoomKind> = report
            .rooms
            .iter()
            .map(|r| (r.id.as_str(), r.kind))
            .collect();
        let street = report.doors[0]
            .leaf
            .as_ref()
            .expect("the street door has a leaf");
        assert_eq!(Some(&street.into), report.doors[0].rooms[0].as_ref());
        assert!(street.initial.abs() < 1e-12, "the street door is shut");
        // Each room's steps from where a person comes onto its storey, found here by a
        // breadth-first walk over the doors and not by the generator's own rule: the entrance
        // room on the ground storey, the stair core above.
        let entrance = report.doors[0].rooms[0]
            .as_deref()
            .expect("the entrance room");
        let mut steps: BTreeMap<&str, usize> = BTreeMap::new();
        for room in &report.rooms {
            let root = if room.storey == 0 {
                room.id == entrance
            } else {
                room.kind == RoomKind::Stair
            };
            if root {
                steps.insert(room.id.as_str(), 0);
            }
        }
        let mut frontier: Vec<&str> = steps.keys().copied().collect();
        while !frontier.is_empty() {
            let mut next = Vec::new();
            for here in frontier {
                let d = steps[here];
                for door in report.doors.iter().filter(|d| d.rooms[1].is_some()) {
                    let [Some(a), Some(b)] = [door.rooms[0].as_deref(), door.rooms[1].as_deref()]
                    else {
                        continue;
                    };
                    let other = if a == here {
                        b
                    } else if b == here {
                        a
                    } else {
                        continue;
                    };
                    if !steps.contains_key(other) {
                        steps.insert(other, d + 1);
                        next.push(other);
                    }
                }
            }
            frontier = next;
        }
        for door in report.doors.iter().filter(|d| d.rooms[1].is_some()) {
            let (Some(leaf), [Some(a), Some(b)]) = (
                &door.leaf,
                [door.rooms[0].as_deref(), door.rooms[1].as_deref()],
            ) else {
                continue;
            };
            let (da, db) = (steps.get(a), steps.get(b));
            assert!(
                da.is_some() && db.is_some(),
                "{size:?} seed {seed}: door {} joins a room no door reaches",
                door.id
            );
            if da != db {
                let farther = if da > db { a } else { b };
                assert_eq!(
                    leaf.into, farther,
                    "{size:?} seed {seed}: door {}'s leaf swings into {}, nearer the way in than {farther}",
                    door.id, leaf.into
                );
            }
        }
        for storey in 0..2 {
            let mut depth: BTreeMap<&str, usize> = BTreeMap::new();
            for door in report
                .doors
                .iter()
                .filter(|d| d.storey == storey && d.rooms[1].is_some())
            {
                let (a, b) = (
                    door.rooms[0].as_deref().expect("a room"),
                    door.rooms[1].as_deref().expect("a room"),
                );
                if depth.is_empty() {
                    depth.insert(a, 0);
                }
                let child = match (depth.get(a).copied(), depth.contains_key(b)) {
                    (Some(d), false) => {
                        depth.insert(b, d + 1);
                        b
                    }
                    _ if depth.get(a) > depth.get(b) => a,
                    _ => b,
                };
                let core = kinds[a] == RoomKind::Stair || kinds[b] == RoomKind::Stair;
                if core {
                    assert!(
                        door.leaf.is_none(),
                        "{size:?} seed {seed}: {} into the core has a leaf",
                        door.id
                    );
                    continue;
                }
                inner_doors += 1;
                let Some(leaf) = &door.leaf else { continue };
                leaves += 1;
                assert_eq!(leaf.into, child, "{size:?} seed {seed}: door {}", door.id);
                let bath = kinds[a] == RoomKind::Bath || kinds[b] == RoomKind::Bath;
                if bath {
                    assert!(
                        leaf.initial.abs() < 1e-12,
                        "{size:?} seed {seed}: the bath's door {} stands open",
                        door.id
                    );
                } else {
                    assert!(
                        (leaf.initial - 1.45_f64.min(leaf.open)).abs() < 1e-12,
                        "{size:?} seed {seed}: door {} stands at {}",
                        door.id,
                        leaf.initial
                    );
                }
            }
        }
    }
    println!("{leaves} leaves on {inner_doors} doors between rooms");
    assert!(
        leaves * 100 >= inner_doors * 95,
        "only {leaves} of {inner_doors} doors have a leaf"
    );
}

#[test]
fn finishes_follow_room_kinds() {
    let finishes = ashlar::layout::Finishes::village();
    let lists = [
        &finishes.walls,
        &finishes.floors,
        &finishes.ceilings,
        &finishes.trims,
    ];
    let mut shared_walls = 0;
    for (size, seed, _, generated) in houses() {
        let rooms = &generated.report.rooms;
        for room in rooms {
            for (surface, list) in lists.iter().enumerate() {
                assert!(
                    list.iter()
                        .any(|f| f.slot == room.slots[surface] && f.fits(room.kind)),
                    "{size:?} seed {seed}: {} ({:?}) wears {} on surface {surface}",
                    room.id,
                    room.kind,
                    room.slots[surface]
                );
            }
        }
        // Neighbours: two rooms whose room lines run back along each other somewhere.
        let touches = |a: &[[f64; 2]], b: &[[f64; 2]]| {
            let (n, m) = (a.len(), b.len());
            (0..n).any(|i| {
                let (p, q) = (DVec2::from_array(a[i]), DVec2::from_array(a[(i + 1) % n]));
                let d = (q - p).normalize();
                (0..m).any(|j| {
                    let (r, s) = (DVec2::from_array(b[j]), DVec2::from_array(b[(j + 1) % m]));
                    let e = (s - r).normalize();
                    if d.perp_dot(e).abs() > 1e-9 || d.perp_dot(r - p).abs() > 1e-6 {
                        return false;
                    }
                    let (t0, t1) = ((r - p).dot(d), (s - p).dot(d));
                    t0.max(t1).min(p.distance(q)) - t0.min(t1).max(0.0) > 1e-6
                })
            })
        };
        for (later, room) in rooms.iter().enumerate() {
            for earlier in &rooms[..later] {
                if earlier.storey != room.storey
                    || earlier.slots[0] != room.slots[0]
                    || !touches(&room.ring, &earlier.ring)
                {
                    continue;
                }
                shared_walls += 1;
                // The later room had no other wall slot its kind allows that no earlier
                // neighbour wore.
                let worn: BTreeSet<&str> = rooms[..later]
                    .iter()
                    .filter(|o| o.storey == room.storey && touches(&room.ring, &o.ring))
                    .map(|o| o.slots[0].as_str())
                    .collect();
                assert!(
                    finishes
                        .walls
                        .iter()
                        .filter(|f| f.fits(room.kind))
                        .all(|f| worn.contains(f.slot.as_str())),
                    "{size:?} seed {seed}: {} and {} both wear {} though {} had another",
                    earlier.id,
                    room.id,
                    room.slots[0],
                    room.id
                );
            }
        }
    }
    println!("{shared_walls} pairs of neighbours share a wall slot");
}
