use super::{
    FLOOR, Geometry, PartBuilder, Plan, Pose, SHOP_HEIGHT, STOCK_Z, at, block, inside, print, spot,
};

/// Set into the storey's slab. The rubber and its lip finish at floor height.
pub(in crate::city) fn mat_pocket(centre: f64) -> Geometry {
    block([2.76, 0.08, 1.53], [centre - 1.38, FLOOR - 0.026, 1.17])
}

pub(super) fn reception(mut part: PartBuilder, plan: &Plan, height: f64) -> PartBuilder {
    let c = plan.width * 0.5;
    let ([left, _, _], size) = plan.room(height);
    let wall = super::division(plan);
    let core = left + size[2];
    let ceiling = height - super::LINER;
    let pocket = block([2.75, 0.024, 1.52], [c - 1.375, FLOOR - 0.024, 1.175]);
    let mat = block([2.64, 0.025, 1.41], [c - 1.32, FLOOR - 0.024, 1.23]);
    let rim = pocket.subtract(block([2.65, 0.06, 1.42], [c - 1.325, FLOOR - 0.04, 1.225]));
    part = part
        .element(inside("mat-well-edge", rim, "trim"))
        .element(inside("entrance-mat", mat, "tyre"))
        .element(inside(
            "mat-ribs",
            block([2.56, 0.003, 0.016], [c - 1.28, FLOOR + 0.001, 1.30])
                .arrayed(12, Pose::at([0.0, 0.0, 0.11])),
            "dark",
        ));
    let mut beams = Vec::new();
    for f in [0.18, 0.55, 0.88] {
        beams.push(block(
            [0.135, 0.22, core - left],
            [left + (wall - left) * f, ceiling - 0.223, left],
        ));
    }
    for f in [0.18, 0.51, 0.82] {
        beams.push(block(
            [wall - left - 0.13, 0.17, 0.14],
            [left + 0.06, ceiling - 0.171, left + (core - left) * f],
        ));
    }
    let rails = [
        block([0.068, 0.18, core - left], [left, FLOOR + 0.009, left]),
        block(
            [wall - left - 0.42, 0.18, 0.054],
            [left + 0.07, FLOOR + 0.009, core - 0.235],
        ),
        block(
            [0.066, 0.18, core - 3.68],
            [wall - 0.205, FLOOR + 0.009, 3.65],
        ),
    ];
    part.element(inside(
        "lobby-coffers",
        Geometry::union_all(beams),
        "walnut",
    ))
    .element(inside(
        "lobby-skirting",
        Geometry::union_all(rails),
        "walnut",
    ))
}

pub(super) fn tenant(
    mut part: PartBuilder,
    left: f64,
    end: f64,
    back: f64,
    y: f64,
    bar: bool,
) -> PartBuilder {
    let front = 0.47;
    let rear = if bar { back } else { STOCK_Z };
    let width = end - left;
    let depth = rear - front;
    let floor = if bar { "walnut" } else { "shop-tile" };
    // A band of the underlying tile shows between the field and its inset border.
    part = part.element(inside(
        "tenant-floor-field",
        block(
            [width - 0.33, 0.009, depth - 0.30],
            [left + 0.16, y - 0.006, front + 0.14],
        ),
        floor,
    ));
    let border = [
        block(
            [width - 0.50, 0.003, 0.056],
            [left + 0.24, y + 0.003, front + 0.25],
        ),
        block(
            [width - 0.50, 0.003, 0.056],
            [left + 0.24, y + 0.003, rear - 0.31],
        ),
        block(
            [0.056, 0.003, depth - 0.64],
            [left + 0.24, y + 0.003, front + 0.32],
        ),
        block(
            [0.056, 0.003, depth - 0.64],
            [end - 0.32, y + 0.003, front + 0.32],
        ),
    ];
    let skirts = [
        block([0.045, 0.16, depth - 0.10], [end - 0.065, y + 0.012, front]),
        block([0.05, 0.16, rear - 3.64], [left + 0.005, y + 0.012, 3.60]),
        block(
            [width - 1.93, 0.16, 0.05],
            [left + 1.82, y + 0.012, rear - 0.07],
        ),
    ];
    part = part
        .element(inside(
            "floor-border",
            Geometry::union_all(border),
            "copper",
        ))
        .element(inside(
            "tenant-skirting",
            Geometry::union_all(skirts),
            "walnut",
        ));
    let mut grid: Vec<_> = (1..=4)
        .map(|n| {
            block(
                [
                    width - 0.05,
                    if bar { 0.16 } else { 0.035 },
                    if bar { 0.18 } else { 0.047 },
                ],
                [
                    left + 0.025,
                    y + SHOP_HEIGHT - if bar { 0.165 } else { 0.039 },
                    front + depth * f64::from(n) / 5.0,
                ],
            )
        })
        .collect();
    if !bar {
        for f in [0.25, 0.5, 0.75] {
            grid.push(block(
                [0.043, 0.032, depth - 0.04],
                [left + width * f, y + SHOP_HEIGHT - 0.033, front + 0.02],
            ));
        }
        part = prices(part, left, end, y);
    }
    part.element(inside(
        "tenant-ceiling-grid",
        Geometry::union_all(grid),
        if bar { "walnut" } else { "trim" },
    ))
}

fn prices(part: PartBuilder, left: f64, end: f64, y: f64) -> PartBuilder {
    let sign = spot(left + 0.058, y + 1.61, 5.38, -super::FRAC_PI_2);
    part.element(
        inside(
            "price-board",
            at(block([1.18, 0.79, 0.045], [-0.59, 0.0, 0.0]), sign),
            "price-board",
        )
        .standalone(),
    )
    .element(inside(
        "price-board-type",
        at(
            print::word("DAILY", 0.043),
            sign.compose(Pose::at([-0.44, 0.47, -0.01])),
        ),
        "price-lettering",
    ))
    .element(
        inside(
            "drinks-board",
            at(block([1.06, 0.79, 0.045], [0.65, 0.0, 0.0]), sign),
            "price-board",
        )
        .standalone(),
    )
    .element(inside(
        "drinks-prices",
        at(
            Geometry::union_all([
                print::word("TEA 2", 0.044).placed(Pose::at([0.76, 0.45, -0.009])),
                print::word("CAN 3", 0.044).placed(Pose::at([0.76, 0.15, -0.009])),
            ]),
            sign,
        ),
        "price-lettering",
    ))
    .element(inside(
        "price-list",
        at(
            block([0.73, 0.027, 0.01], [-0.42, 0.15, -0.015])
                .arrayed(3, Pose::at([0.0, 0.085, 0.0])),
            sign,
        ),
        "amber",
    ))
    .element(inside(
        "counter-mat",
        block([0.83, 0.011, 1.94], [end - 2.55, y + 0.005, 3.28]),
        "tyre",
    ))
}
