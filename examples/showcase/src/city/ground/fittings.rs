use super::{Geometry, Part, Pose, ValidationError, at, block, inside, print, solid, spot};

pub(super) fn shop_parts() -> Result<Vec<Part>, ValidationError> {
    let rack = Part::builder("city:aisle-shelf")
        .collated()
        .element(solid(
            "plinth",
            block([1.44, 0.20, 0.56], [-0.72, 0.0, -0.28]),
            "ink",
        ))
        .element(solid(
            "spine",
            block([1.42, 0.86, 0.055], [-0.71, 0.19, -0.0275]),
            "walnut",
        ))
        .element(inside(
            "shelves",
            block([1.50, 0.052, 0.70], [-0.75, 0.22, -0.35]).arrayed(2, Pose::at([0.0, 0.45, 0.0])),
            "trim",
        ))
        .element(inside(
            "price-rails",
            Geometry::union_all([-0.362, 0.351].map(|z| {
                block([1.49, 0.060, 0.012], [-0.745, 0.218, z])
                    .arrayed(2, Pose::at([0.0, 0.45, 0.0]))
            })),
            "amber",
        ))
        .build()?;
    let chiller = chiller()?;
    let can = Part::builder("city:drink-can")
        .collated()
        .element(inside(
            "tin",
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.052, 0.0],
                    [0.061, 0.011],
                    [0.061, 0.176],
                    [0.054, 0.188],
                    [0.0, 0.188],
                ],
                8,
            ),
            "trim",
        ))
        .element(inside(
            "label",
            Geometry::cylinder(0.062, 0.115, 8).placed(Pose::at([0.0, 0.036, 0.0])),
            "ink",
        ))
        .build()?;
    let lens = Part::builder("city:chiller-strip")
        .element(
            inside(
                "lens",
                block([2.52, 0.027, 0.045], [-1.26, 0.0, -0.0225]),
                "opal",
            )
            .standalone(),
        )
        .build()?;
    Ok(vec![
        rack,
        chiller,
        can,
        counter_display()?,
        shipping_case()?,
        lens,
    ])
}

fn counter_display() -> Result<Part, ValidationError> {
    Part::builder("city:counter-display")
        .collated()
        .element(inside(
            "tray",
            block([0.84, 0.055, 0.39], [-0.42, 0.0, -0.195]),
            "copper",
        ))
        .element(
            inside(
                "glass-hood",
                block([0.82, 0.29, 0.35], [-0.41, 0.056, -0.175])
                    .subtract(block([0.79, 0.28, 0.35], [-0.395, 0.055, -0.156])),
                "clear",
            )
            .standalone(),
        )
        .element(inside(
            "cakes",
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.061, 0.0],
                    [0.070, 0.033],
                    [0.064, 0.061],
                    [0.042, 0.079],
                    [0.0, 0.088],
                ],
                8,
            )
            .placed(Pose::at([-0.275, 0.056, -0.012]))
            .arrayed(4, Pose::at([0.176, 0.0, 0.0])),
            "amber",
        ))
        .element(inside(
            "case-rails",
            block([0.022, 0.253, 0.022], [-0.414, 0.0525, -0.179])
                .arrayed(2, Pose::at([0.806, 0.0, 0.0])),
            "trim",
        ))
        .build()
}

fn shipping_case() -> Result<Part, ValidationError> {
    Part::builder("city:shipping-case")
        .collated()
        .element(solid(
            "carton",
            block([0.64, 0.32, 0.39], [-0.32, 0.0, -0.195]),
            "walnut",
        ))
        .element(inside(
            "paper-tape",
            block([0.077, 0.018, 0.392], [-0.0385, 0.305, -0.196]),
            "amber",
        ))
        .element(inside(
            "stock-label",
            block([0.14, 0.087, 0.004], [0.09, 0.17, -0.198]),
            "paper",
        ))
        .build()
}

fn chiller() -> Result<Part, ValidationError> {
    Part::builder("city:chiller-front")
        .collated()
        .element(inside(
            "compressor",
            block([2.68, 0.27, 0.55], [-1.34, 0.008, -0.34]),
            "metal",
        ))
        .element(inside(
            "toe-vent",
            block([2.45, 0.023, 0.02], [-1.225, 0.06, -0.354])
                .arrayed(4, Pose::at([0.0, 0.045, 0.0])),
            "trim",
        ))
        .element(inside(
            "case-head",
            block([2.72, 0.20, 0.58], [-1.36, 2.19, -0.35]),
            "ink",
        ))
        .element(inside(
            "insulated-ends",
            block([0.045, 1.91, 0.55], [-1.377, 0.278, -0.33])
                .arrayed(2, Pose::at([2.709, 0.0, 0.0])),
            "ink",
        ))
        .element(inside(
            "door-stiles",
            block([0.055, 1.92, 0.065], [-1.337, 0.277, -0.343])
                .arrayed(3, Pose::at([1.312, 0.0, 0.0])),
            "trim",
        ))
        .element(
            inside(
                "glass-doors",
                block([1.252, 1.88, 0.018], [-1.283, 0.292, -0.316])
                    .arrayed(2, Pose::at([1.312, 0.0, 0.0])),
                "clear",
            )
            .standalone(),
        )
        .element(inside(
            "handles",
            block([0.039, 0.55, 0.07], [-0.115, 0.96, -0.383])
                .arrayed(2, Pose::at([0.182, 0.0, 0.0])),
            "metal",
        ))
        .build()
}

