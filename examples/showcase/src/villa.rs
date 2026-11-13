//! A two-storey walkable Mediterranean villa authored with [`Floorplan`],
//! [`Stair`] and [`Railing`], dressed outside with swept stone mouldings, a
//! Tuscan portico and a hand-built hipped pantile roof.
//!
//! The interior is the [`Floorplan`]'s: three ground-floor rooms (`foyer`,
//! `living`, `kitchen`) and three upper rooms (`gallery`, `master`, `study`),
//! walkable doorways, room and portal graph, a straight oak stair rising
//! through an upper stairwell [`Cutout`], and a swept balustrade round the
//! well.
//!
//! The exterior is built on top of the plan's walls, in real sizes:
//! - lime-rendered walls on a 0.58 m coursed-stone plinth, with long-and-short
//!   quoins at every corner and a moulded string course at the first floor;
//! - every window in a moulded stone architrave on a projecting sill, under a
//!   cornice hood, with a painted casement frame, two sashes, glazing bars and
//!   glass set 0.135 m back in the reveal, and louvred shutters folded back
//!   against the wall;
//! - board doors standing open into the foyer, in stone architraves;
//! - a Tuscan portico at the front door: two columns (square plinth, torus,
//!   shaft with entasis, astragal, echinus, abacus) and wall pilasters carrying
//!   an architrave, frieze and cornice, under a low pediment with raking
//!   cornices and its own pantile roof;
//! - a moulded eaves cornice under a 25-degree hipped pantile roof with a
//!   0.48 m overhang, boarded soffit and fascia, ridge and hip tiles, and a
//!   rendered chimney with a stone band and a tiled cap on stone piers.
use std::f64::consts::{FRAC_PI_2, PI};

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Binding, Building, CapBevel, Collision, Cutout, DoorSpec, Element, FaceSlots, Floorplan,
    Geometry, Instance, MergeGroup, ParamValue, Part, PartBuilder, Pose, Profile2D, Railing,
    RoomSpec, Spine3D, Stair, StoreyPlan, UvMode, UvTransform, ValidationError, WindowSpec, ZoneId,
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
/// Exterior wall thickness.
const EXT_WALL: f64 = 0.28;
/// Interior partition wall thickness.
const PART_WALL: f64 = 0.14;

/// The plan's room-line extent: rooms cover `0..W` by `0..D`.
const W: f64 = 10.5;
const D: f64 = 7.5;
/// Outer wall faces.
const X0: f64 = -EXT_WALL;
const X1: f64 = W + EXT_WALL;
const Z0: f64 = -EXT_WALL;
const Z1: f64 = D + EXT_WALL;

/// Top of the upper walls, where the roof sits.
const WALL_TOP: f64 = UPPER_Y + UPPER_CLEAR;
/// Plinth: grade to 0.58 m, 70 mm proud of the render.
const PLINTH_TOP: f64 = 0.58;
/// The string course sits on the ground walls' top and covers the upper
/// slab's edge, 0.23 m tall.
const STRING_BOTTOM: f64 = GROUND_Y + GROUND_CLEAR;
const STRING_HEIGHT: f64 = 0.23;
/// Eaves cornice: 0.36 m tall, 0.30 m projection.
const CORNICE_BOTTOM: f64 = WALL_TOP - 0.32;
const CORNICE_TOP: f64 = WALL_TOP + 0.04;
const CORNICE_PROJECTION: f64 = 0.30;
/// Roof: 25 degree pitch, 0.48 m overhang from the wall face, 0.12 m thick.
const ROOF_SLOPE: f64 = 0.466_307_658_154_998_6; // tan(25 deg)
const ROOF_OVERHANG: f64 = 0.48;
const ROOF_THICKNESS: f64 = 0.12;

/// Windows: 1.0 m wide; ground 1.55 m tall on a 0.80 m sill, upper 1.35 m.
const WINDOW_WIDTH: f64 = 1.0;
const GROUND_WINDOW_HEIGHT: f64 = 1.55;
const UPPER_WINDOW_HEIGHT: f64 = 1.35;
const WINDOW_SILL: f64 = 0.80;
/// Width of the stone architrave round every opening.
const ARCHITRAVE: f64 = 0.16;

/// Front door (in the portico) and garden door: width and height.
const FRONT_DOOR: [f64; 2] = [1.15, 2.25];
const GARDEN_DOOR: [f64; 2] = [1.05, 2.15];
/// Every exterior door is centred on this x, front and back.
const DOOR_X: f64 = 2.45;
/// A door's architrave stands 2 cm down in the platform or step under it,
/// off the floor line the plan's own door casing ends on.
const DOOR_ARCHITRAVE_FOOT: f64 = -0.02;

/// Portico columns: centres and height (plinth to abacus).
const COLUMN_X: [f64; 2] = [0.95, 3.95];
const COLUMN_Z: f64 = -2.30;
const COLUMN_HEIGHT: f64 = 2.55;
/// Pediment pitch (15 degrees): a pediment is lower than a roof.
const PEDIMENT_SLOPE: f64 = 0.27;

/// Which exterior wall an opening is on.
#[derive(Clone, Copy)]
enum Side {
    Front,
    Back,
    East,
    West,
}

impl Side {
    /// The opening's position on the plan's room line, for a [`WindowSpec`].
    fn plan_at(self, along: f64) -> [f64; 2] {
        match self {
            Self::Front => [along, 0.0],
            Self::Back => [along, D],
            Self::East => [W, along],
            Self::West => [0.0, along],
        }
    }

    /// A frame on the wall's outer face: X along the wall, Y up, -Z outward
    /// and +Z into the wall, the showcase's convention for a bay.
    fn face_pose(self, along: f64, y: f64) -> Pose {
        match self {
            Self::Front => Pose::at([along, y, Z0]),
            Self::Back => Pose::at([along, y, Z1]).rotated(DQuat::from_rotation_y(PI)),
            Self::East => Pose::at([X1, y, along]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)),
            Self::West => Pose::at([X0, y, along]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
        }
    }
}

/// `(id, wall, position along it, upper storey)`.
const WINDOWS: [(&str, Side, f64, bool); 13] = [
    ("win-living-front-a", Side::Front, 6.2, false),
    ("win-living-front-b", Side::Front, 8.8, false),
    ("win-living-east", Side::East, 2.25, false),
    ("win-kitchen-east", Side::East, 6.0, false),
    ("win-kitchen-back", Side::Back, 7.5, false),
    ("win-foyer-west", Side::West, 3.75, false),
    ("win-gallery-front", Side::Front, DOOR_X, true),
    ("win-gallery-back", Side::Back, DOOR_X, true),
    ("win-master-front-a", Side::Front, 6.2, true),
    ("win-master-front-b", Side::Front, 8.8, true),
    ("win-master-east", Side::East, 2.25, true),
    ("win-study-east", Side::East, 6.0, true),
    ("win-study-back", Side::Back, 7.5, true),
];

/// A blind window on the upper west wall, over the foyer's window, where the
/// stair runs inside: `(wall, position along it)`.
const BLIND_WINDOW: (Side, f64) = (Side::West, 3.75);

