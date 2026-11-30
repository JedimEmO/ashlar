use super::{
    Axis, FRAC_PI_2, Joint, Layout, Part, Pose, SHOP_HEIGHT, STOCK_Z, ValidationError, at, block,
    inside, plate, print, solid, spot,
};
use ashlar_things::{ThingRequest, Value};

fn goods(name: &str, role: &str, seed: u64) -> Result<Part, ValidationError> {
    let mut request = ThingRequest::seeded(seed);
    if role == "bottle" {
        request = request.with_param("detail", Value::Choice("merged".into()));
    }
    let family = crate::household::family(role);
    let made = family.make(&request)?;
    // Rows of palm-sized stock use the family's shelf profile: the bowl keeps
    // its hollow well and lip, the bottle its shoulder and neck.
    let mut p = Part::builder(format!("city:{name}"));
    for mut el in made
        .part
        .elements
        .into_iter()
        .filter(|el| el.id.ends_with("-light"))
    {
        el.stand_in = None;
        el.far = false;
        if let ashlar::Shape::Revolve { segments, .. } = &mut el.geometry.shape {
            *segments = 8;
        }
        p = p.element(el.interior().lod_size(0.0));
    }
    if role == "bottle" {
        let [width, height, _] = family.footprint(&request);
        // A paper label wraps the three front facets. The back of an
        // eight-centimetre shelf bottle needs no second closed cylinder.
        let r = width * 0.51;
        let profile = [
            [-0.73 * r, r * 0.32],
            [-0.39 * r, 0.06 * r],
            [0.39 * r, 0.06 * r],
            [0.73 * r, 0.32 * r],
            [0.0, 0.40 * r],
        ];
        let band = super::Geometry::extrude(profile, height * 0.24).placed(Pose::at([
            0.0,
            height * 0.22,
            -0.003,
        ]));
        p = p.element(
            inside(
                "paper-label",
                band,
                if seed == 4 { "paper" } else { "amber" },
            )
            .lod_size(0.0),
        );
    }
    p.build()
}

fn stock_door() -> Result<Part, ValidationError> {
    let joint = "stock-hinge";
    Part::builder("city:stock-door")
        .joint(Joint::hinge(joint, Pose::default(), Axis::Y, [-FRAC_PI_2, 0.0]).closing("stock"))
        .element(
            solid(
                "leaf",
                plate([1.065, 2.275, 0.048], [0.0, 0.012, -0.024]),
                "jade",
            )
            .on_joint(joint),
        )
        .element(
            inside(
                "kick-plate",
                plate([0.98, 0.23, 0.015], [0.045, 0.065, -0.039]),
                "trim",
            )
            .on_joint(joint),
        )
        .element(
            inside(
                "lever",
                plate([0.175, 0.035, 0.074], [0.818, 1.00, -0.108]),
                "copper",
            )
            .on_joint(joint),
        )
        .element(
            inside(
                "stock-sign",
                at(print::word("STOCK", 0.032), Pose::at([0.225, 1.65, -0.033])),
                "paper",
            )
            .on_joint(joint),
        )
        .build()
}

fn till() -> Result<Part, ValidationError> {
    Part::builder("city:till")
        .element(inside(
            "cash-drawer",
            plate([0.42, 0.095, 0.38], [-0.21, 0.0, -0.19]),
            "metal",
        ))
        .element(inside(
            "neck",
            plate([0.09, 0.18, 0.08], [-0.045, 0.095, 0.015]),
            "trim",
        ))
        .element(inside(
            "housing",
            plate([0.37, 0.245, 0.051], [-0.185, 0.235, -0.048]),
            "metal",
        ))
        .element(inside(
            "display",
            block([0.332, 0.185, 0.008], [-0.166, 0.267, -0.056]),
            "ink",
        ))
        .element(inside(
            "display-lines",
            block([0.14, 0.013, 0.006], [-0.13, 0.38, -0.062])
                .arrayed(3, Pose::at([0.0, -0.033, 0.0])),
            "paper",
        ))
        .build()
}

fn sign(id: &str, label: &str) -> Result<Part, ValidationError> {
    let x = f64::from(u32::try_from(label.len()).unwrap_or(0)) * 0.18;
    Part::builder(format!("city:{id}"))
        .element(inside(
            "rim",
            plate([2.48, 0.58, 0.08], [-1.24, 0.0, 0.0]),
            "copper",
        ))
        .element(inside(
            "enamel",
            plate([2.41, 0.505, 0.025], [-1.205, 0.038, -0.025]),
            "ink",
        ))
        .element(inside(
            "type",
            at(
                print::word(label, 0.045),
                Pose::at([-x * 0.5, 0.177, -0.032]),
            ),
            "paper",
        ))
        .build()
}

pub(super) fn parts() -> Result<Vec<Part>, ValidationError> {
    let packet = Part::builder("city:tea-carton")
        .element(
            inside(
                "folded-box",
                block([0.15, 0.24, 0.086], [-0.075, 0.0, -0.043]),
                "amber",
            )
            .lod_size(0.0),
        )
        .element(
            inside(
                "band",
                block([0.134, 0.075, 0.006], [-0.067, 0.093, -0.049]),
                "paper",
            )
            .lod_size(0.0),
        )
        .element(
            inside(
                "seal",
                block([0.035, 0.045, 0.004], [-0.0175, 0.108, -0.053]),
                "ink",
            )
            .lod_size(0.0),
        )
        .build()?;
    Ok(vec![
        goods("round-bottle", "bottle", 4)?,
        goods("tall-bottle", "bottle", 17)?,
        goods("rice-bowl", "bowl", 7)?,
        stock_door()?,
        till()?,
        packet,
        sign("pantry-sign", "PANTRY")?,
        sign("noodle-sign", "BOWLS")?,
        sign("bar-sign", "BAR")?,
    ])
}

