//! A walkable two-storey medieval tower keep authored with [`Floorplan`],
//! [`Stair`] and [`Railing`] for the rooms, and dressed in the recipe API's
//! real shapes outside:
//!
//! - a battered plinth (one convex hull per straight run, mitred at the
//!   corners) under a swept plinth course,
//! - coursed ashlar walls with long-and-short quoins and a swept string
//!   course at the first floor,
//! - cross-slit arrow loops with oillets in the ground storey and two-light
//!   round-headed windows in the hall storey, each with jamb stones, a head,
//!   a weathered sill, a swept hood mould and iron saddle bars,
//! - a projecting gate porch with jamb stones, imposts, eleven voussoirs, an
//!   extruded hood mould and a pair of boarded, iron-strapped oak leaves on
//!   hinges, authored shut and standing open when the keep spawns,
//! - two banners on iron rods on the front face, swaying in the wind,
//! - stepped machicolation corbels carrying an arcaded parapet with merlons
//!   2.0 m above the wall walk, crenels 0.73 to 0.88 m wide and weathered
//!   copes,
//! - a round stair turret with a battered foot, slit lights, a corbel table
//!   and a bellcast conical roof,
//! - a slated roof behind the parapet: a pitched roof on wallheads between
//!   crow-stepped gables, with a stone ridge, eaves gutters and a tapered
//!   chimney stack with an oversailing cope on the back gable.
//!
//! Dimensions are real ones: ashlar courses of about 0.25 to 0.33 m, doors
//! 1.04 x 2.16 m and a 1.40 m gate, storeys of 3.3 and 3.8 m, window reveals
//! of 0.30 m to the frame, a 0.35 m eaves overhang and a 48 degree slate roof.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{
    ArchStyle, Axis, Binding, Building, BuildingBuilder, Collision, Cutout, DoorSpec, Element,
    Floorplan, Geometry, Instance, Joint, LoftStation, MergeGroup, ParamValue, Part, Pose,
    Profile2D, Railing, RoomSpec, Stair, StoreyPlan, UvMode, UvTransform, ValidationError,
    WindowSpec, ZoneId,
};

use crate::furnishings::{
    Hand, HandHeap, Param, bookcase_where, catalogue_piece, family_piece, hearth_fireplace,
};

/// Ground finished floor elevation above exterior grade.
const GROUND_Y: f64 = 0.26;
/// Ground guardroom clear ceiling height.
const GROUND_CLEAR: f64 = 3.30;
/// Structural floor slab thickness.
const SLAB: f64 = 0.30;
/// Hall storey finished floor elevation (`3.86 m`).
const UPPER_Y: f64 = GROUND_Y + GROUND_CLEAR + SLAB;
/// Hall storey clear height: the hall is the tall room of a keep.
const UPPER_CLEAR: f64 = 3.80;
/// Wall head, where the wall walk's deck starts (`7.66 m`).
const EAVE_Y: f64 = UPPER_Y + UPPER_CLEAR;
/// Thickness of the wall walk's stone deck.
const DECK: f64 = 0.22;
/// Wall walk level (`7.88 m`).
const WALK_Y: f64 = EAVE_Y + DECK;
/// Exterior wall thickness.
const EXT_WALL: f64 = 0.60;
/// Interior partition thickness.
const PART_WALL: f64 = 0.22;
/// Interior X span.
const W: f64 = 7.40;
/// Interior Z span.
const D: f64 = 6.80;
/// Outer wall faces.
const X0: f64 = -EXT_WALL;
const X1: f64 = W + EXT_WALL;
const Z0: f64 = -EXT_WALL;
const Z1: f64 = D + EXT_WALL;

/// Battered plinth: height and how far its foot stands out of the wall face.
const PLINTH_H: f64 = 1.10;
const PLINTH_OUT: f64 = 0.32;

/// Arrow loop: a 0.16 m slit, 1.30 m tall, 0.90 m above the floor.
const LOOP_W: f64 = 0.16;
const LOOP_H: f64 = 1.30;
const LOOP_SILL: f64 = 0.90;
/// Two-light hall window: 1.10 x 1.60 m with a 0.14 m mullion.
const LIGHT_W: f64 = 1.10;
const LIGHT_H: f64 = 1.60;
const LIGHT_SILL: f64 = 0.75;
const MULLION: f64 = 0.14;
/// Main gate: 1.40 m passage behind a 1.30 m arch springing 1.95 m up.
const GATE_X: f64 = 2.65;
const GATE_W: f64 = 1.40;
const GATE_H: f64 = 2.62;
const ARCH_W: f64 = 1.30;
const SPRING: f64 = GROUND_Y + 1.95;
/// Back door.
const POSTERN_X: f64 = 5.95;
const POSTERN_W: f64 = 1.04;
const POSTERN_H: f64 = 2.16;

/// Machicolation corbels: three 0.28 m courses projecting 0.2 m each.
const CORBEL_COURSE: f64 = 0.28;
const CORBEL_W: f64 = 0.40;
/// The parapet's outer face stands this far out of the wall face, and its
/// inner face `MACHI_SLOT` out, leaving the drop slot between.
const PARAPET_OUT: f64 = 0.60;
const MACHI_SLOT: f64 = 0.25;
/// Breastwork top above the walk, and merlon top above the walk.
const BREAST: f64 = 0.90;
/// Top of the arcaded skirt under the breastwork, above the wall head.
const SKIRT_TOP: f64 = 0.15;
const MERLON_TOP: f64 = 2.00;

/// Stair turret on the front-east corner.
const TURRET_C: [f64; 2] = [X1 + 0.55, Z0 - 0.55];
const TURRET_R: f64 = 1.35;

/// Roof behind the parapet: wallheads, crow-stepped gables, 48 degree pitch.
const ROOF_X0: f64 = X0 + 1.25;
const ROOF_X1: f64 = X1 - 1.25;
const GABLE_Z0: f64 = Z0 + 1.20;
const GABLE_Z1: f64 = Z1 - 1.20;
const GABLE_T: f64 = 0.50;
const WALLHEAD_H: f64 = 0.70;
const PITCH_DEG: f64 = 48.0;
const ROOF_T: f64 = 0.14;
const EAVES: f64 = 0.35;

/// Which outer wall face something sits on.
#[derive(Clone, Copy, Debug)]
enum Face {
    Front,
    Back,
    East,
    West,
}

impl Face {
    /// Turn about Y that takes local `+Z` to this face's outward normal.
    fn yaw(self) -> f64 {
        match self {
            Self::Front => PI,
            Self::Back => 0.0,
            Self::East => FRAC_PI_2,
            Self::West => -FRAC_PI_2,
        }
    }

    /// A frame on the outer wall plane at `along` (x for front and back, z
    /// for east and west) and height `y`: local `+X` along the wall, `+Y`
    /// up, `+Z` outward.
    fn pose(self, along: f64, y: f64) -> Pose {
        let at = match self {
            Self::Front => [along, y, Z0],
            Self::Back => [along, y, Z1],
            Self::East => [X1, y, along],
            Self::West => [X0, y, along],
        };
        Pose::at(at).rotated(DQuat::from_rotation_y(self.yaw()))
    }

    /// The floorplan's `[x, z]` for an opening centred at `along`.
    fn plan(self, along: f64) -> [f64; 2] {
        match self {
            Self::Front => [along, 0.0],
            Self::Back => [along, D],
            Self::East => [W, along],
            Self::West => [0.0, along],
        }
    }
}

/// Arrow loops in the ground storey.
const LOOPS: [(&str, Face, f64); 5] = [
    ("loop-armoury-front", Face::Front, 5.95),
    ("loop-armoury-east-a", Face::East, 2.00),
    ("loop-armoury-east-b", Face::East, 4.90),
    ("loop-guard-back", Face::Back, 2.65),
    ("loop-guard-west", Face::West, 3.40),
];

/// Two-light windows in the hall storey.
const LIGHTS: [(&str, Face, f64); 7] = [
    ("win-solar-front", Face::Front, 2.65),
    ("win-chamber-front", Face::Front, 5.95),
    ("win-chamber-east-a", Face::East, 2.00),
    ("win-chamber-east-b", Face::East, 4.90),
    ("win-solar-back", Face::Back, 2.65),
    ("win-chamber-back", Face::Back, 5.95),
    ("win-solar-west", Face::West, 3.40),
];

/// Build the walkable stone tower keep with furnished guardroom and hall.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
pub fn building() -> Result<Building, ValidationError> {
    dressed(builder()?.build()?)
}

/// The keep with a gargoyle on each of the parapet's two left corner legs,
/// front and back, fused into the breastwork through the roof's merge group.
///
/// The plain keep is [`building`], whose recipe this one holds unchanged with
/// one part and two instances added. The front-right corner is the stair
/// turret, so both gargoyles stand on the left.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
pub fn carved() -> Result<Building, ValidationError> {
    let mut builder = builder()?.part(crate::carving::gargoyle("keep:gargoyle")?);
    for (id, face) in [
        ("gargoyle_front", Face::Front),
        ("gargoyle_back", Face::Back),
    ] {
        builder = builder.instance(
            Instance::new(id, "keep:gargoyle")
                .placed(gargoyle_pose(face))
                .group("roof"),
        );
    }
    dressed(builder.build()?)
}

/// Where a gargoyle's spout foot sits on `face`'s parapet: the middle of the
/// run's 1.2 m left corner leg, 0.30 m above the walk, on the breastwork's
/// outer face, with local `+Z` out of the wall.
fn gargoyle_pose(face: Face) -> Pose {
    face.pose(X0, EAVE_Y + DECK + 0.30)
        .compose(Pose::at([0.0, 0.0, PARAPET_OUT]))
}

/// The ivy's roots, each 8 cm in front of the battered plinth's foot: two on
/// the front face left of the gate porch, one on the west face. Ivy grown
/// from them climbs the plinth, the front wall left of the gate and round the
/// front-left corner onto the west face.
#[must_use]
pub fn ivy_roots() -> Vec<[f64; 3]> {
    vec![
        [0.3, 0.05, Z0 - PLINTH_OUT - 0.08],
        [1.2, 0.05, Z0 - PLINTH_OUT - 0.08],
        [X0 - PLINTH_OUT - 0.08, 0.05, 1.0],
    ]
}