/// Build the two-storey walkable villa.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "complete two-storey villa recipe: floorplans, stair, balustrade and the dressed exterior"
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

    let mut ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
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
        .door(DoorSpec::new("front-door", [DOOR_X, 0.0]).size(FRONT_DOOR[0], FRONT_DOOR[1]))
        .door(DoorSpec::new("garden-door", [DOOR_X, D]).size(GARDEN_DOOR[0], GARDEN_DOOR[1]))
        .door(DoorSpec::new("door-foyer-living", [4.5, 2.25]).size(1.05, 2.15))
        .door(DoorSpec::new("door-foyer-kitchen", [4.5, 6.0]).size(0.95, 2.15))
        .door(DoorSpec::new("door-living-kitchen", [7.5, 4.5]).size(1.10, 2.15));

    let mut upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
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
        .door(DoorSpec::new("door-gallery-study", [4.5, 6.0]).size(0.95, 2.10));

    // The plan cuts each opening and publishes its portal; the window itself
    // (architrave, sill, frame, sashes, glass and shutters) is the villa's own
    // part, placed on the wall face.
    for (id, side, along, is_upper) in WINDOWS {
        let height = if is_upper {
            UPPER_WINDOW_HEIGHT
        } else {
            GROUND_WINDOW_HEIGHT
        };
        let spec = WindowSpec::new(id, side.plan_at(along))
            .dimensions(WINDOW_WIDTH, height, WINDOW_SILL)
            .with_glazing(false);
        if is_upper {
            upper = upper.window(spec);
        } else {
            ground = ground.window(spec);
        }
    }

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

    let stone =
        Binding::new("library:ashlar-blocks").param("color", ParamValue::Color([0.30, 0.27, 0.21]));
    // The dressings are the plinth's stone, worked: tooled faces with no
    // joints of their own, since every joint in a quoin or a moulding is
    // geometry.
    let dressing =
        Binding::new("library:dressed-stone").param("color", ParamValue::Color([0.31, 0.27, 0.20]));
    // The string course, cornice and entablature are long runs of stones,
    // so the same stone draws the joints between them.
    let dressing_course = dressing.clone().param("perpends", ParamValue::Float(1.0));
    // Paint on joinery: little worn, so the film's chips do not flash bare
    // metal in the sun.
    let joinery = Binding::new("library:painted-metal")
        .param("color", ParamValue::Color([0.62, 0.60, 0.54]))
        .param("wear", ParamValue::Float(0.10));
    // Painted timber shutters: the metal paint's specular flared white off
    // the slats seen from the ground in sun; the boards' paint is matt.
    let shutter = Binding::new("library:painted-boards")
        .param("color", ParamValue::Color([0.03, 0.08, 0.05]))
        .param("age", ParamValue::Float(0.15));
    // Painted board doors in the shutters' green; the boards run up the leaf
    // (see `door_leaves`).
    let door = Binding::new("library:painted-boards")
        .param("color", ParamValue::Color([0.035, 0.07, 0.045]))
        .param("age", ParamValue::Float(0.15));
    // Copper gone brown.
    let gutter = Binding::new("library:painted-metal")
        .param("color", ParamValue::Color([0.11, 0.06, 0.035]))
        .param("wear", ParamValue::Float(0.5));

    let mut builder = Floorplan::new("showcase:villa")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "showcase:lime-wash")
        .material("reveal", "showcase:lime-wash")
        .material("structure", "library:formed-concrete")
        .material("plaster", "showcase:interior-plaster")
        .material("ceiling", "showcase:interior-plaster")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-metal")
        .material("metal", "showcase:dark-metal")
        .material("glass", "showcase:cottage-glass")
        .material("roof", "library:pantiles")
        .material("eaves", "showcase:dark-oak")
        .storey(ground)
        .storey(upper)
        .into_builder()?
        .binding("stone", stone)
        .binding("dressing", dressing)
        .binding("dressing_course", dressing_course)
        .binding("joinery", joinery)
        .binding("shutter", shutter)
        .binding("door", door)
        .binding("gutter", gutter)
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
        .part(ground_dressings()?)
        .instance(Instance::new("dressings_ground", "villa:dressings-ground").group("ground"))
        .part(upper_dressings()?)
        .instance(Instance::new("dressings_upper", "villa:dressings-upper").group("upper"))
        .part(window_part("villa:window-ground", GROUND_WINDOW_HEIGHT)?)
        .part(window_part("villa:window-upper", UPPER_WINDOW_HEIGHT)?)
        .part(blind_window_part(
            "villa:window-blind",
            UPPER_WINDOW_HEIGHT,
        )?)
        .instance(
            Instance::new("blind_gallery_west", "villa:window-blind")
                .placed(
                    BLIND_WINDOW
                        .0
                        .face_pose(BLIND_WINDOW.1, UPPER_Y + WINDOW_SILL),
                )
                .group("upper"),
        )
        .part(front_door_part()?)
        .instance(
            Instance::new("front_door", "villa:front-door")
                .placed(Side::Front.face_pose(DOOR_X, GROUND_Y))
                .group("ground"),
        )
        .part(garden_door_part()?)
        .instance(
            Instance::new("garden_door", "villa:garden-door")
                .placed(Side::Back.face_pose(DOOR_X, GROUND_Y))
                .group("ground"),
        )
        .part(column_part()?)
        .part(portico_part()?)
        .instance(Instance::new("portico", "villa:portico").group("ground"))
        .part(roof_part()?)
        .instance(Instance::new("roof", "villa:roof").group("roof"))
        .part(chimney_part()?)
        .instance(Instance::new("chimney", "villa:chimney").group("roof"));

    for (index, x) in COLUMN_X.into_iter().enumerate() {
        builder = builder.instance(
            Instance::new(format!("column_{index}"), "villa:column")
                .placed(Pose::at([x, GROUND_Y, COLUMN_Z]))
                .group("ground"),
        );
    }
    for (id, side, along, is_upper) in WINDOWS {
        let (part, elevation, group) = if is_upper {
            ("villa:window-upper", UPPER_Y, "upper")
        } else {
            ("villa:window-ground", GROUND_Y, "ground")
        };
        builder = builder.instance(
            Instance::new(id.replace('-', "_"), part)
                .placed(side.face_pose(along, elevation + WINDOW_SILL))
                .group(group),
        );
    }

    builder.build()
}

/// Points along a circular arc about `centre`, from `from` to `to` degrees
/// (0 along +X, counter-clockwise), the first point left out so arcs and
/// straight runs chain without repeating a vertex.
fn arc(centre: [f64; 2], radius: f64, from: f64, to: f64, steps: u32) -> Vec<[f64; 2]> {
    (1..=steps)
        .map(|i| {
            let t = (from + (to - from) * f64::from(i) / f64::from(steps)).to_radians();
            [centre[0] + radius * t.cos(), centre[1] + radius * t.sin()]
        })
        .collect()
}

/// One kernel union over two or more solids, or the solid itself.
fn fuse(mut solids: Vec<Geometry>) -> Geometry {
    if solids.len() == 1 {
        solids.remove(0)
    } else {
        Geometry::union_all(solids)
    }
}

/// The convex hull of building-space points.
fn hull(points: impl IntoIterator<Item = DVec3>) -> Geometry {
    Geometry::hull(points.into_iter().map(|p| p.to_array()))
}

