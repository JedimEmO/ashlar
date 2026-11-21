//! The stone keep with a working yard in front of it and to its west: the
//! scene for everything a building does at run time.
//!
//! - a post mill on a trestle, its four sails on a rotor,
//! - a dry-stone wall run with a boarded gate that slides behind the next
//!   section, and one section that breaks into twelve stones,
//! - three oak crates, one stacked on another, that break into shell pieces,
//! - a banner and a lantern on posts, swaying in the wind.
//!
//! - a working yard's things: a cresset brazier by the keep's gate, a woodpile against
//!   the wall, a handcart by the mill, sacks and barrels at its door, a trough and hay
//!   bales.
//!
//! The keep brings its own: gate leaves and a postern on hinges, and two
//! banners on its front face. Everything that moves is authored at rest: the
//! gate shut, the sails at their first angle, the leaves shut across their
//! doorways. The joints say how each one moves, and where a spawned building
//! puts it.

use std::f64::consts::FRAC_PI_2;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Axis, Binding, Building, Collision, Element, Fracture, Geometry, Instance, Joint, Part, Pose,
    UvMode, ValidationError,
};

use crate::furnishings::{Hand, HandHeap, Param};
use crate::keep;

/// The windshaft's height above grade.
const SHAFT_Y: f64 = 5.60;
/// Where the sails' hub turns, in the mill's frame: in front of the buck,
/// whose front face, roof overhang included, is at `z = -1.90`.
const HUB: [f64; 3] = [0.0, SHAFT_Y, -2.35];
/// How fast the sails turn, radians a second: one turn in about seven seconds,
/// anticlockwise seen from in front.
const SAIL_SPEED: f64 = -0.9;

/// The wall run's outer face, and how deep a section is.
const WALL_Z: f64 = -7.75;
const WALL_DEPTH: f64 = 0.5;
/// The wall run, west to east: each section's west end. The gap between the
/// second and third holds the sliding gate.
const WALLS: [(&str, &str, f64); 4] = [
    ("wall-1", "yard:wall", -14.4),
    ("wall-2", "yard:wall", -11.4),
    ("wall-3", "yard:wall", -6.2),
    ("breach", "yard:wall-breach", -3.2),
];
/// The gateway between `wall-2` and `wall-3`.
const GAP: [f64; 2] = [-8.4, -6.2];
/// The gate's width: 5 cm wider than the gap at each side.
const GATE_W: f64 = 2.3;

/// Where the keep, and the yard laid out in its frame, stands in the scene:
/// turned half round about the keep's middle, so its front and the yard face
/// `+Z`.
///
/// The web demo frames every scene from the south-east, `+X` and `+Z`, and
/// the keep's gate faces `-Z`. Turned, the opening view looks at the gate
/// leaves, the front banners and the yard rather than at the back wall.
pub fn keep_pose() -> Pose {
    Pose::at([7.4, 0.0, 6.8]).rotated(DQuat::from_rotation_y(std::f64::consts::PI))
}

