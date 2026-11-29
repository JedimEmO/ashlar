use super::{
    Element, Geometry, Layout, Part, PartBuilder, Plan, Pose, TENEMENT, ValidationError, block,
};
use crate::city::storey::Shopfront;

fn detail(id: &str, shape: Geometry, slot: &str) -> Element {
    Element::new(id, shape, slot).lod_size(0.0)
}

pub(super) fn finish(mut part: PartBuilder, plan: &Plan, height: f64) -> PartBuilder {
    let front = Shopfront::of(plan, height);
    for (i, (left, right)) in front.spans.into_iter().enumerate() {
        let w = right - left;
        let transom = block(
            [w - 0.06, 0.075, 0.14],
            [left + 0.03, 2.32, front.glass - 0.15],
        );
        let sill = block([w - 0.04, 0.12, 0.36], [left + 0.02, 0.52, -0.107]);
        let panels = block([w - 0.08, 0.48, 0.14], [left + 0.04, 0.045, -0.085]);
        let mut bars = vec![transom];
        for fraction in [0.22, 0.50, 0.78] {
            bars.push(block(
                [0.055, front.transom - 0.64, 0.125],
                [left + w * fraction, 0.63, front.glass - 0.13],
            ));
        }
        part = part
            .element(detail(
                &format!("shop-frame-{i}"),
                Geometry::union_all(bars),
                "trim",
            ))
            .element(detail(&format!("display-sill-{i}"), sill, "copper"))
            .element(detail(&format!("stall-riser-{i}"), panels, "ink"));
    }
    let (left, right) = (front.left - 0.46, front.right + 0.065);
    let pipe = Geometry::cylinder(0.056, height - 0.38, 8).placed(Pose::at([
        front.spans[0].0 + 0.16,
        0.06,
        -0.21,
    ]));
    let collars = Geometry::cylinder(0.071, 0.07, 8)
        .placed(Pose::at([front.spans[0].0 + 0.16, 0.58, -0.21]))
        .arrayed(3, Pose::at([0.0, 1.79, 0.0]));
    part = part
        .element(detail("downpipe", pipe.union(collars), "copper"))
        .element(detail(
            "entry-sconce",
            block([0.27, 0.54, 0.13], [left, 1.98, -0.429]),
            "metal",
        ))
        .element(detail(
            "entry-lens",
            block([0.19, 0.39, 0.035], [left + 0.04, 2.05, -0.46]),
            "opal",
        ))
        .element(detail(
            "entry-phone",
            block([0.23, 0.39, 0.045], [right, 1.22, -0.344]),
            "trim",
        ))
        .element(detail(
            "phone-speaker",
            block([0.15, 0.014, 0.012], [right + 0.04, 1.48, -0.354])
                .arrayed(4, Pose::at([0.0, 0.023, 0.0])),
            "dark",
        ))
        .element(detail(
            "call-button",
            block([0.064, 0.068, 0.015], [right + 0.10, 1.30, -0.358]),
            "amber",
        ));
    let (from, to) = front.spans[1];
    part = part
        .element(detail(
            "shutter-drum",
            block(
                [to - from - 0.22, 0.19, 0.26],
                [from + 0.11, front.transom - 0.23, -0.19],
            ),
            "metal",
        ))
        .element(detail(
            "service-hatch",
            block([0.56, 0.38, 0.09], [to - 0.75, 0.083, -0.175]),
            "metal",
        ))
        .element(detail(
            "vent-blades",
            block([0.44, 0.028, 0.038], [to - 0.69, 0.14, -0.202])
                .arrayed(5, Pose::at([0.0, 0.057, 0.0])),
            "trim",
        ));
    if plan.name == TENEMENT.name {
        tenement_entry(part, &front)
    } else {
        part
    }
}