/// A dressed stone element with box UVs, so the tooling is metre-true on
/// every face.
fn dressed(id: &str, geometry: Geometry) -> Element {
    Element::new(id, geometry, "dressing").uv(UvMode::Box)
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
    Element::new(id, geometry, "dressing_course")
        .uv(UvMode::Intrinsic)
        .uv_transform(UvTransform::default().scaled([1.0, perimeter]))
}

/// `geometry` clipped to the box from `low` to `high`, which must contain it.
///
/// A sweep's bounds are its path's box grown by its profile's reach for the
/// mitres, so a coarse level judges a 1.3 m window surround as 1.8 m and
/// keeps it after the window it frames has gone. An intersection's bounds
/// are its operands' overlap, so the clipped surround is judged by its real
/// size; the shape is unchanged.
fn clipped(geometry: Geometry, low: [f64; 3], high: [f64; 3]) -> Geometry {
    let size = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
    geometry.intersect(Geometry::cuboid(size).placed(Pose::at(low)))
}

/// The perimeter ring on the outer wall faces, ordered so a sweep's profile
/// `+X` points out of the wall and `+Y` up.
fn perimeter(y: f64) -> [[f64; 3]; 4] {
    [[X1, y, Z0], [X0, y, Z0], [X0, y, Z1], [X1, y, Z1]]
}

// ---------------------------------------------------------------------------
// Plinth, quoins and string course
// ---------------------------------------------------------------------------

/// Plinth section, outward `+X`: 70 mm proud, with a weathered top.
const PLINTH_PROFILE: [[f64; 2]; 6] = [
    [-0.06, -0.05],
    [0.07, -0.05],
    [0.07, 0.50],
    [0.05, 0.545],
    [0.02, PLINTH_TOP],
    [-0.06, PLINTH_TOP],
];

/// Quoins of one storey at all four corners, `courses` courses from `bottom`
/// to `top`, alternately 0.45 m and 0.28 m along each face, 25 mm proud.
fn quoins(bottom: f64, top: f64, courses: u32) -> Vec<Element> {
    let course = (top - bottom) / f64::from(courses);
    let (proud, embed) = (0.025, 0.06);
    let (long, short) = (0.45, 0.28);
    let corners = [
        ("sw", X0, Z0, -1.0, -1.0),
        ("se", X1, Z0, 1.0, -1.0),
        ("nw", X0, Z1, -1.0, 1.0),
        ("ne", X1, Z1, 1.0, 1.0),
    ];
    corners
        .into_iter()
        .map(|(name, cx, cz, sx, sz)| {
            // `u` runs in from the corner along the X face, `w` along the Z
            // face; negative is out of the wall.
            let at = |u: f64, w: f64| [cx - sx * u, cz - sz * w];
            let block = |along_x: f64, along_z: f64| {
                Geometry::extrude(
                    [
                        at(-proud, -proud),
                        at(along_x, -proud),
                        at(along_x, embed),
                        at(embed, embed),
                        at(embed, along_z),
                        at(-proud, along_z),
                    ],
                    course,
                )
                .with_cap_bevel(CapBevel::chamfer(0.012))
            };
            let pair =
                block(long, short).union(block(short, long).placed(Pose::at([0.0, course, 0.0])));
            let column = pair
                .arrayed(courses / 2, Pose::at([0.0, 2.0 * course, 0.0]))
                .placed(Pose::at([0.0, bottom, 0.0]));
            dressed(&format!("quoins_{name}"), column)
        })
        .collect()
}

/// The ground storey's stonework: the plinth, broken at the two doors'
/// architraves, and the ground-floor quoins.
fn ground_dressings() -> Result<Part, ValidationError> {
    let front = [
        DOOR_X - FRONT_DOOR[0] * 0.5 - ARCHITRAVE,
        DOOR_X + FRONT_DOOR[0] * 0.5 + ARCHITRAVE,
    ];
    let back = [
        DOOR_X - GARDEN_DOOR[0] * 0.5 - ARCHITRAVE,
        DOOR_X + GARDEN_DOOR[0] * 0.5 + ARCHITRAVE,
    ];
    // Each run is ordered so the profile's +X faces out of the wall.
    let east_run = Geometry::sweep(
        PLINTH_PROFILE,
        [
            [back[1], 0.0, Z1],
            [X1, 0.0, Z1],
            [X1, 0.0, Z0],
            [front[1], 0.0, Z0],
        ],
    );
    let west_run = Geometry::sweep(
        PLINTH_PROFILE,
        [
            [front[0], 0.0, Z0],
            [X0, 0.0, Z0],
            [X0, 0.0, Z1],
            [back[0], 0.0, Z1],
        ],
    );
    let mut part = Part::builder("villa:dressings-ground").element(
        // The plinth is coursed: the ashlar's own joints are its courses.
        Element::new("plinth", east_run.union(west_run), "stone").uv(UvMode::Box),
    );
    for element in quoins(PLINTH_TOP, STRING_BOTTOM, 8) {
        part = part.element(element);
    }
    part.build()
}

/// The upper storey's stonework: the string course over the first-floor slab
/// edge, the upper quoins, and the eaves cornice.
///
/// These are in the upper group, with the upper walls, so a merged build
/// unions them: the faces of the render they cover go, rather than staying
/// as hidden faces whose vertices bake no sky and darken the open render
/// round them. For the same reason the course stands on the ground walls'
/// top, where the ground group ends, and runs 3 cm above the upper floor
/// line, where the plan's wall segments meet.
fn upper_dressings() -> Result<Part, ValidationError> {
    let string_profile = [
        [-0.05, 0.0],
        [0.03, 0.0],
        [0.05, 0.02],
        [0.05, 0.15],
        [0.065, 0.165],
        [0.075, 0.19],
        [0.075, STRING_HEIGHT],
        [-0.05, STRING_HEIGHT],
    ];
    let string_course = Geometry::sweep_closed(string_profile, perimeter(STRING_BOTTOM));
    let mut part = Part::builder("villa:dressings-upper")
        .element(course("string_course", string_course, &string_profile))
        .element(course(
            "cornice",
            Geometry::sweep_closed(cornice_profile(), perimeter(WALL_TOP)),
            &cornice_profile(),
        ));
    for element in quoins(STRING_BOTTOM + STRING_HEIGHT, CORNICE_BOTTOM, 8) {
        part = part.element(element);
    }
    part.build()
}

// ---------------------------------------------------------------------------
// Openings
// ---------------------------------------------------------------------------

/// The architrave round an opening `width` wide and `height` tall, standing on
/// `bottom`: a sweep up one jamb, over the head and down the other. Its
/// profile's `+X` points into the opening and `+Y` into the wall.
fn architrave(width: f64, height: f64, bottom: f64) -> Geometry {
    let (x0, x1) = (-width * 0.5, width * 0.5);
    let profile = [
        [0.015, 0.03],
        [0.015, -0.03],
        [0.0, -0.04],
        [-0.07, -0.04],
        [-0.075, -0.05],
        [-0.13, -0.05],
        [-0.145, -0.04],
        [-ARCHITRAVE, -0.02],
        [-ARCHITRAVE, 0.03],
    ];
    let reach = ARCHITRAVE + 0.004;
    clipped(
        Geometry::sweep(
            profile,
            [
                [x0, bottom, 0.0],
                [x0, height, 0.0],
                [x1, height, 0.0],
                [x1, bottom, 0.0],
            ],
        ),
        [x0 - reach, bottom - 0.004, -0.054],
        [x1 + reach, height + reach, 0.034],
    )
}