/// The keep with the yard's parts and placements added, all of it turned by
/// [`keep_pose`]. Every position in this module is in the keep's own frame.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or the assembly fails
/// validation.
pub fn building() -> Result<Building, ValidationError> {
    let mut recipe = keep::building()?.into_recipe();
    recipe.id = "showcase:keep-yard".into();
    for (slot, key) in [
        ("oak", "library:beam-oak"),
        ("crate", "library:beam-oak"),
        ("splinters", "library:varnished-oak"),
        ("drystone", "library:ashlar-blocks"),
        ("rubble_core", "library:bedrock"),
    ] {
        recipe.materials.insert(slot.into(), Binding::new(key));
    }
    recipe.parts.extend([
        windmill()?,
        crate_part()?,
        wall("yard:wall", None)?,
        wall(
            "yard:wall-breach",
            Some(Fracture::new(23, 12, "rubble_core")),
        )?,
        gate()?,
        banner_post()?,
        lantern_post()?,
    ]);

    let mut instances = vec![
        Instance::new("windmill", "yard:windmill").placed(Pose::at([-8.0, 0.0, 3.0])),
        Instance::new("yard_gate", "yard:gate").placed(Pose::at([
            GAP[0] - (GATE_W - (GAP[1] - GAP[0])) * 0.5,
            0.0,
            WALL_Z + WALL_DEPTH + 0.03,
        ])),
        // West of the gate's approach, so the opening view sees the gate
        // past it rather than through it.
        Instance::new("banner_post", "yard:banner-post").placed(Pose::at([-4.5, 0.0, -2.2])),
        Instance::new("lantern_post", "yard:lantern-post").placed(Pose::at([1.0, 0.0, -5.2])),
    ];
    for (id, part, x) in WALLS {
        instances.push(Instance::new(id, part).placed(Pose::at([x, 0.0, WALL_Z])));
    }
    // Two crates on the ground and the third on the first, each turned a
    // little so the stack does not read as one block.
    for (id, at, turn) in [
        ("crate-1", [-5.0, 0.0, -5.4], 0.10),
        ("crate-2", [-3.7, 0.0, -5.7], -0.25),
        ("crate-3", [-5.0, 0.901, -5.4], 0.50),
    ] {
        instances.push(
            Instance::new(id, "yard:crate")
                .placed(Pose::at(at).rotated(DQuat::from_rotation_y(turn))),
        );
    }
    recipe.instances.extend(instances);
    let turn = keep_pose();
    for instance in &mut recipe.instances {
        instance.pose = turn.compose(instance.pose);
    }
    for room in &mut recipe.rooms {
        room.pose = turn.compose(room.pose);
    }
    dressed(recipe.build()?)
}

/// What the yard is dressed with by hand, in the keep's frame: a cresset brazier by the keep's
/// gate, a woodpile against the wall run, a handcart by the mill, barrels at the mill's door, a
/// trough and hay bales.
pub const YARD_THINGS: [Hand; 6] = [
    Hand::new("yard-brazier", "keep:brazier", "", [4.3, 0.0, -1.5], 0.0, 3),
    Hand::new(
        "yard-woodpile",
        "village:woodpile",
        "",
        [-11.0, 0.0, -7.22],
        0.0,
        4,
    ),
    Hand::new(
        "yard-handcart",
        "village:handcart",
        "",
        [-5.2, 0.0, 1.6],
        70.0,
        5,
    ),
    Hand::new(
        "yard-barrel-0",
        "village:barrel",
        "",
        [-6.6, 0.0, 0.45],
        180.0,
        6,
    )
    .params(&[
        ("size", Param::Choice("barrel")),
        ("weathered", Param::Bool(true)),
    ]),
    Hand::new(
        "yard-barrel-1",
        "village:barrel",
        "",
        [-6.0, 0.0, 0.2],
        160.0,
        7,
    )
    .params(&[
        ("size", Param::Choice("keg")),
        ("weathered", Param::Bool(true)),
    ]),
    Hand::new(
        "yard-trough",
        "village:trough",
        "",
        [2.6, 0.0, -4.4],
        0.0,
        8,
    ),
];

/// What the yard piles by hand: sacks at the mill's door and hay bales by the wall.
pub const YARD_HEAPS: [HandHeap; 2] = [
    HandHeap {
        id: "yard-sacks",
        room: "",
        roles: &[("sack", 1.0)],
        count: [3, 4],
        how: "pile",
        at: [-9.4, 0.0, 0.25],
        yaw: 180.0,
        size: [1.6, 0.6],
        seed: 41,
    },
    HandHeap {
        id: "yard-bales",
        room: "",
        roles: &[("bale", 1.0)],
        count: [3, 3],
        how: "pile",
        at: [-13.4, 0.0, -6.75],
        yaw: 0.0,
        size: [2.0, 1.0],
        seed: 42,
    },
];

/// Every thing the yard is dressed with, in the keep's frame: the hand table and heaps.
///
/// # Errors
///
/// What a family or an arrangement refuses.
pub fn things() -> Result<Vec<ashlar_things::Placement>, ValidationError> {
    use crate::things::{self, Style};
    let kit = things::kit(Style::Village);
    let mut placements = crate::furnishings::hand_placements(&YARD_THINGS, &kit);
    for heap in &YARD_HEAPS {
        placements.extend(heap.placements(&kit)?);
    }
    Ok(placements)
}

