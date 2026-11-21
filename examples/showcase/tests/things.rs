//! The reference things: every family, at twelve seeds and in each of its states, makes the
//! same thing twice, meshes closed at every level of its class, stays inside its footprint
//! and within its class's triangles, and keeps its sockets on itself.
//!
//! The loops over every family run the families on up to eight threads, each family's
//! checks in the order they always ran, and gather every result before asserting, so the
//! messages come out in family order whatever thread finished first.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ashlar::{Building, LodPolicy, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::things::{self, bed, book, gallery};
use ashlar_things::{Family, ThingRequest};
use glam::DVec3;

/// The most threads one family loop runs on, unless `THINGS_TEST_THREADS` says otherwise.
/// Several tests run at once, each with its own loop, so the harness's threads times this is
/// what the machine carries.
const THREADS: usize = 4;

/// `check` of every family, on up to [`THREADS`] scoped threads, answered in family order.
fn per_family<T: Send>(check: impl Fn(&dyn Family) -> T + Sync) -> Vec<T> {
    let families: Vec<Arc<dyn Family>> = things::families();
    let most = std::env::var("THINGS_TEST_THREADS")
        .ok()
        .and_then(|threads| threads.parse::<usize>().ok())
        .unwrap_or(THREADS);
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, most.max(1))
        .min(families.len().max(1));
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let (families, check) = (&families, &check);
                scope.spawn(move || {
                    families
                        .iter()
                        .enumerate()
                        .skip(t)
                        .step_by(threads)
                        .map(|(k, family)| (k, check(family.as_ref())))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a family check panicked"))
            .collect()
    });
    done.sort_by_key(|(k, _)| *k);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Seeds every family is made at.
const SEEDS: u64 = 12;
/// The same, as a count.
const SEED_COUNT: usize = 12;

/// The requests a family is held to: twelve seeds at its defaults, and each value of each
/// state it lists at three seeds, with a chest made open.
fn requests(family: &dyn Family) -> Vec<ThingRequest> {
    let mut requests: Vec<ThingRequest> = (0..SEEDS).map(ThingRequest::seeded).collect();
    for spec in family.states() {
        for value in spec.values {
            for seed in 0..3 {
                requests.push(ThingRequest::seeded(seed).with_state(spec.name, *value));
            }
        }
    }
    if family.kind() == "chest" {
        requests.push(ThingRequest::seeded(1).with_state("open", "1.2"));
    }
    if family.id() == "village:book" {
        requests.push(
            ThingRequest::seeded(2)
                .with_state("state", "open")
                .with_state("opened", "1.0"),
        );
    }
    requests
}

/// A building of the thing alone, shut, bound to the showcase's materials.
fn alone(family: &dyn Family, request: &ThingRequest) -> Building {
    let thing = family
        .make(request)
        .unwrap_or_else(|error| panic!("{} {request:?}: {error}", family.id()));
    gallery::building("test:thing", vec![(thing.part, Pose::default())])
        .unwrap_or_else(|error| panic!("{} {request:?}: {error}", family.id()))
}

/// Whether every element's triangles close: each directed edge between two positions
/// (to a micrometre) has exactly one twin running the other way. An element split into an
/// outer and a cut batch is judged whole.
fn open_elements(building: &Building) -> Vec<String> {
    let meshed = mesh_building(building, &ManifoldMesher::default()).expect("the thing meshes");
    #[allow(
        clippy::cast_possible_truncation,
        reason = "positions within a metre or two"
    )]
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
    let mut open = Vec::new();
    for (part, elements) in &meshed.parts {
        let mut by_id: BTreeMap<&str, BTreeMap<([i64; 3], [i64; 3]), i32>> = BTreeMap::new();
        for element in elements {
            let edges = by_id.entry(element.id.as_str()).or_default();
            let mesh = &element.mesh;
            for corners in mesh.corners() {
                let points = corners.map(|index| key(mesh.positions[index]));
                for k in 0..3 {
                    let (a, b) = (points[k], points[(k + 1) % 3]);
                    if a == b {
                        continue;
                    }
                    *edges.entry((a, b)).or_default() += 1;
                }
            }
        }
        for (id, edges) in by_id {
            let unmatched = edges
                .iter()
                .filter(|((a, b), count)| edges.get(&(*b, *a)).copied().unwrap_or(0) != **count)
                .count();
            if unmatched > 0 {
                open.push(format!("{part}/{id}: {unmatched} edges without a twin"));
            }
        }
    }
    open
}