/// A cornice hood over an opening, its underside at `y`: `+X` of the profile
/// runs into the wall.
fn hood(width: f64, y: f64) -> Geometry {
    let length = width + 2.0 * ARCHITRAVE + 0.16;
    let profile = [
        [0.03, 0.0],
        [-0.075, 0.0],
        [-0.075, 0.025],
        [-0.10, 0.04],
        [-0.135, 0.05],
        [-0.135, 0.085],
        [-0.15, 0.095],
        [-0.16, 0.125],
        [0.03, 0.125],
    ];
    Geometry::sweep(profile, [[-length * 0.5, y, 0.0], [length * 0.5, y, 0.0]])
}

/// One window, on its wall face, the opening `WINDOW_WIDTH` by `height` with
/// its sill at the part origin. The wall runs from `z = 0` to `EXT_WALL`.
#[allow(
    clippy::too_many_lines,
    reason = "one window assembly: architrave, hood, sill, frame, sashes, bars, glass, shutters"
)]
fn window_part(id: &str, height: f64) -> Result<Part, ValidationError> {
    let w = WINDOW_WIDTH;
    let half = w * 0.5;

    // Casement frame, 60 x 70 mm, 0.10 m back from the face; two sashes,
    // 50 x 50 mm, meeting in the middle.
    let frame_z = 0.135;
    let ring = |x0: f64, y0: f64, x1: f64, y1: f64| {
        [
            [x0, y0, frame_z],
            [x1, y0, frame_z],
            [x1, y1, frame_z],
            [x0, y1, frame_z],
        ]
    };
    let section = |depth: f64, width: f64| {
        [
            [-depth, -width],
            [depth, -width],
            [depth, width],
            [-depth, width],
        ]
    };
    let (fx0, fx1, fy0, fy1) = (-half + 0.028, half - 0.028, 0.06, height - 0.028);
    let (sy0, sy1) = (fy0 + 0.055, fy1 - 0.055);
    let frame = Geometry::sweep_closed(section(0.035, 0.03), ring(fx0, fy0, fx1, fy1));
    let sash_left =
        Geometry::sweep_closed(section(0.025, 0.025), ring(fx0 + 0.055, sy0, -0.025, sy1));
    let sash_right =
        Geometry::sweep_closed(section(0.025, 0.025), ring(0.025, sy0, fx1 - 0.055, sy1));

    // Two glazing bars per sash, three panes a leaf.
    let mut bars = Vec::new();
    for (x0, x1) in [(fx0 + 0.055, -0.025), (0.025, fx1 - 0.055)] {
        for third in [1.0, 2.0] {
            let y = sy0 + (sy1 - sy0) * third / 3.0;
            bars.push(Geometry::cuboid([x1 - x0, 0.022, 0.03]).placed(Pose::at([
                x0,
                y - 0.011,
                0.12,
            ])));
        }
    }
    let glass = Geometry::cuboid([w - 0.10, height - 0.13, 0.008]).placed(Pose::at([
        -half + 0.05,
        0.08,
        frame_z - 0.004,
    ]));

    // Louvred shutters folded back against the wall beside the architrave.
    let leaf = half + 0.02;
    let mut leaves = Vec::new();
    let mut louvres = Vec::new();
    for sign in [-1.0, 1.0] {
        let inner = sign * (half + ARCHITRAVE + 0.012);
        let outer = sign * (half + ARCHITRAVE + 0.012 + leaf);
        shutter_leaf(
            [inner.min(outer), inner.max(outer)],
            [0.02, height],
            &mut leaves,
            &mut louvres,
        );
    }

    let mut part = window_stone(Part::builder(id), height)
        .element(
            Element::new("frame", fuse(vec![frame, sash_left, sash_right]), "joinery")
                .uv(UvMode::Box),
        )
        .element(Element::new("bars", fuse(bars), "joinery").uv(UvMode::Box))
        .element(
            Element::new("glass", glass, "glass")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(Element::new("shutters", fuse(leaves), "shutter").uv(UvMode::Box));
    // One element per half leaf, so a coarse level judges each run of slats
    // by its own 0.21 m width; see `shutter_leaf`.
    for (index, slats) in louvres.into_iter().enumerate() {
        part = part
            .element(Element::new(format!("louvres_{index}"), slats, "shutter").uv(UvMode::Box));
    }
    part.build()
}

/// A blind window, the Italian *finestra finta*: the stone dressing of an
/// upper window, `WINDOW_WIDTH` by `height`, on a wall with no opening behind
/// it, its two louvred leaves closed across where the glass would be. It
/// keeps a long blank elevation in the rhythm of the others.
fn blind_window_part(id: &str, height: f64) -> Result<Part, ValidationError> {
    // Each leaf stops 2 mm short of the middle and of the architrave's
    // 15 mm return into the opening, and stands clear of the sill.
    let edge = WINDOW_WIDTH * 0.5 - 0.017;
    let mut leaves = Vec::new();
    let mut louvres = Vec::new();
    for [x0, x1] in [[-edge, -0.002], [0.002, edge]] {
        shutter_leaf([x0, x1], [0.035, height - 0.02], &mut leaves, &mut louvres);
    }
    let mut part = window_stone(Part::builder(id), height)
        .element(Element::new("shutters", fuse(leaves), "shutter").uv(UvMode::Box));
    for (index, slats) in louvres.into_iter().enumerate() {
        part = part
            .element(Element::new(format!("louvres_{index}"), slats, "shutter").uv(UvMode::Box));
    }
    part.build()
}

/// The stone dressing of a window `WINDOW_WIDTH` wide and `height` tall, its
/// sill at the part origin: the architrave, the cornice hood over it, and a
/// stone sill 95 mm proud, its top weathered outward, running 0.17 m into
/// the reveal to the frame and 0.05 m past the architrave each side.
fn window_stone(part: PartBuilder, height: f64) -> PartBuilder {
    let w = WINDOW_WIDTH;
    let sill_profile = [
        [0.17, 0.03],
        [0.10, 0.03],
        [-0.085, 0.012],
        [-0.095, 0.0],
        [-0.095, -0.06],
        [-0.08, -0.075],
        [0.17, -0.075],
    ];
    let sill_length = w + 2.0 * (ARCHITRAVE + 0.05);
    let sill = Geometry::sweep(
        sill_profile,
        [
            [-sill_length * 0.5, 0.0, 0.0],
            [sill_length * 0.5, 0.0, 0.0],
        ],
    );
    part.element(dressed("surround", architrave(w, height, 0.01)))
        .element(dressed("hood", hood(w, height + ARCHITRAVE)))
        .element(dressed("sill", sill))
}

/// One louvred shutter leaf from `x0` to `x1` and `y0` to `y1`, 35 mm thick
/// and standing 10 mm off the wall: a frame, a mid rail and a backing board
/// pushed to `leaves`, and its slats, in two runs across the leaf, to
/// `louvres`.
fn shutter_leaf(
    [x0, x1]: [f64; 2],
    [ly0, ly1]: [f64; 2],
    leaves: &mut Vec<Geometry>,
    louvres: &mut Vec<Geometry>,
) {
    let leaf_z = -0.0275;
    let leaf_ring = [
        [x0 + 0.03, ly0 + 0.03, leaf_z],
        [x1 - 0.03, ly0 + 0.03, leaf_z],
        [x1 - 0.03, ly1 - 0.03, leaf_z],
        [x0 + 0.03, ly1 - 0.03, leaf_z],
    ];
    let section = [
        [-0.0175, -0.03],
        [0.0175, -0.03],
        [0.0175, 0.03],
        [-0.0175, 0.03],
    ];
    leaves.push(Geometry::sweep_closed(section, leaf_ring));
    let mid = f64::midpoint(ly0, ly1);
    leaves.push(
        Geometry::cuboid([x1 - x0 - 0.08, 0.07, 0.031]).placed(Pose::at([
            x0 + 0.04,
            mid - 0.035,
            -0.043,
        ])),
    );
    // A board behind the slats, inside the frame, so a level that drops the
    // slats still draws a solid green leaf. Its back stands 2.5 mm behind the
    // slats' and its face is buried in them.
    leaves.push(
        Geometry::cuboid([x1 - x0 - 0.08, ly1 - ly0 - 0.08, 0.009]).placed(Pose::at([
            x0 + 0.04,
            ly0 + 0.04,
            -0.0205,
        ])),
    );
    // A sawtooth section across the leaf reads as slats at 55 mm.
    let (q0, q1) = (ly0 + 0.055, ly1 - 0.055);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a slat count of a metre or two at 55 mm"
    )]
    let slats = ((q1 - q0) / 0.055).floor() as u32;
    let pitch = (q1 - q0) / f64::from(slats);
    // The sawtooth is drawn as `[-height, depth]` and extruded along Y, then
    // turned a quarter about Z so the extrusion runs across the leaf (+Y to
    // +X) and the drawing stands up (-X to +Y). An extrusion's bounds are
    // tight, so a coarse level judges it by its width across the leaf. Each
    // leaf's slats are two runs of about 0.2 m, lapping 8 mm at the middle,
    // so level 1 (35 cm) drops them and keeps the backing board; one 0.42 m
    // run would survive to 250 m.
    let mut saw = vec![[-q1, -0.014], [-q0, -0.014]];
    for k in 0..slats {
        let base = q0 + f64::from(k) * pitch;
        saw.push([-(base + 0.008), -0.041]);
        saw.push([-(base + pitch), -0.024]);
    }
    let run = (x1 - x0 - 0.10) * 0.5;
    for start in [x0 + 0.05, x0 + 0.05 + run - 0.004] {
        louvres.push(
            Geometry::extrude(saw.clone(), run + 0.004)
                .placed(Pose::at([start, 0.0, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2))),
        );
    }
}

