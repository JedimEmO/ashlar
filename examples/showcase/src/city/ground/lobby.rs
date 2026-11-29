use super::{
    FLOOR, FRAC_PI_2, Geometry, LINER, Layout, Part, PartBuilder, Plan, Pose, ValidationError, at,
    block, inside, plate, print, solid, spot,
};

pub(super) fn lift_finish(mut part: PartBuilder, plan: &Plan, z: f64) -> PartBuilder {
    let c = plan.width * 0.5;
    // A sunrise in three bands of glazed tile marks the lift landing.
    let panel = block([4.18, 1.72, 0.065], [c - 2.09, FLOOR + 2.59, z - 0.078]);
    part = part.element(inside("lift-frieze", panel, "ink"));
    for (i, r) in [0.52, 0.78, 1.04].into_iter().enumerate() {
        let arc = |radius: f64, k: u32| {
            let angle = std::f64::consts::PI * f64::from(k) / 16.0;
            [radius * angle.cos(), -radius * angle.sin()]
        };
        let shape = (0..=16)
            .map(|k| arc(r, k))
            .chain((0..=16).rev().map(|k| arc(r - 0.085, k)));
        let pose =
            Pose::at([c, FLOOR + 2.91, z - 0.096]).rotated(glam::DQuat::from_rotation_x(FRAC_PI_2));
        part = part.element(inside(
            format!("lift-sunrise-{i}"),
            Geometry::extrude(shape, 0.015).placed(pose),
            "amber",
        ));
    }
    let threshold =
        [-1.78, 1.74].map(|dx| block([0.04, 0.006, z - 0.9], [c + dx, FLOOR + 0.002, 0.8]));
    part = part.element(inside(
        "lift-floor-inlay",
        Geometry::union_all(threshold),
        "copper",
    ));
    // The old dark leaves become the shadow reveals behind brushed steel.
    for (index, dx) in [-0.70, 0.70].into_iter().enumerate() {
        let x = c + dx;
        let jambs = [-0.58, 0.52]
            .map(|offset| plate([0.06, 2.27, 0.1], [x + offset, FLOOR + 0.01, z - 0.105]));
        part = part.element(inside(
            format!("lift-surround-{index}"),
            Geometry::union_all(jambs.into_iter().chain([plate(
                [1.16, 0.08, 0.10],
                [x - 0.58, FLOOR + 2.28, z - 0.105],
            )])),
            "copper",
        ));
        for (side, offset) in [-0.515, 0.008].into_iter().enumerate() {
            part = part.element(inside(
                format!("lift-{index}-leaf-{side}"),
                plate([0.507, 2.18, 0.032], [x + offset, FLOOR + 0.012, z - 0.054]),
                "trim",
            ));
        }
    }
    part = landing_details(part, plan, z);
    part.element(inside(
        "stair-casing",
        plate(
            [1.21, 2.31, 0.14],
            [c - plan.core[0] * 0.5 - 1.54, FLOOR + 0.01, z - 0.14],
        ),
        "metal",
    ))
    .element(inside(
        "stair-door",
        plate(
            [1.04, 2.18, 0.048],
            [c - plan.core[0] * 0.5 - 1.455, FLOOR + 0.03, z - 0.188],
        ),
        "jade",
    ))
    .element(inside(
        "stair-push-bar",
        plate(
            [0.72, 0.065, 0.085],
            [c - plan.core[0] * 0.5 - 1.30, FLOOR + 1.02, z - 0.27],
        ),
        "copper",
    ))
    .element(inside(
        "stair-lettering",
        at(
            print::word("STAIR", 0.031),
            Pose::at([c - plan.core[0] * 0.5 - 1.23, FLOOR + 1.65, z - 0.197]),
        ),
        "paper",
    ))
}

