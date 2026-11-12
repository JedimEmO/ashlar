//! A two-storey walkable half-timbered rustic cottage / village inn authored
//! with [`Floorplan`], [`Stair`], [`Railing`], [`Roof`] (`RoofStyle::Gable`),
//! proud exposed oak framing, stone chimney stack, and furnished rooms.

use ashlar::glam::DQuat;
use ashlar::{
    Building, Collision, Cutout, DoorSpec, Element, Floorplan, Geometry, Instance, MergeGroup,
    Part, Pose, Railing, Roof, RoofStyle, RoomSpec, Stair, StoreyPlan, UvMode, ValidationError,
    WindowSpec, ZoneId,
};

use crate::furnishings::{
    bookshelf, hearth_fireplace, refectory_table_set, storage_chest, wooden_bed,
};

/// Ground finished floor elevation above grade.
const GROUND_Y: f64 = 0.22;
/// Ground storey clear ceiling height.
const GROUND_CLEAR: f64 = 2.85;
/// Structural slab thickness.
const SLAB: f64 = 0.20;
/// Upper finished floor elevation (`GROUND_Y + GROUND_CLEAR + SLAB = 3.27`).
const UPPER_Y: f64 = GROUND_Y + GROUND_CLEAR + SLAB;
/// Upper storey clear ceiling height (`UPPER_Y + UPPER_CLEAR = 5.92`).
const UPPER_CLEAR: f64 = 2.65;
/// Exterior wall thickness.
const EXT_WALL: f64 = 0.26;
/// Interior partition wall thickness.
const PART_WALL: f64 = 0.14;
/// Interior X span (`9.60 m`).
const W: f64 = 9.60;
/// Interior Z span (`7.00 m`).
const D: f64 = 7.00;
/// Steep gable ridge rise above eaves.
const ROOF_RISE: f64 = 2.95;