/// The keep's recipe up to its build, so [`carved`] can add to it.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "one place that lists the keep's rooms, openings, dressings and furnishings; \
              the stair well's x and z origins"
)]
fn builder() -> Result<BuildingBuilder, ValidationError> {
    let stair = Stair::straight("keep:stair", GROUND_CLEAR + SLAB, 1.04)
        .step_profile(0.24, 0.176)
        .slots("stone_floor", "timber_frame", "metal")
        .railings(false, true)
        .zone(ZoneId::Room("guardroom".into()));
    let [stair_w, stair_run] = stair.footprint();
    let stair_part = stair.build()?;

    let well_x0 = 0.36;
    let well_z0 = 0.90;
    let well_w = stair_w + 0.14;
    let well_d = stair_run + 0.30;

    let mut ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
        .room(RoomSpec::rect(
            "guardroom",
            [0.0, 0.0],
            [4.5, D],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "armoury",
            [4.5, 0.0],
            [2.9, D],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("front-gate", [GATE_X, 0.0]).size(GATE_W, GATE_H))
        .door(DoorSpec::new("postern-door", [POSTERN_X, D]).size(POSTERN_W, POSTERN_H))
        .door(DoorSpec::new("door-guard-armoury", [4.5, 3.40]).size(1.04, 2.20));
    for (id, face, along) in LOOPS {
        ground = ground.window(
            WindowSpec::new(id, face.plan(along))
                .dimensions(LOOP_W, LOOP_H, LOOP_SILL)
                .with_glazing(false),
        );
    }

    let mut upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
        .cutout(Cutout::rect(
            "stairwell",
            [well_x0, well_z0],
            [well_w, well_d],
        ))
        .room(
            RoomSpec::rect(
                "solar",
                [0.0, 0.0],
                [4.5, D],
                "plaster",
                "wood_floor",
                "ceiling",
            )
            .with_cornice(false),
        )
        .room(RoomSpec::rect(
            "lord_chamber",
            [4.5, 0.0],
            [2.9, D],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("door-solar-chamber", [4.5, 3.40]).size(1.00, 2.14));
    for (id, face, along) in LIGHTS {
        upper = upper
            .window(WindowSpec::new(id, face.plan(along)).dimensions(LIGHT_W, LIGHT_H, LIGHT_SILL));
    }

    let railing_part = Railing::new(
        "keep:well-railing",
        [
            [well_x0 - 0.04, 0.0, well_z0 + well_d + 0.04],
            [well_x0 - 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 + well_d - 0.36],
        ],
        0.96,
    )
    .slot("timber_frame")
    .zone(ZoneId::Room("solar".into()))
    .build()?;

    // Furnished guardroom, armoury, solar and lord's chamber.
    // The guard room's long table is a `village:trestle`; its forms, and every thing the
    // rooms are dressed with, are placements (`KEEP_THINGS`).
    let guard_table = family_piece(
        "village:trestle",
        &ashlar_things::ThingRequest::seeded(3)
            .with_param("length", ashlar_things::Value::Float(2.4))
            .with_param("width", ashlar_things::Value::Float(0.75)),
        "keep:guard-table",
        "guardroom",
    )?;
    let guard_hearth = hearth_fireplace("keep:guard-hearth", "guardroom")?;
    let armoury_chest_a = catalogue_piece("chest", "keep:armoury-chest-a", "armoury")?;
    let armoury_chest_b = catalogue_piece("chest", "keep:armoury-chest-b", "armoury")?;
    let solar_hearth = hearth_fireplace("keep:solar-hearth", "solar")?;
    let solar_shelf = catalogue_piece("bookshelf", "keep:solar-shelf", "solar")?;
    let chamber_bed = catalogue_piece("bed", "keep:chamber-bed", "lord_chamber")?;
    let chamber_chest = catalogue_piece("chest", "keep:chamber-chest", "lord_chamber")?;

    // The keep's limestone, darker in the plinth. The dressings are a warmer,
    // paler freestone with tooled faces and no joints of their own, because
    // every joint in a quoin, a voussoir or a corbel is geometry.
    let plinth_stone = Binding::new("library:ashlar-blocks")
        .param("color", ParamValue::Color([0.16, 0.155, 0.145]));
    let dressed_stone = Binding::new("library:dressed-stone")
        .param("color", ParamValue::Color([0.33, 0.295, 0.24]));
    // The string and plinth courses and the gate steps are long runs of
    // stones, so the same stone draws the joints between them.
    let course_stone = dressed_stone
        .clone()
        .param("perpends", ParamValue::Float(1.0));
    // Weathered blue-black slate, matt: the showcase slate is a glossy
    // blue-grey that reads as glazed tile on a keep.
    let slate = Binding::new("showcase:roof-scales")
        .param("color", ParamValue::Color([0.065, 0.07, 0.075]))
        .param("roughness", ParamValue::Float(0.72));

    let mut builder = Floorplan::new("showcase:stone-keep")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "library:ashlar-blocks")
        .material("structure", "library:ashlar-blocks")
        .material("timber_frame", "showcase:dark-oak")
        .material("plaster", "showcase:lime-wash")
        .material("ceiling", "showcase:dark-oak")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-oak")
        .material("door", "showcase:dark-oak")
        .material("reveal", "library:ashlar-blocks")
        .material("metal", "showcase:dark-metal")
        // Clear glass near, and from level 1, where the rooms behind are
        // dropped, the interior-mapped pane it wore before.
        .far_glass_slot("glass_far")
        .material("glass", "showcase:keep-window-glass")
        .material("glass_far", "showcase:keep-glass")
        .material("linen", "showcase:linen")
        .material("book_red", "showcase:book-red")
        .material("book_blue", "showcase:book-blue")
        .material("embers", "showcase:embers")
        .material("coals", "showcase:coals")
        .material("banner", "library:woven-banner")
        .material("lamp", "showcase:lamp-glow");
    // The things' own materials, where the keep binds the slot to nothing of its own.
    for (slot, key) in crate::things::bindings() {
        if !KEEP_SLOTS.contains(&slot) {
            builder = builder.material(slot, key);
        }
    }
    let mut builder = builder
        .storey(ground)
        .storey(upper)
        .into_builder()?
        .binding("stone_plinth", plinth_stone)
        .binding("dressed", dressed_stone.clone())
        .binding("dressed_course", course_stone)
        .binding("sill", dressed_stone)
        .binding("roof", slate)
        .group(MergeGroup::new("roof").storey(2))
        .part(stair_part)
        .instance(
            Instance::new("stair", "keep:stair")
                .placed(Pose::at([well_x0 + 0.05, GROUND_Y, well_z0 + 0.16]))
                .group("ground"),
        )
        .part(railing_part)
        .instance(
            Instance::new("well_railing", "keep:well-railing")
                .placed(Pose::at([0.0, UPPER_Y, 0.0]))
                .group("upper"),
        )
        .part(plinth()?)
        .instance(Instance::new("plinth", "keep:plinth").group("ground"))
        .part(dressings()?)
        .instance(Instance::new("dressings", "keep:dressings").group("ground"))
        .part(gate()?)
        .instance(Instance::new("gate", "keep:gate").group("ground"))
        .part(postern()?)
        .instance(
            Instance::new("postern", "keep:postern")
                .placed(Face::Back.pose(POSTERN_X, GROUND_Y))
                .group("ground"),
        )
        .part(turret()?)
        .instance(
            Instance::new("stair_turret", "keep:turret")
                .placed(Pose::at([TURRET_C[0], 0.0, TURRET_C[1]]))
                .group("ground"),
        )
        .part(parapet()?)
        .instance(
            Instance::new("parapet", "keep:parapet")
                .placed(Pose::at([0.0, EAVE_Y, 0.0]))
                .group("roof"),
        )
        .part(roof()?)
        .instance(Instance::new("roof", "keep:roof").group("roof"))
        .part(roof_slope()?)
        .part(loop_surround()?)
        .part(light_surround()?)
        .part(banner()?);

    for (id, along) in BANNERS {
        builder = builder.instance(
            Instance::new(id, "keep:banner")
                .placed(Face::Front.pose(along, BANNER_Y))
                .group("upper"),
        );
    }

    for (index, pose) in roof_slope_poses().into_iter().enumerate() {
        builder = builder.instance(
            Instance::new(format!("roof_slope_{index}"), "keep:roof-slope")
                .placed(pose)
                .group("roof"),
        );
    }
    for (id, face, along) in LOOPS {
        builder = builder.instance(
            Instance::new(format!("{id}-surround"), "keep:loop")
                .placed(face.pose(along, GROUND_Y + LOOP_SILL))
                .group("ground"),
        );
    }
    for (id, face, along) in LIGHTS {
        builder = builder.instance(
            Instance::new(format!("{id}-surround"), "keep:light")
                .placed(face.pose(along, UPPER_Y + LIGHT_SILL))
                .group("upper"),
        );
    }

    Ok(builder
        // Ground-floor guardroom and armoury furnishings.
        .part(guard_table)
        .instance(
            Instance::new("guard_table", "keep:guard-table")
                .placed(
                    Pose::at([2.025, GROUND_Y, 3.85]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(guard_hearth)
        .instance(
            Instance::new("guard_hearth", "keep:guard-hearth")
                .placed(Pose::at([3.92, GROUND_Y, 5.55]).rotated(DQuat::from_rotation_y(FRAC_PI_2)))
                .group("ground"),
        )
        .part(armoury_chest_a)
        .instance(
            Instance::new("armoury_chest_a", "keep:armoury-chest-a")
                .placed(Pose::at([W, GROUND_Y, 0.90]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)))
                .group("ground"),
        )
        .part(armoury_chest_b)
        .instance(
            Instance::new("armoury_chest_b", "keep:armoury-chest-b")
                .placed(Pose::at([W, GROUND_Y, 3.40]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)))
                .group("ground"),
        )
        // Hall storey: solar and chamber furnishings.
        .part(solar_hearth)
        .instance(
            Instance::new("solar_hearth", "keep:solar-hearth")
                .placed(Pose::at([3.92, UPPER_Y, 5.55]).rotated(DQuat::from_rotation_y(FRAC_PI_2)))
                .group("upper"),
        )
        .part(solar_shelf)
        .instance(
            Instance::new("solar_shelf", "keep:solar-shelf")
                .placed(bookcase_where(
                    Pose::at([4.02, UPPER_Y, 2.0]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                ))
                .group("upper"),
        )
        .part(chamber_bed)
        .instance(
            Instance::new("chamber_bed", "keep:chamber-bed")
                .placed(
                    // North of the solar door's approach.
                    Pose::at([W - 0.08, UPPER_Y, 5.20]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)),
                )
                .group("upper"),
        )
        .part(chamber_chest)
        .instance(
            Instance::new("chamber_chest", "keep:chamber-chest")
                .placed(Pose::at([5.95, UPPER_Y, 0.0]))
                .group("upper"),
        ))
}

/// The slots the keep binds to materials of its own; every other slot a thing wears takes the
/// things' binding.
const KEEP_SLOTS: [&str; 25] = [
    "facade",
    "structure",
    "timber_frame",
    "plaster",
    "ceiling",
    "wood_floor",
    "stone_floor",
    "trim",
    "door",
    "reveal",
    "metal",
    "glass",
    "glass_far",
    "linen",
    "book_red",
    "book_blue",
    "embers",
    "coals",
    "banner",
    "lamp",
    "stone_plinth",
    "dressed",
    "dressed_course",
    "sill",
    "roof",
];

/// Ground floor, hall storey.
const G: f64 = GROUND_Y;
const U: f64 = UPPER_Y;

/// What the keep's rooms are dressed with by hand, room by room. The guard room: a weapon
/// rack by the gate, two shields and two torches, the long table's two forms, two barrels.
/// The armoury: two weapon racks, shields, a chain. The solar: a banner, a picture,
/// candlesticks on the mantel, a rug and a stool. The lord's chamber: a rug, a peg rail and a
/// candlestick on a stool by the bed. Each stands in the keep's own frame.
pub const KEEP_THINGS: [Hand; 28] = [
    // The guard room.
    Hand::new(
        "guard-rack",
        "keep:weapon-rack",
        "guardroom",
        [3.87, G, 0.0],
        0.0,
        3,
    )
    .params(&[("width", Param::Float(1.0))]),
    Hand::new(
        "guard-shield-0",
        "keep:shield",
        "guardroom",
        [4.39, G + 1.3, 1.4],
        -90.0,
        4,
    ),
    Hand::new(
        "guard-shield-1",
        "keep:shield",
        "guardroom",
        [4.39, G + 1.3, 2.2],
        -90.0,
        5,
    ),
    Hand::new(
        "guard-torch-0",
        "keep:torch-sconce",
        "guardroom",
        [3.2, G + 1.6, 6.8],
        180.0,
        6,
    ),
    Hand::new(
        "guard-torch-1",
        "keep:torch-sconce",
        "guardroom",
        [1.75, G + 1.6, 0.0],
        0.0,
        7,
    ),
    Hand::new(
        "guard-form-0",
        "village:bench",
        "guardroom",
        [1.695, G, 3.85],
        90.0,
        8,
    )
    .params(&[("length", Param::Float(1.8))]),
    // West of the armoury door's approach.
    Hand::new(
        "guard-form-1",
        "village:bench",
        "guardroom",
        [3.105, G, 3.85],
        -90.0,
        9,
    )
    .params(&[("length", Param::Float(1.8))]),
    Hand::new(
        "guard-barrel",
        "village:barrel",
        "guardroom",
        [2.15, G, 6.8],
        180.0,
        10,
    )
    .params(&[
        ("size", Param::Choice("barrel")),
        ("weathered", Param::Bool(false)),
    ]),
    Hand::new(
        "guard-keg",
        "village:barrel",
        "guardroom",
        [2.9, G, 6.8],
        180.0,
        11,
    )
    .params(&[
        ("size", Param::Choice("keg")),
        ("weathered", Param::Bool(false)),
    ]),
    // Firewood between the hearth and the armoury door's way, a bucket by the
    // barrels, and a tankard left on the barrel's head.
    Hand::new(
        "guard-logs",
        "village:log-basket",
        "guardroom",
        [4.1, G, 3.97],
        0.0,
        29,
    ),
    Hand::new(
        "guard-bucket",
        "village:bucket",
        "guardroom",
        [1.62, G, 6.8],
        180.0,
        30,
    ),
    Hand::new(
        "guard-tankard",
        "village:tankard",
        "guardroom",
        [0.0; 3],
        0.4,
        31,
    )
    .on("guard-barrel", "top"),
    // The armoury.
    Hand::new(
        "armoury-rack-0",
        "keep:weapon-rack",
        "armoury",
        [4.61, G, 1.5],
        90.0,
        12,
    ),
    Hand::new(
        "armoury-rack-1",
        "keep:weapon-rack",
        "armoury",
        [4.61, G, 5.0],
        90.0,
        13,
    ),
    Hand::new(
        "armoury-shield-0",
        "keep:shield",
        "armoury",
        [5.2, G + 1.4, 0.0],
        0.0,
        14,
    ),
    Hand::new(
        "armoury-shield-1",
        "keep:shield",
        "armoury",
        [6.7, G + 1.4, 0.0],
        0.0,
        15,
    ),
    Hand::new(
        "armoury-chain-0",
        "keep:chain",
        "armoury",
        [7.4, G + 1.8, 5.9],
        -90.0,
        16,
    ),
    // The solar.
    Hand::new(
        "solar-banner",
        "village:wall-hanging",
        "solar",
        [3.85, U + 1.0, 0.0],
        0.0,
        18,
    )
    .params(&[("width", Param::Float(1.0)), ("drop", Param::Float(1.1))])
    .states(&[("cloth", "banner")]),
    Hand::new(
        "solar-picture",
        "village:picture",
        "solar",
        [1.75, U + 1.5, 6.8],
        180.0,
        19,
    )
    .params(&[("cell", Param::Int(5)), ("frame", Param::Choice("dark"))]),
    Hand::new(
        "solar-candle-0",
        "village:candlestick",
        "solar",
        [3.91, U + 1.18, 5.1],
        -90.0,
        20,
    ),
    Hand::new(
        "solar-candle-1",
        "village:candlestick",
        "solar",
        [3.91, U + 1.18, 6.0],
        -90.0,
        21,
    ),
    // Between the stair well's railing and the door's approach.
    Hand::new("solar-rug", "village:rug", "solar", [2.5, U, 2.8], 0.0, 22)
        .params(&[("width", Param::Float(1.6)), ("depth", Param::Float(1.25))]),
    Hand::new(
        "solar-stool",
        "village:stool",
        "solar",
        [2.9, U, 4.25],
        20.0,
        23,
    ),
    // The lord's chamber.
    Hand::new(
        "chamber-rug",
        "village:rug",
        "lord_chamber",
        [6.0, U, 1.6],
        0.0,
        24,
    )
    .params(&[("width", Param::Float(1.6)), ("depth", Param::Float(1.1))]),
    Hand::new(
        "chamber-pegs",
        "village:peg-rail",
        "lord_chamber",
        [4.61, U + 1.6, 5.3],
        90.0,
        25,
    ),
    Hand::new(
        "chamber-stool",
        "village:stool",
        "lord_chamber",
        [6.95, U, 4.0],
        0.0,
        26,
    )
    .params(&[
        ("form", Param::Choice("square")),
        ("height", Param::Float(0.42)),
        ("seat", Param::Float(0.32)),
    ]),
    Hand::new(
        "chamber-candle",
        "village:candlestick",
        "lord_chamber",
        [6.95, U + 0.421, 4.1],
        0.0,
        27,
    ),
    Hand::new(
        "chamber-cloak",
        "village:cloak",
        "lord_chamber",
        [0.0; 3],
        0.0,
        28,
    )
    .on("chamber-pegs", "peg-1"),
];

/// What the keep piles by hand: sacks by the guard room's gate and grain in the armoury.
pub const KEEP_HEAPS: [HandHeap; 2] = [
    HandHeap {
        id: "guard-sacks",
        room: "guardroom",
        roles: &[("sack", 1.0)],
        count: [3, 4],
        how: "pile",
        at: [0.95, G, 0.32],
        yaw: 0.0,
        size: [1.5, 0.6],
        seed: 41,
    },
    HandHeap {
        id: "armoury-grain",
        room: "armoury",
        roles: &[("sack", 1.0)],
        count: [2, 3],
        how: "pile",
        // West of the back door's approach.
        at: [5.0, G, 6.5],
        yaw: 180.0,
        size: [0.8, 0.6],
        seed: 42,
    },
];

/// The keep's rooms as the things see them: plan rings, floors and storey groups.
#[must_use]
pub fn rooms() -> Vec<ashlar::furnish::FurnishRoom> {
    use ashlar::furnish::{FurnishRoom, RoomKind};
    let room = |id: &str, kind, x: [f64; 2], upper: bool| FurnishRoom {
        id: id.into(),
        kind,
        group: Some(if upper { "upper" } else { "ground" }.into()),
        ring: vec![[x[0], 0.0], [x[1], 0.0], [x[1], D], [x[0], D]],
        floor: if upper { UPPER_Y } else { GROUND_Y },
        height: if upper { UPPER_CLEAR } else { GROUND_CLEAR },
        openings: Vec::new(),
    };
    vec![
        room("guardroom", RoomKind::Hall, [0.0, 4.5], false),
        room("armoury", RoomKind::Store, [4.5, W], false),
        room("solar", RoomKind::Living, [0.0, 4.5], true),
        room("lord_chamber", RoomKind::Bedroom, [4.5, W], true),
    ]
}

/// Every thing the keep is dressed with, before it is merged: the hand table and heaps,
/// a row of books on the solar's shelf, and tankards and bowls down the guard room's table.
///
/// # Errors
///
/// What a family, an arrangement or a socket refuses.
pub fn things(building: &Building) -> Result<Vec<ashlar_things::Placement>, ValidationError> {
    use crate::things::{self, Style};
    use ashlar_things::{Arrangement, SurfaceRequest, on_surface};
    let kit = things::kit(Style::Village);
    let rules = things::rules(Style::Village);
    let books = rules
        .iter()
        .find(|rule| rule.id == "shelf-books")
        .map(|rule| rule.arrangement.clone())
        .expect("the shelf-books rule");
    let mut placements = crate::furnishings::hand_placements(&KEEP_THINGS, &kit);
    for heap in &KEEP_HEAPS {
        placements.extend(heap.placements(&kit)?);
    }
    let ask = |host: &str, socket: &str, id: &str, arrangement: Arrangement, seed| {
        on_surface(
            building,
            &SurfaceRequest {
                id: id.into(),
                host: host.into(),
                socket: socket.into(),
                arrangement,
                tidiness: 0.5,
                seed,
            },
            &kit,
        )
    };
    placements.extend(ask("solar_shelf", "shelf-2", "books", books, 62)?);
    let ware = Arrangement::Scatter {
        roles: vec![
            ("tankard".into(), 3.0),
            ("bowl".into(), 2.0),
            ("jug".into(), 1.0),
        ],
        count: [6, 9],
        spacing: 0.22,
    };
    placements.extend(ask("guard_table", "top", "ware", ware, 64)?);
    Ok(crate::parametric::uncrowded(placements, &rooms(), &kit))
}

/// The keep with its things merged into it.
fn dressed(building: Building) -> Result<Building, ValidationError> {
    use crate::things::{self, Style};
    use ashlar_things::{Disposition, Placement, apply, check};
    let kit = things::kit(Style::Village);
    let mut placements = things(&building)?;
    // Held to the rooms as a furnisher would have left them: each door's swing and approach
    // kept clear.
    check(
        &placements,
        &kit,
        &building,
        &crate::parametric::hand_furnished(&building, &rooms()),
    )?;
    things::rules::merged_detail(&mut placements, &kit, &|_, _| true);
    let merged = |_: &Placement, _: &ashlar::ThingMeta| Disposition::Merged;
    Ok(apply(building, &placements, &kit, &rooms(), "things", &merged)?.building)
}

/// A chamfered block from `min` to `max`.
fn block(min: [f64; 3], max: [f64; 3], bevel: f64) -> Geometry {
    Geometry::chamfered_cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]], bevel)
        .placed(Pose::at(min))
}