/// The yard with its things merged into it, turned with the keep.
fn dressed(building: Building) -> Result<Building, ValidationError> {
    use crate::things::{self, Style};
    use ashlar_things::{Disposition, Placement, apply};
    let kit = things::kit(Style::Village);
    let turn = keep_pose();
    let mut placements = things()?;
    for placement in &mut placements {
        placement.pose = turn.compose(placement.pose);
    }
    things::rules::merged_detail(&mut placements, &kit, &|_, _| true);
    let merged = |_: &Placement, _: &ashlar::ThingMeta| Disposition::Merged;
    Ok(apply(building, &placements, &kit, &[], "things", &merged)?.building)
}

/// A plain box from `min` to `max`.
fn cut_box(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// A straight member of `size` across, from `from` to `to`: the hull of its
/// eight corners.
fn beam(from: DVec3, to: DVec3, size: [f64; 2]) -> Geometry {
    let along = (to - from).normalize();
    let reference = if along.y.abs() < 0.9 {
        DVec3::Y
    } else {
        DVec3::X
    };
    let across = along.cross(reference).normalize() * (size[0] * 0.5);
    let up = across.cross(along).normalize() * (size[1] * 0.5);
    let mut corners = Vec::with_capacity(8);
    for end in [from, to] {
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            corners.push((end + across * a + up * b).to_array());
        }
    }
    Geometry::hull(corners)
}

/// One sail in its own frame: radial along `+Y` from the hub, the lattice to
/// its `+X` side and to the front (`-Z`) of the stock.
///
/// Every member is a separate box with a few millimetres between it and the
/// next, so the union adds no faces where bars would otherwise cross the
/// stock and the rails.
fn sail(turn: f64) -> Vec<Geometry> {
    let rotation = DQuat::from_rotation_z(turn);
    let hub = DVec3::from(HUB);
    let placed = |min: [f64; 3], size: [f64; 3]| {
        Geometry::cuboid(size).placed(Pose {
            translation: hub + rotation * DVec3::from(min),
            rotation,
        })
    };
    // The stock, 0.18 m square, to 5.0 m out.
    let mut members = vec![placed([-0.09, 0.252, -0.09], [0.18, 5.0 - 0.252, 0.18])];
    // Two rails, 1.5 m apart outside to outside, from 1.0 m out.
    for x in [-0.45, 0.99] {
        members.push(placed([x, 1.0, -0.17], [0.06, 4.0, 0.08]));
    }
    // Nine bars across, in front of the stock and between the rails.
    for k in 0..9 {
        let r = 1.025 + f64::from(k) * (3.95 / 8.0);
        members.push(placed([-0.387, r - 0.025, -0.15], [1.374, 0.05, 0.055]));
    }
    members
}

