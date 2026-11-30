use super::{Collision, Element, FLOOR, Geometry, PartBuilder, Plan, block};
use crate::city::storey::CAGE;
use ashlar::Pose;
use glam::DVec3;

/// The seeded cage family has a recessed foundation and a 4 mm weather sill.
pub(in crate::city) fn floor_drop(plan: &Plan) -> f64 {
    if plan.name == CAGE[0].name {
        FLOOR - 0.004
    } else {
        0.0
    }
}

fn rail(a: DVec3, b: DVec3, radius: f64) -> Geometry {
    let axis = b - a;
    Geometry::cylinder(radius, axis.length(), 10).placed(
        Pose::at(a.to_array()).rotated(glam::DQuat::from_rotation_arc(DVec3::Y, axis.normalize())),
    )
}

pub(super) fn entrance(mut part: PartBuilder, plan: &Plan, sill: f64) -> PartBuilder {
    let c = plan.width / 2.0;
    let add = |id: &str, shape, slot: &str, proxy| {
        Element::new(id, shape, slot).collision(proxy).lod_size(0.0)
    };
    if floor_drop(plan) > 0.0 {
        return part.element(add(
            "entrance-sill",
            block([3.18, FLOOR, sill + 0.108], [c - 1.59, 0.0, -0.10]),
            "concrete",
            Collision::Bounds,
        ));
    }
    let edge = -1.65;
    let high = c + 1.65;
    let low = high + 3.84;
    part = part.element(add(
        "entrance-landing",
        block([3.3, FLOOR, sill + 0.008 - edge], [c - 1.65, 0.0, edge]),
        "concrete",
        Collision::Bounds,
    ));
    let wedge = |z0, z1, bottom: [f64; 2], top: [f64; 2]| {
        Geometry::hull([z0, z1].into_iter().flat_map(|z| {
            [
                [high, bottom[0], z],
                [high, top[0], z],
                [low, bottom[1], z],
                [low, top[1], z],
            ]
        }))
    };
    part = part
        .element(add(
            "entrance-ramp",
            wedge(edge, -0.33, [0.0, 0.0], [FLOOR, 0.004]),
            "concrete",
            Collision::Hull,
        ))
        .element(add(
            "ramp-upstand",
            wedge(edge - 0.09, edge, [0.0, 0.0], [FLOOR + 0.11, 0.114]),
            "metal",
            Collision::Hull,
        ));
    // The landing forms the second tread. Both nosings wrap its leading edge.
    let width = 3.27;
    part = part.element(add(
        "entrance-tread-0",
        block([width, FLOOR / 2.0, 0.37], [c - 1.65, 0.0, edge - 0.37]),
        "concrete",
        Collision::Bounds,
    ));
    for (i, (z, y)) in [(edge - 0.37, FLOOR / 2.0), (edge, FLOOR)]
        .into_iter()
        .enumerate()
    {
        part = part.element(add(
            &format!("entrance-nosing-{i}"),
            block(
                [width - 0.04, 0.027, 0.05],
                [c - 1.63, y - 0.025, z - 0.012],
            ),
            "copper",
            Collision::None,
        ));
    }
    let x = c - 1.60;
    let foot = DVec3::new(x, 0.0, edge - 0.73);
    let head = DVec3::new(x, FLOOR, edge + 0.02);
    for (i, p) in [foot, head].into_iter().enumerate() {
        part = part.element(add(
            &format!("stair-post-{i}"),
            rail(p, p + DVec3::Y * 0.89, 0.028),
            "metal",
            Collision::Hull,
        ));
    }
    part.element(add(
        "stair-handrail",
        rail(foot + DVec3::Y * 0.91, head + DVec3::Y * 0.91, 0.038),
        "copper",
        Collision::Hull,
    ))
}
