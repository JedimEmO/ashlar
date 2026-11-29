//! A public lobby and its street tenant share the sliding entrance. The cross
//! passage, furniture and room volumes all use the storey's own frame.
use super::storey::{Plan, TENEMENT};
use super::{
    Axis, BuildingBuilder, Collision, Element, FRAC_PI_2, Geometry, Instance, LINER, Part,
    PartBuilder, Pose, SLAB, ValidationError, at, plate, spot,
};
use ashlar::{Joint, Room};

mod bar;
mod finishes;
mod fittings;
mod frontage;
mod furniture;
mod lobby;
mod market;
pub(super) mod print;
mod shop;

pub(super) use finishes::mat_pocket;
pub(super) use market::{WIDTH as MARKET_WIDTH, place as market_shop};

const FLOOR: f64 = SLAB + LINER;
const SHOP_HEIGHT: f64 = 3.35;
const STOCK_Z: f64 = 9.1;

pub(super) fn division(plan: &Plan) -> f64 {
    plan.width * 0.5 + (plan.core[0] * 0.5 + 0.35).max(3.0)
}

fn block(size: [f64; 3], origin: [f64; 3]) -> Geometry {
    Geometry::cuboid(size).placed(Pose::at(origin))
}

fn inside(id: impl Into<String>, shape: Geometry, slot: &str) -> Element {
    Element::new(id, shape, slot)
        .uv(ashlar::UvMode::Box)
        .interior()
}

fn solid(id: impl Into<String>, shape: Geometry, slot: &str) -> Element {
    inside(id, shape, slot).collision(Collision::Bounds)
}

// The jambs each have a proxy. Only the reveal carries the portal cutter.
fn partition(
    mut part: PartBuilder,
    id: &str,
    pose: Pose,
    length: f64,
    height: f64,
    gap: [f64; 2],
) -> PartBuilder {
    let [left, right] = gap;
    for (suffix, x, width) in [("left", 0.0, left), ("right", right, length - right)] {
        part = part.element(solid(
            format!("{id}-{suffix}"),
            at(block([width, height, 0.12], [x, 0.0, 0.0]), pose),
            "liner",
        ));
    }
    let reveal = block([right - left, height, 0.12], [left, 0.0, 0.0]).subtract(
        block(
            [right - left - 0.12, 2.32, 0.32],
            [left + 0.06, -0.02, -0.1],
        )
        .portal(id),
    );
    part.element(inside(format!("{id}-head"), at(reveal, pose), "walnut"))
}

pub(super) fn walls(mut part: PartBuilder, plan: &Plan, height: f64) -> PartBuilder {
    let ([inset, _, _], _) = plan.room(height);
    let x = division(plan);
    let end = plan.width - inset;
    let back = plan.depth - inset;
    let core = back - plan.core[1];
    let middle = plan.width * 0.5;
    part = frontage::finish(part, plan, height);
    let ramp = Geometry::hull([middle + 0.23, middle + 1.59].into_iter().flat_map(|x| {
        [
            [x, 0.0, -1.8],
            [x, 0.004, -1.8],
            [x, FLOOR, inset - LINER],
            [x, 0.0, inset - LINER],
        ]
    }));
    part = part.element(
        Element::new("entrance-ramp", ramp, "concrete")
            .collision(Collision::Hull)
            .lod_size(0.0),
    );
    // Two 160 mm rises share a landing with the ramp. Each tread has
    // its own walkable top all the way to the next riser.
    for (i, (front, rear, top)) in [(-0.88, -0.52, FLOOR * 0.5), (-0.52, inset - LINER, FLOOR)]
        .into_iter()
        .enumerate()
    {
        let width = 1.82;
        part = part
            .element(
                Element::new(
                    format!("entrance-tread-{i}"),
                    block([width, top, rear - front], [middle - 1.59, 0.0, front]),
                    "concrete",
                )
                .collision(Collision::Bounds)
                .lod_size(0.0),
            )
            .element(
                Element::new(
                    format!("entrance-nosing-{i}"),
                    block(
                        [width - 0.044, 0.027, 0.054],
                        [middle - 1.568, top - 0.025, front - 0.006],
                    ),
                    "copper",
                )
                .lod_size(0.0),
            );
    }
    // Local +X runs towards the back of the building, local +Z to the left.
    part = partition(
        part,
        "arcade",
        spot(x, FLOOR, 0.43, -FRAC_PI_2),
        back - 0.43,
        height - FLOOR - LINER,
        [1.0, 3.1],
    );
    part = part.element(inside(
        "tenant-ceiling",
        block([end - x, 0.1, back - 0.43], [x, FLOOR + SHOP_HEIGHT, 0.43]),
        "liner",
    ));
    // The timber facing conceals the dead space beside the lift shaft.
    let left = (plan.width - plan.core[0]) * 0.5;
    part = part.element(solid(
        "service-wall",
        block(
            [left - inset, height - FLOOR - LINER, 0.16],
            [inset, FLOOR, core],
        ),
        "walnut",
    ));
    if plan.name == TENEMENT.name {
        part = bar::booth_wall(part, end, back);
    } else {
        part = partition(
            part,
            "stock",
            Pose::at([x, FLOOR, STOCK_Z]),
            end - x,
            SHOP_HEIGHT,
            [0.45, 1.65],
        );
    }
    // A tiled dado returns through the lobby. The two rails stop at the
    // passage, so neither runs across its opening.
    let start = 3.55;
    let dado = block(
        [0.045, 1.12, core - start],
        [x - 0.166, FLOOR + 0.012, start],
    );
    part = part
        .element(inside("arcade-dado", dado, "jade"))
        .element(inside(
            "arcade-cap",
            block(
                [0.06, 0.037, core - start],
                [x - 0.182, FLOOR + 1.133, start],
            ),
            "copper",
        ));
    part = finishes::tenant(part, x, end, back, FLOOR, plan.name == TENEMENT.name);
    part = finishes::reception(part, plan, height);
    lobby::lift_finish(part, plan, core)
}

