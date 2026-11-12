//! A walkable two-storey fortified medieval border keep / watchtower authored
//! with [`Floorplan`], [`Stair`], [`Railing`], [`Roof`] (`RoofStyle::Hip`),
//! battered ashlar base, clasping corner buttresses, arched barbican gatehouse
//! with portcullis & cresset braziers, machicolated crenellations, corner
//! beacon turret, and furnished guardroom & lord's solar.

use ashlar::glam::DQuat;
use ashlar::{
    Axis, Building, Collision, Cutout, DoorSpec, Element, Floorplan, Geometry, Instance,
    MergeGroup, Part, Pose, Railing, Roof, RoofStyle, RoomSpec, Stair, StoreyPlan, UvMode,
    ValidationError, WindowSpec, ZoneId,
};

use crate::furnishings::{
    bookshelf, hearth_fireplace, refectory_table_set, storage_chest, wooden_bed,
};

/// Ground finished floor elevation above exterior grade.
const GROUND_Y: f64 = 0.26;
/// Ground guardroom clear ceiling height.
const GROUND_CLEAR: f64 = 3.10;
/// Structural stone/timber floor slab thickness.
const SLAB: f64 = 0.24;
/// Upper lord's solar finished floor elevation (`3.60 m`).
const UPPER_Y: f64 = GROUND_Y + GROUND_CLEAR + SLAB;
/// Upper solar clear ceiling height (`UPPER_Y + UPPER_CLEAR = 6.55 m`).
const UPPER_CLEAR: f64 = 2.95;
/// Parapet allure deck underside (`6.55 m`).
const EAVE_Y: f64 = UPPER_Y + UPPER_CLEAR;
/// Thick fortified exterior ashlar curtain wall (`0.48 m`).
const EXT_WALL: f64 = 0.48;
/// Interior masonry partition wall thickness.
const PART_WALL: f64 = 0.22;
/// Interior X span (`7.40 m`).
const W: f64 = 7.40;
/// Interior Z span (`6.80 m`).
const D: f64 = 6.80;