pub(super) fn bar_parts() -> Result<Vec<Part>, ValidationError> {
    let taps = Part::builder("city:beer-taps")
        .collated()
        .element(inside(
            "column",
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.08, 0.0],
                    [0.067, 0.035],
                    [0.044, 0.052],
                    [0.044, 0.40],
                    [0.0, 0.43],
                ],
                10,
            ),
            "copper",
        ))
        .element(inside(
            "manifold",
            block([0.54, 0.073, 0.089], [-0.27, 0.34, -0.045]),
            "copper",
        ))
        .element(inside(
            "spouts",
            block([0.034, 0.096, 0.11], [-0.195, 0.255, -0.14])
                .arrayed(3, Pose::at([0.18, 0.0, 0.0])),
            "trim",
        ))
        .element(inside(
            "pulls",
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.018, 0.0],
                    [0.021, 0.075],
                    [0.032, 0.115],
                    [0.028, 0.20],
                    [0.0, 0.212],
                ],
                7,
            )
            .placed(Pose::at([-0.18, 0.395, -0.024]))
            .arrayed(3, Pose::at([0.18, 0.0, 0.0])),
            "ceramic",
        ))
        .build()?;
    let glass = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.036, 0.0],
            [0.056, 0.048],
            [0.055, 0.086],
            [0.018, 0.12],
            [0.013, 0.19],
            [0.046, 0.197],
            [0.047, 0.21],
            [0.0, 0.21],
        ],
        8,
    );
    let glasses = Part::builder("city:glass-rack")
        .collated()
        .element(inside(
            "brackets",
            block([0.035, 0.35, 0.34], [-0.64, 0.204, -0.17])
                .arrayed(2, Pose::at([1.28, 0.0, 0.0])),
            "copper",
        ))
        .element(inside(
            "slides",
            block([1.43, 0.027, 0.03], [-0.715, 0.177, -0.055])
                .arrayed(2, Pose::at([0.0, 0.0, 0.089])),
            "trim",
        ))
        .element(
            inside(
                "stemware",
                glass
                    .placed(Pose::at([-0.53, 0.0, 0.0]))
                    .arrayed(6, Pose::at([0.211, 0.0, 0.0])),
                "clear",
            )
            .standalone(),
        )
        .build()?;
    Ok(vec![taps, glasses])
}

pub(super) fn lobby_parts() -> Result<Vec<Part>, ValidationError> {
    let table = Part::builder("city:low-table")
        .collated()
        .element(solid(
            "base",
            block([0.58, 0.34, 0.48], [-0.29, 0.0, -0.24]),
            "walnut",
        ))
        .element(solid(
            "top",
            block([1.12, 0.075, 0.72], [-0.56, 0.34, -0.36]),
            "copper",
        ))
        .build()?;
    let directory = Part::builder("city:directory")
        .collated()
        .element(inside(
            "case",
            block([1.32, 1.22, 0.065], [-0.66, 0.0, 0.0]),
            "copper",
        ))
        .element(inside(
            "field",
            block([1.25, 1.15, 0.024], [-0.625, 0.035, -0.025]),
            "ink",
        ))
        .element(inside(
            "heading",
            at(
                print::word("FLOORS", 0.043),
                Pose::at([-0.49, 0.84, -0.035]),
            ),
            "paper",
        ))
        .element(inside(
            "list",
            block([0.76, 0.025, 0.012], [-0.45, 0.21, -0.038])
                .arrayed(4, Pose::at([0.0, 0.145, 0.0])),
            "paper",
        ))
        .build()?;
    let post = Part::builder("city:barrier-post")
        .element(solid(
            "stanchion",
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.13, 0.0],
                    [0.12, 0.038],
                    [0.035, 0.07],
                    [0.035, 0.82],
                    [0.048, 0.87],
                    [0.0, 0.90],
                ],
                8,
            ),
            "copper",
        ))
        .build()?;
    Ok(vec![table, directory, post])
}

pub(super) fn stock_aisle(
    layout: &mut super::Layout<'_>,
    id: &str,
    x: f64,
    z: f64,
    turn: f64,
    seed: u64,
) {
    layout.put(id, "aisle-shelf", [x, 0.0, z], turn);
    let frame = spot(x, 0.0, z, turn);
    for row in 0..2_u8 {
        for side in 0..2_u8 {
            for column in 0..4 {
                let bit = row * 8 + side * 4 + column;
                if side == 1 && column == 3 || (seed.rotate_right(u32::from(bit)) & 31) == 13 {
                    continue;
                }
                let part = ["tea-carton", "drink-can", "round-bottle"]
                    [(usize::from(row + side + column / 2) + usize::from((seed & 1) != 0)) % 3];
                let pos = frame.transform_point(glam::DVec3::new(
                    -0.54 + 0.34 * f64::from(column),
                    0.272 + 0.45 * f64::from(row),
                    if side == 0 { -0.255 } else { 0.14 },
                ));
                layout.put(
                    &format!("{id}/face-{side}/shelf-{row}/goods#{column}"),
                    part,
                    pos.to_array(),
                    turn + f64::from(side) * std::f64::consts::PI,
                );
            }
        }
    }
}