/// A door frame in the inner half of the reveal and a pair of panelled
/// leaves standing open into the room, 50 mm thick, each with a short lower
/// and a tall upper raised panel on both faces. The leaves stand along the
/// jambs, clear of the doorway, and carry no collision.
fn door_joinery(width: f64, height: f64) -> (Geometry, Geometry) {
    let (x0, x1) = (-width * 0.5, width * 0.5);
    // Profile `+X` into the opening, `+Y` into the wall (see `architrave`).
    let frame = clipped(
        Geometry::sweep(
            [[-0.02, -0.05], [0.07, -0.05], [0.07, 0.04], [-0.02, 0.04]],
            [
                [x0, 0.0, 0.23],
                [x0, height, 0.23],
                [x1, height, 0.23],
                [x1, 0.0, 0.23],
            ],
        ),
        [x0 - 0.024, -0.004, 0.176],
        [x1 + 0.024, height + 0.024, 0.274],
    );
    let (leaf_w, leaf_h, thick) = (width * 0.5 - 0.07, height - 0.07, 0.05);
    // One leaf in its own frame: width along X, height along Y, thickness
    // centred on Z, panels on both faces.
    let mut leaf = vec![
        Geometry::chamfered_cuboid([leaf_w, leaf_h, thick], 0.006).placed(Pose::at([
            0.0,
            0.0,
            -thick * 0.5,
        ])),
    ];
    let border = 0.09;
    let lower = 0.62;
    for (y0, y1) in [
        (0.16, 0.16 + lower),
        (0.16 + lower + border, leaf_h - border),
    ] {
        for z in [thick * 0.5 - 0.004, -thick * 0.5 - 0.012] {
            leaf.push(
                Geometry::chamfered_cuboid([leaf_w - 2.0 * border, y1 - y0, 0.016], 0.006)
                    .placed(Pose::at([border, y0, z])),
            );
        }
    }
    let leaf = fuse(leaf);
    // A quarter turn about Y lays the leaf's width along +Z, into the room;
    // the leaf is the same on both faces, so one turn serves both jambs.
    let leaves = fuse(
        [x0 + 0.095, x1 - 0.095]
            .into_iter()
            .map(|x| {
                leaf.clone()
                    .placed(Pose::at([x, 0.0, 0.23]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)))
            })
            .collect(),
    );
    (frame, leaves)
}

/// A door frame, its boards running up the jambs.
fn door_frame(frame: Geometry) -> Element {
    Element::new("door_frame", frame, "door")
        .uv(UvMode::Box)
        .uv_transform(UvTransform::default().rotated(90.0))
}

/// Open door leaves: boards running up the leaf, and in the foyer, which
/// both exterior doors open into, so hiding the exterior keeps them.
fn door_leaves(leaves: Geometry) -> Element {
    Element::new("leaves", leaves, "door")
        .uv(UvMode::Box)
        .uv_transform(UvTransform::default().rotated(90.0))
        .in_room("foyer")
}

/// The front door's architrave, inside the portico, and its open leaves.
fn front_door_part() -> Result<Part, ValidationError> {
    let [w, h] = FRONT_DOOR;
    let (frame, leaves) = door_joinery(w, h);
    Part::builder("villa:front-door")
        .element(dressed(
            "architrave",
            architrave(w, h, DOOR_ARCHITRAVE_FOOT),
        ))
        .element(door_frame(frame))
        .element(door_leaves(leaves))
        .build()
}

/// A stone step or platform with paving on its tread, its own box collider
/// so each step is stood on at its own height.
fn stone_step(id: &str, geometry: Geometry) -> Element {
    Element::new(id, geometry, "dressing")
        .face_slots(FaceSlots::new().top("stone_floor"))
        .uv(UvMode::Box)
        .collision(Collision::Bounds)
}