/// Build the walkable fortified medieval stone keep with furnished guardroom & solar.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "complete multi-storey fortified stone keep with barbican, battlements, turret and room furnishings"
)]
pub fn building() -> Result<Building, ValidationError> {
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

    let ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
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
        .door(DoorSpec::new("front-gate", [2.65, 0.0]).size(1.32, 2.36))
        .door(DoorSpec::new("postern-door", [5.95, D]).size(1.04, 2.16))
        .door(DoorSpec::new("door-guard-armoury", [4.5, 3.40]).size(1.04, 2.20))
        .window(WindowSpec::new("win-armoury-front", [5.95, 0.0]).dimensions(0.62, 1.50, 0.98))
        .window(WindowSpec::new("win-armoury-east-a", [W, 2.00]).dimensions(0.62, 1.50, 0.98))
        .window(WindowSpec::new("win-armoury-east-b", [W, 4.90]).dimensions(0.62, 1.50, 0.98))
        .window(WindowSpec::new("win-guard-back", [2.65, D]).dimensions(0.68, 1.50, 0.98))
        .window(WindowSpec::new("win-guard-west", [0.0, 6.05]).dimensions(0.56, 1.45, 1.00));

    let upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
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
        .door(DoorSpec::new("door-solar-chamber", [4.5, 3.40]).size(1.00, 2.14))
        .window(WindowSpec::new("win-solar-front", [2.65, 0.0]).dimensions(1.12, 1.52, 0.86))
        .window(WindowSpec::new("win-chamber-front", [5.95, 0.0]).dimensions(1.02, 1.52, 0.86))
        .window(WindowSpec::new("win-chamber-east-a", [W, 2.00]).dimensions(0.92, 1.48, 0.88))
        .window(WindowSpec::new("win-chamber-east-b", [W, 4.90]).dimensions(0.92, 1.48, 0.88))
        .window(WindowSpec::new("win-solar-back", [2.65, D]).dimensions(1.12, 1.48, 0.88))
        .window(WindowSpec::new("win-chamber-back", [5.95, D]).dimensions(0.98, 1.48, 0.88))
        .window(WindowSpec::new("win-solar-west", [0.0, 6.05]).dimensions(0.68, 1.42, 0.90));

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

    // Steep pitched slate pavilion roof inset inside the stone allure walkway.
    let roof_part = Roof::new(
        "keep:watch-roof",
        RoofStyle::Hip,
        [W - 0.80, D - 0.80],
        2.55,
    )
    .overhang(0.28)
    .slots("roof", "facade", "timber_frame")
    .build()?;

    let buttresses_part = build_buttresses_and_plinth()?;
    let gatehouse_part = build_gatehouse_barbican()?;
    let battlements_part = build_machicolated_battlements()?;
    let turret_part = build_watch_turret()?;
    let chimney_part = build_keep_chimney()?;

    // Furnished guardroom, armoury, solar & lord's chamber
    let guard_table = refectory_table_set("keep:guard-table", "guardroom")?;
    let guard_hearth = hearth_fireplace("keep:guard-hearth", "guardroom")?;
    let armoury_chest_a = storage_chest("keep:armoury-chest-a", "armoury")?;
    let armoury_chest_b = storage_chest("keep:armoury-chest-b", "armoury")?;
    let solar_hearth = hearth_fireplace("keep:solar-hearth", "solar")?;
    let solar_shelf = bookshelf("keep:solar-shelf", "solar")?;
    let chamber_bed = wooden_bed("keep:chamber-bed", "lord_chamber")?;
    let chamber_chest = storage_chest("keep:chamber-chest", "lord_chamber")?;

    let builder = Floorplan::new("showcase:stone-keep")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "library:ashlar-blocks")
        .material("structure", "library:ashlar-blocks")
        .material("stone_plinth", "showcase:cliff-rock")
        .material("timber_frame", "showcase:dark-oak")
        .material("plaster", "showcase:lime-wash")
        .material("ceiling", "showcase:dark-oak")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-oak")
        .material("sill", "showcase:trim-stone")
        .material("reveal", "library:ashlar-blocks")
        .material("metal", "showcase:dark-metal")
        .material("glass", "showcase:keep-glass")
        .material("roof", "library:basalt")
        .material("linen", "showcase:linen")
        .material("book_red", "showcase:book-red")
        .material("book_blue", "showcase:book-blue")
        .material("embers", "showcase:embers")
        .storey(ground)
        .storey(upper)
        .into_builder()?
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
        .part(buttresses_part)
        .instance(
            Instance::new("buttresses", "keep:buttresses")
                .placed(Pose::default())
                .group("ground"),
        )
        .part(gatehouse_part)
        .instance(
            Instance::new("gatehouse", "keep:gatehouse")
                .placed(Pose::at([2.65, 0.0, -EXT_WALL]))
                .group("ground"),
        )
        .part(battlements_part)
        .instance(
            Instance::new("battlements", "keep:battlements")
                .placed(Pose::at([0.0, EAVE_Y, 0.0]))
                .group("roof"),
        )
        .part(roof_part)
        .instance(
            Instance::new("watch_roof", "keep:watch-roof")
                .placed(Pose::at([0.40, EAVE_Y + 0.22, 0.40]))
                .group("roof"),
        )
        .part(turret_part)
        .instance(
            Instance::new("watch_turret", "keep:turret")
                .placed(Pose::at([-0.24, EAVE_Y + 0.22, D + 0.24]))
                .group("roof"),
        )
        .part(chimney_part)
        .instance(
            Instance::new("chimney", "keep:chimney")
                .placed(Pose::at([W + EXT_WALL, 0.0, 3.45]))
                .group("roof"),
        )
        // Ground-floor guardroom & armoury furnishings
        .part(guard_table)
        .instance(
            Instance::new("guard_table", "keep:guard-table")
                .placed(
                    Pose::at([2.75, GROUND_Y, 3.85])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(guard_hearth)
        .instance(
            Instance::new("guard_hearth", "keep:guard-hearth")
                .placed(
                    Pose::at([3.92, GROUND_Y, 5.55])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(armoury_chest_a)
        .instance(
            Instance::new("armoury_chest_a", "keep:armoury-chest-a")
                .placed(
                    Pose::at([W - 0.36, GROUND_Y, 0.90])
                        .rotated(DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(armoury_chest_b)
        .instance(
            Instance::new("armoury_chest_b", "keep:armoury-chest-b")
                .placed(
                    Pose::at([W - 0.36, GROUND_Y, 3.40])
                        .rotated(DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        // Upper solar & chamber furnishings
        .part(solar_hearth)
        .instance(
            Instance::new("solar_hearth", "keep:solar-hearth")
                .placed(
                    Pose::at([3.92, UPPER_Y, 5.55])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("upper"),
        )
        .part(solar_shelf)
        .instance(
            Instance::new("solar_shelf", "keep:solar-shelf")
                .placed(Pose::at([2.65, UPPER_Y, 0.42]))
                .group("upper"),
        )
        .part(chamber_bed)
        .instance(
            Instance::new("chamber_bed", "keep:chamber-bed")
                .placed(
                    Pose::at([W - 0.08, UPPER_Y, 3.40])
                        .rotated(DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2)),
                )
                .group("upper"),
        )
        .part(chamber_chest)
        .instance(
            Instance::new("chamber_chest", "keep:chamber-chest")
                .placed(Pose::at([5.95, UPPER_Y, 0.40]))
                .group("upper"),
        );

    builder.build()
}

/// Battered fortress talus base collar, eight clasping corner buttresses, and
/// dressed mid-storey stringcourse belt.
fn build_buttresses_and_plinth() -> Result<Part, ValidationError> {
    let base_h = 0.96;
    let base_out = 0.26;
    let x0 = -EXT_WALL - base_out;
    let x1 = W + EXT_WALL + base_out;
    let z0 = -EXT_WALL - base_out;
    let z1 = D + EXT_WALL + base_out;
    let thick = 0.32;

    // Front (`-Z`) battered base flanking gatehouse (`2.65 ± 1.30`)
    let f_left = Geometry::chamfered_cuboid([1.35 - x0, base_h, thick], 0.025)
        .placed(Pose::at([x0, 0.0, z0]));
    let f_right = Geometry::chamfered_cuboid([x1 - 3.95, base_h, thick], 0.025)
        .placed(Pose::at([3.95, 0.0, z0]));
    // Back (`+Z`) battered base flanking postern (`5.95 ± 0.68`)
    let b_left = Geometry::chamfered_cuboid([5.27 - x0, base_h, thick], 0.025).placed(Pose::at([
        x0,
        0.0,
        z1 - thick,
    ]));
    let b_right = Geometry::chamfered_cuboid([x1 - 6.63, base_h, thick], 0.025).placed(Pose::at([
        6.63,
        0.0,
        z1 - thick,
    ]));
    // West (`-X`) and East (`+X`) continuous runs
    let west =
        Geometry::chamfered_cuboid([thick, base_h, z1 - z0], 0.025).placed(Pose::at([x0, 0.0, z0]));
    let east = Geometry::chamfered_cuboid([thick, base_h, z1 - z0], 0.025).placed(Pose::at([
        x1 - thick,
        0.0,
        z0,
    ]));

    let mut masonry = f_left
        .union(f_right)
        .union(b_left)
        .union(b_right)
        .union(west)
        .union(east);

    // Eight clasping corner buttresses rising from `Y = 0` to `EAVE_Y - 0.34`
    let butt_out = 0.16;
    let butt_h = EAVE_Y - 0.34;
    let west_x = -EXT_WALL - butt_out;
    let east_x = W + EXT_WALL + butt_out;
    let south_z = -EXT_WALL - butt_out;
    let north_z = D + EXT_WALL + butt_out;
    let bw = 0.88;
    let bd = 0.24;

    for (cx, cz) in [
        (west_x, south_z),
        (east_x - bw, south_z),
        (west_x, north_z - bd),
        (east_x - bw, north_z - bd),
    ] {
        masonry = masonry.union(
            Geometry::chamfered_cuboid([bw, butt_h, bd], 0.018).placed(Pose::at([cx, 0.0, cz])),
        );
    }
    for (cx, cz) in [
        (west_x, south_z),
        (east_x - bd, south_z),
        (west_x, north_z - bw),
        (east_x - bd, north_z - bw),
    ] {
        masonry = masonry.union(
            Geometry::chamfered_cuboid([bd, butt_h, bw], 0.018).placed(Pose::at([cx, 0.0, cz])),
        );
    }

    // Continuous mid-storey stringcourse ring standing `21 cm` proud (`5 cm` prouder than buttresses)
    let belt_out = 0.21;
    let belt_outer = Geometry::chamfered_cuboid(
        [
            W + 2.0 * (EXT_WALL + belt_out),
            0.18,
            D + 2.0 * (EXT_WALL + belt_out),
        ],
        0.014,
    )
    .placed(Pose::at([
        -EXT_WALL - belt_out,
        UPPER_Y - 0.16,
        -EXT_WALL - belt_out,
    ]));
    let inner_void =
        Geometry::cuboid([W + 2.0 * EXT_WALL - 0.08, 0.40, D + 2.0 * EXT_WALL - 0.08]).placed(
            Pose::at([-EXT_WALL + 0.04, UPPER_Y - 0.26, -EXT_WALL + 0.04]),
        );
    let stringcourse = belt_outer.subtract(inner_void);

    Part::builder("keep:buttresses")
        .element(
            Element::new("masonry", masonry, "stone_plinth")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("stringcourse", stringcourse, "sill")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Projecting arched stone gatehouse barbican with entrance steps, semicircular
/// barrel arch, wrought-iron portcullis grille, and twin glowing cresset braziers.
fn build_gatehouse_barbican() -> Result<Part, ValidationError> {
    let step1 = Geometry::chamfered_cuboid([2.72, 0.13, 1.66], 0.014)
        .placed(Pose::at([-1.36, 0.01, -1.64]));
    let step2 = Geometry::chamfered_cuboid([2.40, 0.13, 1.32], 0.014)
        .placed(Pose::at([-1.20, 0.13, -1.30]));

    let arch_r = 0.68;
    let spring_y = 1.72;
    let portal_body = Geometry::chamfered_cuboid([2.56, 3.38, 1.16], 0.022)
        .placed(Pose::at([-1.28, 0.0, -1.18]))
        .subtract(
            Geometry::cuboid([arch_r * 2.0, spring_y + 0.10, 1.60])
                .placed(Pose::at([-arch_r, -0.08, -1.40])),
        )
        .subtract(
            Geometry::cylinder(arch_r, 1.60, 20).placed(
                Pose::at([0.0, spring_y, -1.40])
                    .rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
            ),
        );

    // Overhanging coped stone weather-hood (`6 cm` wider & prouder so zero coplanar clash!)
    let hood_cap = Geometry::chamfered_cuboid([2.68, 0.18, 1.24], 0.016)
        .placed(Pose::at([-1.34, 3.38, -1.24]));

    // Raised iron portcullis grille recessed inside the arch throat + flanking cresset brackets
    let mut iron = Geometry::cuboid([1.28, 0.06, 0.05])
        .placed(Pose::at([-0.64, 2.04, -0.58]))
        .union(Geometry::cuboid([1.28, 0.06, 0.05]).placed(Pose::at([-0.64, 2.26, -0.58])));
    for spike in -2..=2 {
        let sx = f64::from(spike) * 0.24 - 0.02;
        iron =
            iron.union(Geometry::cuboid([0.04, 0.56, 0.04]).placed(Pose::at([sx, 1.84, -0.575])));
    }
    for side in [-1.02_f64, 1.02_f64] {
        let arm = Geometry::cuboid([0.06, 0.06, 0.24]).placed(Pose::at([side - 0.03, 1.98, -1.40]));
        let basket = Geometry::cylinder(0.13, 0.18, 10).placed(Pose::at([side, 2.02, -1.38]));
        iron = iron.union(arm).union(basket);
    }

    let fire_l = Geometry::chamfered_cuboid([0.16, 0.15, 0.16], 0.03).placed(Pose::at([
        -1.02 - 0.08,
        2.20,
        -1.38 - 0.08,
    ]));
    let fire_r = Geometry::chamfered_cuboid([0.16, 0.15, 0.16], 0.03).placed(Pose::at([
        1.02 - 0.08,
        2.20,
        -1.38 - 0.08,
    ]));

    Part::builder("keep:gatehouse")
        .element(
            Element::new("steps", step1.union(step2), "stone_floor")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("portal_masonry", portal_body, "stone_plinth")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("hood_coping", hood_cap, "sill")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("portcullis_and_baskets", iron, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("cresset_flames", fire_l.union(fire_r), "embers")
                .uv(UvMode::Box)
                .far()
                .standalone(),
        )
        .build()
}

/// Roof allure stone slab, projecting machicolation corbels, crenellated parapet
/// merlons, and overhanging coping stones around all four elevations.
#[allow(
    clippy::too_many_lines,
    reason = "builds four-sided machicolation corbels, parapet breastwork, merlons and coping stones"
)]
fn build_machicolated_battlements() -> Result<Part, ValidationError> {
    let out = 0.18;
    let x_min = -EXT_WALL - out;
    let x_max = W + EXT_WALL + out;
    let z_min = -EXT_WALL - out;
    let z_max = D + EXT_WALL + out;
    let span_x = x_max - x_min;
    let span_z = z_max - z_min;
    let wall_t = 0.30;
    let deck_h = 0.22;
    let breast_h = 0.86;
    let merlon_h = 0.72;

    // Allure stone roof deck slab
    let mut parapet = Geometry::chamfered_cuboid([span_x, deck_h, span_z], 0.016)
        .placed(Pose::at([x_min, 0.0, z_min]));

    // Projecting machicolation stone corbel brackets underneath the overhang (`Y = -0.34 .. 0.0`)
    let corbels_along_x = 9_u32;
    for i in 0..corbels_along_x {
        let cx = x_min + 0.18 + f64::from(i) * ((span_x - 0.56) / f64::from(corbels_along_x - 1));
        parapet = parapet
            .union(
                Geometry::chamfered_cuboid([0.20, 0.34, 0.24], 0.012).placed(Pose::at([
                    cx,
                    -0.34,
                    z_min + 0.02,
                ])),
            )
            .union(
                Geometry::chamfered_cuboid([0.20, 0.34, 0.24], 0.012).placed(Pose::at([
                    cx,
                    -0.34,
                    z_max - 0.26,
                ])),
            );
    }
    let corbels_along_z = 8_u32;
    for i in 1..(corbels_along_z - 1) {
        let cz = z_min + 0.18 + f64::from(i) * ((span_z - 0.56) / f64::from(corbels_along_z - 1));
        parapet = parapet
            .union(
                Geometry::chamfered_cuboid([0.24, 0.34, 0.20], 0.012).placed(Pose::at([
                    x_min + 0.02,
                    -0.34,
                    cz,
                ])),
            )
            .union(
                Geometry::chamfered_cuboid([0.24, 0.34, 0.20], 0.012).placed(Pose::at([
                    x_max - 0.26,
                    -0.34,
                    cz,
                ])),
            );
    }

    // Continuous waist-high parapet breastwork (`Y = deck_h .. deck_h + breast_h`)
    parapet = parapet
        .union(
            Geometry::chamfered_cuboid([span_x, breast_h, wall_t], 0.014)
                .placed(Pose::at([x_min, deck_h, z_min])),
        )
        .union(
            Geometry::chamfered_cuboid([span_x, breast_h, wall_t], 0.014).placed(Pose::at([
                x_min,
                deck_h,
                z_max - wall_t,
            ])),
        )
        .union(
            Geometry::chamfered_cuboid([wall_t, breast_h, span_z], 0.014)
                .placed(Pose::at([x_min, deck_h, z_min])),
        )
        .union(
            Geometry::chamfered_cuboid([wall_t, breast_h, span_z], 0.014).placed(Pose::at([
                x_max - wall_t,
                deck_h,
                z_min,
            ])),
        );

    // Crenellation merlons (`Y = deck_h + breast_h .. deck_h + breast_h + merlon_h`) + coping caps
    let merlon_y = deck_h + breast_h;
    let cap_y = merlon_y + merlon_h;
    let cap_over = 0.025;
    let cap_h = 0.09;
    let mut coping: Option<Geometry> = None;
    let mut push_coping = |g: Geometry| {
        coping = Some(match coping.take() {
            Some(acc) => acc.union(g),
            None => g,
        });
    };

    // 4 merlons across Front (`-Z`) and Back (`+Z`)
    let mw_x = 1.38;
    for i in 0..4_u32 {
        let mx = x_min + f64::from(i) * ((span_x - mw_x) / 3.0);
        for mz in [z_min, z_max - wall_t] {
            parapet = parapet.union(
                Geometry::chamfered_cuboid([mw_x, merlon_h, wall_t], 0.014)
                    .placed(Pose::at([mx, merlon_y, mz])),
            );
            push_coping(
                Geometry::chamfered_cuboid(
                    [mw_x + 2.0 * cap_over, cap_h, wall_t + 2.0 * cap_over],
                    0.012,
                )
                .placed(Pose::at([mx - cap_over, cap_y, mz - cap_over])),
            );
        }
    }

    // 2 intermediate merlons on West (`-X`) and East (`+X`) between corner merlons
    let mw_z = 1.34;
    for i in 1..=2_u32 {
        let mz = z_min + f64::from(i) * ((span_z - mw_z) / 3.0);
        for mx in [x_min, x_max - wall_t] {
            parapet = parapet.union(
                Geometry::chamfered_cuboid([wall_t, merlon_h, mw_z], 0.014)
                    .placed(Pose::at([mx, merlon_y, mz])),
            );
            push_coping(
                Geometry::chamfered_cuboid(
                    [wall_t + 2.0 * cap_over, cap_h, mw_z + 2.0 * cap_over],
                    0.012,
                )
                .placed(Pose::at([mx - cap_over, cap_y, mz - cap_over])),
            );
        }
    }

    Part::builder("keep:battlements")
        .element(
            Element::new("parapet_masonry", parapet, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("merlon_copings", coping.expect("merlon copings"), "sill")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Cylindrical corner watch-turret rising above the battlements with a glowing
/// rooftop beacon brazier visible across the valley at night.
fn build_watch_turret() -> Result<Part, ValidationError> {
    let drum = Geometry::cylinder(0.92, 2.75, 16);
    let collar = Geometry::cylinder(1.00, 0.18, 16).placed(Pose::at([0.0, 2.75, 0.0]));
    let brazier = Geometry::cylinder(0.34, 0.32, 12).placed(Pose::at([0.0, 2.93, 0.0]));
    let beacon = Geometry::cylinder(0.26, 0.24, 10).placed(Pose::at([0.0, 3.25, 0.0]));

    Part::builder("keep:turret")
        .element(
            Element::new("turret_drum", drum, "facade")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("turret_collar", collar, "sill")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .standalone(),
        )
        .element(
            Element::new("beacon_brazier", brazier, "metal")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .standalone(),
        )
        .element(
            Element::new("beacon_fire", beacon, "embers")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .far()
                .standalone(),
        )
        .build()
}

/// Stepped fortress stone chimney rising alongside the east curtain wall.
fn build_keep_chimney() -> Result<Part, ValidationError> {
    let lower =
        Geometry::chamfered_cuboid([0.78, 4.20, 1.64], 0.022).placed(Pose::at([0.0, 0.0, -0.82]));
    let mid =
        Geometry::chamfered_cuboid([0.64, 3.40, 1.28], 0.020).placed(Pose::at([0.0, 4.15, -0.64]));
    let flue =
        Geometry::chamfered_cuboid([0.52, 2.65, 1.00], 0.018).placed(Pose::at([0.0, 7.50, -0.50]));
    let cap = Geometry::chamfered_cuboid([0.62, 0.16, 1.12], 0.014)
        .placed(Pose::at([-0.05, 10.15, -0.56]));

    Part::builder("keep:chimney")
        .element(
            Element::new("chimney_stack", lower.union(mid).union(flue), "facade")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("chimney_cap", cap, "sill")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}