/// The post mill, in its own frame: the post's axis at grade, the sails in
/// front of the buck toward `-Z`.
///
/// A 0.40 m post rises to 2.60 m from two crossed trees on stone piers,
/// braced by quarter bars. The buck on top is 3.2 m wide, 3.6 m deep and
/// reaches 6.80 m under a pitched roof, with a ladder and a tail pole behind.
/// The windshaft comes out of its front at 5.60 m, and the four sails, each a
/// stock to 5.0 m and a 1.5 by 4.0 m lattice of two rails and nine bars, turn
/// on a rotor about it. Their tips pass about 0.6 m above the ground.
fn windmill() -> Result<Part, ValidationError> {
    let mut piers = Vec::new();
    for (x, z, height) in [
        (-1.8, 0.0, 0.40),
        (1.8, 0.0, 0.40),
        (0.0, -1.8, 0.70),
        (0.0, 1.8, 0.70),
    ] {
        piers.push(cut_box(
            [x - 0.25, 0.0, z - 0.25],
            [x + 0.25, height, z + 0.25],
        ));
    }
    let mut trestle = vec![
        cut_box([-2.0, 0.40, -0.15], [2.0, 0.70, 0.15]),
        cut_box([-0.15, 0.70, -2.0], [0.15, 1.00, 2.0]),
    ];
    for side in [-1.0, 1.0] {
        trestle.push(beam(
            DVec3::new(side * 1.6, 0.62, 0.0),
            DVec3::new(side * 0.18, 2.05, 0.0),
            [0.14, 0.14],
        ));
        trestle.push(beam(
            DVec3::new(0.0, 0.92, side * 1.6),
            DVec3::new(0.0, 2.05, side * 0.18),
            [0.14, 0.14],
        ));
    }
    let post = cut_box([-0.2, 0.45, -0.2], [0.2, 2.60, 0.2]);
    let roof = Geometry::hull([
        [-1.7, 6.0, -1.9],
        [1.7, 6.0, -1.9],
        [0.0, 6.80, -1.9],
        [-1.7, 6.0, 1.9],
        [1.7, 6.0, 1.9],
        [0.0, 6.80, 1.9],
    ]);
    let buck = cut_box([-1.6, 2.60, -1.8], [1.6, 6.10, 1.8]).union(roof);
    let windshaft = Geometry::cylinder(0.13, 0.92, 12).placed(
        Pose::at([HUB[0], HUB[1], HUB[2] + 0.13]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
    );
    let mut sails = vec![cut_box(
        [HUB[0] - 0.25, HUB[1] - 0.25, HUB[2] - 0.12],
        [HUB[0] + 0.25, HUB[1] + 0.25, HUB[2] + 0.12],
    )];
    for k in 0..4 {
        sails.extend(sail(f64::from(k) * FRAC_PI_2));
    }
    // A ladder up to the buck's door at the back: two strings and eight
    // treads between them, clear of each other.
    let top = DVec3::new(0.0, 2.65, 1.85);
    let foot = DVec3::new(0.0, 0.0, 4.2);
    let mut ladder = Vec::new();
    for x in [-0.43, 0.43] {
        ladder.push(beam(top + DVec3::X * x, foot + DVec3::X * x, [0.06, 0.18]));
    }
    for k in 1..=8 {
        let at = top.lerp(foot, f64::from(k) / 9.0);
        ladder.push(cut_box(
            [-0.398, at.y - 0.02, at.z - 0.11],
            [0.398, at.y + 0.02, at.z + 0.11],
        ));
    }
    let tail = beam(
        DVec3::new(0.0, 3.0, 1.85),
        DVec3::new(0.0, 0.8, 6.0),
        [0.2, 0.2],
    );

    Part::builder("yard:windmill")
        .element(Element::new("piers", Geometry::union_all(piers), "dressed").uv(UvMode::Box))
        .element(Element::new("trestle", Geometry::union_all(trestle), "oak").uv(UvMode::Box))
        .element(
            Element::new("post", post, "oak")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("buck", buck, "oak")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(Element::new("windshaft", windshaft, "oak").uv(UvMode::Box))
        .element(Element::new("ladder", Geometry::union_all(ladder), "oak").uv(UvMode::Box))
        .element(Element::new("tail_pole", tail, "oak").uv(UvMode::Box))
        .element(
            Element::new("sails", Geometry::union_all(sails), "oak")
                .uv(UvMode::Box)
                .on_joint("sails"),
        )
        .joint(Joint::rotor("sails", Pose::at(HUB), Axis::Z, SAIL_SPEED))
        .build()
}

/// An oak crate 0.90 m across, hollow inside 4 cm walls, its origin at the
/// centre of its foot. It breaks into eight shards whose broken faces wear
/// `splinters`; a shard is a piece of the shell, never a solid lump.
fn crate_part() -> Result<Part, ValidationError> {
    let body = cut_box([-0.45, 0.0, -0.45], [0.45, 0.90, 0.45])
        .subtract(cut_box([-0.41, 0.04, -0.41], [0.41, 0.86, 0.41]));
    Part::builder("yard:crate")
        .element(
            Element::new("body", body, "crate")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .fracture(Fracture::new(11, 8, "splinters")),
        )
        .build()
}

/// A dry-stone wall section 3.0 m long, 1.2 m high and 0.5 m deep, from its
/// origin along `+X` and `+Z`. With a fracture it breaks into stones whose
/// broken faces show the wall's core.
fn wall(id: &str, fracture: Option<Fracture>) -> Result<Part, ValidationError> {
    let mut element = Element::new(
        "wall",
        cut_box([0.0; 3], [3.0, 1.2, WALL_DEPTH]),
        "drystone",
    )
    .uv(UvMode::Box)
    .collision(Collision::Bounds);
    if let Some(fracture) = fracture {
        element = element.fracture(fracture);
    }
    Part::builder(id).element(element).build()
}

/// A boarded gate 2.3 m wide and 1.6 m tall, its boards grooved on the outer
/// face (`z = 0`) and two ledges and a brace on the inner one. It stands just
/// behind the wall run and slides along it, 2.3 m east, behind the next
/// section.
fn gate() -> Result<Part, ValidationError> {
    let mut grooves = Vec::new();
    for k in 1..12 {
        let x = f64::from(k) * GATE_W / 12.0;
        grooves.push(cut_box([x - 0.006, 0.0, -0.01], [x + 0.006, 1.70, 0.004]));
    }
    let boards =
        cut_box([0.0, 0.04, 0.0], [GATE_W, 1.64, 0.06]).subtract(Geometry::union_all(grooves));
    let gate = Geometry::union_all([
        boards,
        cut_box([0.08, 0.30, 0.055], [GATE_W - 0.08, 0.45, 0.09]),
        cut_box([0.08, 1.20, 0.055], [GATE_W - 0.08, 1.35, 0.09]),
        beam(
            DVec3::new(0.25, 0.42, 0.0725),
            DVec3::new(GATE_W - 0.25, 1.23, 0.0725),
            [0.13, 0.035],
        ),
    ]);
    Part::builder("yard:gate")
        .element(
            Element::new("gate", gate, "oak")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .on_joint("slide"),
        )
        .joint(Joint::slider(
            "slide",
            Pose::default(),
            Axis::X,
            [0.0, GATE_W],
        ))
        .build()
}

/// A 3.5 m oak post with a 1.2 m arm along `+X` at its head, and a banner of
/// 0.8 by 1.8 m hung from the arm on a flexing swing about it.
fn banner_post() -> Result<Part, ValidationError> {
    Part::builder("yard:banner-post")
        .element(
            Element::new(
                "post",
                cut_box([-0.08, 0.0, -0.08], [0.08, 3.5, 0.08]),
                "oak",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(
            Element::new("arm", cut_box([0.0, 3.28, -0.05], [1.2, 3.38, 0.05]), "oak")
                .uv(UvMode::Box),
        )
        .element(
            Element::new(
                "cloth",
                cut_box([0.3, 1.46, -0.0075], [1.1, 3.26, 0.0075]),
                "banner",
            )
            .uv(UvMode::Box)
            .on_joint("banner"),
        )
        // The arm is the frame's +X already, and -Y is down.
        .joint(Joint::swing("banner", Pose::at([0.7, 3.33, 0.0]), 0.25).flexing())
        .build()
}

/// A 2.4 m iron post with a 0.6 m arm along `+X`, and a lantern 0.2 m across
/// hanging from its tip: a cap, four bars and a base round a lit glass. The
/// lantern swings rigidly about the arm.
fn lantern_post() -> Result<Part, ValidationError> {
    let x = 0.55;
    let hook = cut_box([x - 0.006, 2.235, -0.006], [x + 0.006, 2.302, 0.006]);
    let cap = Geometry::hull([
        [x - 0.11, 2.20, -0.11],
        [x + 0.11, 2.20, -0.11],
        [x - 0.11, 2.20, 0.11],
        [x + 0.11, 2.20, 0.11],
        [x, 2.26, 0.0],
    ]);
    let base = cut_box([x - 0.10, 1.955, -0.10], [x + 0.10, 1.98, 0.10]);
    let mut cage = vec![hook, cap, base];
    for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (bx, bz) = (x + sx * 0.085, sz * 0.085);
        cage.push(cut_box(
            [bx - 0.006, 1.975, bz - 0.006],
            [bx + 0.006, 2.205, bz + 0.006],
        ));
    }
    let glow = cut_box([x - 0.07, 1.985, -0.07], [x + 0.07, 2.19, 0.07]);
    Part::builder("yard:lantern-post")
        .element(
            Element::new(
                "post",
                cut_box([-0.05, 0.0, -0.05], [0.05, 2.4, 0.05]),
                "metal",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "arm",
                cut_box([0.0, 2.30, -0.025], [0.6, 2.36, 0.025]),
                "metal",
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new("cage", Geometry::union_all(cage), "metal")
                .uv(UvMode::Box)
                .on_joint("lantern"),
        )
        .element(
            Element::new("light", glow, "embers")
                .uv(UvMode::Box)
                .on_joint("lantern"),
        )
        .joint(Joint::swing("lantern", Pose::at([x, 2.30, 0.0]), 0.2))
        .build()
}
