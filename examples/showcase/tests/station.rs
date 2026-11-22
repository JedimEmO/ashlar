//! The station kit: every part validates and meshes closed, and a bulkhead's
//! leaves cover its opening shut and clear it open.

mod common;

use ashlar::glam::DVec3;
use ashlar::{Building, Instance, Part, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::scifi::station::{self, doors};

/// `part` alone in a building with every station slot bound.
fn alone(part: &Part) -> Building {
    let mut builder = Building::builder(format!("test:{}", part.id))
        .part(part.clone())
        .instance(Instance::new("it", &part.id));
    for (slot, key) in station::PALETTE {
        builder = builder.material(slot, key);
    }
    builder.build().expect("the part builds alone")
}

#[test]
fn every_kit_part_validates_and_meshes_closed() {
    let parts = station::parts().expect("the kit validates");
    assert!(parts.len() >= 20, "{} parts", parts.len());
    let mut open = Vec::new();
    for part in &parts {
        let meshed = mesh_building(&alone(part), &ManifoldMesher::default())
            .unwrap_or_else(|error| panic!("{} does not mesh: {error}", part.id));
        open.extend(common::open_elements(&meshed));
        for elements in meshed.parts.values() {
            for element in elements {
                assert!(
                    element.mesh.triangle_count() > 0,
                    "{}/{} meshes empty",
                    part.id,
                    element.id
                );
            }
        }
    }
    assert_eq!(open, Vec::<String>::new(), "open elements");
}

/// The box an element's geometry bounds, with `offset` along `X`.
fn bounds(part: &Part, element: &str, offset: f64) -> [DVec3; 2] {
    let found = part
        .elements
        .iter()
        .find(|e| e.id == element)
        .unwrap_or_else(|| panic!("{} has no {element}", part.id));
    let [lo, hi] = found.geometry.bounds().expect("bounded");
    let shift = DVec3::new(offset, 0.0, 0.0);
    [lo + shift, hi + shift]
}

#[test]
fn bulkhead_leaves_cover_the_opening_shut_and_clear_it_open() {
    let part = doors::bulkhead("test:bulkhead", "door", doors::Bulkhead::Door).expect("builds");
    let [w, h] = doors::BULKHEAD;
    let half = w * 0.5;
    let joint = |id: &str| part.joint(id).expect("a slider");
    for (leaf, open) in [
        ("leaf-a", -doors::BULKHEAD_SLIDE),
        ("leaf-b", doors::BULKHEAD_SLIDE),
    ] {
        assert_eq!(joint(leaf).closes, vec!["door".to_owned()]);
        // Open, the leaf is clear of the opening's prism and inside its
        // housing.
        let [lo, hi] = bounds(&part, leaf, open);
        assert!(
            hi.x <= -half + 1e-9 || lo.x >= half - 1e-9,
            "{leaf} open spans {lo} {hi}"
        );
        let housing = if open < 0.0 {
            "housing-west"
        } else {
            "housing-east"
        };
        let [hlo, hhi] = bounds(&part, housing, 0.0);
        assert!(
            lo.x >= hlo.x - 1e-9
                && hi.x <= hhi.x + 1e-9
                && lo.z >= hlo.z - 1e-9
                && hi.z <= hhi.z + 1e-9,
            "{leaf} open {lo} {hi} outside its housing {hlo} {hhi}"
        );
    }
    // Shut, the two leaves together reach across the whole opening and up
    // to its head, with no gap between them at any height.
    let [alo, ahi] = bounds(&part, "leaf-a", 0.0);
    let [blo, bhi] = bounds(&part, "leaf-b", 0.0);
    assert!(alo.x <= -half && bhi.x >= half, "{alo} {bhi}");
    assert!(alo.y < 0.03 && ahi.y >= h - 1e-9 && blo.y < 0.03 && bhi.y >= h - 1e-9);
    let meshed = mesh_building(&alone(&part), &ManifoldMesher::default()).expect("meshes");
    for y in [0.3, 1.0, 1.5, 2.0] {
        for x in [-0.6, -0.2, -0.031, 0.0, 0.031, 0.2, 0.6] {
            let hit = meshed.pick_ray(DVec3::new(x, y, 1.0), DVec3::new(0.0, 0.0, -1.0));
            assert!(
                hit.is_some_and(|hit| hit.picked.element.starts_with("leaf-")),
                "a ray at x {x}, y {y} passes the shut leaves"
            );
        }
    }
    // The frame stands proud of the wall and the threshold reaches back
    // across the collar.
    let [_, head] = bounds(&part, "head", 0.0);
    assert!(head.z >= 0.15);
    let [slo, shi] = bounds(&part, "sill", 0.0);
    assert!(shi.z - slo.z >= 0.6 - 1e-9 && shi.x - slo.x >= 1.6 - 1e-9);
}

#[test]
fn a_seal_has_no_joints_and_a_hatch_slides_into_its_housing() {
    let seal = doors::bulkhead("test:seal", "door", doors::Bulkhead::Seal).expect("builds");
    assert_eq!(seal.joints.len(), 0, "a seal does not move");
    // A seal says so on its leaves, at head height, where a doorway's length
    // away sees it; a door does not.
    let red_bars = |part: &Part| {
        part.elements
            .iter()
            .filter(|e| e.material_slot == "lamp-red" && e.id.starts_with("leaf-"))
            .filter_map(|e| e.geometry.bounds())
            .filter(|[lo, hi]| lo.y > 1.5 && hi.y < doors::BULKHEAD[1])
            .count()
    };
    assert_eq!(red_bars(&seal), 2, "a red bar on each leaf");
    let door = doors::bulkhead("test:door", "door", doors::Bulkhead::Door).expect("builds");
    assert_eq!(red_bars(&door), 0);
    // An arch's shutter covers the arch whole, on the room's side of its
    // frame, with its red bar facing back through the arch.
    let (half, [w, h]) = (0.075, [1.8, 2.2]);
    let shutter = doors::arch_seal("test:arch-seal", w, h, half).expect("builds");
    let [lo, hi] = bounds(&shutter, "shutter", 0.0);
    assert!(lo.x <= -w * 0.5 && hi.x >= w * 0.5 && lo.y < 0.02 && hi.y >= h);
    assert!(
        lo.z >= half + 0.07,
        "clear of the arch frame's front at {lo}"
    );
    let [blo, _] = bounds(&shutter, "sealed", 0.0);
    assert!(blo.z < lo.z, "the bar stands on the arch's side");
    let spec = doors::Hatch {
        width: 1.0,
        housing: 1.1,
        side: 1.0,
        sliding: true,
    };
    let hatch = doors::hatch("test:hatch", "door", 0.075, spec).expect("builds");
    let joint = hatch.joint("leaf").expect("a slider");
    assert_eq!(joint.closes, vec!["door".to_owned()]);
    let [lo, hi] = bounds(&hatch, "leaf", spec.width);
    let [hlo, hhi] = bounds(&hatch, "housing", 0.0);
    assert!(
        lo.x >= 0.5 - 1e-9,
        "the open leaf still crosses the opening at {lo}"
    );
    assert!(
        lo.x >= hlo.x - 1e-9 && hi.x <= hhi.x + 1e-9,
        "{lo} {hi} {hlo} {hhi}"
    );
}

/// The open bunk the cabins ask for, in each of its bedding states.
fn bunk_requests() -> Vec<ashlar_things::ThingRequest> {
    use ashlar_things::{ThingRequest, Value};
    let mut out = Vec::new();
    for (seed, bedding, head) in [
        (0, "made", "right"),
        (1, "slept-in", "right"),
        (2, "stripped", "right"),
        (3, "slept-in", "right"),
        (3, "slept-in", "left"),
    ] {
        let mut request = ThingRequest::seeded(seed)
            .with_state("bedding", bedding)
            .with_state("head", head);
        request
            .params
            .insert("shell".into(), Value::Choice("open".into()));
        request.params.insert("drawers".into(), Value::Int(2));
        out.push(request);
    }
    out
}

#[test]
fn the_rebuilt_bunk_passes_the_family_scaffold() {
    use ashlar_showcase::things::{self, bed::Bunk};
    use ashlar_things::Family;
    let family = Bunk::new();
    let (ladder, _) = family.class().ladder();
    for request in bunk_requests() {
        // The same twice, each made afresh.
        let first = things::shapes::fresh(|| family.make(&request)).expect("made");
        let second = things::shapes::fresh(|| family.make(&request)).expect("made again");
        let text = |thing: &ashlar_things::Thing| ron::to_string(&thing.part).expect("writes");
        assert_eq!(
            text(&first),
            text(&second),
            "{request:?} differs made twice"
        );
        // An open frame of tube, a curtain, drawers and a head shelf to stand
        // things on.
        for id in ["tubes", "curtain", "drawers", "shelf", "mattress", "pillow"] {
            assert!(
                first.part.elements.iter().any(|e| e.id == id),
                "{request:?} has no {id}"
            );
        }
        let top = first
            .part
            .sockets
            .iter()
            .find(|s| s.id == "top")
            .expect("a head shelf socket");
        assert!(top.surface.is_some());
        // It fills its footprint and no more, and meshes closed at every level.
        let building =
            things::gallery::building("test:bunk", vec![(first.part.clone(), Pose::default())])
                .expect("builds");
        let meshed = mesh_building(&building, &ManifoldMesher::default()).expect("meshes");
        let open = common::open_elements(&meshed);
        assert!(open.is_empty(), "{request:?}: {open:?}");
        let [length, height, depth] = family.footprint(&request);
        let (mut low, mut high) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for piece in meshed.pieces() {
            for p in &piece.mesh.positions {
                let p = piece.pose.transform_point(*p);
                low = low.min(p);
                high = high.max(p);
            }
        }
        let want = [
            DVec3::new(-length * 0.5, 0.0, 0.0),
            DVec3::new(length * 0.5, height, depth),
        ];
        assert!(
            (low - want[0]).abs().max_element() <= 0.005
                && (high - want[1]).abs().max_element() <= 0.005,
            "{request:?}: drawn {low} to {high}, footprint {want:?}"
        );
        for policy in ladder.iter().skip(1) {
            let simplified = building
                .simplified(policy)
                .expect("simplifies")
                .expect("draws");
            let meshed = mesh_building(&simplified, &ManifoldMesher::default()).expect("meshes");
            let open = common::open_elements(&meshed);
            assert!(open.is_empty(), "{request:?} at a coarser level: {open:?}");
        }
    }
}

/// The seed the station's content step gives a thing of `id`.
fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// How far an element of `part` reaches up, from its lowest point to its
/// highest.
fn rise(part: &Part, element: &str) -> f64 {
    let [lo, hi] = bounds(part, element, 0.0);
    hi.y - lo.y
}

#[test]
fn a_slept_in_bunk_is_rucked_and_its_pillow_plump() {
    use ashlar_showcase::things::{self, bed::Bunk};
    use ashlar_things::Family;
    let family = Bunk::new();
    let mut requests = bunk_requests();
    let mut cabin = requests[4].clone();
    cabin.seed = seed_of("cabin-1/bunk");
    requests.push(cabin);
    for request in requests.iter().filter(|r| r.state["bedding"] != "stripped") {
        let thing = things::shapes::fresh(|| family.make(request)).expect("made");
        // A blanket that fell back to the flat sheet the drape keeps last
        // lies under 2 cm from its lowest point to its highest; kicked back
        // over where she lay it stands more than 5 cm, and made it hangs
        // over the mattress's sides.
        let blanket = rise(&thing.part, "blanket");
        assert!(
            blanket > 0.05,
            "seed {} {}: the blanket rises {blanket:.4} m",
            request.seed,
            request.state["bedding"]
        );
        let pillow = rise(&thing.part, "pillow");
        assert!(
            pillow > 0.1,
            "seed {}: the pillow is {pillow:.4} m",
            request.seed
        );
    }
}

#[test]
fn a_bunk_made_head_left_is_its_mirror() {
    use ashlar_showcase::things::{self, bed::Bunk};
    use ashlar_things::Family;
    let family = Bunk::new();
    let requests = bunk_requests();
    let (right, left) = (&requests[3], &requests[4]);
    let made = |request| things::shapes::fresh(|| family.make(request)).expect("made");
    let (right, left) = (made(right), made(left));
    // The pillow, the head shelf and its socket change ends, and nothing
    // else of the bunk moves: its footprint is the same both ways.
    for id in ["pillow", "shelf", "light"] {
        let r = right
            .part
            .elements
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("no {id} head right"));
        let l = left
            .part
            .elements
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("no {id} head left"));
        let [rlo, rhi] = r.geometry.bounds().expect("bounded");
        let [llo, lhi] = l.geometry.bounds().expect("bounded");
        assert!(rlo.x > 0.0, "{id} is at the right-hand end");
        assert!(
            (llo.x + rhi.x).abs() < 1e-6 && (lhi.x + rlo.x).abs() < 1e-6,
            "{id}: {rlo} {rhi} against {llo} {lhi}"
        );
        assert!((llo.y - rlo.y).abs() < 1e-6 && (llo.z - rlo.z).abs() < 1e-6);
    }
    let socket = |thing: &ashlar_things::Thing| {
        thing
            .part
            .sockets
            .iter()
            .find(|s| s.id == "top")
            .expect("a head shelf")
            .pose
            .translation
    };
    assert!(socket(&right).x > 0.0);
    assert!((socket(&left).x + socket(&right).x).abs() < 1e-9);
    assert_eq!(
        family.footprint(&requests[3]),
        family.footprint(&requests[4])
    );
}