/// The triangles a building draws at `level`.
fn triangles_at(building: &Building, level: &LodPolicy) -> usize {
    let Some(simplified) = building.simplified(level).expect("the level simplifies") else {
        return 0;
    };
    mesh_building(&simplified, &ManifoldMesher::default())
        .expect("the level meshes")
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum()
}

/// The bounds of everything a building draws at level 0.
fn drawn_bounds(building: &Building) -> [DVec3; 2] {
    let meshed = mesh_building(building, &ManifoldMesher::default()).expect("the thing meshes");
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = -lo;
    for piece in meshed.pieces() {
        for p in &piece.mesh.positions {
            let p = piece.pose.transform_point(*p);
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    [lo, hi]
}

#[test]
fn every_family_makes_the_same_thing_twice() {
    let problems: Vec<String> = per_family(|family| {
        let mut problems = Vec::new();
        for request in requests(family) {
            // Both made afresh, so a drape kept from the first is not what the second answers.
            let a = things::shapes::fresh(|| family.make(&request)).expect("made");
            let b = things::shapes::fresh(|| family.make(&request)).expect("made again");
            let text = |thing: &ashlar_things::Thing| {
                ron::to_string(&thing.part).expect("a part writes") + &format!("{:?}", thing.meta)
            };
            if text(&a) != text(&b) {
                problems.push(format!("{} {request:?}", family.id()));
            }
        }
        problems
    })
    .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_family_meshes_closed_at_every_level_of_its_class_within_its_ceilings() {
    let problems: Vec<String> =
        per_family(|family| {
            let mut problems = Vec::new();
            let class = family.class().clone();
            let (ladder, _) = class.ladder();
            for (k, request) in requests(family).into_iter().enumerate() {
                let building = alone(family, &request);
                problems.extend(
                    open_elements(&building)
                        .into_iter()
                        .map(|open| format!("{} {request:?}: {open}", family.id())),
                );
                // Every level of the first seeds and of every state; level 0 of the rest.
                let levels = if (4..SEED_COUNT).contains(&k) {
                    1
                } else {
                    ladder.len()
                };
                for (level, (policy, limits)) in
                    ladder.iter().zip(&class.levels).enumerate().take(levels)
                {
                    let count = triangles_at(&building, policy);
                    if count > limits.max_triangles as usize {
                        problems.push(format!(
                        "{} {request:?}: {count} triangles at level {level}, over the class's {}",
                        family.id(),
                        limits.max_triangles
                    ));
                    }
                    if level > 0 {
                        let simplified = building
                            .simplified(policy)
                            .expect("simplifies")
                            .expect("something is drawn at every level");
                        problems.extend(open_elements(&simplified).into_iter().map(|open| {
                            format!("{} {request:?} level {level}: {open}", family.id())
                        }));
                    }
                }
            }
            problems
        })
        .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_thing_fills_its_footprint_and_no_more() {
    let problems: Vec<String> = per_family(|family| {
        let mut problems = Vec::new();
        for request in requests(family) {
            let [a, u, d] = family.footprint(&request);
            let thing = family.make(&request).expect("made");
            let [lo, hi] = drawn_bounds(&alone(family, &request));
            let inside = lo.x >= -a * 0.5 - 1e-3
                && hi.x <= a * 0.5 + 1e-3
                && lo.y >= -1e-3
                && hi.y <= u + 1e-3
                && lo.z >= -1e-3
                && hi.z <= d + 1e-3;
            let reaches = (lo.x + a * 0.5).abs() <= 5e-3
                && (hi.x - a * 0.5).abs() <= 5e-3
                && lo.z.abs() <= 5e-3
                && (hi.z - d).abs() <= 5e-3;
            if !(inside && reaches) {
                problems.push(format!(
                    "{} {request:?}: footprint {:?}, drawn {lo:?} to {hi:?}",
                    family.id(),
                    [a, u, d]
                ));
            }
            let [mlo, mhi] = thing.meta.bounds;
            if !((mlo[0] + a * 0.5).abs() < 1e-9 && (mhi[2] - d).abs() < 1e-9) {
                problems.push(format!(
                    "{}: the metadata's bounds are the footprint",
                    family.id()
                ));
            }
        }
        problems
    })
    .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_socket_surface_lies_on_the_thing_and_inside_it() {
    let problems: Vec<String> = per_family(|family| {
        let mut problems = Vec::new();
        for request in requests(family) {
            let [a, u, d] = family.footprint(&request);
            let thing = family.make(&request).expect("made");
            for socket in &thing.part.sockets {
                let Some(surface) = &socket.surface else {
                    continue;
                };
                let [w, deep] = surface.size;
                for (sx, sz) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                    let corner = socket
                        .pose
                        .transform_point(DVec3::new(sx * w, 0.0, sz * deep));
                    if !(corner.x >= -a * 0.5 - 1e-6
                        && corner.x <= a * 0.5 + 1e-6
                        && corner.z >= -1e-6
                        && corner.z <= d + 1e-6
                        && corner.y > 0.0
                        && corner.y <= u + 1e-6)
                    {
                        problems.push(format!(
                            "{} {request:?}: socket {} reaches {corner:?} outside {:?}",
                            family.id(),
                            socket.id,
                            [a, u, d]
                        ));
                    }
                }
            }
            let ids: BTreeSet<&str> = thing.part.sockets.iter().map(|s| s.id.as_str()).collect();
            for held in &thing.meta.holds {
                if !ids.contains(held.as_str()) {
                    problems.push(format!(
                        "{}: holds {held} it has no socket for",
                        family.id()
                    ));
                }
            }
        }
        problems
    })
    .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn twelve_village_books_are_twelve_different_books() {
    let family = book::Book::new();
    let looks: Vec<(u32, [f64; 3])> = (0..SEEDS)
        .map(|seed| family.look(&ThingRequest::seeded(seed)))
        .collect();
    let whole: BTreeSet<String> = looks
        .iter()
        .map(|(cell, [h, w, t])| format!("{cell}:{h:.4}:{w:.4}:{t:.4}"))
        .collect();
    assert_eq!(whole.len(), SEED_COUNT, "{looks:?}");
    // And each of the four varies on its own: a shelf of one colour, or of one height, is
    // not twelve different books however their thicknesses differ.
    let cells: BTreeSet<u32> = looks.iter().map(|(cell, _)| *cell).collect();
    assert!(
        cells.len() >= 5,
        "only {} cover colours: {cells:?}",
        cells.len()
    );
    for (k, name) in ["height", "width", "thickness"].into_iter().enumerate() {
        let values: BTreeSet<String> = looks.iter().map(|(_, d)| format!("{:.4}", d[k])).collect();
        assert_eq!(values.len(), SEED_COUNT, "the {name}s repeat: {values:?}");
    }
}

#[test]
fn a_beds_cloth_settles_within_the_solvers_limits() {
    for bedding in ["made", "slept-in"] {
        for seed in 0..4 {
            let request = ThingRequest::seeded(seed).with_state("bedding", bedding);
            let drapes = bed::bed_drapes(&request).expect("the bedding drapes");
            assert_eq!(drapes.len(), 2, "a sheet and a blanket");
            for draped in drapes {
                let report = draped.report;
                assert!(
                    report.penetration <= draped.thickness * 0.25,
                    "{bedding} {seed}: {report:?}"
                );
                assert!(report.stretch <= 1.15, "{bedding} {seed}: {report:?}");
            }
        }
    }
    let stripped = ThingRequest::seeded(0).with_state("bedding", "stripped");
    let cloth = bed::bed_drapes(&stripped).expect("no cloth");
    assert_eq!(cloth.len(), 0, "a stripped bed has no sheet or blanket");
}

/// How far `p` stands outside a collider box, negative inside. Only boxes the bed models,
/// unturned.
fn outside(collider: &ashlar_cloth::Collider, p: DVec3) -> f64 {
    let ashlar_cloth::Collider::RoundBox {
        pose,
        half,
        rounding,
    } = collider
    else {
        panic!("the bed's solids are boxes: {collider:?}");
    };
    assert!(
        pose.rotation.abs_diff_eq(glam::DQuat::IDENTITY, 1e-12),
        "{pose:?}"
    );
    let q = (p - pose.translation).abs() - (DVec3::from_array(*half) - *rounding);
    q.max(DVec3::ZERO).length() + q.max_element().min(0.0) - rounding
}

/// The made cloth, front, back and rim, measured against the solids it hangs past: the
/// sheet keeps out of the mattress and the rails, the blanket keeps a sheet's thickness off
/// the mattress and out of the rails, and neither passes the bed's footprint. This is the
/// geometry the bed draws, after anything the family did to the drape, so it holds what
/// the solver's own report cannot see.
#[test]
fn a_beds_cloth_as_made_keeps_out_of_the_mattress_the_rails_and_the_sheet() {
    for bedding in ["made", "slept-in"] {
        for seed in 0..4 {
            let request = ThingRequest::seeded(seed).with_state("bedding", bedding);
            let drapes = bed::bed_drapes(&request).expect("the bedding drapes");
            let solids = bed::bed_solids(&request).expect("the bed's solids");
            let half = bed::bed_half_width(&request).expect("the bed's width");
            let sheet = drapes[0].thickness;
            for (k, draped) in drapes.iter().enumerate() {
                let what = format!("{bedding} {seed} {}", ["sheet", "blanket"][k]);
                let mesh = ashlar::grid::tessellate(
                    &draped.points,
                    draped.columns,
                    &draped.uvs,
                    &ashlar::GridBack::Thickness(draped.thickness),
                    45.0,
                )
                .expect("the cloth tessellates");
                // The mattress, then the rails. A blanket lies on the sheet over the
                // mattress, so it keeps the sheet's thickness off it; half a millimetre is
                // the slack the solver itself is held to on a 2 mm sheet.
                let clear = |solid: usize| {
                    if k == 1 && solid == 0 {
                        sheet - 0.0005
                    } else {
                        -0.0005
                    }
                };
                let mut deepest = [f64::INFINITY; 3];
                for p in &mesh.positions {
                    assert!(
                        p.x.abs() <= half + 0.001,
                        "{what}: a point at x {:.4} past the side {half:.4}",
                        p.x
                    );
                    for (solid, collider) in solids.iter().enumerate() {
                        deepest[solid] = deepest[solid].min(outside(collider, *p));
                    }
                }
                for (solid, gap) in deepest.iter().enumerate() {
                    assert!(
                        *gap >= clear(solid),
                        "{what}: {:.4} m off the {}, under {:.4}",
                        gap,
                        ["mattress", "left rail", "right rail"][solid],
                        clear(solid)
                    );
                }
            }
        }
    }
}

#[test]
fn every_kit_maps_every_role_its_rules_name() {
    for style in [things::Style::Village, things::Style::Scifi] {
        let kit = things::kit(style);
        for role in [
            "book",
            "shelf-item",
            "plate",
            "bowl",
            "cup",
            "jug",
            "knife",
            "spoon",
            "fork",
            "chest",
            "bed",
        ] {
            assert!(
                kit.get(role).is_some(),
                "{style:?} has no family for {role}"
            );
        }
    }
}

/// The four village houses, dressed with every thing merged: every placement stands on a
/// socket of a piece of furniture and none on a floor, the dressed building meshes, and no
/// two of its faces fight for depth.
#[test]
fn the_dressed_village_houses_mesh_with_no_coplanar_overlap() {
    use ashlar::ThingMeta;
    use ashlar_showcase::parametric::{VILLAGE, dressed_house, village_dressing, village_spec};
    use ashlar_things::{Disposition, Placement};
    let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
    let mut counts = Vec::new();
    for (name, size, seed) in VILLAGE {
        let spec = village_spec(name, size, seed);
        let (_, furnished, placements, dressed) =
            dressed_house(&spec, &village_dressing(seed), &merged, "things")
                .unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
        assert!(!placements.is_empty(), "{name} is dressed");
        assert_eq!(dressed.merged, placements.len());
        for placement in &placements {
            assert!(
                placement.host.is_some() && placement.socket.is_some(),
                "{name}: {} stands on no furniture",
                placement.id
            );
            let room = furnished
                .rooms
                .iter()
                .find(|room| Some(&room.id) == placement.room.as_ref())
                .expect("a placement's room is furnished");
            let floor = room.approach.first().map_or(0.0, |a| a[1]);
            assert!(
                placement.pose.translation.y > floor + 0.1,
                "{name}: {} is on the floor",
                placement.id
            );
        }
        let meshed = mesh_building(&dressed.building, &ManifoldMesher::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let overlaps: Vec<String> = meshed
            .coplanar_overlaps()
            .iter()
            .filter(|o| !o.same_binding())
            .map(|o| format!("{} and {} at {:.3}", o.first, o.second, o.point))
            .collect();
        assert!(overlaps.is_empty(), "{name}:\n{}", overlaps.join("\n"));
        counts.push(format!("{name}: {} things", placements.len()));
    }
    println!("{}", counts.join("\n"));
}

#[test]
fn bindings_name_each_slot_once() {
    let bindings = things::bindings();
    let mut seen = BTreeSet::new();
    for (slot, key) in &bindings {
        assert!(
            seen.insert(*slot),
            "{slot} is bound twice, the second time to {key}"
        );
    }
    // Every slot a reference thing wears is bound, so a house that binds them dresses.
    let missing: Vec<String> = per_family(|family| {
        let mut missing = Vec::new();
        for request in requests(family) {
            let thing = family.make(&request).expect("made");
            for slot in thing.part.slots() {
                if !seen.contains(slot) {
                    missing.push(format!("{} wears {slot}", family.id()));
                }
            }
        }
        missing
    })
    .concat();
    assert!(missing.is_empty(), "unbound: {}", missing.join(", "));
}

/// The families the first things pass built, before `detail` was asked of every family.
const BEFORE_POPULATE: [&str; 18] = [
    "scifi:bunk",
    "scifi:cargo-case",
    "scifi:cartridge",
    "scifi:mug",
    "scifi:slate",
    "scifi:spork",
    "scifi:tray",
    "village:bed",
    "village:book",
    "village:bowl",
    "village:chest",
    "village:cup",
    "village:fork",
    "village:jug",
    "village:knife",
    "village:plate",
    "village:spoon",
    "village:tankard",
];

#[test]
fn every_new_family_takes_merged_detail_within_sixty_percent() {
    use ashlar_things::{ParamRange, Value};
    let problems: Vec<String> = per_family(|family| {
        if BEFORE_POPULATE.contains(&family.id()) {
            return Vec::new();
        }
        let takes = family.params().iter().any(|spec| {
            spec.name == "detail"
                && matches!(spec.range, ParamRange::Choice(names)
                    if names.contains(&"full") && names.contains(&"merged"))
        });
        if !takes {
            return vec![format!("{} has no `detail = full | merged`", family.id())];
        }
        let level = &family.class().ladder().0[0];
        let mut problems = Vec::new();
        for seed in 0..3 {
            let at = |detail: &str| {
                ThingRequest::seeded(seed).with_param("detail", Value::Choice(detail.into()))
            };
            let (full, merged) = (at("full"), at("merged"));
            let (a, b) = (family.footprint(&full), family.footprint(&merged));
            if a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1e-12) {
                problems.push(format!(
                    "{} seed {seed}: merged changes the footprint",
                    family.id()
                ));
            }
            let count = |request: &ThingRequest| triangles_at(&alone(family, request), level);
            let (f, m) = (count(&full), count(&merged));
            if m * 10 > f * 6 {
                problems.push(format!(
                    "{} seed {seed}: merged draws {m} triangles, over 60 % of full's {f}",
                    family.id()
                ));
            }
        }
        problems
    })
    .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_hook_lies_inside_its_thing() {
    let problems: Vec<String> = per_family(|family| {
        let mut problems = Vec::new();
        for request in requests(family) {
            let Some(hook) = family.hook(&request) else {
                continue;
            };
            let size = family.footprint(&request);
            let inside = hook[0].abs() <= size[0] * 0.5 + 1e-3
                && (-1e-3..=size[1] + 1e-3).contains(&hook[1])
                && (-1e-3..=size[2] + 1e-3).contains(&hook[2]);
            if !inside {
                problems.push(format!(
                    "{} {request:?}: its hook {hook:?} is outside {size:?}",
                    family.id(),
                ));
            }
        }
        problems
    })
    .concat();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