/// The four shelf boards carry separate rows. Seed bits change the contents of
/// a bay without changing the keys of goods on the next board.
pub(super) fn rack(
    layout: &mut Layout<'_>,
    id: &str,
    x: f64,
    z: f64,
    turn: f64,
    seed: u64,
    bottles_only: bool,
) {
    layout.put(id, "display-rack", [x, 0.0, z], turn);
    let frame = spot(x, 0.0, z, turn);
    let chiller = matches!(id, "window-display" | "chiller-rack");
    for row in 0..4_u32 {
        for column in 0..7_u32 {
            let index = row * 7 + column;
            if (seed.rotate_right(index) & 31) == 13 {
                continue;
            }
            let family = match (row + column / 3 + u32::from((seed & 1) != 0)) % 4 {
                1 if chiller => "drink-can",
                0 if !bottles_only => "rice-bowl",
                1 if !bottles_only => "tea-carton",
                0 | 2 => "round-bottle",
                _ => "tall-bottle",
            };
            let pos = frame.transform_point(glam::DVec3::new(
                -1.12 + f64::from(column) * 0.35,
                0.395 + f64::from(row) * 0.52,
                -0.084,
            ));
            layout.put(
                &format!("{id}/shelf-{row}/goods#{column}"),
                family,
                pos.to_array(),
                turn,
            );
        }
    }
}

fn stockroom(layout: &mut Layout<'_>, x: f64, end: f64, back: f64) {
    layout.put(
        "stock-door",
        "stock-door",
        [x + 0.515, 0.0, STOCK_Z + 0.059],
        0.0,
    );
    // The rack sits against the far corner, clear of the open stock leaf.
    let reserve_x = end - 1.46;
    layout.put(
        "stock-rack",
        "display-rack",
        [reserve_x, 0.0, back - 0.36],
        0.0,
    );
    for n in 0..3 {
        layout.put(
            &format!("stock-rack/reserve#{n}"),
            "tea-carton",
            [reserve_x - 0.3 + f64::from(n) * 0.20, 0.915, back - 0.40],
            0.0,
        );
    }
    for (n, (dx, y, dz, turn)) in [
        (0.0, 0.0, 0.0, 0.0),
        (0.67, 0.0, 0.04, 0.04),
        (0.02, 0.323, 0.01, -0.055),
    ]
    .into_iter()
    .enumerate()
    {
        layout.put(
            &format!("delivery-case-{n}"),
            "shipping-case",
            [end - 1.30 + dx, y, STOCK_Z + 0.80 + dz],
            turn,
        );
    }
}

pub(super) fn place(layout: &mut Layout<'_>, x: f64, end: f64, back: f64, seed: u64) {
    let noodle = seed & 1 == 0;
    let mid = f64::midpoint(x, end);
    stockroom(layout, x, end, back);
    rack(
        layout,
        "back-display",
        end - 1.55,
        STOCK_Z - 1.57,
        0.0,
        seed.rotate_left(17),
        false,
    );
    layout.put(
        "shop-sign",
        if noodle { "noodle-sign" } else { "pantry-sign" },
        [end - 1.55, 2.42, STOCK_Z - 0.10],
        0.0,
    );
    let cx = end - 1.44;
    layout.put("shop-counter", "fluted-counter", [cx, 0.0, 4.35], FRAC_PI_2);
    layout.put("shop-till", "till", [cx, 1.125, 5.38], FRAC_PI_2);
    super::fittings::stock_aisle(layout, "aisle-shelf", x + 2.45, 7.06, 0.0, seed);
    super::fittings::stock_aisle(
        layout,
        "window-aisle",
        x + 2.38,
        1.54,
        FRAC_PI_2,
        seed.rotate_left(27),
    );
    layout.put(
        "counter-display",
        "counter-display",
        [cx + 0.18, 1.125, 3.61],
        FRAC_PI_2,
    );
    let rack_id = if noodle {
        "chiller-rack"
    } else {
        "window-display"
    };
    rack(layout, rack_id, end - 0.28, 2.17, FRAC_PI_2, seed, true);
    layout.put(
        "chiller-doors",
        "chiller-front",
        [end - 0.28, 0.0, 2.17],
        FRAC_PI_2,
    );
    layout.lamp(
        "light-strip",
        "chiller",
        "chiller-strip",
        [end - 0.28 - 0.264, 2.16, 2.17],
        FRAC_PI_2,
    );
    if noodle {
        for n in 0..3 {
            let z = 3.23 + f64::from(n) * 0.71;
            layout.put(
                &format!("counter-stool-{n}"),
                "counter-stool",
                [cx - 0.96, 0.0, z],
                0.0,
            );
            layout.put(
                &format!("counter/bowls#{n}"),
                "rice-bowl",
                [cx - 0.27, 1.125, z],
                0.0,
            );
        }
    }
    for (i, z) in [1.10, 3.74, 6.53].into_iter().enumerate() {
        layout.put(
            &format!("aisle-tube-{i}"),
            "tenant-strip",
            [end - 0.95, SHOP_HEIGHT - 0.127, z],
            FRAC_PI_2,
        );
    }
    for (n, z) in [2.25, 5.35, 7.65, STOCK_Z + (back - STOCK_Z) * 0.5]
        .into_iter()
        .enumerate()
    {
        layout.lamp(
            "light-strip",
            &format!("shop-{n}"),
            "tenant-strip",
            [mid, SHOP_HEIGHT - 0.127, z],
            0.0,
        );
    }
}