/// The garden door: architrave, a cornice hood on two consoles, and two
/// steps down to grade.
fn garden_door_part() -> Result<Part, ValidationError> {
    let [w, h] = GARDEN_DOOR;
    let hood_y = h + ARCHITRAVE;
    let console_profile = [
        [0.02, 0.0],
        [-0.12, 0.0],
        [-0.12, -0.04],
        [-0.09, -0.07],
        [-0.06, -0.14],
        [-0.03, -0.22],
        [-0.01, -0.30],
        [0.02, -0.30],
    ];
    let consoles = fuse(
        [-1.0, 1.0]
            .into_iter()
            .map(|sign: f64| {
                let x = sign * (w * 0.5 + ARCHITRAVE + 0.06);
                clipped(
                    Geometry::sweep(
                        console_profile,
                        [[x - 0.05, hood_y, 0.0], [x + 0.05, hood_y, 0.0]],
                    ),
                    [x - 0.054, hood_y - 0.304, -0.124],
                    [x + 0.054, hood_y + 0.004, 0.024],
                )
            })
            .collect(),
    );
    // Each step from `bottom` to `top`; the lower one's foot is set 2 cm
    // lower, so the two bottoms, both below grade, share no plane.
    let step = |top: f64, z0: f64, z1: f64, half: f64, bottom: f64| {
        Geometry::chamfered_cuboid([2.0 * half, top - bottom, z1 - z0], 0.012)
            .placed(Pose::at([-half, bottom, z0]))
    };
    let (frame, leaves) = door_joinery(w, h);
    Part::builder("villa:garden-door")
        .element(dressed(
            "architrave",
            architrave(w, h, DOOR_ARCHITRAVE_FOOT),
        ))
        .element(door_frame(frame))
        .element(door_leaves(leaves))
        .element(dressed("hood", hood(w + 0.24, hood_y)))
        .element(dressed("consoles", consoles))
        .element(stone_step("step_upper", step(0.0, -0.32, 0.0, 0.80, -0.25)))
        .element(stone_step(
            "step_lower",
            step(-0.10, -0.64, -0.30, 0.90, -0.27),
        ))
        .build()
}

// ---------------------------------------------------------------------------
// Portico
// ---------------------------------------------------------------------------

/// A Tuscan column 2.55 m tall, 0.33 m across at the foot of the shaft: a
/// square plinth, a torus, a shaft swelling a little above its foot and
/// narrowing to 0.28 m (entasis), an astragal, a neck, an echinus and a square
/// abacus. Its axis is the part's Y axis.
fn column_part() -> Result<Part, ValidationError> {
    let top = COLUMN_HEIGHT;
    let mut profile = vec![[0.0, 0.09], [0.175, 0.09]];
    // Torus, 0.41 m across, inside the 0.42 m plinth.
    profile.extend(arc([0.165, 0.13], 0.04, -75.0, 75.0, 6));
    profile.extend([[0.168, 0.18]]);
    // Shaft with entasis: widest about a quarter of the way up, 0.14 m at the top.
    let shaft = [
        (0.30, 0.167),
        (0.70, 0.168),
        (1.10, 0.166),
        (1.50, 0.160),
        (1.90, 0.151),
        (2.30, 0.141),
    ];
    profile.extend(shaft.map(|(y, r)| [r, y]));
    // Astragal, neck and echinus.
    profile.extend([
        [0.152, 2.315],
        [0.156, 2.335],
        [0.150, 2.355],
        [0.140, 2.365],
        [0.140, 2.42],
        [0.158, 2.435],
        [0.180, 2.455],
        [0.196, 2.48],
        [0.200, 2.50],
        [0.0, 2.50],
    ]);
    let shaft = Geometry::revolve(profile, 24);
    let plinth =
        Geometry::chamfered_cuboid([0.42, 0.09, 0.42], 0.012).placed(Pose::at([-0.21, 0.0, -0.21]));
    let abacus = Geometry::chamfered_cuboid([0.44, top - 2.49, 0.44], 0.01)
        .placed(Pose::at([-0.22, 2.49, -0.22]));
    // The column is 0.44 m across, under the coarsest level's 1.5 m, but the
    // portico roof that survives that level stands on it: every piece is
    // kept far, with its segments still coarsened.
    Part::builder("villa:column")
        .element(dressed("plinth", plinth).far())
        .element(
            Element::new("shaft", shaft, "dressing")
                .uv(UvMode::Cylindrical {
                    axis: ashlar::Axis::Y,
                })
                .collision(Collision::Bounds)
                .far(),
        )
        .element(dressed("abacus", abacus).far())
        .build()
}

/// The portico in building space: platform and step, wall pilasters, the
/// entablature round three sides, a ceiling, the pediment with raking
/// cornices, and a pantile roof over it. The columns are their own part.
#[allow(
    clippy::too_many_lines,
    reason = "one portico: platform, pilasters, entablature, ceiling, pediment and roof"
)]
fn portico_part() -> Result<Part, ValidationError> {
    let base = GROUND_Y + COLUMN_HEIGHT;
    let [cx0, cx1] = COLUMN_X;
    let mid = f64::midpoint(cx0, cx1);

    // Platform at floor level, 3.5 x 2.27 m, and a step 0.10 m below it,
    // its foot 2 cm lower so the two bottoms share no plane.
    let platform = Geometry::chamfered_cuboid([3.5, GROUND_Y + 0.05, Z0 + 2.55], 0.015)
        .placed(Pose::at([0.70, -0.05, -2.55]));
    let step =
        Geometry::chamfered_cuboid([3.1, 0.17, 0.36], 0.012).placed(Pose::at([0.90, -0.07, -2.90]));

    // Pilasters answering the columns on the wall, 0.32 m wide and 50 mm
    // proud, rising out of the plinth. Each stands on a base 0.38 m wide and
    // 90 mm proud, set on the plinth's weathered top so it reads in front of
    // the plinth's 70 mm, and is capped by a capital level with the
    // columns' abacus.
    let pilasters = fuse(
        COLUMN_X
            .into_iter()
            .flat_map(|x| {
                [
                    Geometry::chamfered_cuboid([0.32, COLUMN_HEIGHT, 0.10], 0.012)
                        .placed(Pose::at([x - 0.16, GROUND_Y, Z0 - 0.05])),
                    Geometry::chamfered_cuboid([0.38, 0.14, 0.14], 0.012).placed(Pose::at([
                        x - 0.19,
                        PLINTH_TOP - 0.09,
                        Z0 - 0.09,
                    ])),
                    Geometry::chamfered_cuboid([0.38, 0.09, 0.13], 0.01).placed(Pose::at([
                        x - 0.19,
                        base - 0.09,
                        Z0 - 0.08,
                    ])),
                ]
            })
            .collect(),
    );

    // Entablature on the column line: architrave in two fasciae, a plain
    // frieze, and a cornice with a bed moulding, corona and cyma. Profile
    // `+X` runs in under the portico; out is negative.
    let entablature_profile = [
        [0.16, 0.0],
        [-0.15, 0.0],
        [-0.15, 0.08],
        [-0.163, 0.08],
        [-0.163, 0.14],
        [-0.175, 0.155],
        [-0.175, 0.165],
        [-0.155, 0.165],
        [-0.155, 0.29],
        [-0.175, 0.305],
        [-0.19, 0.32],
        [-0.30, 0.32],
        [-0.30, 0.38],
        [-0.312, 0.39],
        [-0.325, 0.41],
        [-0.335, 0.44],
        [0.16, 0.44],
    ];
    let entablature = Geometry::sweep(
        entablature_profile,
        [
            [cx0, base, Z0 + 0.08],
            [cx0, base, COLUMN_Z],
            [cx1, base, COLUMN_Z],
            [cx1, base, Z0 + 0.08],
        ],
    );
    let top = base + 0.44;

    // Flat ceiling inside the entablature, its soffit at the architrave's top.
    let ceiling = Geometry::cuboid([cx1 - cx0 - 0.32, 0.19, (Z0 + 0.08) - (COLUMN_Z + 0.16)])
        .placed(Pose::at([cx0 + 0.16, base + 0.165, COLUMN_Z + 0.16]));

    // Pediment. The roof's underside rises from the cornice's outer edge at
    // the pediment slope; the tympanum is set in the frieze's plane.
    let edge = 0.335;
    let underside = |x: f64| top + ((x - (cx0 - edge)).min((cx1 + edge) - x)) * PEDIMENT_SLOPE;
    let apex = underside(mid);
    let (tx0, tx1) = (cx0 - 0.155, cx1 + 0.155);
    let (tz0, tz1) = (COLUMN_Z - 0.155, Z0 + 0.08);
    let mut tympanum_points = Vec::new();
    for z in [tz0, tz1] {
        tympanum_points.extend([
            DVec3::new(tx0, top, z),
            DVec3::new(tx1, top, z),
            DVec3::new(tx0, underside(tx0), z),
            DVec3::new(tx1, underside(tx1), z),
            DVec3::new(mid, apex, z),
        ]);
    }
    let tympanum = hull(tympanum_points);

    // Raking cornices up the two slopes, on the tympanum face.
    let raking_profile = [
        [0.04, 0.0],
        [-0.18, 0.0],
        [-0.168, -0.025],
        [-0.155, -0.04],
        [-0.155, -0.10],
        [-0.03, -0.10],
        [-0.015, -0.12],
        [0.04, -0.12],
    ];
    let raking = Geometry::sweep(
        raking_profile,
        [
            [cx0 - edge, top, tz0],
            [mid, apex, tz0],
            [cx1 + edge, top, tz0],
        ],
    );

    // Roof: two slabs 0.09 m thick, 0.08 m past the cornices.
    let thick = 0.09;
    let eave = 0.08;
    let (rz0, rz1) = (tz0 - 0.18 - eave, Z0 + 0.08);
    let (ex0, ex1) = (cx0 - edge - eave, cx1 + edge + eave);
    let eave_top = top - eave * PEDIMENT_SLOPE + thick;
    let ridge_top = apex + thick;
    let slab = |x_eave: f64| {
        let mut points = Vec::new();
        for z in [rz0, rz1] {
            for (x, y) in [(x_eave, eave_top), (mid, ridge_top)] {
                points.push(DVec3::new(x, y, z));
                points.push(DVec3::new(x, y - thick, z));
            }
        }
        hull(points)
    };
    let roof_faces = || FaceSlots::new().top("roof").bottom("eaves");
    // The first tile stands 3 cm behind the slabs' verge, off their plane.
    let ridge = ridge_tiles(
        [mid, ridge_top + 0.02, rz0 + 0.03],
        [mid, ridge_top + 0.02, Z0 + 0.02],
        0.085,
    );

    Part::builder("villa:portico")
        .element(stone_step("platform", platform))
        .element(stone_step("step", step))
        .element(dressed("pilasters", pilasters))
        .element(course("entablature", entablature, &entablature_profile))
        .element(Element::new("ceiling", ceiling, "facade").uv(UvMode::Box))
        .element(Element::new("tympanum", tympanum, "facade").uv(UvMode::Box))
        .element(course("raking_cornice", raking, &raking_profile))
        .element(
            Element::new("roof_west", slab(ex0), "eaves")
                .face_slots(roof_faces())
                .uv_transform(UvTransform::default().rotated(90.0)),
        )
        .element(
            Element::new("roof_east", slab(ex1), "eaves")
                .face_slots(roof_faces())
                .uv_transform(UvTransform::default().rotated(-90.0)),
        )
        .element(ridge_element("ridge", ridge))
        .build()
}

