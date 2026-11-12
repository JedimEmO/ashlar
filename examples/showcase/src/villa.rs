//! A two-storey walkable villa authored with [`Floorplan`], [`Stair`],
//! [`Railing`] and [`Roof`].
//!
//! Demonstrates Ashlar v2's architectural interior & exterior toolkit:
//! - Three ground-floor rooms (`foyer`, `living`, `kitchen`) and three
//!   upper-floor rooms (`gallery`, `master`, `study`) sharing single-solid
//!   T-junction partitions dressed via [`ashlar::FaceSlots`] and
//!   [`ashlar::ZoneId::Room`] with zero `2 cm` wall liners.
//! - Physically walkable doorway openings (`Collision::None` reveal collars
//!   with split jamb/lintel `Collision::Bounds` piers) and connected
//!   [`ashlar::Room`] + [`ashlar::Portal`] graph edges.
//! - A walkable straight oak staircase rising through an `extrude_with_holes`
//!   upper stairwell [`Cutout`], guarded by a swept 3D [`Railing`] balustrade.
//! - Swept 3D mitered baseboards, ceiling cornices, door casings and window
//!   frames, crowned by an overhanging clay-tiled hipped [`Roof`].
use ashlar::{
    Building, Collision, Cutout, DoorSpec, Element, Floorplan, Geometry, Instance, MergeGroup,
    Part, Pose, Railing, Roof, RoofStyle, RoomSpec, Stair, StoreyPlan, UvMode, ValidationError,
    WindowSpec, ZoneId,
};

/// Ground finished floor elevation above grade.
const GROUND_Y: f64 = 0.20;
/// Ground storey clear ceiling height.
const GROUND_CLEAR: f64 = 3.00;
/// Structural slab thickness.
const SLAB: f64 = 0.20;
/// Upper finished floor elevation (`GROUND_Y + GROUND_CLEAR + SLAB`).
const UPPER_Y: f64 = GROUND_Y + GROUND_CLEAR + SLAB;
/// Upper storey clear ceiling height.
const UPPER_CLEAR: f64 = 2.85;
///Exterior wall thickness.
const EXT_WALL: f64 = 0.28;
/// Interior partition wall thickness.
const PART_WALL: f64 = 0.14;

