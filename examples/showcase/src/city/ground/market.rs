//! A shop at the back of the open market leaves the lane between stalls free.
use super::{
    BuildingBuilder, Collision, Element, Instance, Layout, Part, Pose, Room, SHOP_HEIGHT, STOCK_Z,
    ValidationError, block, inside, partition, shop,
};
use ashlar::{CardinalFace, FaceSlots, StandIn};

pub(in crate::city) const WIDTH: f64 = 5.6;
const DEPTH: f64 = 12.0;

pub(super) fn shell() -> Result<Part, ValidationError> {
    let mut p = Part::builder("city:market-shop");
    for (id, shape) in [
        (
            "west-wall",
            block([0.12, SHOP_HEIGHT, DEPTH], [-0.12, 0.0, 0.0]),
        ),
        (
            "east-wall",
            block([0.12, SHOP_HEIGHT, DEPTH], [WIDTH, 0.0, 0.0]),
        ),
        (
            "rear-wall",
            block([WIDTH, SHOP_HEIGHT, 0.12], [0.0, 0.0, DEPTH]),
        ),
        (
            "display-sill",
            block([WIDTH - 2.05, 0.42, 0.16], [2.05, 0.0, -0.16]),
        ),
        (
            "fascia",
            block(
                [WIDTH - 2.05, 0.46, 0.19],
                [2.05, SHOP_HEIGHT - 0.46, -0.19],
            ),
        ),
    ] {
        p = p.element(Element::new(id, shape, "clad").collision(Collision::Bounds));
    }
    let entry = block([2.05, SHOP_HEIGHT, 0.16], [0.0, 0.0, -0.16])
        .subtract(block([1.38, 2.43, 0.38], [0.30, -0.03, -0.27]).portal("market-entrance"));
    let glass = block(
        [WIDTH - 2.05, SHOP_HEIGHT - 0.88, 0.04],
        [2.05, 0.42, -0.07],
    );
    let bead = block(
        [WIDTH - 2.05, SHOP_HEIGHT - 0.88, 0.05],
        [2.05, 0.42, -0.13],
    )
    .subtract(
        block(
            [WIDTH - 2.15, SHOP_HEIGHT - 0.98, 0.20],
            [2.10, 0.47, -0.21],
        )
        .portal("market-display"),
    );
    p = p
        .element(Element::new("entry-frame", entry, "walnut"))
        .element(Element::new("display-bead", bead, "trim").lod_size(0.0))
        .element(
            Element::new("display-glass", glass.clone(), "clear")
                .lod_size(0.0)
                .standalone()
                .collision(Collision::Bounds),
        )
        .element(Element::new("display-panel", glass, "shop").stand_in(StandIn::from_size(0.0)))
        .element(
            Element::new(
                "roof",
                block(
                    [WIDTH + 0.6, 0.19, DEPTH + 0.95],
                    [-0.30, SHOP_HEIGHT, -0.73],
                ),
                "metal",
            )
            .face_slots(
                FaceSlots::new()
                    .bottom("liner")
                    .mark_interior(CardinalFace::Bottom),
            ),
        )
        .element(
            inside(
                "floor",
                block([WIDTH, 0.04, DEPTH], [0.0, -0.04, 0.0]),
                "floor",
            )
            .collision(Collision::Bounds),
        );
    p = super::finishes::tenant(p, 0.0, WIDTH, DEPTH, 0.0, false);
    for (suffix, x, w) in [("left", 0.0, 0.30), ("right", 1.68, 0.37)] {
        p = p.element(
            Element::new(
                format!("entry-trim-{suffix}"),
                block([w - 0.008, 2.38, 0.19], [x + 0.004, 0.014, -0.178]),
                "copper",
            )
            .collision(Collision::Bounds),
        );
    }
    partition(
        p,
        "stock",
        Pose::at([0.0, 0.0, STOCK_Z]),
        WIDTH,
        SHOP_HEIGHT,
        [0.45, 1.65],
    )
    .build()
}

pub(in crate::city) fn place(
    mut builder: BuildingBuilder,
    prefix: &str,
    base: Pose,
    seed: u64,
) -> BuildingBuilder {
    let id = format!("{prefix}/market");
    builder = builder.instance(
        Instance::new(format!("{id}/shell"), "city:market-shop")
            .placed(base)
            .group("storey-0"),
    );
    for (name, z, depth) in [
        ("shop", 0.0, STOCK_Z),
        ("stock", STOCK_Z + 0.12, DEPTH - STOCK_Z - 0.12),
    ] {
        let mut room = Room::new(format!("{id}/{name}"), [WIDTH, SHOP_HEIGHT, depth])
            .placed(base.compose(Pose::at([0.0, 0.0, z])))
            .group("storey-0")
            .portal("stock");
        if name == "shop" {
            room = room.portal("market-entrance").portal("market-display");
        }
        builder = builder.room(room);
    }
    let mut layout = Layout {
        prefix: &id,
        base: base.compose(Pose::at([0.0, -super::FLOOR, 0.0])),
        instances: Vec::new(),
    };
    shop::place(&mut layout, 0.0, WIDTH, DEPTH, seed);
    for i in layout.instances {
        builder = builder.instance(i);
    }
    builder
}
