//! The corporate tower's facade, placed by a grammar, against the hand-written
//! ring it replaced.
//!
//! The oracle below is the old `ring`-based assembly, copied from
//! `corporate.rs` as it stood before the grammar. It holds the instances only,
//! which is everything the grammar decides: ids, parts, overrides and poses.
use ashlar::glam::{DQuat, DVec3};
use ashlar::{Instance, Pose};
use ashlar_showcase::corporate;

const STOREY: f64 = 3.8;
const PODIUM: f64 = 6.45;

fn ring(
    mut out: Vec<Instance>,
    level: u32,
    origin: [f64; 3],
    bays: [u32; 2],
    podium: bool,
) -> Vec<Instance> {
    let width = f64::from(bays[0]) * 4.0;
    let depth = f64::from(bays[1]) * 4.0;
    for (side, count, corner, angle) in [
        ("front", bays[0], [0.0, 0.0, 0.0], 0.0),
        ("back", bays[0], [width, 0.0, depth], std::f64::consts::PI),
        (
            "left",
            bays[1],
            [0.0, 0.0, depth],
            std::f64::consts::FRAC_PI_2,
        ),
        (
            "right",
            bays[1],
            [width, 0.0, 0.0],
            -std::f64::consts::FRAC_PI_2,
        ),
    ] {
        let rotation = DQuat::from_rotation_y(angle);
        for bay in 0..count {
            if podium && side == "front" && (bay == 1 || bay == 2) {
                continue;
            }
            let at = DVec3::from_array(origin)
                + DVec3::from_array(corner)
                + rotation * DVec3::new(f64::from(bay) * 4.0, 0.0, 0.0);
            let mut instance = Instance::new(
                format!("{level}-{side}-{bay}"),
                if podium {
                    "metro:podium"
                } else {
                    "metro:curtain"
                },
            )
            .placed(Pose::at(at.to_array()).rotated(rotation));
            if !podium && (bay + level).is_multiple_of(3) {
                instance = instance.material("glass", "showcase:occupied-glass");
            }
            out.push(instance);
        }
    }
    out
}

/// The instances the old `corporate::building(storeys)` placed, in its order.
fn oracle(storeys: u32) -> Vec<Instance> {
    let mut out = ring(Vec::new(), 0, [0.0, 0.0, 0.0], [4, 3], true);
    out.push(Instance::new("base", "metro:base"));
    out.push(Instance::new("lobby", "metro:lobby").placed(Pose::at([4.0, 0.0, 0.0])));
    out.push(Instance::new("podium-cap", "metro:podium-cap").placed(Pose::at([0.0, 6.0, 0.0])));
    out.push(Instance::new("core-base", "metro:core-base").placed(Pose::at([13.35, 0.0, 5.0])));
    out.push(Instance::new("identity", "metro:identity").placed(Pose::at([4.5, 6.48, -0.52])));
    for floor in 0..storeys {
        let y = PODIUM + f64::from(floor) * STOREY;
        out = ring(out, floor + 1, [2.0, y, 2.0], [3, 2], false);
        out.push(
            Instance::new(format!("core-{floor}"), "metro:service-riser")
                .placed(Pose::at([13.35, y, 5.0])),
        );
    }
    let roof = PODIUM + f64::from(storeys) * STOREY;
    out.push(Instance::new("tower-cap", "metro:tower-cap").placed(Pose::at([2.0, roof, 2.0])));
    out.push(Instance::new("core-crown", "metro:core-crown").placed(Pose::at([13.35, roof, 5.0])));
    out.push(Instance::new("roof-plant", "metro:plant").placed(Pose::at([5.0, roof + 0.5, 4.0])));
    for (i, (at, yaw)) in [
        ([2.0, roof + 0.5, 2.0], 0.0),
        ([6.0, roof + 0.5, 2.0], 0.0),
        ([10.0, roof + 0.5, 2.0], 0.0),
        ([14.0, roof + 0.5, 10.0], std::f64::consts::PI),
        ([10.0, roof + 0.5, 10.0], std::f64::consts::PI),
        ([6.0, roof + 0.5, 10.0], std::f64::consts::PI),
    ]
    .into_iter()
    .enumerate()
    {
        out.push(
            Instance::new(format!("rail-{i}"), "metro:rail")
                .placed(Pose::at(at).rotated(DQuat::from_rotation_y(yaw))),
        );
    }
    out
}

#[test]
fn the_grammar_places_the_hand_written_ring() {
    for storeys in [1, 4, 40] {
        let built = corporate::building(storeys).expect("the tower builds");
        let mut got = built.recipe().instances.clone();
        let mut want = oracle(storeys);
        assert_eq!(got.len(), want.len(), "{storeys} storeys: instance count");

        // In order: the same list, so the same recipe and the same cooked bytes.
        let order = |list: &[Instance]| list.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            order(&got),
            order(&want),
            "{storeys} storeys: instance order"
        );

        got.sort_by(|a, b| a.id.cmp(&b.id));
        want.sort_by(|a, b| a.id.cmp(&b.id));
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(g.id, w.id);
            assert_eq!(g.part, w.part, "{}", g.id);
            assert_eq!(g.materials, w.materials, "{}", g.id);
            assert_eq!(g.group, w.group, "{}", g.id);
            assert!(
                g.pose.translation.abs_diff_eq(w.pose.translation, 1e-12),
                "{}: at {} not {}",
                g.id,
                g.pose.translation,
                w.pose.translation
            );
            assert!(
                g.pose.rotation.abs_diff_eq(w.pose.rotation, 1e-12),
                "{}: turned {} not {}",
                g.id,
                g.pose.rotation,
                w.pose.rotation
            );
            assert_eq!(g, w, "{}: bit for bit", g.id);
        }
    }
}