/// Build the two-storey walkable half-timbered cottage with interior furnishings.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "complete two-storey half-timbered cottage recipe with framing, chimney and room furnishings"
)]
pub fn building() -> Result<Building, ValidationError> {
    let stair = Stair::straight("cottage:stair", GROUND_CLEAR + SLAB, 1.02)
        .step_profile(0.25, 0.178)
        .slots("wood_floor", "timber_frame", "metal")
        .railings(false, true)
        .zone(ZoneId::Room("hall".into()));
    let [stair_w, stair_run] = stair.footprint();
    let stair_part = stair.build()?;

    let well_x0 = 0.34;
    let well_z0 = 1.05;
    let well_w = stair_w + 0.12;
    let well_d = stair_run + 0.28;

    let ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
        .room(RoomSpec::rect(
            "hall",
            [0.0, 0.0],
            [5.4, D],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "parlour",
            [5.4, 0.0],
            [4.2, 4.2],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "pantry",
            [5.4, 4.2],
            [4.2, 2.8],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("front-door", [2.30, 0.0]).size(1.12, 2.20))
        .door(DoorSpec::new("back-door", [3.60, D]).size(1.05, 2.15))
        .door(DoorSpec::new("door-hall-parlour", [5.4, 2.10]).size(1.05, 2.15))
        .door(DoorSpec::new("door-hall-pantry", [5.4, 5.60]).size(0.95, 2.15))
        .door(DoorSpec::new("door-parlour-pantry", [7.50, 4.2]).size(1.00, 2.15))
        .window(WindowSpec::new("win-hall-front", [4.25, 0.0]).dimensions(1.20, 1.30, 0.90))
        .window(WindowSpec::new("win-parlour-front", [7.50, 0.0]).dimensions(1.45, 1.30, 0.90))
        .window(WindowSpec::new("win-pantry-east", [W, 5.60]).dimensions(1.15, 1.15, 0.95))
        .window(WindowSpec::new("win-pantry-back", [7.50, D]).dimensions(1.30, 1.15, 0.95))
        .window(WindowSpec::new("win-hall-west", [0.0, 5.95]).dimensions(1.00, 1.25, 0.92));

    let upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
        .cutout(Cutout::rect(
            "stairwell",
            [well_x0, well_z0],
            [well_w, well_d],
        ))
        .room(
            RoomSpec::rect(
                "landing",
                [0.0, 0.0],
                [4.5, D],
                "plaster",
                "wood_floor",
                "ceiling",
            )
            .with_cornice(false),
        )
        .room(RoomSpec::rect(
            "chamber",
            [4.5, 0.0],
            [5.1, 4.2],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "garret",
            [4.5, 4.2],
            [5.1, 2.8],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("door-landing-chamber", [4.5, 2.10]).size(0.95, 2.08))
        .door(DoorSpec::new("door-landing-garret", [4.5, 5.60]).size(0.95, 2.08))
        .window(WindowSpec::new("win-landing-front", [2.30, 0.0]).dimensions(1.20, 1.25, 0.85))
        .window(WindowSpec::new("win-chamber-front-a", [5.95, 0.0]).dimensions(1.20, 1.25, 0.85))
        .window(WindowSpec::new("win-chamber-front-b", [8.35, 0.0]).dimensions(1.20, 1.25, 0.85))
        .window(WindowSpec::new("win-landing-back", [2.30, D]).dimensions(1.20, 1.25, 0.85))
        .window(WindowSpec::new("win-garret-back", [7.10, D]).dimensions(1.30, 1.20, 0.88))
        .window(WindowSpec::new("win-garret-east", [W, 5.60]).dimensions(1.15, 1.20, 0.88))
        .window(WindowSpec::new("win-landing-west", [0.0, 5.95]).dimensions(1.00, 1.20, 0.88));

    let railing_part = Railing::new(
        "cottage:well-railing",
        [
            [well_x0 - 0.04, 0.0, well_z0 + well_d + 0.04],
            [well_x0 - 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 + well_d - 0.35],
        ],
        0.94,
    )
    .slot("timber_frame")
    .zone(ZoneId::Room("landing".into()))
    .build()?;

    let roof_w = W + 2.0 * EXT_WALL;
    let roof_d = D + 2.0 * EXT_WALL;
    let roof_part = Roof::new(
        "cottage:roof",
        RoofStyle::Gable {
            ridge_along_x: true,
        },
        [roof_w, roof_d],
        ROOF_RISE,
    )
    .overhang(0.52)
    .slots("roof", "facade", "timber_frame")
    .build()?;

    let plinth_part = build_stone_plinth()?;
    let framing_part = build_half_timber_framing()?;
    let porch_part = build_timber_porch()?;
    let chimney_part = build_chimney_stack()?;

    // Interior furniture parts, tagged `.interior()` and bound to their room zones!
    let hall_table = refectory_table_set("cottage:hall-table", "hall")?;
    let hall_chest = storage_chest("cottage:hall-chest", "hall")?;
    let parlour_hearth = hearth_fireplace("cottage:parlour-hearth", "parlour")?;
    let parlour_shelf = bookshelf("cottage:parlour-shelf", "parlour")?;
    let pantry_chest = storage_chest("cottage:pantry-chest", "pantry")?;
    let landing_shelf = bookshelf("cottage:landing-shelf", "landing")?;
    let chamber_bed = wooden_bed("cottage:chamber-bed", "chamber")?;
    let chamber_chest = storage_chest("cottage:chamber-chest", "chamber")?;
    let garret_shelf = bookshelf("cottage:garret-shelf", "garret")?;

    let builder = Floorplan::new("showcase:timber-cottage")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "showcase:lime-wash")
        .material("structure", "library:ashlar-blocks")
        .material("stone_plinth", "library:ashlar-blocks")
        .material("timber_frame", "showcase:dark-oak")
        .material("plaster", "showcase:interior-plaster")
        .material("ceiling", "showcase:interior-plaster")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-oak")
        .material("sill", "showcase:trim-stone")
        .material("reveal", "showcase:lime-wash")
        .material("metal", "showcase:dark-metal")
        .material("glass", "showcase:cottage-glass")
        .material("roof", "library:clay-roof-tiles")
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
            Instance::new("stair", "cottage:stair")
                .placed(Pose::at([well_x0 + 0.05, GROUND_Y, well_z0 + 0.18]))
                .group("ground"),
        )
        .part(railing_part)
        .instance(
            Instance::new("well_railing", "cottage:well-railing")
                .placed(Pose::at([0.0, UPPER_Y, 0.0]))
                .group("upper"),
        )
        .part(plinth_part)
        .instance(
            Instance::new("stone_plinth", "cottage:plinth")
                .placed(Pose::default())
                .group("ground"),
        )
        .part(framing_part)
        .instance(
            Instance::new("timber_framing", "cottage:framing")
                .placed(Pose::default())
                .group("upper"),
        )
        .part(porch_part)
        .instance(
            Instance::new("entry_porch", "cottage:porch")
                .placed(Pose::at([2.30, 0.0, -EXT_WALL]))
                .group("ground"),
        )
        .part(chimney_part)
        .instance(
            Instance::new("chimney", "cottage:chimney")
                .placed(Pose::at([W + EXT_WALL, 0.0, 2.10]))
                .group("roof"),
        )
        .part(roof_part)
        .instance(
            Instance::new("roof", "cottage:roof")
                .placed(Pose::at([-EXT_WALL, UPPER_Y + UPPER_CLEAR, -EXT_WALL]))
                .group("roof"),
        )
        // Ground-floor interior furnishings
        .part(hall_table)
        .instance(
            Instance::new("hall_table", "cottage:hall-table")
                .placed(
                    Pose::at([3.35, GROUND_Y, 3.05])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(hall_chest)
        .instance(
            Instance::new("hall_chest", "cottage:hall-chest")
                .placed(Pose::at([1.85, GROUND_Y, 6.55]))
                .group("ground"),
        )
        .part(parlour_hearth)
        .instance(
            Instance::new("parlour_hearth", "cottage:parlour-hearth")
                .placed(
                    Pose::at([W - 0.58, GROUND_Y, 2.10])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(parlour_shelf)
        .instance(
            Instance::new("parlour_shelf", "cottage:parlour-shelf")
                .placed(Pose::at([6.35, GROUND_Y, 3.60]))
                .group("ground"),
        )
        .part(pantry_chest)
        .instance(
            Instance::new("pantry_chest", "cottage:pantry-chest")
                .placed(
                    Pose::at([8.85, GROUND_Y, 4.75])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                )
                .group("ground"),
        )
        // Upper-floor interior furnishings
        .part(landing_shelf)
        .instance(
            Instance::new("landing_shelf", "cottage:landing-shelf")
                .placed(Pose::at([3.55, UPPER_Y, 6.50]))
                .group("upper"),
        )
        .part(chamber_bed)
        .instance(
            Instance::new("chamber_bed", "cottage:chamber-bed")
                .placed(
                    Pose::at([W - 0.08, UPPER_Y, 2.05])
                        .rotated(DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2)),
                )
                .group("upper"),
        )
        .part(chamber_chest)
        .instance(
            Instance::new("chamber_chest", "cottage:chamber-chest")
                .placed(Pose::at([7.15, UPPER_Y, 3.74]))
                .group("upper"),
        )
        .part(garret_shelf)
        .instance(
            Instance::new("garret_shelf", "cottage:garret-shelf")
                .placed(
                    Pose::at([6.10, UPPER_Y, 4.54])
                        .rotated(DQuat::from_rotation_y(std::f64::consts::PI)),
                )
                .group("upper"),
        );

    builder.build()
}

/// Dressed ashlar stone plinth collar standing `4.5 cm` proud around the cottage foot,
/// interrupted cleanly at the front and back doorways.
fn build_stone_plinth() -> Result<Part, ValidationError> {
    let h = 0.56;
    let out = 0.045;
    let x_min = -EXT_WALL - out;
    let x_max = W + EXT_WALL + out;
    let z_min = -EXT_WALL - out;
    let z_max = D + EXT_WALL + out;
    let thick = 0.09;

    // Front (`-Z`) left & right of front door (`2.30 ± 0.62`)
    let f_left = Geometry::chamfered_cuboid([1.64 - x_min, h, thick], 0.012)
        .placed(Pose::at([x_min, 0.0, z_min]));
    let f_right = Geometry::chamfered_cuboid([x_max - 2.96, h, thick], 0.012)
        .placed(Pose::at([2.96, 0.0, z_min]));

    // Back (`+Z`) left & right of back door (`3.60 ± 0.60`)
    let b_left = Geometry::chamfered_cuboid([3.00 - x_min, h, thick], 0.012).placed(Pose::at([
        x_min,
        0.0,
        z_max - thick,
    ]));
    let b_right = Geometry::chamfered_cuboid([x_max - 4.20, h, thick], 0.012).placed(Pose::at([
        4.20,
        0.0,
        z_max - thick,
    ]));

    // West (`-X`) & East (`+X`) full-depth runs
    let west = Geometry::chamfered_cuboid([thick, h, z_max - z_min], 0.012)
        .placed(Pose::at([x_min, 0.0, z_min]));
    let east = Geometry::chamfered_cuboid([thick, h, z_max - z_min], 0.012).placed(Pose::at([
        x_max - thick,
        0.0,
        z_min,
    ]));

    let combined = f_left
        .union(f_right)
        .union(b_left)
        .union(b_right)
        .union(west)
        .union(east);

    Part::builder("cottage:plinth")
        .element(
            Element::new("plinth_collar", combined, "stone_plinth")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Exposed dark-oak half-timber framing (`posts`, `jetty bressummer`, `wall plates`,
/// `diagonal braces`, and `gable king-post trusses`) standing `4 cm` proud of the
/// lime-wash facade so every beam casts crisp shadows with zero coplanar overlap!
#[allow(
    clippy::too_many_lines,
    reason = "complete four-elevation oak post, beam, diagonal brace and gable truss assembly"
)]
fn build_half_timber_framing() -> Result<Part, ValidationError> {
    let proud = 0.040;
    let depth = 0.065;
    let z_front = -EXT_WALL - proud;
    let z_back = D + EXT_WALL + proud - depth;
    let x_west = -EXT_WALL - proud;
    let x_east = W + EXT_WALL + proud - depth;
    let eave_y = UPPER_Y + UPPER_CLEAR;
    let jetty_y = GROUND_Y + GROUND_CLEAR - 0.02;

    let mut beams: Option<Geometry> = None;
    let mut push = |g: Geometry| {
        beams = Some(match beams.take() {
            Some(acc) => acc.union(g),
            None => g,
        });
    };

    // 1. Horizontal mid-storey jetty bressummer belt & upper eaves wall-plate all around!
    let full_w = W + 2.0 * (EXT_WALL + proud + 0.02);
    let full_d = D + 2.0 * (EXT_WALL + proud + 0.02);
    let belt_min = -EXT_WALL - proud - 0.02;

    for (by, bh, extra) in [(jetty_y, 0.24, 0.025), (eave_y - 0.16, 0.16, 0.0)] {
        push(
            Geometry::chamfered_cuboid([full_w, bh, depth + extra], 0.008).placed(Pose::at([
                belt_min,
                by,
                z_front - extra,
            ])),
        );
        push(
            Geometry::chamfered_cuboid([full_w, bh, depth + extra], 0.008)
                .placed(Pose::at([belt_min, by, z_back])),
        );
        push(
            Geometry::chamfered_cuboid([depth + extra, bh, full_d], 0.008).placed(Pose::at([
                x_west - extra,
                by,
                belt_min,
            ])),
        );
        push(
            Geometry::chamfered_cuboid([depth + extra, bh, full_d], 0.008)
                .placed(Pose::at([x_east, by, belt_min])),
        );
    }

    // 2. Ground & Upper vertical oak posts on Front (`-Z`) & Back (`+Z`) elevations
    let ground_post_h = jetty_y - 0.56;
    for px in [-0.28_f64, 1.32, 3.16, 5.28, 6.40, 8.64, W + 0.14] {
        push(
            Geometry::chamfered_cuboid([0.14, ground_post_h, depth], 0.008)
                .placed(Pose::at([px, 0.56, z_front])),
        );
    }
    for px in [-0.28_f64, 1.32, 3.18, 4.96, 7.10, W + 0.14] {
        let uh = (eave_y - 0.16) - (jetty_y + 0.24);
        push(
            Geometry::chamfered_cuboid([0.14, uh, depth], 0.008).placed(Pose::at([
                px,
                jetty_y + 0.24,
                z_front,
            ])),
        );
    }
    // Back (`+Z`) posts avoiding back door (`3.60 ± 0.55`) and windows (`2.30`, `7.10..7.50`)
    for px in [-0.28_f64, 1.30, 4.45, 6.10, 8.45, W + 0.14] {
        push(
            Geometry::chamfered_cuboid([0.14, ground_post_h, depth], 0.008)
                .placed(Pose::at([px, 0.56, z_back])),
        );
        let uh = (eave_y - 0.16) - (jetty_y + 0.24);
        push(
            Geometry::chamfered_cuboid([0.14, uh, depth], 0.008).placed(Pose::at([
                px,
                jetty_y + 0.24,
                z_back,
            ])),
        );
    }

    // 3. West (`-X`) & East (`+X`) side posts (avoiding windows at `z = 5.60..5.95`)
    for pz in [-0.28_f64, 1.65, 3.55, 4.80, D + 0.14] {
        push(
            Geometry::chamfered_cuboid([depth, ground_post_h, 0.14], 0.008)
                .placed(Pose::at([x_west, 0.56, pz])),
        );
        let uh = (eave_y - 0.16) - (jetty_y + 0.24);
        push(
            Geometry::chamfered_cuboid([depth, uh, 0.14], 0.008).placed(Pose::at([
                x_west,
                jetty_y + 0.24,
                pz,
            ])),
        );
    }
    for pz in [-0.28_f64, 1.15, 3.15, 4.75, D + 0.14] {
        push(
            Geometry::chamfered_cuboid([depth, ground_post_h, 0.14], 0.008)
                .placed(Pose::at([x_east, 0.56, pz])),
        );
        let uh = (eave_y - 0.16) - (jetty_y + 0.24);
        push(
            Geometry::chamfered_cuboid([depth, uh, 0.14], 0.008).placed(Pose::at([
                x_east,
                jetty_y + 0.24,
                pz,
            ])),
        );
    }

    // 4. Angled diagonal oak wind-braces on the front & side half-timber panels!
    let add_front_brace = |x0: f64, y0: f64, dx: f64, dy: f64, z_pos: f64| -> Geometry {
        let len = (dx * dx + dy * dy).sqrt();
        let ang = dy.atan2(dx);
        Geometry::chamfered_cuboid([len, 0.11, depth * 0.92], 0.006)
            .placed(Pose::at([x0, y0, z_pos]).rotated(DQuat::from_rotation_z(ang)))
    };
    // Ground left bay & right bay braces
    push(add_front_brace(-0.10, 0.68, 1.38, 2.25, z_front));
    push(add_front_brace(5.40, 2.90, 0.98, -2.20, z_front));
    push(add_front_brace(9.72, 0.68, -0.96, 2.25, z_front));
    // Upper braces flanking the upper windows
    push(add_front_brace(-0.10, jetty_y + 0.30, 1.38, 2.25, z_front));
    push(add_front_brace(3.30, jetty_y + 2.50, 1.62, -2.20, z_front));
    push(add_front_brace(4.92, jetty_y + 2.50, -1.62, -2.20, z_front));

    // 5. Gable-end king-post & collar-beam trusses on West (`x_west`) and East (`x_east`)!
    for gx in [x_west, x_east] {
        // Vertical king post from eaves (`eave_y`) up to gable ridge (`eave_y + ROOF_RISE - 0.25`)
        push(
            Geometry::chamfered_cuboid([depth, ROOF_RISE - 0.22, 0.15], 0.008).placed(Pose::at([
                gx,
                eave_y,
                D * 0.5 - 0.075,
            ])),
        );
        // Horizontal collar tie-beam halfway up the gable triangle
        let collar_y = eave_y + ROOF_RISE * 0.44;
        let collar_span = f64::midpoint(D, 2.0 * EXT_WALL);
        push(
            Geometry::chamfered_cuboid([depth, 0.14, collar_span], 0.008).placed(Pose::at([
                gx,
                collar_y,
                D * 0.5 - collar_span * 0.5,
            ])),
        );
    }

    Part::builder("cottage:framing")
        .element(
            Element::new(
                "oak_framing",
                beams.expect("non-empty framing"),
                "timber_frame",
            )
            .uv(UvMode::Box)
            .standalone(),
        )
        .build()
}

/// Covered half-timbered entry porch on the `-Z` front elevation with dressed
/// stone steps, chamfered oak posts, pitched clay-tile hood, and warm lantern.
fn build_timber_porch() -> Result<Part, ValidationError> {
    let step1 =
        Geometry::chamfered_cuboid([2.10, 0.12, 1.24], 0.012).placed(Pose::at([-1.05, 0.0, -1.24]));
    let step2 = Geometry::chamfered_cuboid([1.82, 0.11, 0.92], 0.012)
        .placed(Pose::at([-0.91, 0.11, -0.92]));

    let post_l = Geometry::chamfered_cuboid([0.13, 2.30, 0.13], 0.010)
        .placed(Pose::at([-0.86, 0.22, -0.88]));
    let post_r =
        Geometry::chamfered_cuboid([0.13, 2.30, 0.13], 0.010).placed(Pose::at([0.73, 0.22, -0.88]));
    let lintel = Geometry::chamfered_cuboid([1.96, 0.14, 0.98], 0.010)
        .placed(Pose::at([-0.98, 2.48, -0.96]));

    let slope_l = Geometry::chamfered_cuboid([1.22, 0.09, 1.16], 0.010)
        .placed(Pose::at([-1.10, 2.60, -1.06]).rotated(DQuat::from_rotation_z(0.42)));
    let slope_r = Geometry::chamfered_cuboid([1.22, 0.09, 1.16], 0.010)
        .placed(Pose::at([0.02, 3.08, -1.06]).rotated(DQuat::from_rotation_z(-0.42)));

    let lantern =
        Geometry::chamfered_cuboid([0.16, 0.24, 0.16], 0.015).placed(Pose::at([0.62, 1.85, -0.22]));

    Part::builder("cottage:porch")
        .element(
            Element::new("steps", step1.union(step2), "stone_floor")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new(
                "posts_and_plate",
                post_l.union(post_r).union(lintel),
                "timber_frame",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .standalone(),
        )
        .element(
            Element::new("porch_roof", slope_l.union(slope_r), "roof")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("porch_lantern", lantern, "embers")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Tall stepped ashlar stone chimney stack (`9.4 m` tall) with terracotta chimney pots.
fn build_chimney_stack() -> Result<Part, ValidationError> {
    let base_shaft =
        Geometry::chamfered_cuboid([0.74, 3.60, 1.56], 0.020).placed(Pose::at([0.0, 0.0, -0.78]));
    let mid_shaft =
        Geometry::chamfered_cuboid([0.60, 3.20, 1.24], 0.018).placed(Pose::at([0.0, 3.55, -0.62]));
    let upper_flue =
        Geometry::chamfered_cuboid([0.48, 2.55, 0.96], 0.016).placed(Pose::at([0.0, 6.70, -0.48]));
    let oversailing_cap = Geometry::chamfered_cuboid([0.58, 0.14, 1.08], 0.014)
        .placed(Pose::at([-0.04, 9.22, -0.54]));

    let pot_a = Geometry::cylinder(0.11, 0.44, 12).placed(Pose::at([0.24, 9.34, -0.22]));
    let pot_b = Geometry::cylinder(0.11, 0.44, 12).placed(Pose::at([0.24, 9.34, 0.22]));

    Part::builder("cottage:chimney")
        .element(
            Element::new(
                "stack_masonry",
                base_shaft
                    .union(mid_shaft)
                    .union(upper_flue)
                    .union(oversailing_cap),
                "stone_plinth",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .standalone(),
        )
        .element(
            Element::new("chimney_pots", pot_a.union(pot_b), "roof")
                .uv(UvMode::Cylindrical {
                    axis: ashlar::Axis::Y,
                })
                .standalone(),
        )
        .build()
}