struct Layout<'a> {
    prefix: &'a str,
    base: Pose,
    instances: Vec<Instance>,
}

impl Layout<'_> {
    fn put(&mut self, id: &str, part: &str, position: [f64; 3], turn: f64) {
        let [x, y, z] = position;
        self.instances.push(
            Instance::new(
                format!("{}/ground/{id}", self.prefix),
                format!("city:{part}"),
            )
            .placed(self.base.compose(spot(x, FLOOR + y, z, turn)))
            .group(super::metropolis::storey_group(0)),
        );
    }

    // fixtures.rs reads these without slashes. The origin is the lower lens.
    fn lamp(&mut self, kind: &str, id: &str, part: &str, position: [f64; 3], turn: f64) {
        self.put(id, part, position, turn);
        if let Some(last) = self.instances.last_mut() {
            last.id = format!("{kind}-{}-{id}", self.prefix.replace('/', "-"));
        }
    }
}

pub(super) fn furnish(
    mut builder: BuildingBuilder,
    prefix: &str,
    base: Pose,
    plan: &Plan,
    height: f64,
    seed: u64,
) -> BuildingBuilder {
    let ([inset, _, _], _) = plan.room(height);
    let x = division(plan);
    let back = plan.depth - inset;
    let bar = plan.name == TENEMENT.name;
    let front = 0.43;
    let mut tenant = Room::new(
        format!("{prefix}/{}", if bar { "bar" } else { "shop" }),
        [
            plan.width - inset - x,
            SHOP_HEIGHT,
            if bar { back } else { STOCK_Z } - front,
        ],
    )
    .placed(base.compose(Pose::at([x, FLOOR, front])))
    .group(super::metropolis::storey_group(0))
    .portal("arcade")
    .portal("display-right");
    let mut layout = Layout {
        prefix,
        base,
        instances: Vec::new(),
    };
    frontage::place(&mut layout, plan, seed);
    lobby::place(&mut layout, plan, height);
    if bar {
        bar::place(&mut layout, x, back);
    } else {
        tenant = tenant.portal("stock");
        builder = builder.room(
            Room::new(
                format!("{prefix}/stock"),
                [plan.width - inset - x, SHOP_HEIGHT, back - STOCK_Z - 0.12],
            )
            .placed(base.compose(Pose::at([x, FLOOR, STOCK_Z + 0.12])))
            .group(super::metropolis::storey_group(0))
            .portal("stock"),
        );
        shop::place(&mut layout, x, plan.width - inset, back, seed);
    }
    for i in layout.instances {
        builder = builder.instance(i);
    }
    builder.room(tenant)
}

pub(super) fn parts() -> Result<Vec<Part>, ValidationError> {
    let mut parts = furniture::parts()?;
    parts.extend(lobby::parts()?);
    parts.extend(fittings::shop_parts()?);
    parts.extend(fittings::bar_parts()?);
    parts.extend(fittings::lobby_parts()?);
    parts.extend(shop::parts()?);
    parts.push(market::shell()?);
    parts.push(frontage::awning()?);
    Ok(parts)
}
