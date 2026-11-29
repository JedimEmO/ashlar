use super::{FLOOR, Geometry, Layout, PartBuilder, SHOP_HEIGHT, block, inside, shop};

/// Walnut panelling behind the booths. The cap returns along the side wall.
pub(super) fn booth_wall(part: PartBuilder, end: f64, back: f64) -> PartBuilder {
    let left = end - 6.4;
    let face = back - 0.094;
    let dado = [
        block([6.35, 1.17, 0.05], [left, FLOOR + 0.012, face]),
        block([0.05, 1.17, back - 1.58], [end - 0.09, FLOOR + 0.012, 1.45]),
    ];
    let cap = [
        block(
            [6.38, 0.045, 0.08],
            [left - 0.012, FLOOR + 1.185, face - 0.025],
        ),
        block(
            [0.08, 0.045, back - 1.60],
            [end - 0.115, FLOOR + 1.185, 1.45],
        ),
    ];
    let stiles = (0..7).map(|i| {
        block(
            [0.033, 1.13, 0.027],
            [left + 0.15 + f64::from(i), FLOOR + 0.033, face - 0.021],
        )
    });
    let counter = super::division(&super::TENEMENT) + 4.0;
    let rail = Geometry::cylinder(0.035, 5.24, 10).placed(
        super::Pose::at([counter - 2.62, FLOOR + 0.205, back - 2.99])
            .rotated(glam::DQuat::from_rotation_z(-super::FRAC_PI_2)),
    );
    let shoes = block(
        [0.065, 0.17, 0.27],
        [counter - 2.4, FLOOR + 0.015, back - 3.01],
    )
    .arrayed(4, super::Pose::at([1.57, 0.0, 0.0]));
    let part = part
        .element(inside("bar-foot-rail", rail, "copper"))
        .element(inside("rail-shoes", shoes, "metal"));
    let wall = super::spot(
        super::division(&super::TENEMENT),
        0.0,
        4.0,
        -super::FRAC_PI_2,
    );
    let mut gallery = Vec::new();
    let mut paper = Vec::new();
    let mut hills = Vec::new();
    for n in 0..5 {
        let x = 0.08 + f64::from(n) * 1.32;
        let y = FLOOR + 1.57 + 0.10 * f64::from(n % 2);
        gallery.push(block([1.11, 0.83, 0.08], [x, y, -0.106]));
        paper.push(block([1.01, 0.73, 0.009], [x + 0.05, y + 0.05, -0.116]));
        let peak = 0.33 + 0.16 * f64::from(n % 3);
        let skyline = Geometry::extrude(
            [
                [0.0, 0.0],
                [0.93, 0.0],
                [0.93, -0.18],
                [0.71, -0.42],
                [0.59, -0.23],
                [0.36, -peak],
                [0.0, -0.13],
            ],
            0.01,
        )
        .placed(
            super::Pose::at([x + 0.09, y + 0.09, -0.13])
                .rotated(glam::DQuat::from_rotation_x(super::FRAC_PI_2)),
        );
        hills.push(skyline);
    }
    part.element(inside(
        "picture-frames",
        super::at(Geometry::union_all(gallery), wall),
        "copper",
    ))
    .element(inside(
        "picture-paper",
        super::at(Geometry::union_all(paper), wall),
        "paper",
    ))
    .element(inside(
        "linocuts",
        super::at(Geometry::union_all(hills), wall),
        "ink",
    ))
    .element(inside("booth-dado", Geometry::union_all(dado), "walnut"))
    .element(inside("booth-cap", Geometry::union_all(cap), "copper"))
    .element(inside(
        "booth-stiles",
        Geometry::union_all(stiles),
        "walnut",
    ))
}

pub(super) fn place(layout: &mut Layout<'_>, x: f64, back: f64) {
    use std::f64::consts::PI;
    let bar_x = x + 4.0;
    for (i, dx) in [-1.46, 1.46].into_iter().enumerate() {
        layout.put(
            &format!("bar-counter-{i}"),
            "fluted-counter",
            [bar_x + dx, 0.0, back - 2.36],
            0.0,
        );
        layout.put(
            &format!("tap-bank-{i}"),
            "beer-taps",
            [bar_x + dx, 1.125, back - 2.50],
            0.0,
        );
        layout.put(
            &format!("hanging-glasses-{i}"),
            "glass-rack",
            [bar_x + dx, SHOP_HEIGHT - 0.555, back - 2.39],
            0.0,
        );
        shop::rack(
            layout,
            &format!("back-bar-{i}"),
            bar_x + dx,
            back - 0.34,
            0.0,
            0x7baf_97db_u64.rotate_left(u32::try_from(i).unwrap_or(0) * 5),
            true,
        );
    }
    layout.put("bar-till", "till", [bar_x - 2.42, 1.125, back - 2.36], 0.0);
    layout.put("bar-sign", "bar-sign", [bar_x, 2.42, back - 0.30], 0.0);
    for n in 0..4 {
        layout.put(
            &format!("bar-stool-{n}"),
            "counter-stool",
            [bar_x - 1.8 + f64::from(n) * 1.2, 0.0, back - 3.48],
            0.0,
        );
    }
    for (n, (dx, z)) in [(2.9, 3.65), (6.55, 3.65), (11.4, 3.15), (11.4, 7.65)]
        .into_iter()
        .enumerate()
    {
        let tx = x + dx;
        let booth = n >= 2;
        layout.put(&format!("table-{n}"), "bistro-table", [tx, 0.0, z], 0.0);
        layout.put(
            &format!("table-{n}/bottle#0"),
            "round-bottle",
            [tx + 0.22, 0.745, z - 0.13],
            0.0,
        );
        for (j, (offset, turn)) in [(-0.93, PI), (0.93, 0.0)].into_iter().enumerate() {
            layout.put(
                &format!("table-{n}/seat-{j}"),
                if booth { "banquette" } else { "dining-chair" },
                [tx, 0.0, z + offset],
                turn,
            );
            layout.put(
                &format!("table-{n}/setting#{j}"),
                "rice-bowl",
                [tx, 0.745, z + offset * 0.24 - 0.10],
                0.0,
            );
        }
        layout.lamp(
            "pendant",
            &format!("table-{n}"),
            "opal-pendant",
            [tx, SHOP_HEIGHT - 1.25, z],
            0.0,
        );
    }
    for (i, dx) in [-1.5, 1.5].into_iter().enumerate() {
        layout.lamp(
            "pendant",
            &format!("bar-{i}"),
            "opal-pendant",
            [bar_x + dx, SHOP_HEIGHT - 1.25, back - 2.36],
            0.0,
        );
    }
}