fn tenement_entry(mut part: PartBuilder, front: &Shopfront) -> PartBuilder {
    let x = front.left - 1.85;
    let panel = block([1.34, 2.48, 0.41], [x - 0.06, 0.61, -0.078]);
    let casing = Geometry::union_all([
        block([0.12, 3.10, 0.095], [front.left - 0.55, 0.016, -0.371]),
        block([0.12, 3.10, 0.095], [front.right + 0.43, 0.016, -0.371]),
        block(
            [front.right - front.left + 1.23, 0.18, 0.21],
            [front.left - 0.615, 3.09, -0.407],
        ),
    ]);
    let vent = front.spans[0].0 + 1.05;
    part = part
        .element(detail("letterbox-panel", panel, "walnut"))
        .element(detail("entry-casing", casing, "walnut"))
        .element(detail(
            "cellar-light-reveal",
            block([1.42, 0.28, 0.049], [vent, 0.16, -0.132]),
            "metal",
        ))
        .element(detail(
            "cellar-light",
            block([1.30, 0.19, 0.018], [vent + 0.06, 0.205, -0.151]),
            "glass",
        ))
        .element(detail(
            "cellar-guards",
            block([0.025, 0.209, 0.025], [vent + 0.18, 0.195, -0.174])
                .arrayed(6, Pose::at([0.21, 0.0, 0.0])),
            "trim",
        ));
    part = part.element(detail(
        "post-bank",
        block([1.20, 0.78, 0.25], [x, 0.86, -0.115]),
        "walnut",
    ));
    let doors = (0..6).map(|n| {
        block(
            [0.54, 0.225, 0.034],
            [
                x + 0.044 + f64::from(n % 2) * 0.575,
                0.89 + f64::from(n / 2) * 0.246,
                -0.147,
            ],
        )
    });
    let pulls = (0..6).map(|n| {
        block(
            [0.34, 0.034, 0.012],
            [
                x + 0.12 + f64::from(n % 2) * 0.575,
                1.03 + f64::from(n / 2) * 0.246,
                -0.158,
            ],
        )
    });
    part = part
        .element(detail("letter-boxes", Geometry::union_all(doors), "copper"))
        .element(detail("letter-slots", Geometry::union_all(pulls), "dark"));
    part
}

pub(super) fn awning() -> Result<Part, ValidationError> {
    let end = [
        [-0.03, 0.0],
        [-0.03, 0.09],
        [-0.99, -0.10],
        [-0.99, -0.24],
        [-0.91, -0.24],
        [-0.91, -0.17],
    ];
    // The extrusion runs along the fascia. The free edge folds down over its rail.
    let sheet = Geometry::extrude(end.map(|[z, y]| [y, z]), 3.16).placed(
        Pose::at([1.58, 0.0, 0.0])
            .rotated(glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2)),
    );
    let brace = Geometry::extrude([[0.0, 0.0], [-0.44, 0.0], [-0.14, -0.90]], 0.05).placed(
        Pose::at([-1.28, 0.0, 0.0])
            .rotated(glam::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2)),
    );
    Part::builder("city:shop-awning")
        .element(detail("canvas", sheet, "awning"))
        .element(detail(
            "brackets",
            brace.arrayed(2, Pose::at([2.55, 0.0, 0.0])),
            "metal",
        ))
        .build()
}

pub(super) fn place(layout: &mut Layout<'_>, plan: &Plan, seed: u64) {
    let x = (plan.width * 0.5 + 2.1 + plan.width - plan.chamfer) * 0.5;
    let label = if plan.name == TENEMENT.name {
        "bar-sign"
    } else if seed & 1 == 0 {
        "noodle-sign"
    } else {
        "pantry-sign"
    };
    layout.put("fascia-sign", label, [x, 3.36 - super::FLOOR, -0.345], 0.0);
    if seed & 2 != 0 {
        layout.put(
            "display-awning",
            "shop-awning",
            [x, 2.98 - super::FLOOR, -0.20],
            0.0,
        );
        if let Some(awning) = layout.instances.last_mut() {
            let colour = if seed & 4 == 0 {
                [0.27, 0.074, 0.034]
            } else {
                [0.035, 0.19, 0.145]
            };
            *awning = awning.clone().binding(
                "awning",
                ashlar::Binding::new("library:signage-ink")
                    .param("color", ashlar::ParamValue::Color(colour)),
            );
        }
    }
}