// ---------------------------------------------------------------------------
// Roof
// ---------------------------------------------------------------------------

/// Ridge or hip tiles as an element on the roof's pantiles, mapped round
/// each tile: U is metres round its axis and V once along its length (see
/// [`ridge_tiles`]). The scale lays one course of a single tile's roll over
/// the 0.31 m of a tile's upper half and its 0.40 m length, so each reads as
/// one curved clay tile with a lip at its foot rather than the slope's
/// courses and side laps wrapped round it.
fn ridge_element(id: &str, tiles: Geometry) -> Element {
    Element::new(id, tiles, "roof")
        .uv(UvMode::Intrinsic)
        .uv_transform(UvTransform::default().scaled([0.4, 0.73]))
}

/// Half-round ridge or hip tiles (coppi) from `from` to `to`: tapered 0.40 m
/// tiles laid at 0.36 m, each lapping the next, their axis on the line.
fn ridge_tiles(from: [f64; 3], to: [f64; 3], radius: f64) -> Geometry {
    let (from, to) = (DVec3::from_array(from), DVec3::from_array(to));
    let run = to - from;
    // Laid at no more than 0.36 m, spread so the last tile ends on `to`.
    let spare = (run.length() - 0.40).max(0.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a tile count along a roof line of a few metres"
    )]
    let gaps = (spare / 0.36).ceil().max(1.0) as u32;
    let pitch = spare / f64::from(gaps);
    let count = gaps + 1;
    let tile = Geometry::revolve(
        [
            [0.0, 0.0],
            [radius, 0.0],
            [radius * 0.86, 0.40],
            [0.0, 0.40],
        ],
        10,
    );
    tile.arrayed(count, Pose::at([0.0, pitch, 0.0])).placed(
        Pose::at(from.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, run.normalize())),
    )
}

/// Cornice section under the eaves, outward `+X`, relative to the wall top:
/// a fillet, an ovolo, the corona with its soffit, and a cyma under the roof.
fn cornice_profile() -> Vec<[f64; 2]> {
    let mut profile = vec![[-0.06, -0.32], [0.015, -0.32], [0.015, -0.29]];
    // Ovolo: a quarter round from below its centre out to its side.
    profile.extend(arc([0.015, -0.22], 0.07, -90.0, 0.0, 6));
    profile.extend([
        [0.10, -0.22],
        [0.10, -0.20],
        [0.25, -0.20],
        [0.25, -0.08],
        [0.262, -0.07],
        [0.278, -0.055],
        [0.29, -0.03],
        [CORNICE_PROJECTION, 0.0],
        [CORNICE_PROJECTION, 0.04],
        [-0.06, 0.04],
    ]);
    profile
}