fn landing_details(mut part: PartBuilder, plan: &Plan, z: f64) -> PartBuilder {
    let c = plan.width * 0.5;
    // An amber arrow and floor number sit over each pair of leaves.
    for (n, dx) in [-0.70, 0.70].into_iter().enumerate() {
        let x = c + dx;
        let y = FLOOR + 2.39;
        let arrow = Geometry::extrude([[-0.067, 0.0], [0.067, 0.0], [0.0, -0.099]], 0.012).placed(
            Pose::at([x - 0.11, y + 0.035, z - 0.148])
                .rotated(glam::DQuat::from_rotation_x(FRAC_PI_2)),
        );
        part = part
            .element(inside(
                format!("indicator-case-{n}"),
                block([0.50, 0.18, 0.046], [x - 0.25, y, z - 0.139]),
                "metal",
            ))
            .element(inside(format!("indicator-arrow-{n}"), arrow, "amber"))
            .element(inside(
                format!("indicator-one-{n}"),
                block([0.027, 0.103, 0.012], [x + 0.061, y + 0.036, z - 0.149]),
                "opal",
            ));
    }
    let left = (plan.width - plan.core[0]) * 0.5;
    let width = left - 2.37;
    let start = 0.57;
    part = part
        .element(inside(
            "reception-feature",
            block([width, 3.25, 0.085], [start, FLOOR + 0.15, z - 0.254]),
            "ink",
        ))
        .element(inside(
            "relief-flutes",
            Geometry::union_all((0..9).map(|n| {
                let x = start + 0.16 + (width - 0.38) * f64::from(n) / 8.0;
                let h = 1.25 + 1.39 * (f64::from(n) * 0.30).sin();
                block([0.066, h, 0.063], [x, FLOOR + 0.31, z - 0.311])
            })),
            "copper",
        ));
    part
}

fn planter() -> Result<Part, ValidationError> {
    let pot = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.27, 0.0],
            [0.30, 0.04],
            [0.36, 0.54],
            [0.37, 0.59],
            [0.37, 0.65],
            [0.32, 0.65],
            [0.32, 0.59],
            [0.0, 0.59],
        ],
        16,
    );
    let leaves = (0..13).map(|i| {
        let angle = f64::from(i) * 2.40;
        let spread = 0.23 + 0.085 * f64::from(i % 4);
        let h = 0.53 + 0.095 * f64::from(i % 6);
        at(
            Geometry::hull([
                [0.0, 0.58, 0.095],
                [-0.072, 0.68 + h * 0.45, spread * 0.65],
                [0.073, 0.68 + h * 0.45, spread * 0.65],
                [0.0, 0.72 + h * 0.45, spread * 0.58],
                [0.0, 0.60 + h, spread],
            ]),
            spot(0.0, 0.0, 0.0, angle),
        )
    });
    Part::builder("city:lobby-planter")
        .element(solid("turned-pot", pot, "ceramic"))
        .element(inside(
            "soil",
            Geometry::cylinder(0.315, 0.015, 20).placed(Pose::at([0.0, 0.591, 0.0])),
            "dark",
        ))
        .element(inside("fronds", Geometry::union_all(leaves), "foliage"))
        .build()
}

pub(super) fn place(layout: &mut Layout<'_>, plan: &Plan, height: f64) {
    let c = plan.width * 0.5;
    let (_, size) = plan.room(height);
    let z = (size[2] * 0.53).max(3.75);
    layout.put("reception", "fluted-counter", [c - 2.5, 0.0, z], 0.0);
    layout.put("reception-terminal", "till", [c - 1.83, 1.125, z], 0.0);
    layout.put(
        "reception-chair",
        "dining-chair",
        [c - 2.45, 0.0, z + 1.05],
        0.0,
    );
    for (i, along) in [2.3, 5.4].into_iter().enumerate() {
        layout.put(
            &format!("lounge-{i}"),
            "banquette",
            [1.48, 0.0, along],
            -FRAC_PI_2,
        );
    }
    layout.put("lounge-table", "low-table", [2.48, 0.0, 3.85], 0.0);
    layout.put(
        "directory",
        "directory",
        [super::division(plan) - 0.18, 1.28, 6.34],
        FRAC_PI_2,
    );
    let (min, _) = plan.room(height);
    let core = plan.depth - min[0] - plan.core[1];
    for (i, dx) in [-1.55, 1.55].into_iter().enumerate() {
        layout.put(
            &format!("queue-post-{i}"),
            "barrier-post",
            [c + dx, 0.0, core - 1.46],
            0.0,
        );
    }
    for (i, [x, pz]) in [[3.25, 1.21], [c - 4.6, z], [c + 1.75, z + 1.7]]
        .into_iter()
        .enumerate()
    {
        layout.put(&format!("planter-{i}"), "lobby-planter", [x, 0.0, pz], 0.0);
    }
    for (i, [x, pz]) in [[c - 2.3, z], [c, z + 2.8], [2.6, 3.4]]
        .into_iter()
        .enumerate()
    {
        layout.lamp(
            "light-panel",
            &format!("lobby-{i}"),
            "tenant-strip",
            [x, height - FLOOR - LINER - 0.127, pz],
            0.0,
        );
    }
}

pub(super) fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![planter()?])
}
