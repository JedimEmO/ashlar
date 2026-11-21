//! The household families, each held to what it must read as: a barrel's staves and hoops, a
//! crock's glaze, a crate's and a cupboard's hinges, a sack on its base, a rug on the floor,
//! wall things on their wall, the catalogue's sizes, and wooden tableware in wood.
//!
//! The generic checks every family passes (the same twice, closed at every level, inside its
//! footprint, its sockets on it) are in `things.rs`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::manual_midpoint,
    reason = "positions in tenths of a millimetre, within a few metres; middles as sums halved"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use ashlar::{Axis, JointKind, LodPolicy, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::things::{self, gallery};
use ashlar_things::{Family, ThingRequest, Value};
use glam::DVec3;

/// The family `id`, from every reference family.
fn family(id: &str) -> std::sync::Arc<dyn Family> {
    things::families()
        .into_iter()
        .find(|family| family.id() == id)
        .unwrap_or_else(|| panic!("{id} is registered"))
}

/// The thing's elements meshed at level 0, by element id, in the part's frame.
fn meshed(family: &dyn Family, request: &ThingRequest) -> BTreeMap<String, Vec<DVec3>> {
    let thing = family
        .make(request)
        .unwrap_or_else(|error| panic!("{} {request:?}: {error}", family.id()));
    let building = gallery::building("test:thing", vec![(thing.part, Pose::default())])
        .unwrap_or_else(|error| panic!("{}: {error}", family.id()));
    let level = family.class().ladder().0[0];
    let building = building
        .simplified(&level)
        .expect("level 0 simplifies")
        .unwrap_or(building);
    let meshed = mesh_building(&building, &ManifoldMesher::default()).expect("the thing meshes");
    let mut out: BTreeMap<String, Vec<DVec3>> = BTreeMap::new();
    for elements in meshed.parts.values() {
        for element in elements {
            out.entry(element.id.clone())
                .or_default()
                .extend(element.mesh.positions.iter().copied());
        }
    }
    out
}

fn choice(value: &str) -> Value {
    Value::Choice(value.to_owned())
}

/// The radius of `p` off the vertical line through `[x, z]`.
fn radius(p: DVec3, x: f64, z: f64) -> f64 {
    (p.x - x).hypot(p.z - z)
}

/// Values sorted and split into runs wherever two neighbours are more than `gap` apart.
fn clusters(mut values: Vec<f64>, gap: f64) -> Vec<Vec<f64>> {
    values.sort_by(f64::total_cmp);
    let mut out: Vec<Vec<f64>> = Vec::new();
    for v in values {
        match out.last_mut() {
            Some(run) if v - run[run.len() - 1] <= gap => run.push(v),
            _ => out.push(vec![v]),
        }
    }
    out
}

#[test]
fn a_barrel_has_eighteen_stave_seams_and_four_hoops_on_its_bulge() {
    let barrel = family("village:barrel");
    let request = ThingRequest::seeded(3).with_param("size", choice("barrel"));
    let [_, h, d] = barrel.footprint(&request);
    let (cx, cz) = (0.0, d * 0.5);
    let elements = meshed(barrel.as_ref(), &request);
    let staves = &elements["staves"];
    // Round the bilge's band, the faces stand at the bilge and the seams' floors 1.5 mm in:
    // eighteen runs of angle where the wall dips.
    let rb = staves
        .iter()
        .filter(|p| (p.y - h * 0.5).abs() < 0.05)
        .map(|p| radius(*p, cx, cz))
        .fold(0.0, f64::max);
    let dips: Vec<f64> = staves
        .iter()
        .filter(|p| (p.y - h * 0.5).abs() < 0.05)
        .filter(|p| {
            let r = radius(**p, cx, cz);
            r < rb - 0.001 && r > rb - 0.004
        })
        .map(|p| (p.z - cz).atan2(p.x - cx).rem_euclid(2.0 * PI))
        .collect();
    let mut seams = clusters(dips, 0.02);
    // A seam on the cut between 2π and 0 is one seam.
    if seams.len() > 1
        && seams[0][0] < 0.02
        && seams[seams.len() - 1]
            .last()
            .is_some_and(|a| *a > 2.0 * PI - 0.02)
    {
        seams.pop();
    }
    assert_eq!(seams.len(), 18, "seams at the bilge: {}", seams.len());
    // Four hoops, each lying on the staves where it is: its outside at most 5 mm proud of
    // the staves' corners there, and its inside under the middle of their faces, so no gap
    // shows between hoop and stave.
    let mut rings: BTreeMap<i64, f64> = BTreeMap::new();
    for p in staves {
        let r = rings.entry((p.y * 1e4).round() as i64).or_insert(0.0);
        *r = r.max(radius(*p, cx, cz));
    }
    let rings: Vec<(f64, f64)> = rings
        .into_iter()
        .map(|(y, r)| (y as f64 * 1e-4, r))
        .filter(|(_, r)| *r > rb * 0.8)
        .collect();
    let staves_at = |y: f64| -> f64 {
        let below = rings
            .iter()
            .rfind(|(ry, _)| *ry <= y)
            .copied()
            .unwrap_or(rings[0]);
        let above = rings
            .iter()
            .find(|(ry, _)| *ry >= y)
            .copied()
            .unwrap_or(rings[rings.len() - 1]);
        if (above.0 - below.0).abs() < 1e-9 {
            below.1
        } else {
            below.1 + (above.1 - below.1) * (y - below.0) / (above.0 - below.0)
        }
    };
    let hoops = &elements["hoops"];
    let bands = clusters(hoops.iter().map(|p| p.y).collect(), 0.05);
    assert_eq!(bands.len(), 4, "hoops: {}", bands.len());
    for band in &bands {
        let y = (band[0] + band[band.len() - 1]) * 0.5;
        let near: Vec<DVec3> = hoops
            .iter()
            .copied()
            .filter(|p| (p.y - y).abs() < 0.02)
            .collect();
        let inner = near
            .iter()
            .map(|p| radius(*p, cx, cz))
            .fold(f64::INFINITY, f64::min);
        // How far each point of the hoop stands off the staves at its own height.
        let proud: Vec<f64> = near
            .iter()
            .map(|p| radius(*p, cx, cz) - staves_at(p.y))
            .collect();
        let most = proud.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let face = staves_at(y) * (PI / 18.0).cos();
        assert!(
            (0.0..=0.006).contains(&most),
            "the hoop at {y:.3} stands {most:.4} off the staves"
        );
        assert!(
            inner < face,
            "the hoop at {y:.3} has its inside at {inner:.4}, off the faces at {face:.4}"
        );
    }
}

#[test]
fn a_crocks_glaze_meets_its_body_on_one_ring() {
    let crock = family("village:crock");
    for seed in 0..4 {
        let request = ThingRequest::seeded(seed)
            .with_param("glaze", choice("upper"))
            .with_state("lid", "off");
        let elements = meshed(crock.as_ref(), &request);
        let (body, glaze) = (&elements["body"], &elements["glaze"]);
        let top = body.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        let key = |p: &DVec3| [(p.x * 1e5).round() as i64, (p.z * 1e5).round() as i64];
        let ring: BTreeSet<[i64; 2]> = body
            .iter()
            .filter(|p| (p.y - top).abs() < 1e-7)
            .map(key)
            .collect();
        let under: BTreeSet<[i64; 2]> = glaze
            .iter()
            .filter(|p| (p.y - top).abs() < 1e-7)
            .map(key)
            .collect();
        assert!(!ring.is_empty(), "seed {seed}: the body has a top");
        assert!(
            ring.is_subset(&under),
            "seed {seed}: {} of the body's top ring are not on the glaze's foot",
            ring.difference(&under).count()
        );
        // The glaze reaches below its line by its drip lip and no more.
        let lowest = glaze.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!(
            lowest >= top - 0.0031,
            "seed {seed}: the glaze runs {:.4} m under its line",
            top - lowest
        );
    }
}

#[test]
fn a_crate_lid_opens_on_a_hinge_named_lid() {
    let crate_family = family("village:crate");
    let request = ThingRequest::seeded(1)
        .with_param("stack", Value::Int(2))
        .with_state("lid", "hinged");
    let thing = crate_family.make(&request).expect("a hinged crate");
    let joint = thing
        .part
        .joints
        .iter()
        .find(|joint| joint.id == "lid")
        .expect("a joint named lid");
    let JointKind::Hinge { axis, limits } = joint.kind else {
        panic!("the lid is a hinge: {:?}", joint.kind);
    };
    assert_eq!(axis, Axis::X);
    assert!(limits[0] <= 0.0 && limits[1] >= 1.5, "{limits:?}");
    // The hinge is on the top crate's back edge.
    let [_, u, d] = crate_family.footprint(&request);
    let at = joint.frame.translation;
    assert!(
        at.z.abs() < d * 0.2 && at.y > u * 0.5,
        "the hinge at {at:?}"
    );
    let on: Vec<&str> = thing
        .part
        .elements
        .iter()
        .filter(|e| e.joint.as_deref() == Some("lid"))
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(on, ["lid"], "the lid's boards are on the joint");
    assert!(thing.part.sockets.iter().any(|s| s.id == "inside"));
    // Shut, it has no joint and a top to stand things on.
    let shut = crate_family
        .make(&ThingRequest::seeded(1).with_state("lid", "on"))
        .expect("a crate");
    assert_eq!(shut.part.joints.len(), 0, "a shut crate has no joint");
    assert!(shut.part.sockets.iter().any(|s| s.id == "top"));
}

#[test]
fn a_cupboards_doors_hinge_and_its_shelves_are_inside_it() {
    let cupboard = family("village:cupboard");
    for doors in ["shut", "ajar", "open"] {
        let request = ThingRequest::seeded(2).with_state("doors", doors);
        let thing = cupboard.make(&request).expect("a cupboard");
        let [w, _, d] = cupboard.footprint(&request);
        for id in ["door-left", "door-right"] {
            let joint = thing
                .part
                .joints
                .iter()
                .find(|joint| joint.id == id)
                .unwrap_or_else(|| panic!("{doors}: no {id}"));
            assert!(
                matches!(joint.kind, JointKind::Hinge { axis: Axis::Y, .. }),
                "{id}: {:?}",
                joint.kind
            );
            // On the door's outer edge, at the front.
            let at = joint.frame.translation;
            assert!(
                at.x.abs() > w * 0.35 && at.z > d * 0.8,
                "{id} hinged at {at:?}"
            );
            let door = thing
                .part
                .elements
                .iter()
                .find(|e| e.id == id)
                .expect("a door");
            assert_eq!(door.joint.as_deref(), Some(id));
        }
        // Each door opens outward: the leaf's inner edge comes forward as it turns.
        let elements = meshed(cupboard.as_ref(), &request);
        let leaf = &elements["door-left"];
        let joint = thing
            .part
            .joints
            .iter()
            .find(|j| j.id == "door-left")
            .expect("left");
        let turn = joint.frame.rotation
            * glam::DQuat::from_rotation_y(0.5)
            * joint.frame.rotation.inverse();
        let inner = leaf
            .iter()
            .copied()
            .fold(DVec3::splat(f64::NEG_INFINITY), |a, p| {
                if p.x > a.x { p } else { a }
            });
        let moved = joint.frame.translation + turn * (inner - joint.frame.translation);
        assert!(
            moved.z > inner.z + 0.05,
            "{doors}: the left door swings back into the carcass: {inner:?} to {moved:?}"
        );
        // The carcass's front, under its cornice: where the doors close.
        let front = elements["carcass"]
            .iter()
            .filter(|p| p.y < 0.5)
            .map(|p| p.z)
            .fold(f64::NEG_INFINITY, f64::max);
        for k in 0..3 {
            let socket = thing
                .part
                .sockets
                .iter()
                .find(|s| s.id == format!("shelf-{k}"))
                .unwrap_or_else(|| panic!("shelf-{k}"));
            let surface = socket.surface.as_ref().expect("a surface");
            let p = socket.pose.translation;
            assert!(
                p.x.abs() + surface.size[0] * 0.5 < w * 0.5 - 0.03
                    && p.z + surface.size[1] * 0.5 < front,
                "shelf-{k} at {p:?} {:?} is not inside the carcass of {w} wide, its front at {front}",
                surface.size
            );
        }
    }
}

#[test]
fn a_sack_stands_on_its_base_within_a_centimetre() {
    let sack = family("village:sack");
    for fill in ["full", "half", "slumped"] {
        for seed in 0..4 {
            let request = ThingRequest::seeded(seed).with_state("fill", fill);
            let [a, _, _] = sack.footprint(&request);
            let body = &meshed(sack.as_ref(), &request)["body"];
            let lowest = body.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            assert!(
                (-0.001..=0.01).contains(&lowest),
                "{fill} {seed}: its lowest point is at {lowest:.4}"
            );
            let foot: Vec<f64> = body
                .iter()
                .filter(|p| p.y < lowest + 0.01)
                .map(|p| p.x)
                .collect();
            let span = foot.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - foot.iter().copied().fold(f64::INFINITY, f64::min);
            assert!(
                span > a * 0.5,
                "{fill} {seed}: it stands on {span:.3} of its {a:.3}"
            );
        }
    }
}

#[test]
fn a_rug_lies_within_three_millimetres_of_the_floor_but_its_ridges() {
    let rug = family("village:rug");
    for seed in 0..4 {
        let request = ThingRequest::seeded(seed);
        let [w, _, d] = rug.footprint(&request);
        let elements = meshed(rug.as_ref(), &request);
        // The lowest point of the rug in each 10 cm square of its plan.
        let mut lowest: BTreeMap<(i64, i64), f64> = BTreeMap::new();
        for p in &elements["rug"] {
            let cell = ((p.x / 0.1).floor() as i64, (p.z / 0.1).floor() as i64);
            let y = lowest.entry(cell).or_insert(f64::INFINITY);
            *y = y.min(p.y);
        }
        let all = lowest.len();
        let flat = lowest.values().filter(|y| **y <= 0.003).count();
        assert!(
            lowest.values().all(|y| *y >= -0.0005),
            "seed {seed}: under the floor"
        );
        assert!(
            flat * 10 >= all * 7,
            "seed {seed}: only {flat} of {all} squares lie on the floor"
        );
        assert!(
            elements["fringe"].iter().all(|p| p.y <= 0.003),
            "seed {seed}: the fringe lifts"
        );
        let _ = (w, d);
    }
}

#[test]
fn every_wall_thing_has_its_back_on_z_zero() {
    for id in [
        "village:shelf",
        "village:peg-rail",
        "village:picture",
        "village:utensil-rail",
        "village:onion-string",
        "village:herb-bundle",
        "village:wall-hanging",
        "village:cloak",
    ] {
        let thing = family(id);
        for seed in 0..3 {
            let request = ThingRequest::seeded(seed);
            let back = meshed(thing.as_ref(), &request)
                .values()
                .flatten()
                .map(|p| p.z)
                .fold(f64::INFINITY, f64::min);
            assert!(
                back.abs() <= 0.001,
                "{id} {seed}: its back is at z {back:.4}"
            );
        }
    }
}

#[test]
fn the_catalogue_sizes_fit_the_rebuilt_families() {
    // The household catalogue's barrels, crates and rug, as `household.rs` sizes them.
    let barrel = family("village:barrel")
        .footprint(&ThingRequest::seeded(0).with_param("size", choice("barrel")));
    for (k, limit) in [0.60, 0.90, 0.60].into_iter().enumerate() {
        assert!(
            barrel[k] <= limit && barrel[k] >= limit - 0.11,
            "the barrel is {barrel:?}"
        );
    }
    let crates = family("village:crate").footprint(
        &ThingRequest::seeded(0)
            .with_param("width", Value::Float(0.80))
            .with_param("depth", Value::Float(0.60))
            .with_param("height", Value::Float(0.35))
            .with_param("stack", Value::Int(2)),
    );
    for (got, want) in crates.iter().zip([0.80, 0.70, 0.60]) {
        assert!((got - want).abs() < 1e-9, "the crates are {crates:?}");
    }
    let made = family("village:crate")
        .make(
            &ThingRequest::seeded(0)
                .with_param("width", Value::Float(0.80))
                .with_param("depth", Value::Float(0.60))
                .with_param("height", Value::Float(0.35))
                .with_param("stack", Value::Int(2)),
        )
        .expect("two crates");
    assert_eq!(made.meta.bounds, [[-0.40, 0.0, 0.0], [0.40, 0.70, 0.60]]);
    let rug = family("village:rug").footprint(
        &ThingRequest::seeded(0)
            .with_param("width", Value::Float(1.80))
            .with_param("depth", Value::Float(1.25)),
    );
    assert!(
        (rug[0] - 1.80).abs() < 1e-9 && (rug[2] - 1.25).abs() < 1e-9,
        "the rug is {rug:?}"
    );
}

#[test]
fn wooden_ware_wears_the_wood_slot() {
    for id in ["village:plate", "village:bowl", "village:cup"] {
        let ware = family(id);
        for seed in 0..3 {
            let plain = ThingRequest::seeded(seed);
            let wood = plain.clone().with_param("ware", choice("wood"));
            let slots = |request: &ThingRequest| -> BTreeSet<String> {
                ware.make(request)
                    .expect("made")
                    .part
                    .elements
                    .iter()
                    .map(|e| e.material_slot.clone())
                    .collect()
            };
            assert_eq!(
                slots(&wood),
                BTreeSet::from(["furniture_inner".to_owned()]),
                "{id} {seed}"
            );
            assert_eq!(
                slots(&plain),
                BTreeSet::from(["ceramic".to_owned()]),
                "{id} {seed}"
            );
            assert_eq!(ware.footprint(&wood), ware.footprint(&plain), "{id} {seed}");
            // An unset `ware` is the earthenware it always was, and is drawn from no stream.
            let earthen = plain.clone().with_param("ware", choice("earthenware"));
            assert_eq!(
                ron::to_string(&ware.make(&earthen).expect("made").part).expect("writes"),
                ron::to_string(&ware.make(&plain).expect("made").part).expect("writes"),
                "{id} {seed}"
            );
        }
    }
}

#[test]
fn a_size_share_pins_every_unset_dimension() {
    let bench = family("village:bench");
    let at = |share: f64| ThingRequest::seeded(5).with_param("size", Value::Float(share));
    assert_eq!(bench.footprint(&at(0.0)), [1.0, 0.42, 0.26]);
    let large = bench.footprint(&at(1.0));
    for (got, want) in large.iter().zip([1.8, 0.46, 0.32]) {
        assert!((got - want).abs() < 1e-12, "{large:?}");
    }
    // A dimension set by hand keeps its value; the rest follow the share.
    let set = bench.footprint(&at(1.0).with_param("length", Value::Float(1.2)));
    assert!(
        (set[0] - 1.2).abs() < 1e-12 && (set[2] - 0.32).abs() < 1e-12,
        "{set:?}"
    );
    // Unset, the seed draws what it always drew.
    let drawn = bench.footprint(&ThingRequest::seeded(5));
    assert_ne!(drawn, bench.footprint(&at(0.0)));
    assert_eq!(drawn, bench.footprint(&ThingRequest::seeded(5)));
}

/// The triangles each household family draws at every level, at full and merged detail, for
/// its default seed and the most it draws over twelve. Run with `--ignored --nocapture`; the
/// report quotes it.
#[test]
#[ignore = "a table for the report, not a check"]
fn triangle_table() {
    let ids = [
        "village:crock",
        "village:bottle",
        "village:basket",
        "village:sack",
        "village:barrel",
        "village:bucket",
        "village:crate",
        "village:board",
        "village:loaf",
        "village:cheese",
        "village:onion-string",
        "village:herb-bundle",
        "village:utensil-rail",
        "village:butter-churn",
        "village:stool",
        "village:bench",
        "village:trestle",
        "village:shelf",
        "village:cupboard",
        "village:ladder",
        "village:peg-rail",
        "village:picture",
        "village:rug",
        "village:wall-hanging",
        "village:cloak",
        "village:hat",
        "village:spinning-wheel",
    ];
    let count = |family: &dyn Family, request: &ThingRequest, level: &LodPolicy| -> usize {
        let thing = family.make(request).expect("made");
        let building =
            gallery::building("test:thing", vec![(thing.part, Pose::default())]).expect("builds");
        let Some(simplified) = building.simplified(level).expect("simplifies") else {
            return 0;
        };
        mesh_building(&simplified, &ManifoldMesher::default())
            .expect("meshes")
            .pieces()
            .map(|piece| piece.mesh.triangle_count())
            .sum()
    };
    println!(
        "| family | class | full L0 / L1 / L2 (seed 0) | merged L0 / L1 / L2 (seed 0) | full L0 worst of 12 | merged L0 worst of 12 |"
    );
    println!("| --- | --- | --- | --- | --- | --- |");
    for id in ids {
        let family = family(id);
        let ladder = family.class().ladder().0;
        let at = |detail: &str, seed: u64| {
            ThingRequest::seeded(seed).with_param("detail", choice(detail))
        };
        let levels = |detail: &str| -> String {
            ladder
                .iter()
                .map(|level| count(family.as_ref(), &at(detail, 0), level).to_string())
                .collect::<Vec<_>>()
                .join(" / ")
        };
        let worst = |detail: &str| -> usize {
            (0..12)
                .map(|seed| count(family.as_ref(), &at(detail, seed), &ladder[0]))
                .max()
                .unwrap_or(0)
        };
        println!(
            "| `{id}` | {} | {} | {} | {} | {} |",
            family.class().id,
            levels("full"),
            levels("merged"),
            worst("full"),
            worst("merged")
        );
    }
}