/// The hipped roof in building space, on the eaves cornice: four slabs (pantiles
/// on top, boarded soffit and fascia), the attic mass that closes them down to
/// the walls, and the ridge and hip tiles.
fn roof_part() -> Result<Part, ValidationError> {
    let s = ROOF_SLOPE;
    let t = ROOF_THICKNESS;
    let oh = ROOF_OVERHANG;
    // The underside meets the cornice's outer top edge.
    let eave_top = CORNICE_TOP + t - (oh - CORNICE_PROJECTION) * s;
    let (xa, xb, za, zb) = (X0 - oh, X1 + oh, Z0 - oh, Z1 + oh);
    let half = (zb - za) * 0.5;
    let zm = f64::midpoint(za, zb);
    let ridge_top = eave_top + half * s;
    let (rx0, rx1) = (xa + half, xb - half);

    let eave = |x: f64, z: f64| DVec3::new(x, eave_top, z);
    let ridge0 = DVec3::new(rx0, ridge_top, zm);
    let ridge1 = DVec3::new(rx1, ridge_top, zm);
    let slab = |top: Vec<DVec3>| {
        let mut points = top.clone();
        points.extend(top.iter().map(|p| *p - DVec3::Y * t));
        hull(points)
    };
    let planes = [
        (
            "roof_front",
            vec![eave(xa, za), eave(xb, za), ridge1, ridge0],
            0.0,
        ),
        (
            "roof_back",
            vec![eave(xb, zb), eave(xa, zb), ridge0, ridge1],
            180.0,
        ),
        ("roof_west", vec![eave(xa, zb), eave(xa, za), ridge0], 90.0),
        ("roof_east", vec![eave(xb, za), eave(xb, zb), ridge1], -90.0),
    ];

    // The attic: from the wall tops up to the slabs' underside.
    let at_wall = eave_top - t + oh * s;
    let mut attic = Vec::new();
    for (x, z) in [(X0, Z0), (X1, Z0), (X1, Z1), (X0, Z1)] {
        attic.push(DVec3::new(x, WALL_TOP, z));
        attic.push(DVec3::new(x, at_wall, z));
    }
    attic.push(ridge0 - DVec3::Y * t);
    attic.push(ridge1 - DVec3::Y * t);

    let lift = DVec3::Y * 0.025;
    let line = |a: DVec3, b: DVec3| ridge_tiles((a + lift).to_array(), (b + lift).to_array(), 0.10);
    // A hip's first tile starts 0.15 m up from the eave corner, so its round
    // end sits over the slab rather than hanging past the corner.
    let hip = |corner: DVec3, top: DVec3| line(corner + (top - corner).normalize() * 0.15, top);
    let hips = fuse(vec![
        line(ridge0, ridge1),
        hip(eave(xa, za), ridge0),
        hip(eave(xa, zb), ridge0),
        hip(eave(xb, za), ridge1),
        hip(eave(xb, zb), ridge1),
    ]);

    let mut part = Part::builder("villa:roof")
        .element(Element::new("attic", hull(attic), "facade").uv(UvMode::Box));
    for (id, top, rotation) in planes {
        part = part.element(
            Element::new(id, slab(top), "eaves")
                .face_slots(FaceSlots::new().top("roof"))
                .uv_transform(UvTransform::default().rotated(rotation))
                .collision(Collision::Hull),
        );
    }
    let (gutter, downpipes) = rainwater(eave_top, [xa, xb, za, zb]);
    part.element(ridge_element("ridge_and_hips", hips))
        .element(Element::new("gutter", gutter, "gutter").uv(UvMode::Box))
        .element(Element::new("downpipes", downpipes, "gutter").uv(UvMode::Box))
        .build()
}

/// A half-round gutter, 0.13 m across and 8 mm thick, hung round the eaves
/// under the tiles' edge, and two 80 mm downpipes on the back wall that
/// swan-neck in under the cornice and run down 0.12 m off the render, clear
/// of the string course, to a shoe over the plinth.
fn rainwater(eave_top: f64, [xa, xb, za, zb]: [f64; 4]) -> (Geometry, Geometry) {
    let (centre, outer, inner) = (0.06, 0.065, 0.057);
    let mut section = arc([centre, 0.0], outer, 180.0, 360.0, 10);
    section.insert(0, [centre - outer, 0.0]);
    section.push([centre + inner, 0.0]);
    section.extend(arc([centre, 0.0], inner, 0.0, -180.0, 10));
    let rim = eave_top - 0.05;
    let gutter = Geometry::sweep_closed(
        section,
        [[xb, rim, za], [xa, rim, za], [xa, rim, zb], [xb, rim, zb]],
    );

    let pipe = Profile2D::circle(0.04, 10);
    let bottom = rim - outer;
    let stand_off = Z1 + 0.12;
    let out = zb + centre;
    let drop = out - stand_off;
    let downpipes = fuse(
        [X0 + 0.55, X1 - 0.55]
            .into_iter()
            .map(|x| {
                Geometry::sweep_curve(
                    pipe.clone(),
                    Spine3D::polyline([
                        [x, bottom + 0.03, out],
                        [x, bottom - 0.10, out],
                        [x, bottom - 0.10 - drop, stand_off],
                        [x, 0.30, stand_off],
                        [x, 0.12, stand_off + 0.18],
                    ]),
                )
            })
            .collect(),
    );
    (gutter, downpipes)
}

/// A rendered chimney stack through the back slope over the study: a stone
/// band, a corbelled stone slab, four stone piers with the flue open between
/// them, and a tiled cap.
fn chimney_part() -> Result<Part, ValidationError> {
    let (cx, cz) = (8.3, 5.7);
    let (sx, sz) = (0.80, 0.55);
    let shaft_top = 8.70;
    let block = |w: f64, h: f64, d: f64, y: f64, bevel: f64| {
        Geometry::chamfered_cuboid([w, h, d], bevel).placed(Pose::at([
            cx - w * 0.5,
            y,
            cz - d * 0.5,
        ]))
    };
    let shaft = Geometry::cuboid([sx, shaft_top - (WALL_TOP + 0.05), sz]).placed(Pose::at([
        cx - sx * 0.5,
        WALL_TOP + 0.05,
        cz - sz * 0.5,
    ]));
    let band = block(sx + 0.08, 0.08, sz + 0.08, shaft_top - 0.42, 0.012);
    let corbel = block(sx + 0.10, 0.06, sz + 0.10, shaft_top, 0.012).union(block(
        sx + 0.16,
        0.06,
        sz + 0.16,
        shaft_top + 0.06,
        0.012,
    ));
    let pier_y = shaft_top + 0.12;
    let pier_h = 0.26;
    let mut piers = Vec::new();
    for (px, pz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (w, d) = (0.16, 0.16);
        let x = cx + px * (sx * 0.5 - w * 0.5);
        let z = cz + pz * (sz * 0.5 - d * 0.5);
        piers.push(
            Geometry::chamfered_cuboid([w, pier_h, d], 0.01).placed(Pose::at([
                x - w * 0.5,
                pier_y,
                z - d * 0.5,
            ])),
        );
    }
    let cap_y = pier_y + pier_h;
    let cap_slab = block(sx + 0.16, 0.06, sz + 0.16, cap_y, 0.012);
    // A low hipped cap of tiles on the slab.
    let (hx, hz) = (f64::midpoint(sx, 0.22), f64::midpoint(sz, 0.22));
    let cap_base = cap_y + 0.06;
    let rise = 0.20;
    let tiles = hull([
        DVec3::new(cx - hx, cap_base, cz - hz),
        DVec3::new(cx + hx, cap_base, cz - hz),
        DVec3::new(cx + hx, cap_base, cz + hz),
        DVec3::new(cx - hx, cap_base, cz + hz),
        DVec3::new(cx - hx, cap_base + 0.04, cz - hz),
        DVec3::new(cx + hx, cap_base + 0.04, cz - hz),
        DVec3::new(cx + hx, cap_base + 0.04, cz + hz),
        DVec3::new(cx - hx, cap_base + 0.04, cz + hz),
        DVec3::new(cx - (hx - hz), cap_base + 0.04 + rise, cz),
        DVec3::new(cx + (hx - hz), cap_base + 0.04 + rise, cz),
    ]);
    // A chimney is on the skyline at any distance: the whole stack is kept
    // far, though it is narrower than the coarsest level's 1.5 m.
    Part::builder("villa:chimney")
        .element(Element::new("stack", shaft, "facade").uv(UvMode::Box).far())
        .element(dressed("stonework", fuse(vec![band, corbel, fuse(piers), cap_slab])).far())
        .element(Element::new("cap", tiles, "roof").uv(UvMode::Box).far())
        .build()
}