/// A plain box from `min` to `max`.
fn cut_box(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// An arch-headed prism standing in the XY plane, its jambs at `±width / 2`
/// about `x`, springing at `spring`, running from `z0` to `z1` along `+Z`.
/// `drop` is how far the straight jambs reach below the springing.
fn arch_prism(x: f64, spring: f64, width: f64, rise: f64, drop: f64, z0: f64, z1: f64) -> Geometry {
    let profile = Profile2D::arch(width, drop, rise, ArchStyle::Round, 24);
    Geometry::loft([
        LoftStation::at_z(z0, profile.clone()),
        LoftStation::at_z(z1, profile),
    ])
    .placed(Pose::at([x, spring - drop, 0.0]))
}

/// Perimeter of a closed revolve profile in metres: the length one unit of
/// the revolve's intrinsic V stands for.
fn meridian_length(profile: &[[f64; 2]]) -> f64 {
    (0..profile.len())
        .map(|i| {
            let [r0, y0] = profile[i];
            let [r1, y1] = profile[(i + 1) % profile.len()];
            (r1 - r0).hypot(y1 - y0)
        })
        .sum()
}

/// A long run of dressed stone swept along the wall from `profile`: mapped
/// along the run, U in metres and V once round the profile scaled to metres,
/// so the course binding's perpends fall across it as the joints between its
/// stones.
fn course(id: &str, geometry: Geometry, profile: &[[f64; 2]]) -> Element {
    let perimeter: f64 = profile
        .iter()
        .zip(profile.iter().cycle().skip(1))
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .sum();
    Element::new(id, geometry, "dressed_course")
        .uv(UvMode::Intrinsic)
        .uv_transform(UvTransform::default().scaled([1.0, perimeter]))
}

/// The plinth, wall-face mouldings and quoins share this outward-facing
/// ring: travelled this way, a sweep's profile `+X` points out of the wall.
fn wall_ring() -> [[f64; 2]; 4] {
    [[X0, Z0], [X0, Z1], [X1, Z1], [X1, Z0]]
}

/// One straight run of the battered plinth between plan points `a` and `b`,
/// with outward normal `n`, mitred at the ends that turn a corner.
fn batter_run(a: [f64; 2], b: [f64; 2], n: [f64; 2], mitre_a: bool, mitre_b: bool) -> Geometry {
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let point = |end: [f64; 2], ext: f64, mitre: bool, offset: f64, y: f64| {
        let along = if mitre { ext * offset } else { 0.0 };
        [
            end[0] + n[0] * offset + dir[0] * along,
            y,
            end[1] + n[1] * offset + dir[1] * along,
        ]
    };
    let inner = -0.15;
    let mut points = Vec::with_capacity(8);
    for (end, ext, mitre) in [(a, -1.0, mitre_a), (b, 1.0, mitre_b)] {
        points.push(point(end, ext, mitre, inner, 0.0));
        points.push(point(end, ext, mitre, PLINTH_OUT, 0.0));
        points.push(point(end, ext, mitre, inner, PLINTH_H));
        points.push(point(end, ext, mitre, 0.0, PLINTH_H));
    }
    Geometry::hull(points)
}

/// The battered plinth, one convex run per straight length so each run is
/// its own collision hull, stopped at the gate porch and the back door.
fn plinth() -> Result<Part, ValidationError> {
    let porch = [GATE_X - 1.25, GATE_X + 1.25];
    let postern = [POSTERN_X - 0.85, POSTERN_X + 0.85];
    let runs = [
        (
            "front_west",
            [porch[0], Z0],
            [X0, Z0],
            [0.0, -1.0],
            false,
            true,
        ),
        ("west", [X0, Z0], [X0, Z1], [-1.0, 0.0], true, true),
        (
            "back_west",
            [X0, Z1],
            [postern[0], Z1],
            [0.0, 1.0],
            true,
            false,
        ),
        (
            "back_east",
            [postern[1], Z1],
            [X1, Z1],
            [0.0, 1.0],
            false,
            true,
        ),
        ("east", [X1, Z1], [X1, Z0], [1.0, 0.0], true, true),
        (
            "front_east",
            [X1, Z0],
            [porch[1], Z0],
            [0.0, -1.0],
            true,
            false,
        ),
    ];
    let mut part = Part::builder("keep:plinth");
    for (id, a, b, n, ma, mb) in runs {
        part = part.element(
            Element::new(
                format!("batter_{id}"),
                batter_run(a, b, n, ma, mb),
                "stone_plinth",
            )
            .uv(UvMode::Box)
            .collision(Collision::Hull)
            // 1.1 m tall and 0.47 m deep: the far level would drop it.
            .far(),
        );
    }
    // A chamfered plinth course along the top of the batter, in two runs
    // that stop at the porch and the back door.
    let profile = [
        [-0.06, -0.08],
        [0.09, -0.08],
        [0.09, 0.0],
        [0.0, 0.09],
        [-0.06, 0.09],
    ];
    let y = PLINTH_H;
    let west_run = [
        [porch[0] + 0.05, y, Z0],
        [X0, y, Z0],
        [X0, y, Z1],
        [postern[0] - 0.02, y, Z1],
    ];
    let east_run = [
        [postern[1] + 0.02, y, Z1],
        [X1, y, Z1],
        [X1, y, Z0],
        [porch[1] - 0.05, y, Z0],
    ];
    part = part.element(course(
        "plinth_course",
        Geometry::sweep(profile, west_run).union(Geometry::sweep(profile, east_run)),
        &profile,
    ));
    part.build()
}

/// Long-and-short quoins on the three free corners and the string course
/// at the hall floor.
fn dressings() -> Result<Part, ValidationError> {
    // Corner, direction along face A, direction along face B.
    let corners = [
        ([X0, Z0], [1.0, 0.0], [0.0, 1.0]),
        ([X0, Z1], [1.0, 0.0], [0.0, -1.0]),
        ([X1, Z1], [-1.0, 0.0], [0.0, -1.0]),
    ];
    let bottom = PLINTH_H + 0.09;
    let top = EAVE_Y - 3.0 * CORBEL_COURSE - 0.22;
    let courses = 17_u32;
    let course_h = (top - bottom) / f64::from(courses);
    let proud = 0.025;
    let mut quoins = Vec::new();
    for (corner, u, v) in corners {
        for k in 0..courses {
            let (la, lb) = if k % 2 == 0 {
                (0.56, 0.30)
            } else {
                (0.30, 0.56)
            };
            let p0 = [
                corner[0] - proud * (u[0] + v[0]),
                corner[1] - proud * (u[1] + v[1]),
            ];
            let p1 = [
                corner[0] + la * u[0] + lb * v[0],
                corner[1] + la * u[1] + lb * v[1],
            ];
            let y0 = bottom + f64::from(k) * course_h;
            quoins.push(block(
                [p0[0].min(p1[0]), y0, p0[1].min(p1[1])],
                [p0[0].max(p1[0]), y0 + course_h, p0[1].max(p1[1])],
                0.02,
            ));
        }
    }
    let string_profile = [
        [-0.06, -0.12],
        [0.08, -0.12],
        [0.13, -0.07],
        [0.13, 0.0],
        [0.0, 0.08],
        [-0.06, 0.08],
    ];
    let y = UPPER_Y - 0.10;
    let ring = wall_ring().map(|[x, z]| [x, y, z]);
    let (garderobe, garderobe_stones) = garderobe();
    let at = Face::West.pose(5.60, UPPER_Y);
    Part::builder("keep:dressings")
        .element(Element::new("quoins", Geometry::union_all(quoins), "dressed").uv(UvMode::Box))
        .element(Element::new("garderobe", garderobe.placed(at), "facade").uv(UvMode::Box))
        .element(
            Element::new("garderobe_stones", garderobe_stones.placed(at), "dressed")
                .uv(UvMode::Box),
        )
        .element(course(
            "string_course",
            Geometry::sweep_closed(string_profile, ring),
            &string_profile,
        ))
        .build()
}

/// A garderobe corbelled out of the hall storey in a face frame at the hall
/// floor: a closet 1.1 m wide standing 0.75 m out, on three stepped
/// corbels, with a chute open underneath, a slit light and a sloping stone
/// roof. Returns the masonry and its dressed stones.
fn garderobe() -> (Geometry, Geometry) {
    let half = 0.55;
    let out = 0.75;
    let y0 = 0.30;
    let y1 = 2.55;
    let body = cut_box([-half, y0, -0.10], [half, y1, out]).subtract(Geometry::union_all([
        cut_box([-0.22, y0 - 0.1, 0.10], [0.22, y0 + 0.25, 0.45]),
        cut_box([-0.05, 1.05, out - 0.25], [0.05, 1.75, out + 0.1]),
    ]));
    let mut stones = Vec::new();
    for x in [-half + 0.18, 0.0, half - 0.18] {
        for k in 0..3_u32 {
            let ya = y0 - 0.75 + 0.25 * f64::from(k);
            let p = out * f64::from(k + 1) / 3.0;
            let mut points = Vec::new();
            for dx in [-0.15, 0.15] {
                points.push([x + dx, ya, -0.10]);
                points.push([x + dx, ya, p - 0.08]);
                points.push([x + dx, ya + 0.08, p]);
                points.push([x + dx, ya + 0.25, p]);
                points.push([x + dx, ya + 0.25, -0.10]);
            }
            stones.push(Geometry::hull(points));
        }
    }
    stones.push(Geometry::hull([
        [-half - 0.08, y1, -0.10],
        [half + 0.08, y1, -0.10],
        [-half - 0.08, y1, out + 0.10],
        [half + 0.08, y1, out + 0.10],
        [-half - 0.08, y1 + 0.55, -0.10],
        [half + 0.08, y1 + 0.55, -0.10],
        [-half - 0.08, y1 + 0.10, out + 0.10],
        [half + 0.08, y1 + 0.10, out + 0.10],
    ]));
    (body, Geometry::union_all(stones))
}

/// Profile of a hood mould swept round an opening: `+X` toward the opening,
/// `+Y` out of the wall.
const HOOD_PROFILE: [[f64; 2]; 6] = [
    [-0.07, -0.02],
    [0.05, -0.02],
    [0.05, 0.03],
    [0.02, 0.07],
    [-0.04, 0.07],
    [-0.07, 0.04],
];

/// A square-headed hood mould: up one side, across, down the other, with a
/// label stop at each foot. `half` is the half width, `y0` the feet, `y1` the
/// top, all in a face frame.
fn hood_mould(half: f64, y0: f64, y1: f64) -> Geometry {
    let path = [
        [-half, y0, 0.0],
        [-half, y1, 0.0],
        [half, y1, 0.0],
        [half, y0, 0.0],
    ];
    let stop = |x: f64| {
        block(
            [x - 0.07, y0 - 0.12, -0.02],
            [x + 0.07, y0 + 0.02, 0.08],
            0.015,
        )
    };
    Geometry::sweep(HOOD_PROFILE, path)
        .union(stop(-half))
        .union(stop(half))
}

/// Jamb stones up both sides of an opening `width` wide, `courses` of them
/// from `y0` to `y1`, long and short in turn, standing `proud` of the face.
fn jamb_stones(width: f64, y0: f64, y1: f64, courses: u32, depth: [f64; 2]) -> Vec<Geometry> {
    let h = (y1 - y0) / f64::from(courses);
    let inner = width * 0.5 + 0.015;
    let mut stones = Vec::new();
    for k in 0..courses {
        let reach = if k % 2 == 0 { 0.30 } else { 0.20 };
        let ya = y0 + f64::from(k) * h;
        for side in [-1.0, 1.0] {
            let (xa, xb) = if side < 0.0 {
                (-inner - reach, -inner)
            } else {
                (inner, inner + reach)
            };
            stones.push(block([xa, ya, depth[0]], [xb, ya + h, depth[1]], 0.02));
        }
    }
    stones
}

/// A weathered sill stone under an opening: its top falls outward.
fn weathered_sill(half: f64, y_top: f64) -> Geometry {
    let mut points = Vec::new();
    for x in [-half, half] {
        points.push([x, y_top - 0.20, -0.12]);
        points.push([x, y_top - 0.20, 0.11]);
        points.push([x, y_top - 0.06, 0.11]);
        points.push([x, y_top, -0.12]);
    }
    Geometry::hull(points)
}

/// The dressed surround of a cross-slit arrow loop, in a face frame whose
/// origin is the bottom of the slit on the wall face.
fn loop_surround() -> Result<Part, ValidationError> {
    let depth = [-0.10, 0.04];
    let mut stones = jamb_stones(LOOP_W, 0.0, LOOP_H, 4, depth);
    // Every jamb course here meets its partner across the slit, so the slit
    // is cut from whole stones: fill the middle of each course.
    let h = LOOP_H / 4.0;
    for k in 0..4_u32 {
        let ya = f64::from(k) * h;
        stones.push(block(
            [-LOOP_W * 0.5 - 0.02, ya, depth[0]],
            [LOOP_W * 0.5 + 0.02, ya + h, depth[1]],
            0.02,
        ));
    }
    stones.push(weathered_sill(0.36, 0.0));
    stones.push(block(
        [-0.36, LOOP_H, depth[0]],
        [0.36, LOOP_H + 0.28, depth[1]],
        0.02,
    ));
    let half = LOOP_W * 0.5 + 0.01;
    let mid = LOOP_H * 0.55;
    let oillet = |y: f64| {
        Geometry::cylinder(0.11, 0.30, 16)
            .placed(Pose::at([0.0, y, -0.12]).rotated(DQuat::from_rotation_x(FRAC_PI_2)))
    };
    let cutters = Geometry::union_all([
        cut_box([-half, -0.03, -0.30], [half, LOOP_H + 0.03, 0.20]),
        cut_box([-0.28, mid - 0.05, -0.04], [0.28, mid + 0.05, 0.20]),
        oillet(0.02),
        oillet(LOOP_H - 0.02),
    ]);
    Part::builder("keep:loop")
        .element(
            Element::new(
                "loop_stones",
                Geometry::union_all(stones).subtract(cutters),
                "dressed",
            )
            .uv(UvMode::Box),
        )
        .build()
}

/// The surround of a two-light round-headed window, in a face frame whose
/// origin is the bottom of the opening on the wall face: jamb stones, a
/// mullion, a head stone with two arched lights, a weathered sill, a hood
/// mould and iron saddle bars in front of the floorplan's frame and glass.
fn light_surround() -> Result<Part, ValidationError> {
    let depth = [-0.14, 0.04];
    let light = (LIGHT_W - MULLION) * 0.5;
    let spring = LIGHT_H - light * 0.5 - 0.06;
    let mut stones = jamb_stones(LIGHT_W, 0.0, spring, 4, depth);
    stones.push(block(
        [-MULLION * 0.5, 0.0, -0.14],
        [MULLION * 0.5, spring, 0.02],
        0.025,
    ));
    stones.push(weathered_sill(LIGHT_W * 0.5 + 0.24, 0.03));
    let head_half = LIGHT_W * 0.5 + 0.30;
    let head = block(
        [-head_half, spring, depth[0]],
        [head_half, LIGHT_H + 0.26, depth[1]],
        0.02,
    );
    let centre = f64::midpoint(MULLION, light);
    let lights = arch_prism(-centre, spring, light, light * 0.5, 0.20, -0.40, 0.30).union(
        arch_prism(centre, spring, light, light * 0.5, 0.20, -0.40, 0.30),
    );
    stones.push(head.subtract(lights));

    // Saddle bars and a stanchion in each light, just outside the frame.
    let wall_mid = -EXT_WALL * 0.5;
    let bar_z = [wall_mid + 0.045, wall_mid + 0.063];
    let mut bars = Vec::new();
    for y in [0.42, 0.84, 1.24] {
        bars.push(cut_box(
            [-LIGHT_W * 0.5 - 0.02, y, bar_z[0]],
            [LIGHT_W * 0.5 + 0.02, y + 0.018, bar_z[1]],
        ));
    }
    for x in [-centre, centre] {
        bars.push(cut_box(
            [x - 0.009, -0.02, bar_z[0] - 0.018],
            [x + 0.009, LIGHT_H - 0.02, bar_z[0]],
        ));
    }

    Part::builder("keep:light")
        .element(
            Element::new("light_stones", Geometry::union_all(stones), "dressed").uv(UvMode::Box),
        )
        .element(
            Element::new(
                "light_hood",
                hood_mould(head_half + 0.08, LIGHT_H - 0.30, LIGHT_H + 0.31),
                "dressed",
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new("saddle_bars", Geometry::union_all(bars), "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// One leaf of a boarded oak door, shut, `width` wide, hung on `hinge` and
/// running toward `side` (-1 or +1) in X, 0.08 m thick toward `+Z`. A joint
/// framed at `hinge` opens it. A `rounded` leaf is half of a round arch
/// springing at `spring`; otherwise it is `spring` tall. Returns the leaf and
/// its iron.
fn door_leaf(
    hinge: Pose,
    width: f64,
    spring: f64,
    side: f64,
    rounded: bool,
) -> (Geometry, Geometry) {
    let t = 0.08;
    let full = if rounded {
        Geometry::loft([
            LoftStation::at_z(
                0.0,
                Profile2D::arch(width * 2.0, spring, width, ArchStyle::Round, 24),
            ),
            LoftStation::at_z(
                t,
                Profile2D::arch(width * 2.0, spring, width, ArchStyle::Round, 24),
            ),
        ])
        .placed(Pose::at([side * width, 0.0, 0.0]))
    } else {
        cut_box(
            [side.min(0.0) * width, 0.0, 0.0],
            [side.max(0.0) * width, spring, t],
        )
    };
    let half = cut_box(
        [side.min(0.0) * width, -0.01, -0.01],
        [side.max(0.0) * width, spring + width + 0.01, t + 0.01],
    );
    let mut grooves = Vec::new();
    let boards = (width / 0.17).round().max(2.0);
    let board = width / boards;
    let mut k = 1.0;
    while k < boards {
        let x = side * k * board;
        grooves.push(cut_box(
            [x - 0.006, -0.02, -0.01],
            [x + 0.006, spring + width, 0.008],
        ));
        k += 1.0;
    }
    let leaf = if rounded { full.intersect(half) } else { full };
    let grooves = if grooves.len() > 1 {
        Geometry::union_all(grooves)
    } else {
        grooves
            .pop()
            .unwrap_or_else(|| cut_box([-0.006, -0.02, -0.01], [0.006, spring, 0.008]))
    };
    let leaf = leaf.subtract(grooves);
    let mut straps = Vec::new();
    for y in [0.30, 1.10, spring - 0.15] {
        let reach = width - 0.06;
        straps.push(cut_box(
            [side.min(0.0) * reach, y, -0.012],
            [side.max(0.0) * reach, y + 0.055, 0.0],
        ));
        straps.push(Geometry::cylinder(0.022, 0.03, 8).placed(
            Pose::at([side * 0.04, y + 0.0275, -0.028]).rotated(DQuat::from_rotation_x(FRAC_PI_2)),
        ));
    }
    let iron = Geometry::union_all(straps).placed(hinge);
    (leaf.placed(hinge), iron)
}

/// The gate porch: a projecting frontispiece with a round arch of eleven
/// voussoirs on moulded imposts and jamb stones, an extruded hood mould, a
/// weathered cope, entrance steps, the two oak leaves on their hinges and a
/// cresset to either side. In building space.
#[allow(
    clippy::too_many_lines,
    reason = "the porch's masonry, arch, leaves and lamps are one composition"
)]
fn gate() -> Result<Part, ValidationError> {
    let front = Z0 - 0.55;
    let back = Z0 + 0.05;
    let porch_x = [GATE_X - 1.30, GATE_X + 1.30];
    let porch_top = 3.50;
    let r_in = ARCH_W * 0.5;
    let r_out = r_in + 0.40;
    let cut_r = r_in + 0.10;
    let body_cut = arch_prism(
        GATE_X,
        SPRING,
        cut_r * 2.0,
        cut_r,
        SPRING + 0.10,
        front - 0.2,
        back + 0.2,
    );
    let pier_l = cut_box([porch_x[0], 0.0, front], [GATE_X - cut_r, porch_top, back]);
    let pier_r = cut_box([GATE_X + cut_r, 0.0, front], [porch_x[1], porch_top, back]);
    // The head over the arch in two: spandrels either side of the arch, which
    // carry no collision, and a lintel course from just above the cut's crown
    // that does. One box with the arch cut out would collide from the
    // springing, 0.65 m lower than the arch that is drawn.
    let crown = SPRING + cut_r;
    let spandrels = cut_box(
        [GATE_X - cut_r - 0.01, SPRING, front],
        [GATE_X + cut_r + 0.01, crown + 0.10, back],
    )
    .subtract(body_cut);
    let lintel = cut_box(
        [GATE_X - cut_r - 0.01, crown + 0.02, front],
        [GATE_X + cut_r + 0.01, porch_top, back],
    );
    let cope = Geometry::hull([
        [porch_x[0] - 0.06, porch_top, front - 0.06],
        [porch_x[1] + 0.06, porch_top, front - 0.06],
        [porch_x[0] - 0.06, porch_top, back],
        [porch_x[1] + 0.06, porch_top, back],
        [porch_x[0] - 0.06, porch_top + 0.08, front - 0.06],
        [porch_x[1] + 0.06, porch_top + 0.08, front - 0.06],
        [porch_x[0] - 0.06, porch_top + 0.40, back],
        [porch_x[1] + 0.06, porch_top + 0.40, back],
    ]);
    let base = block(
        [porch_x[0] - 0.08, 0.0, front - 0.08],
        [porch_x[1] + 0.08, 0.42, back - 0.01],
        0.03,
    )
    .subtract(cut_box(
        [GATE_X - r_in - 0.01, -0.1, front - 0.3],
        [GATE_X + r_in + 0.01, 0.6, back + 0.1],
    ));

    // Jamb stones, imposts and voussoirs: the dressed ring of the arch.
    // The dressed stones stop 2 cm short of the porch's back so no face of
    // theirs lies on the porch's own.
    let stone_back = back - 0.02;
    let stone_depth = [front - 0.03, stone_back];
    let mut dressed = vec![
        Geometry::union_all(jamb_stones(ARCH_W, 0.42, SPRING - 0.20, 6, stone_depth))
            .placed(Pose::at([GATE_X, 0.0, 0.0])),
    ];
    for side in [-1.0_f64, 1.0] {
        let (xa, xb) = if side < 0.0 {
            (GATE_X - r_in - 0.44, GATE_X - r_in + 0.04)
        } else {
            (GATE_X + r_in - 0.04, GATE_X + r_in + 0.44)
        };
        let inner = if side < 0.0 { xb } else { xa };
        let outer = if side < 0.0 { xa } else { xb };
        let mut points = Vec::new();
        for z in [front - 0.05, stone_back] {
            points.push([outer, SPRING - 0.20, z]);
            points.push([inner + side * 0.06, SPRING - 0.20, z]);
            points.push([inner, SPRING - 0.12, z]);
            points.push([inner, SPRING, z]);
            points.push([outer, SPRING, z]);
        }
        dressed.push(Geometry::hull(points));
    }
    let voussoirs = 11_u32;
    let gap = 0.006;
    for i in 0..voussoirs {
        let a0 = PI * f64::from(i) / f64::from(voussoirs) + gap / r_in;
        let a1 = PI * f64::from(i + 1) / f64::from(voussoirs) - gap / r_in;
        let key = i == voussoirs / 2;
        let outer = if key { r_out + 0.06 } else { r_out };
        let face = if key { front - 0.05 } else { front - 0.03 };
        let mut points = Vec::new();
        for z in [face, stone_back] {
            for (a, r) in [(a0, r_in), (a1, r_in), (a0, outer), (a1, outer)] {
                points.push([GATE_X - r * a.cos(), SPRING + r * a.sin(), z]);
            }
        }
        dressed.push(Geometry::hull(points));
    }

    // Hood mould: an arch ring extruded out of the porch face, with stops.
    let hood_in = r_out + 0.08;
    let hood_out = hood_in + 0.13;
    let hood = arch_prism(
        GATE_X,
        SPRING,
        hood_out * 2.0,
        hood_out,
        0.10,
        front - 0.12,
        front + 0.02,
    )
    .subtract(arch_prism(
        GATE_X,
        SPRING,
        hood_in * 2.0,
        hood_in,
        0.30,
        front - 0.3,
        front + 0.2,
    ))
    .union(block(
        [GATE_X - hood_out - 0.02, SPRING - 0.24, front - 0.13],
        [GATE_X - hood_in + 0.02, SPRING - 0.08, front + 0.02],
        0.015,
    ))
    .union(block(
        [GATE_X + hood_in - 0.02, SPRING - 0.24, front - 0.13],
        [GATE_X + hood_out + 0.02, SPRING - 0.08, front + 0.02],
        0.015,
    ));

    // Steps up to the threshold at the finished floor. The upper step stops
    // at the threshold's face rather than running under it: the two are
    // different slots, and their tops are both at the floor.
    let step_1 = block(
        [GATE_X - 1.05, 0.0, front - 0.75],
        [GATE_X + 1.05, 0.13, front + 0.05],
        0.015,
    );
    let step_2 = block(
        [GATE_X - 0.95, 0.13, front - 0.38],
        [GATE_X + 0.95, GROUND_Y, front],
        0.015,
    );
    let threshold = cut_box(
        [GATE_X - r_in - 0.05, 0.0, front],
        [GATE_X + r_in + 0.05, GROUND_Y, Z0 + 0.02],
    );

    // Two oak leaves, authored shut across the passage and hung on hinges
    // that stand them open into it when the keep spawns. A shut leaf blocks
    // the gate and shuts its portal; an open one does neither.
    let leaf_spring = SPRING - GROUND_Y;
    let leaf_w = GATE_W * 0.5 - 0.01;
    let hinge_z = Z0 + 0.07;
    let at_l = Pose::at([GATE_X - leaf_w, GROUND_Y, hinge_z]);
    let at_r = Pose::at([GATE_X + leaf_w, GROUND_Y, hinge_z]);
    let (leaf_l, iron_l) = door_leaf(at_l, leaf_w, leaf_spring, 1.0, true);
    let (leaf_r, iron_r) = door_leaf(at_r, leaf_w, leaf_spring, -1.0, true);

    // Cressets on iron brackets either side of the porch.
    let mut lamp_iron = Vec::new();
    let mut flames = Vec::new();
    for x in [GATE_X - 1.75, GATE_X + 1.75] {
        let z = Z0 - 0.40;
        lamp_iron.push(cut_box(
            [x - 0.025, 2.22, z - 0.02],
            [x + 0.025, 2.27, Z0 + 0.03],
        ));
        lamp_iron.push(cut_box(
            [x - 0.02, 1.86, Z0 - 0.06],
            [x + 0.02, 2.27, Z0 + 0.03],
        ));
        lamp_iron.push(
            Geometry::revolve(
                [
                    [0.0, 0.0],
                    [0.06, 0.0],
                    [0.17, 0.20],
                    [0.145, 0.21],
                    [0.045, 0.04],
                    [0.0, 0.04],
                ],
                14,
            )
            .placed(Pose::at([x, 2.27, z])),
        );
        flames.push(Geometry::ball(0.10, 4).placed(Pose::at([x, 2.40, z])));
    }

    // The porch's masonry, cope, base and steps are each under 1.5 m across
    // in at least two directions, so the far level would drop them and leave
    // the cressets in the air: they are marked far.
    Part::builder("keep:gate")
        .element(
            Element::new("porch_pier_west", pier_l, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("porch_pier_east", pier_r, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("porch_spandrels", spandrels, "facade")
                .uv(UvMode::Box)
                .far(),
        )
        .element(
            Element::new("porch_lintel", lintel, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("porch_base", base, "stone_plinth")
                .uv(UvMode::Box)
                .far(),
        )
        .element(
            Element::new("porch_cope", cope, "dressed")
                .uv(UvMode::Box)
                .far(),
        )
        .element(
            Element::new("arch_stones", Geometry::union_all(dressed), "dressed").uv(UvMode::Box),
        )
        .element(Element::new("hood_mould", hood, "dressed").uv(UvMode::Box))
        .element(
            Element::new("step_lower", step_1, "dressed_course")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("step_upper", step_2, "dressed_course")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("threshold", threshold, "dressed")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("leaf_west", leaf_l, "door")
                .uv(UvMode::Box)
                .uv_transform(UvTransform::default().rotated(90.0))
                .collision(Collision::Bounds)
                .lod_size(0.0)
                .on_joint("leaf-west"),
        )
        .element(
            Element::new("iron_west", iron_l, "metal")
                .uv(UvMode::Box)
                .lod_size(0.0)
                .on_joint("leaf-west"),
        )
        .element(
            Element::new("leaf_east", leaf_r, "door")
                .uv(UvMode::Box)
                .uv_transform(UvTransform::default().rotated(90.0))
                .collision(Collision::Bounds)
                .lod_size(0.0)
                .on_joint("leaf-east"),
        )
        .element(
            Element::new("iron_east", iron_r, "metal")
                .uv(UvMode::Box)
                .lod_size(0.0)
                .on_joint("leaf-east"),
        )
        // The west leaf opens by a negative turn about its hinge and the east
        // leaf by a positive one, so both swing their free edges inward.
        .joint(
            Joint::hinge("leaf-west", at_l, Axis::Y, [-1.6, 0.0])
                .starting_at(-1.25)
                .closing("front-gate"),
        )
        .joint(
            Joint::hinge("leaf-east", at_r, Axis::Y, [0.0, 1.6])
                .starting_at(1.15)
                .closing("front-gate"),
        )
        .element(
            Element::new("cressets", Geometry::union_all(lamp_iron), "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("cresset_flames", Geometry::union_all(flames), "embers")
                .uv(UvMode::Box)
                .far()
                .standalone(),
        )
        .build()
}

/// The back door's surround, in the back face's frame at the threshold:
/// jamb stones, a lintel with a segmental head, a hood mould, a step and an
/// oak leaf on a hinge, authored shut and standing open when spawned.
fn postern() -> Result<Part, ValidationError> {
    let depth = [-0.10, 0.04];
    let head_y = POSTERN_H - 0.20;
    let mut stones = jamb_stones(POSTERN_W, 0.0, head_y, 6, depth);
    let lintel_half = POSTERN_W * 0.5 + 0.32;
    let lintel = block(
        [-lintel_half, head_y, depth[0]],
        [lintel_half, POSTERN_H + 0.34, depth[1]],
        0.02,
    )
    .subtract(arch_prism(
        0.0,
        head_y,
        POSTERN_W + 0.03,
        0.20,
        0.30,
        -0.30,
        0.20,
    ));
    stones.push(lintel);
    let step = block([-0.80, -GROUND_Y, -0.06], [0.80, 0.0, 0.48], 0.015);
    let hinge = Pose::at([POSTERN_W * 0.5 - 0.01, 0.0, -0.15]);
    let (leaf, iron) = door_leaf(hinge, POSTERN_W - 0.02, POSTERN_H - 0.01, -1.0, false);
    Part::builder("keep:postern")
        .element(
            Element::new("postern_stones", Geometry::union_all(stones), "dressed").uv(UvMode::Box),
        )
        .element(
            Element::new(
                "postern_hood",
                hood_mould(lintel_half + 0.06, POSTERN_H - 0.10, POSTERN_H + 0.39),
                "dressed",
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new("postern_step", step, "dressed")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("postern_leaf", leaf, "door")
                .uv(UvMode::Box)
                .uv_transform(UvTransform::default().rotated(90.0))
                .collision(Collision::Bounds)
                .lod_size(0.0)
                .on_joint("leaf"),
        )
        .element(
            Element::new("postern_iron", iron, "metal")
                .uv(UvMode::Box)
                .lod_size(0.0)
                .on_joint("leaf"),
        )
        .joint(
            Joint::hinge("leaf", hinge, Axis::Y, [-1.6, 0.0])
                .starting_at(-1.35)
                .closing("postern-door"),
        )
        .build()
}

/// Height of the banner rods on the front face, in the hall storey.
const BANNER_Y: f64 = 5.0;

/// Where along the front face the two banners hang: clear of the hall
/// windows' surrounds, the gate porch and the cressets beside it.
const BANNERS: [(&str, f64); 2] = [("banner_west", 0.40), ("banner_east", 4.80)];

/// A banner on an iron rod, in a face frame at the rod's root: `+X` along the
/// wall, `+Z` out of it. The rod runs 1.70 m out of the wall; the cloth, 0.90
/// by 2.40 m, hangs under it from 0.70 to 1.60 m out.
///
/// The cloth sways on a flexing swing whose axis is the rod. A turn about the
/// rod keeps every point of the cloth as far from the wall as it hangs, so
/// the wind moves the hem along the wall and never into it.
fn banner() -> Result<Part, ValidationError> {
    let rod = cut_box([-0.015, -0.015, -0.05], [0.015, 0.015, 1.70]);
    let cloth = cut_box([-0.0075, -2.42, 0.70], [0.0075, -0.02, 1.60]);
    // The swing frame's +X along the rod, so -Y stays down.
    let frame = Pose::at([0.0, 0.0, 1.15]).rotated(DQuat::from_rotation_y(-FRAC_PI_2));
    Part::builder("keep:banner")
        .element(
            Element::new("rod", rod, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("cloth", cloth, "banner")
                .uv(UvMode::Box)
                .on_joint("banner"),
        )
        .joint(Joint::swing("banner", frame, 0.15).flexing())
        .build()
}

/// The round stair turret on the front-east corner: a drum with a battered
/// foot, slit lights climbing with the stair, a corbel table and a bellcast
/// conical roof with an iron finial. Its origin is the drum's axis at grade.
#[allow(
    clippy::too_many_lines,
    reason = "drum, slit lights, courses, corbel table, cone and finial of one turret"
)]
fn turret() -> Result<Part, ValidationError> {
    let r = TURRET_R;
    let top = WALK_Y + 2.60;
    let drum = Geometry::revolve(
        [
            [0.0, 0.0],
            [r + 0.25, 0.0],
            [r, PLINTH_H],
            [r, top],
            [0.0, top],
        ],
        32,
    );
    // Slit lights facing out of the corner, one per turn of the stair.
    let slits = [
        (1.70, 0.78 * PI),
        (4.10, 0.58 * PI),
        (6.40, 0.92 * PI),
        (8.90, 0.70 * PI),
    ];
    let slit_at = |y: f64, angle: f64| {
        Pose::at([r * angle.sin(), y, r * angle.cos()]).rotated(DQuat::from_rotation_y(angle))
    };
    let cutters = Geometry::union_all(slits.map(|(y, angle)| {
        Geometry::chamfered_cuboid([0.13, 0.78, 0.60], 0.02)
            .placed(slit_at(y, angle).compose(Pose::at([-0.065, 0.0, -0.30])))
    }));
    let drum = drum.subtract(cutters.clone());
    // A dressed surround round each slit: jambs, a head and a sill stone,
    // set into the curve of the drum.
    let surrounds = Geometry::union_all(slits.map(|(y, angle)| {
        let pose = slit_at(y, angle);
        Geometry::union_all([
            block([-0.24, -0.16, -0.10], [0.24, 0.0, 0.05], 0.015),
            block([-0.20, 0.0, -0.10], [-0.065, 0.40, 0.035], 0.015),
            block([0.065, 0.0, -0.10], [0.20, 0.40, 0.035], 0.015),
            block([-0.16, 0.40, -0.10], [0.16, 0.78, 0.035], 0.015),
            block([-0.22, 0.78, -0.10], [0.22, 0.96, 0.04], 0.015),
        ])
        .placed(pose)
    }))
    .subtract(cutters);
    // The plinth course and the string course carried round the drum.
    let ring = |y: f64, profile: &[[f64; 2]]| {
        Geometry::revolve(profile.iter().map(|&[o, dy]| [r + o, y + dy]), 32)
    };
    let plinth_profile = [
        [-0.10, -0.08],
        [0.09, -0.08],
        [0.09, 0.0],
        [0.0, 0.09],
        [-0.10, 0.09],
    ];
    let string_profile = [
        [-0.10, -0.12],
        [0.08, -0.12],
        [0.13, -0.07],
        [0.13, 0.0],
        [0.0, 0.08],
        [-0.10, 0.08],
    ];
    let plinth_ring = ring(PLINTH_H, &plinth_profile);
    let string_ring = ring(UPPER_Y - 0.10, &string_profile);
    let table_profile = [
        [r - 0.30, top - 0.45],
        [r, top - 0.45],
        [r + 0.08, top - 0.32],
        [r + 0.08, top - 0.22],
        [r + 0.20, top - 0.10],
        [r + 0.20, top + 0.05],
        [r - 0.30, top + 0.05],
    ];
    let corbel_table = Geometry::revolve(table_profile, 32);
    // The revolved mouldings take the revolve's own UVs: U is each vertex's
    // own arc round the axis and V the meridian, scaled here to metres.
    // Cylindrical UVs give each triangle one radius, so on a sloped face
    // neighbours disagree and the joints zigzag. Turned so the seam, where
    // the angle wraps, faces into the keep's corner rather than the front.
    let seam_inward = Pose::default().rotated(DQuat::from_rotation_y(FRAC_PI_4));
    let revolved = |id: &str, geometry: Geometry, slot: &str, meridian: f64| {
        Element::new(id, geometry.placed(seam_inward), slot)
            .uv(UvMode::Intrinsic)
            .uv_transform(UvTransform::default().scaled([1.0, meridian]))
    };
    let base = top + 0.05;
    let cone_h = 2.80;
    // A slightly concave cone in seven bands over a bellcast eave lip, as a
    // loft of rings: `[radius, height]` of each.
    let mut rings = vec![[r + 0.42, base], [r + 0.42, base + 0.08]];
    for i in 0..=7_u32 {
        let t = f64::from(i) / 7.0;
        rings.push([
            0.09 + (r + 0.03) * (1.0 - t).powf(1.25),
            base + 0.42 + t * (cone_h - 0.42),
        ]);
    }
    // A loft's own UVs run up its spine in metres and round each ring as a
    // fraction of it, so the slate courses are level rings with no shear,
    // and the slates narrow toward the apex as a real conical roof's are
    // cut. Round the ring is six 1.6 m repeats of the slate (0.2 m slates
    // at a 1.53 m radius, 0.23 m at the eave), so the pattern closes on
    // itself; up the spine is scaled by the cone's slant (about 1.16 of its
    // height). Turned so the texture's U runs round and its V down the
    // slope, and the ring's start faces into the keep's corner.
    let cone = Geometry::loft(
        rings
            .iter()
            .map(|&[radius, y]| LoftStation::at_y(y, Profile2D::circle(radius, 32))),
    )
    .placed(Pose::default().rotated(DQuat::from_rotation_y(-3.0 * FRAC_PI_4)));
    let slant = 1.16;
    let round = 6.0 * 1.6;
    let finial = Geometry::revolve(
        [
            [0.0, base + cone_h - 0.05],
            [0.07, base + cone_h - 0.05],
            [0.07, base + cone_h + 0.10],
            [0.12, base + cone_h + 0.20],
            [0.06, base + cone_h + 0.32],
            [0.015, base + cone_h + 0.80],
            [0.0, base + cone_h + 0.80],
        ],
        12,
    );
    Part::builder("keep:turret")
        .element(
            Element::new("turret_drum", drum, "facade")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .collision(Collision::Hull),
        )
        .element(revolved(
            "turret_corbel_table",
            corbel_table,
            "dressed",
            meridian_length(&table_profile),
        ))
        .element(revolved(
            "turret_plinth_course",
            plinth_ring,
            "dressed",
            meridian_length(&plinth_profile),
        ))
        .element(revolved(
            "turret_string_course",
            string_ring,
            "dressed",
            meridian_length(&string_profile),
        ))
        .element(Element::new("turret_slit_stones", surrounds, "dressed").uv(UvMode::Box))
        .element(
            Element::new("turret_roof", cone, "roof")
                .uv(UvMode::Intrinsic)
                .uv_transform(UvTransform::default().scaled([slant, round]).rotated(-90.0))
                .standalone(),
        )
        .element(
            Element::new("turret_finial", finial, "metal")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .standalone(),
        )
        .build()
}

/// One machicolation corbel in a face frame: three courses, each 0.2 m
/// further out, with a chamfer under its front edge. The head stops 3 cm
/// short of the parapet's face, which oversails it.
fn corbel() -> Geometry {
    let courses = (0..3_u32).map(|k| {
        let y0 = -3.0 * CORBEL_COURSE + f64::from(k) * CORBEL_COURSE;
        let y1 = y0 + CORBEL_COURSE;
        let p = 0.2 * f64::from(k + 1) - 0.03;
        let mut points = Vec::new();
        for x in [-CORBEL_W * 0.5, CORBEL_W * 0.5] {
            points.push([x, y0, -0.10]);
            points.push([x, y0, p - 0.10]);
            points.push([x, y0 + 0.10, p]);
            points.push([x, y1, p]);
            points.push([x, y1, -0.10]);
        }
        Geometry::hull(points)
    });
    Geometry::union_all(courses)
}

/// Along-face centres of the corbels on a face `length` long between its
/// corner corbels, and the even gap between them.
fn corbel_layout(length: f64) -> (Vec<f64>, f64) {
    let span = length - 0.2;
    let count = ((span - 0.55) / (CORBEL_W + 0.55)).round().max(1.0);
    let gap = (span - count * CORBEL_W) / (count + 1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a handful of corbels"
    )]
    let centres = (0..count as u32)
        .map(|i| 0.1 + gap * f64::from(i + 1) + CORBEL_W * (f64::from(i) + 0.5))
        .collect();
    (centres, gap)
}

/// Merlons along a run `length` long: `(start, width)` from the run's start,
/// with corner legs `corner` wide at both ends and three merlons between.
fn merlon_layout(length: f64, corner: f64) -> Vec<(f64, f64)> {
    let merlon = 1.30;
    let crenel = (length - 2.0 * corner - 3.0 * merlon) / 4.0;
    let mut out = vec![(0.0, corner)];
    for i in 0..3_u32 {
        out.push((
            corner + crenel * f64::from(i + 1) + merlon * f64::from(i),
            merlon,
        ));
    }
    out.push((length - corner, corner));
    out
}

/// The machicolated parapet and wall walk, with its origin at the wall
/// head: the deck, stepped corbels, an arcaded breastwork 0.35 m thick
/// standing 0.6 m out, merlons, and weathered copes.
#[allow(
    clippy::too_many_lines,
    reason = "four runs of corbels, arcade, merlons and copes"
)]
fn parapet() -> Result<Part, ValidationError> {
    let walk = DECK;
    let breast_top = walk + BREAST;
    let merlon_top = walk + MERLON_TOP;
    let bottom = -0.20;
    let mut part = Part::builder("keep:parapet").element(
        // Flagged in the keep's own grey stone: the paving slabs are a buff
        // cast cement that read yellow against the ashlar through every crenel.
        Element::new("deck", cut_box([X0, 0.0, Z0], [X1, DECK, Z1]), "facade")
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
    );

    // Corbels along each face and a square stepped corbel at each corner.
    let mut corbels = Vec::new();
    for (face, start, length) in [
        (Face::Front, X0, X1 - X0),
        (Face::Back, X0, X1 - X0),
        (Face::East, Z0, Z1 - Z0),
        (Face::West, Z0, Z1 - Z0),
    ] {
        let (centres, _) = corbel_layout(length);
        for c in centres {
            corbels.push(corbel().placed(face.pose(start + c, 0.0)));
        }
    }
    for (cx, cz, sx, sz) in [
        (X0, Z0, -1.0, -1.0),
        (X0, Z1, -1.0, 1.0),
        (X1, Z1, 1.0, 1.0),
        (X1, Z0, 1.0, -1.0),
    ] {
        for k in 0..3_u32 {
            let p = 0.2 * f64::from(k + 1) - 0.03;
            let y0 = -3.0 * CORBEL_COURSE + f64::from(k) * CORBEL_COURSE;
            let xa = cx - sx * 0.10;
            let xb = cx + sx * p;
            let za = cz - sz * 0.10;
            let zb = cz + sz * p;
            corbels.push(block(
                [xa.min(xb), y0, za.min(zb)],
                [xa.max(xb), y0 + CORBEL_COURSE, za.max(zb)],
                0.03,
            ));
        }
    }
    part = part
        .element(Element::new("corbels", Geometry::union_all(corbels), "dressed").uv(UvMode::Box));

    // Each run of breastwork with its merlons, cut by the arcade between the
    // corbels and an arrow slit in the middle merlon. Front and back runs
    // take the corners; east and west runs fit between them.
    let mut copes = Vec::new();
    let runs = [
        (
            "front",
            Face::Front,
            X0 - PARAPET_OUT,
            X1 + PARAPET_OUT,
            1.20,
        ),
        ("back", Face::Back, X0 - PARAPET_OUT, X1 + PARAPET_OUT, 1.20),
        ("east", Face::East, Z0 - MACHI_SLOT, Z1 + MACHI_SLOT, 0.85),
        ("west", Face::West, Z0 - MACHI_SLOT, Z1 + MACHI_SLOT, 0.85),
    ];
    for (id, face, a, b, corner) in runs {
        let length = b - a;
        // In the face frame, local x runs along the face but its sign
        // depends on the face, so build in a run frame: x from 0 to length
        // starting at `a`, then map.
        let run_pose = face.pose(a, 0.0);
        let sign = match face {
            Face::Front | Face::East => -1.0,
            Face::Back | Face::West => 1.0,
        };
        let along = |x0: f64, x1: f64| {
            let (l, r) = (sign * x0, sign * x1);
            (l.min(r), l.max(r))
        };
        let (bl, br) = along(0.0, length);
        // The breastwork in two: a skirt carrying the arcade between the
        // corbels, and above it the breastwork and merlons, marked far. Its
        // members are 1.1 to 1.3 m tall, so the far level would otherwise
        // drop the whole parapet; the skirt and its arches can go there.
        let skirt = cut_box(
            [bl, bottom, MACHI_SLOT],
            [br, SKIRT_TOP + 0.01, PARAPET_OUT],
        );
        let mut solid = vec![cut_box(
            [bl, SKIRT_TOP, MACHI_SLOT],
            [br, breast_top, PARAPET_OUT],
        )];
        let layout = merlon_layout(length, corner);
        for (index, &(start, width)) in layout.iter().enumerate() {
            let (ml, mr) = along(start, start + width);
            solid.push(cut_box(
                [ml, breast_top - 0.01, MACHI_SLOT],
                [mr, merlon_top, PARAPET_OUT],
            ));
            let ridge_y = merlon_top + 0.16;
            let mut cap = Vec::new();
            for (x, z, y) in [
                (ml - 0.03, MACHI_SLOT - 0.03, merlon_top),
                (mr + 0.03, MACHI_SLOT - 0.03, merlon_top),
                (ml - 0.03, PARAPET_OUT + 0.03, merlon_top),
                (mr + 0.03, PARAPET_OUT + 0.03, merlon_top),
                (ml - 0.03, MACHI_SLOT - 0.03, merlon_top + 0.06),
                (mr + 0.03, MACHI_SLOT - 0.03, merlon_top + 0.06),
                (ml - 0.03, PARAPET_OUT + 0.03, merlon_top + 0.06),
                (mr + 0.03, PARAPET_OUT + 0.03, merlon_top + 0.06),
                (ml - 0.03, f64::midpoint(MACHI_SLOT, PARAPET_OUT), ridge_y),
                (mr + 0.03, f64::midpoint(MACHI_SLOT, PARAPET_OUT), ridge_y),
            ] {
                cap.push([x, y, z]);
            }
            copes.push(Geometry::hull(cap).placed(run_pose));
            // The crenel after this merlon gets a weathered sill.
            if let Some(&(next, _)) = layout.get(index + 1) {
                let (cl, cr) = along(start + width, next);
                copes.push(
                    Geometry::hull([
                        [cl, breast_top - 0.02, MACHI_SLOT - 0.03],
                        [cr, breast_top - 0.02, MACHI_SLOT - 0.03],
                        [cl, breast_top - 0.02, PARAPET_OUT + 0.04],
                        [cr, breast_top - 0.02, PARAPET_OUT + 0.04],
                        [cl, breast_top + 0.08, MACHI_SLOT - 0.03],
                        [cr, breast_top + 0.08, MACHI_SLOT - 0.03],
                        [cl, breast_top + 0.03, PARAPET_OUT + 0.04],
                        [cr, breast_top + 0.03, PARAPET_OUT + 0.04],
                    ])
                    .placed(run_pose),
                );
            }
        }
        let mut arcade = Vec::new();
        // Arcade between corbels: the face's corbel centres, shifted into
        // this run's frame (a run starts PARAPET_OUT or MACHI_SLOT before
        // the wall corner).
        let face_start = match face {
            Face::Front | Face::Back => X0,
            Face::East | Face::West => Z0,
        };
        let face_length = match face {
            Face::Front | Face::Back => X1 - X0,
            Face::East | Face::West => Z1 - Z0,
        };
        let (centres, gap) = corbel_layout(face_length);
        let mut edges = vec![0.1];
        for c in &centres {
            edges.push(c - CORBEL_W * 0.5);
            edges.push(c + CORBEL_W * 0.5);
        }
        edges.push(face_length - 0.1);
        for pair in edges.chunks(2) {
            let mid = f64::midpoint(pair[0], pair[1]) + face_start - a;
            let (x, _) = along(mid, mid);
            arcade.push(arch_prism(
                x,
                bottom + 0.06,
                gap - 0.02,
                0.14,
                0.10,
                MACHI_SLOT - 0.05,
                PARAPET_OUT + 0.05,
            ));
        }
        let skirt = skirt.subtract(Geometry::union_all(arcade)).placed(run_pose);
        // An arrow slit through the middle merlon of the run.
        let (start, width) = layout[2];
        let (sx, _) = along(start + width * 0.5, start + width * 0.5);
        let slit = cut_box(
            [sx - 0.035, breast_top + 0.15, MACHI_SLOT - 0.05],
            [sx + 0.035, merlon_top - 0.25, PARAPET_OUT + 0.05],
        );
        let run = Geometry::union_all(solid).subtract(slit).placed(run_pose);
        // Two cannon spouts drain the walk through the breastwork.
        for t in [0.3, 0.7] {
            let (x, _) = along(length * t, length * t);
            copes.push(
                Geometry::cylinder(0.065, PARAPET_OUT - MACHI_SLOT + 0.45, 10).placed(
                    run_pose.compose(
                        Pose::at([x, walk + 0.02, MACHI_SLOT - 0.05])
                            .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
                    ),
                ),
            );
        }
        part = part
            .element(
                Element::new(format!("parapet_{id}"), run, "facade")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .far(),
            )
            .element(Element::new(format!("arcade_{id}"), skirt, "facade").uv(UvMode::Box));
    }
    part.element(Element::new("copes", Geometry::union_all(copes), "dressed").uv(UvMode::Box))
        .build()
}

/// Height of the roof's underside above the wall walk at plan `x`.
fn roof_underside(x: f64) -> f64 {
    let mid = f64::midpoint(ROOF_X0, ROOF_X1);
    let rise = (mid - (x - mid).abs() - ROOF_X0) * PITCH_DEG.to_radians().tan();
    WALK_Y + WALLHEAD_H + rise
}

/// Height of the slates' top surface at plan `x`.
fn roof_top(x: f64) -> f64 {
    roof_underside(x) + ROOF_T / PITCH_DEG.to_radians().cos()
}

/// One roof slope, flat in its own frame so box UVs lay the slates at their
/// own size: `x` along the ridge, `y` up through the slates, `z` down the
/// slope from the ridge to the eaves.
fn roof_slope() -> Result<Part, ValidationError> {
    let mid = f64::midpoint(ROOF_X0, ROOF_X1);
    let slope = (mid - ROOF_X0 + EAVES) / PITCH_DEG.to_radians().cos();
    let length = GABLE_Z1 - GABLE_Z0 - 2.0 * GABLE_T;
    // Standalone, because a merge group would re-project box UVs in building
    // space, where the slope is tilted and the slates stretch. A standalone
    // piece's sky visibility is sampled at its vertices, so the slope is laid
    // in tiles that meet face to face: a single slab has only corners buried
    // under the ridge and against the gables, and would read as unlit. The
    // first row is the strip under the ridge cap. The tiles are at least
    // 1.5 m both ways, and every one is marked far: the roof is the keep's
    // silhouette at every distance, and the ridge strip is thinner than any
    // level's feature size.
    let along = 3_u32;
    let strip = 0.25;
    let row = (slope - strip) / 3.0;
    let rows = [0.0, strip, strip + row, strip + 2.0 * row, slope];
    let mut part = Part::builder("keep:roof-slope");
    for i in 0..along {
        let x0 = length * f64::from(i) / f64::from(along);
        let x1 = length * f64::from(i + 1) / f64::from(along);
        for (j, pair) in rows.windows(2).enumerate() {
            part = part.element(
                Element::new(
                    format!("slates_{i}_{j}"),
                    cut_box([x0, 0.0, pair[0]], [x1, ROOF_T, pair[1]]),
                    "roof",
                )
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone()
                .far(),
            );
        }
    }
    part.build()
}

/// The two placements of [`roof_slope`]: west and east of the ridge.
fn roof_slope_poses() -> [Pose; 2] {
    let mid = f64::midpoint(ROOF_X0, ROOF_X1);
    let ridge = roof_underside(mid);
    let (s, c) = PITCH_DEG.to_radians().sin_cos();
    let west = DMat3::from_cols(DVec3::Z, DVec3::new(-s, c, 0.0), DVec3::new(-c, -s, 0.0));
    let east = DMat3::from_cols(DVec3::NEG_Z, DVec3::new(s, c, 0.0), DVec3::new(c, -s, 0.0));
    [
        Pose::at([mid, ridge, GABLE_Z0 + GABLE_T]).rotated(DQuat::from_mat3(&west)),
        Pose::at([mid, ridge, GABLE_Z1 - GABLE_T]).rotated(DQuat::from_mat3(&east)),
    ]
}

/// Everything of the roof but its slopes, in building space: wallheads,
/// crow-stepped gables with coped treads, the ridge, eaves gutters and the
/// chimney on the back gable.
#[allow(
    clippy::too_many_lines,
    reason = "gables, ridge, gutters and chimney of one roof"
)]
fn roof() -> Result<Part, ValidationError> {
    let mid = f64::midpoint(ROOF_X0, ROOF_X1);
    let z_in = GABLE_Z0 + GABLE_T * 0.5;
    let z_out = GABLE_Z1 - GABLE_T * 0.5;
    let wall_top = WALK_Y + WALLHEAD_H;
    let wallheads = [
        cut_box([ROOF_X0, WALK_Y, z_in], [ROOF_X0 + 0.40, wall_top, z_out]),
        cut_box([ROOF_X1 - 0.40, WALK_Y, z_in], [ROOF_X1, wall_top, z_out]),
    ];

    // Crow-stepped gable outline in (x, y), extruded through the gable.
    let gx0 = ROOF_X0 - 0.50;
    let gx1 = ROOF_X1 + 0.50;
    let apex_half = 0.35;
    let steps = 6_u32;
    let step_w = (mid - apex_half - gx0) / f64::from(steps);
    let tread = |i: u32| roof_top(gx0 + f64::from(i + 1) * step_w) + 0.30;
    let apex = roof_top(mid) + 0.45;
    let mut outline = vec![[gx0, WALK_Y], [gx1, WALK_Y]];
    for i in 0..steps {
        outline.push([gx1 - f64::from(i) * step_w, tread(i)]);
        outline.push([gx1 - f64::from(i + 1) * step_w, tread(i)]);
    }
    outline.push([mid + apex_half, apex]);
    outline.push([mid - apex_half, apex]);
    for i in (0..steps).rev() {
        outline.push([gx0 + f64::from(i + 1) * step_w, tread(i)]);
        outline.push([gx0 + f64::from(i) * step_w, tread(i)]);
    }
    let stand = DQuat::from_rotation_x(-FRAC_PI_2);
    let gable = |z_front: f64| {
        Geometry::extrude(outline.clone(), GABLE_T)
            .placed(Pose::at([0.0, 0.0, z_front]).rotated(stand))
    };
    let gables = [gable(GABLE_Z0 + GABLE_T), gable(GABLE_Z1)];

    // Cope stones on every tread and the apex, both gables.
    let mut copes = Vec::new();
    for z0 in [GABLE_Z0, GABLE_Z1 - GABLE_T] {
        let za = z0 - 0.04;
        let zb = z0 + GABLE_T + 0.04;
        for i in 0..steps {
            let y = tread(i);
            for (xa, xb) in [
                (
                    gx0 + f64::from(i) * step_w - 0.04,
                    gx0 + f64::from(i + 1) * step_w,
                ),
                (
                    gx1 - f64::from(i + 1) * step_w,
                    gx1 - f64::from(i) * step_w + 0.04,
                ),
            ] {
                copes.push(block([xa, y, za], [xb, y + 0.07, zb], 0.012));
            }
        }
        copes.push(block(
            [mid - apex_half - 0.04, apex, za],
            [mid + apex_half + 0.04, apex + 0.08, zb],
            0.012,
        ));
    }

    let ridge = Geometry::sweep(
        [
            [-0.22, -0.05],
            [0.22, -0.05],
            [0.22, 0.02],
            [0.06, 0.20],
            [-0.06, 0.20],
            [-0.22, 0.02],
        ],
        [
            [mid, roof_underside(mid), z_in],
            [mid, roof_underside(mid), z_out],
        ],
    );

    // Box gutters under both eaves.
    let eave_x = ROOF_X0 - EAVES;
    let eave_y = roof_underside(eave_x);
    let gutter_profile = [
        [-0.07, 0.0],
        [0.07, 0.0],
        [0.07, 0.11],
        [0.05, 0.11],
        [0.05, 0.02],
        [-0.05, 0.02],
        [-0.05, 0.11],
        [-0.07, 0.11],
    ];
    let gutters = Geometry::sweep(
        gutter_profile,
        [
            [eave_x + 0.02, eave_y - 0.10, z_in],
            [eave_x + 0.02, eave_y - 0.10, z_out],
        ],
    )
    .union(Geometry::sweep(
        gutter_profile,
        [
            [ROOF_X1 + EAVES - 0.02, eave_y - 0.10, z_in],
            [ROOF_X1 + EAVES - 0.02, eave_y - 0.10, z_out],
        ],
    ));

    // Chimney: a stack battered slightly by a loft, rising from the back
    // gable, with an oversailing cope and two flues.
    let chim_z = GABLE_Z1 - GABLE_T * 0.5;
    let chim_base = apex - 1.40;
    let chim_top = apex + 1.05;
    let stack = Geometry::loft([
        LoftStation::at_y(chim_base, Profile2D::centered_rect([0.92, 0.72])),
        LoftStation::at_y(chim_top - 0.26, Profile2D::centered_rect([0.86, 0.66])),
    ])
    .placed(Pose::at([mid, 0.0, chim_z]));
    let cope = Geometry::loft([
        LoftStation::at_y(chim_top - 0.28, Profile2D::centered_rect([0.84, 0.64])),
        LoftStation::at_y(chim_top - 0.18, Profile2D::centered_rect([1.04, 0.84])),
        LoftStation::at_y(chim_top - 0.08, Profile2D::centered_rect([1.04, 0.84])),
        LoftStation::at_y(chim_top, Profile2D::centered_rect([0.94, 0.74])),
    ])
    .placed(Pose::at([mid, 0.0, chim_z]));
    let flues = Geometry::union_all([
        cut_box(
            [mid - 0.36, chim_top - 0.50, chim_z - 0.15],
            [mid - 0.06, chim_top + 0.1, chim_z + 0.15],
        ),
        cut_box(
            [mid + 0.06, chim_top - 0.50, chim_z - 0.15],
            [mid + 0.36, chim_top + 0.1, chim_z + 0.15],
        ),
    ]);

    let mut part = Part::builder("keep:roof");
    for (index, wallhead) in wallheads.into_iter().enumerate() {
        part = part.element(
            Element::new(format!("wallhead_{index}"), wallhead, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                // Under the eaves at every distance, or the attic shows.
                .far(),
        );
    }
    for (index, gable) in gables.into_iter().enumerate() {
        part = part.element(
            Element::new(format!("gable_{index}"), gable, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        );
    }
    part.element(Element::new("gable_copes", Geometry::union_all(copes), "dressed").uv(UvMode::Box))
        .element(
            Element::new("ridge", ridge, "dressed")
                .uv(UvMode::Box)
                .far(),
        )
        .element(
            Element::new("gutters", gutters, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("chimney_stack", stack.subtract(flues.clone()), "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(Element::new("chimney_cope", cope.subtract(flues), "dressed").uv(UvMode::Box))
        .build()
}