/// Build the two-storey walkable villa.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "complete two-storey villa recipe with ground & upper floorplans, stair, balustrade and hip roof"
)]
pub fn building() -> Result<Building, ValidationError> {
    let stair = Stair::straight("villa:stair", GROUND_CLEAR + SLAB, 1.05)
        .step_profile(0.25, 0.178)
        .slots("wood_floor", "trim", "metal")
        .railings(false, true)
        .zone(ZoneId::Room("foyer".into()));
    let [stair_w, stair_run] = stair.footprint();
    let stair_part = stair.build()?;

    let well_x0 = 0.35;
    let well_z0 = 1.25;
    let well_w = stair_w + 0.12;
    let well_d = stair_run + 0.30;

    let ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
        .room(RoomSpec::rect(
            "foyer",
            [0.0, 0.0],
            [4.5, 7.5],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "living",
            [4.5, 0.0],
            [6.0, 4.5],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "kitchen",
            [4.5, 4.5],
            [6.0, 3.0],
            "plaster",
            "stone_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("front-door", [2.45, 0.0]).size(1.15, 2.25))
        .door(DoorSpec::new("garden-door", [2.45, 7.5]).size(1.05, 2.15))
        .door(DoorSpec::new("door-foyer-living", [4.5, 2.25]).size(1.05, 2.15))
        .door(DoorSpec::new("door-foyer-kitchen", [4.5, 6.0]).size(0.95, 2.15))
        .door(DoorSpec::new("door-living-kitchen", [7.5, 4.5]).size(1.10, 2.15))
        .window(WindowSpec::new("win-living-front-a", [6.2, 0.0]).dimensions(1.4, 1.45, 0.80))
        .window(WindowSpec::new("win-living-front-b", [8.8, 0.0]).dimensions(1.4, 1.45, 0.80))
        .window(WindowSpec::new("win-living-east", [10.5, 2.25]).dimensions(1.5, 1.45, 0.80))
        .window(WindowSpec::new("win-kitchen-east", [10.5, 6.0]).dimensions(1.25, 1.20, 0.95))
        .window(WindowSpec::new("win-kitchen-back", [7.5, 7.5]).dimensions(1.5, 1.20, 0.95))
        .window(WindowSpec::new("win-foyer-west", [0.0, 3.75]).dimensions(1.1, 1.45, 0.85));

    let upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
        .cutout(Cutout::rect(
            "stairwell",
            [well_x0, well_z0],
            [well_w, well_d],
        ))
        .room(
            RoomSpec::rect(
                "gallery",
                [0.0, 0.0],
                [4.5, 7.5],
                "plaster",
                "wood_floor",
                "ceiling",
            )
            .with_cornice(false),
        )
        .room(RoomSpec::rect(
            "master",
            [4.5, 0.0],
            [6.0, 4.5],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .room(RoomSpec::rect(
            "study",
            [4.5, 4.5],
            [6.0, 3.0],
            "plaster",
            "wood_floor",
            "ceiling",
        ))
        .door(DoorSpec::new("door-gallery-master", [4.5, 2.25]).size(0.95, 2.10))
        .door(DoorSpec::new("door-gallery-study", [4.5, 6.0]).size(0.95, 2.10))
        .window(WindowSpec::new("win-gallery-front", [2.45, 0.0]).dimensions(1.3, 1.35, 0.85))
        .window(WindowSpec::new("win-gallery-back", [2.45, 7.5]).dimensions(1.3, 1.35, 0.85))
        .window(WindowSpec::new("win-master-front-a", [6.2, 0.0]).dimensions(1.35, 1.35, 0.85))
        .window(WindowSpec::new("win-master-front-b", [8.8, 0.0]).dimensions(1.35, 1.35, 0.85))
        .window(WindowSpec::new("win-master-east", [10.5, 2.25]).dimensions(1.4, 1.35, 0.85))
        .window(WindowSpec::new("win-study-east", [10.5, 6.0]).dimensions(1.25, 1.25, 0.90))
        .window(WindowSpec::new("win-study-back", [7.5, 7.5]).dimensions(1.4, 1.25, 0.90));

    let railing_part = Railing::new(
        "villa:well-railing",
        [
            [well_x0 - 0.04, 0.0, well_z0 + well_d + 0.04],
            [well_x0 - 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 - 0.04],
            [well_x0 + well_w + 0.04, 0.0, well_z0 + well_d - 0.35],
        ],
        0.95,
    )
    .slot("metal")
    .zone(ZoneId::Room("gallery".into()))
    .build()?;

    let roof_w = 10.5 + 2.0 * EXT_WALL;
    let roof_d = 7.5 + 2.0 * EXT_WALL;
    let roof_part = Roof::new("villa:roof", RoofStyle::Hip, [roof_w, roof_d], 2.25)
        .overhang(0.45)
        .slots("roof", "facade", "trim")
        .build()?;

    let porch_part = build_entry_porch()?;

    let builder = Floorplan::new("showcase:villa")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "library:stone-cladding")
        .material("structure", "library:formed-concrete")
        .material("plaster", "showcase:interior-plaster")
        .material("ceiling", "showcase:interior-plaster")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-metal")
        .material("sill", "showcase:trim-stone")
        .material("reveal", "library:formed-concrete")
        .material("metal", "showcase:dark-metal")
        .material("glass", "library:glass")
        .material("roof", "library:clay-roof-tiles")
        .storey(ground)
        .storey(upper)
        .into_builder()?
        .group(MergeGroup::new("roof").storey(2))
        .part(stair_part)
        .instance(
            Instance::new("stair", "villa:stair")
                .placed(Pose::at([well_x0 + 0.06, GROUND_Y, well_z0 + 0.20]))
                .group("ground"),
        )
        .part(railing_part)
        .instance(
            Instance::new("well_railing", "villa:well-railing")
                .placed(Pose::at([0.0, UPPER_Y, 0.0]))
                .group("upper"),
        )
        .part(porch_part)
        .instance(
            Instance::new("entry_porch", "villa:porch")
                .placed(Pose::at([2.45, 0.0, -EXT_WALL]))
                .group("ground"),
        )
        .part(roof_part)
        .instance(
            Instance::new("roof", "villa:roof")
                .placed(Pose::at([-EXT_WALL, UPPER_Y + UPPER_CLEAR, -EXT_WALL]))
                .group("roof"),
        );

    builder.build()
}

fn build_entry_porch() -> Result<Part, ValidationError> {
    let step1 =
        Geometry::chamfered_cuboid([2.2, 0.11, 1.15], 0.012).placed(Pose::at([-1.1, 0.0, -1.15]));
    let step2 =
        Geometry::chamfered_cuboid([1.9, 0.10, 0.85], 0.012).placed(Pose::at([-0.95, 0.10, -0.85]));
    let canopy = Geometry::chamfered_cuboid([2.35, 0.12, 1.05], 0.015)
        .placed(Pose::at([-1.175, 2.55, -1.05]));
    let col_l = Geometry::cylinder(0.085, 2.45, 16).placed(Pose::at([-0.92, 0.10, -0.85]));
    let col_r = Geometry::cylinder(0.085, 2.45, 16).placed(Pose::at([0.92, 0.10, -0.85]));

    Part::builder("villa:porch")
        .element(
            Element::new("steps", step1.union(step2), "stone_floor")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("canopy", canopy, "sill")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("columns", col_l.union(col_r), "facade")
                .uv(UvMode::Cylindrical {
                    axis: ashlar::Axis::Y,
                })
                .collision(Collision::Bounds)
                .standalone(),
        )
        .build()
}
