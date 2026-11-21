//! A two-storey walkable timber-framed cottage authored with [`Floorplan`],
//! [`Stair`] and [`Railing`], dressed outside as a built thing rather than a
//! box: a weathered stone plinth, a close-studded oak frame of real section
//! standing proud of lime-washed infill, moulded bressummer and wall plate,
//! leaded casements set back in their reveals with weathered oak sills, plank
//! doors on strap hinges that open inward, a pitched plain-tile roof with thickness, rafter
//! feet, bargeboards, finials, ridge tiles and cast-iron rainwater goods, an
//! external stone chimney breast with a brick shaft and pots, and a framed
//! gabled porch on braced posts.
//!
//! Dimensions are real-world. Oak posts and rails are 0.18–0.25 m on the face
//! and studs 0.14–0.18 m, all standing 35 mm proud of the wall and 20 mm proud
//! of the lime-plaster infill; the bressummer is 0.30 m and the
//! wall plate 0.25 m. Ground windows are 1.0–1.4 m wide and 1.2 m tall on a
//! 1.0 m sill, upper ones 1.35 m tall tucked under the wall plate; doors are
//! 0.95–1.0 m by 2.2 m. The roof is pitched at 42 degrees with a 0.45 m eaves
//! overhang and 0.35 m verges; plain clay tiles are laid in 0.24 m courses on
//! a 25 mm deck. The stone plinth stands 0.50 m and projects 75 mm.

use std::f64::consts::{FRAC_PI_2, PI};

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{
    Axis, Building, Collision, Cutout, DoorSpec, Element, Floorplan, Geometry, Instance, Joint,
    MergeGroup, Part, Pose, Profile2D, Railing, RoomSpec, Spine3D, Stair, StandIn, StoreyPlan,
    UvMode, UvTransform, ValidationError, WindowSpec, ZoneId,
};

use crate::furnishings::{
    Hand, HandHeap, Param, bookcase_where, catalogue_piece, chest_where, hearth_fireplace,
    table_where,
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

/// Outer plaster faces of the four walls.
const X0: f64 = -EXT_WALL;
const X1: f64 = W + EXT_WALL;
const Z0: f64 = -EXT_WALL;
const Z1: f64 = D + EXT_WALL;
/// Top of the walls, where the wall plate is and the rafters seat.
const EAVE_Y: f64 = UPPER_Y + UPPER_CLEAR;
/// Ridge line along X, over the middle of the plan.
const RIDGE_Z: f64 = D * 0.5;

/// Roof pitch: 42 degrees, the bottom of the range for plain clay tiles.
const PITCH_DEGREES: f64 = 42.0;
/// Horizontal eaves overhang past the wall face.
const EAVES: f64 = 0.45;
/// Horizontal verge overhang past the gable face.
const VERGE: f64 = 0.35;
/// Tile layer thickness (a double-lapped plain tile course).
const TILE_T: f64 = 0.05;
/// Sarking deck under the tiles.
const DECK_T: f64 = 0.025;
/// How far tiles oversail the deck and bargeboards at a verge or eave.
const TILE_LAP: f64 = 0.03;

/// Stone plinth: top height and projection past the plaster.
const PLINTH_TOP: f64 = 0.50;
const PLINTH_OUT: f64 = 0.075;

/// Oak framing on the face: how far members stand proud of the plaster.
const PROUD: f64 = 0.035;
/// Lime-plaster infill: 15 mm proud of the wall, so the oak stands 20 mm
/// proud of it. Each panel is its own face, so its baked sky visibility is
/// read at its own corners rather than at wall vertices that lie under a
/// post. Its back is let 4 mm into the wall, so it shares no plane with the
/// backs of the members laid over it.
const INFILL_W: [f64; 2] = [-0.004, 0.015];
/// How far an infill panel stops short of the members round it, so its
/// edges share no plane with the ends of the rails and studs laid over it.
const INFILL_GAP: f64 = 0.002;
/// Arris chamfer on framing members.
const ARRIS: f64 = 0.012;
/// Corner post width on each face.
const CORNER: f64 = 0.24;
/// Jamb post width beside an opening.
const JAMB: f64 = 0.18;
/// Intermediate post width.
const BAY_POST: f64 = 0.20;
/// Stud width.
const STUD: f64 = 0.16;
/// Brace width (perpendicular to its length).
const BRACE: f64 = 0.16;
/// Widest bay between posts before another post goes in.
const MAX_BAY: f64 = 2.4;

/// Sole plate on the plinth.
const SOLE: [f64; 2] = [PLINTH_TOP, 0.68];
/// Bressummer (girt) at the first floor, moulded and heavier than the rest.
const GIRT: [f64; 2] = [3.00, 3.30];
/// Wall plate under the eaves; the upper windows' heads.
const PLATE: [f64; 2] = [5.67, EAVE_Y];

/// Door height and window heights (sills and heads lie on the rails).
const DOOR_H: f64 = 2.20;
const GROUND_SILL: f64 = 1.00;
const GROUND_WIN_H: f64 = 1.20;
const UPPER_SILL: f64 = 1.05;
const UPPER_WIN_H: f64 = 1.35;

/// Window joinery, `w` measured outward from the plaster face.
const CASE_F: f64 = 0.06;
const CASE_W: [f64; 2] = [-0.145, -0.07];
/// Mullions and transoms step back from the frame's faces, and from each
/// other's, so no two members of one casement share a face plane.
const MULLION_W: [f64; 2] = [CASE_W[0] + 0.006, CASE_W[1] - 0.006];
const TRANSOM_W: [f64; 2] = [CASE_W[0] + 0.011, CASE_W[1] - 0.011];
const LEAD_W: [f64; 2] = [-0.114, -0.098];
const GLASS_W: [f64; 2] = [-0.1095, -0.1025];
const CAME: f64 = 0.012;

/// One side of the house. `u` runs along the face (X on the front and back, Z
/// on the gables), `v` is height and `w` is distance outward from the plaster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Front,
    Back,
    West,
    East,
}

impl Face {
    const ALL: [Self; 4] = [Self::Front, Self::Back, Self::West, Self::East];

    fn point(self, u: f64, v: f64, w: f64) -> [f64; 3] {
        match self {
            Self::Front => [u, v, Z0 - w],
            Self::Back => [u, v, Z1 + w],
            Self::West => [X0 - w, v, u],
            Self::East => [X1 + w, v, u],
        }
    }

    fn span(self) -> [f64; 2] {
        match self {
            Self::Front | Self::Back => [X0, X1],
            Self::West | Self::East => [Z0, Z1],
        }
    }

    /// An axis-aligned block over `u`, `v` and `w` ranges on this face.
    fn block(self, u: [f64; 2], v: [f64; 2], w: [f64; 2], bevel: f64) -> Geometry {
        let first = DVec3::from(self.point(u[0], v[0], w[0]));
        let second = DVec3::from(self.point(u[1], v[1], w[1]));
        boxed(first.min(second), first.max(second), bevel)
    }

    /// An oak member standing `PROUD` off the plaster: a section with its two
    /// front arrises chamfered (the back lies on the wall and is never seen),
    /// swept along its length. `u` and `v` are its extent on the face.
    fn member(self, run: Run, u: [f64; 2], v: [f64; 2]) -> Oak {
        let (across, along) = match run {
            Run::Up => (u, v),
            Run::Along => (v, u),
        };
        let at = |a: f64, l: f64, w: f64| {
            DVec3::from(match run {
                Run::Up => self.point(a, l, w),
                Run::Along => self.point(l, a, w),
            })
        };
        let (w0, w1) = (0.0, PROUD);
        let section = [
            [across[0], w0],
            [across[1], w0],
            [across[1], w1 - ARRIS],
            [across[1] - ARRIS, w1],
            [across[0] + ARRIS, w1],
            [across[0], w1 - ARRIS],
        ]
        .map(|[a, w]| at(a, along[0], w));
        let mid = f64::midpoint(across[0], across[1]);
        Oak::swept(
            &section,
            at(mid, along[0], PROUD * 0.5),
            at(mid, along[1], PROUD * 0.5),
        )
    }

    /// A plain member over `u`, `v` and `w` ranges with its long arrises
    /// chamfered, swept along its length the way `run` says.
    fn timber(self, run: Run, u: [f64; 2], v: [f64; 2], w: [f64; 2], chamfer: f64) -> Oak {
        let (across, along) = match run {
            Run::Up => (u, v),
            Run::Along => (v, u),
        };
        let at = |a: f64, l: f64, w: f64| {
            DVec3::from(match run {
                Run::Up => self.point(a, l, w),
                Run::Along => self.point(l, a, w),
            })
        };
        let (mid_a, mid_w) = (
            f64::midpoint(across[0], across[1]),
            f64::midpoint(w[0], w[1]),
        );
        let from = at(mid_a, along[0], mid_w);
        let section = chamfered_section(
            from,
            at(mid_a + 1.0, along[0], mid_w) - from,
            at(mid_a, along[0], mid_w + 1.0) - from,
            [across[1] - across[0], w[1] - w[0]],
            chamfer,
        );
        Oak::swept(&section, from, at(mid_a, along[1], mid_w))
    }

    /// A convex outline in `(u, v)` extruded over a `w` range.
    fn prism(self, outline: &[[f64; 2]], w: [f64; 2]) -> Geometry {
        Geometry::hull(
            outline
                .iter()
                .flat_map(|&[u, v]| [self.point(u, v, w[0]), self.point(u, v, w[1])]),
        )
    }
}

/// A box between two corners, chamfered when the bevel fits.
fn boxed(lo: DVec3, hi: DVec3, bevel: f64) -> Geometry {
    let size = (hi - lo).to_array();
    let thinnest = size.iter().copied().fold(f64::INFINITY, f64::min);
    let solid = if bevel > 0.0 && bevel < thinnest * 0.5 - 1e-6 {
        Geometry::chamfered_cuboid(size, bevel)
    } else {
        Geometry::cuboid(size)
    };
    solid.placed(Pose::at(lo.to_array()))
}

/// The beam oak's repeat along the grain (`library:beam-oak`), and so the
/// most a member's grain is moved along it.
const GRAIN_REPEAT: f64 = 4.0;

/// A rectangle `size` across, its corners chamfered by `chamfer`, centred on
/// `centre` in the plane spanned by the unit vectors `a` and `b`.
fn chamfered_section(
    centre: DVec3,
    a: DVec3,
    b: DVec3,
    size: [f64; 2],
    chamfer: f64,
) -> [DVec3; 8] {
    let [ha, hb] = size.map(|s| s * 0.5);
    let c = chamfer;
    [
        [-ha + c, -hb],
        [ha - c, -hb],
        [ha, -hb + c],
        [ha, hb - c],
        [ha - c, hb],
        [-ha + c, hb],
        [-ha, hb - c],
        [-ha, -hb + c],
    ]
    .map(|[s, t]| centre + a * s + b * t)
}

/// An oak member, the perimeter of its section and where its grain starts.
///
/// Every member is swept along its own axis and mapped with
/// [`UvMode::Intrinsic`], so its U runs along it in metres and its V once
/// round its section, whichever way it stands: the beam oak's grain follows
/// a post, a rail, a brace or a rafter without any member's UVs being turned
/// by hand. The element scales V by its members' mean perimeter, so V is in
/// metres too (see [`fuse_oak`]).
///
/// Each member is cut from its own stretch of the timber: its sweep starts up
/// to one grain repeat before the member does and is cut off there, and its
/// section starts at a different corner, both hashed from where the member
/// stands. Two posts built alike do not show the same knot at the same
/// height.
struct Oak {
    solid: Geometry,
    perimeter: f64,
    /// The point on the member's axis where its U is zero.
    origin: DVec3,
}

impl Oak {
    /// `section`, an outline in part space on the plane through `from` square
    /// to the member, swept from `from` to `to`. The cut at `from` is the
    /// member's end, so the end that runs into a joint goes there.
    fn swept(section: &[DVec3], from: DVec3, to: DVec3) -> Self {
        let run = to - from;
        let axis = run.normalize();
        let seed = [from.x, from.y, from.z, to.x, to.y + to.z].map(f64::to_bits);
        // At least 5 cm, so a plate's gap cutters, which start where its
        // grain does, never end on its cut.
        let lead = 0.05 + (jitter(seed, 1) * 0.5 + 0.5) * (GRAIN_REPEAT - 0.05);
        let count = section.len();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a corner of a handful"
        )]
        let first = ((jitter(seed, 2) * 0.5 + 0.5) * count as f64) as usize % count;
        let timber: Vec<DVec3> = (0..count)
            .map(|i| section[(first + i) % count] - axis * lead)
            .collect();
        let timber = Geometry::sweep_section(
            timber.iter().map(DVec3::to_array),
            (run + axis * lead).to_array(),
        );
        // The cut: the section 5 % fuller about `from`, so none of its long
        // faces lies on the member's, run on past `to`.
        let fuller: Vec<DVec3> = section.iter().map(|p| from + (*p - from) * 1.05).collect();
        let keep = Geometry::sweep_section(
            fuller.iter().map(DVec3::to_array),
            (run + axis * 0.05).to_array(),
        );
        Self {
            solid: timber.intersect(keep),
            perimeter: outline_length(section.iter().copied()),
            origin: from - axis * lead,
        }
    }

    /// The same member with `clip` kept.
    fn intersect(self, clip: Geometry) -> Self {
        Self {
            solid: self.solid.intersect(clip),
            ..self
        }
    }

    /// Several members as one solid, with their mean perimeter, or `None`
    /// for no members. The origin is the first member's.
    fn union(members: Vec<Self>) -> Option<Self> {
        let origin = members.first()?.origin;
        let (solid, perimeter) = fuse_oak(members)?;
        Some(Self {
            solid,
            perimeter,
            origin,
        })
    }

    /// This member and `others` as one solid, with their mean perimeter.
    fn with(self, others: Vec<Self>) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "a handful of members")]
        let count = (others.len() + 1) as f64;
        let perimeter = (self.perimeter + others.iter().map(|m| m.perimeter).sum::<f64>()) / count;
        Self {
            solid: Geometry::union_all(
                std::iter::once(self.solid).chain(others.into_iter().map(|m| m.solid)),
            ),
            perimeter,
            origin: self.origin,
        }
    }
}

/// Oak members as one element on the frame's oak, mapped along the grain
/// with V in metres (see [`Oak`]).
fn oak_element(id: &str, oak: Oak) -> Element {
    Element::new(id, oak.solid, "frame_oak")
        .uv(UvMode::Intrinsic)
        .uv_transform(UvTransform::default().scaled([1.0, oak.perimeter]))
        .standalone()
}

/// The length round a closed outline.
fn outline_length(points: impl IntoIterator<Item = DVec3>) -> f64 {
    let points: Vec<DVec3> = points.into_iter().collect();
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.distance(*b))
        .sum()
}

/// Members of one kind as one solid, and the perimeter their element scales
/// V by: the mean over the members, since an element has one UV transform.
/// A member whose own perimeter is off the mean has its grain drawn that much
/// finer or coarser across it.
fn fuse_oak(members: Vec<Oak>) -> Option<(Geometry, f64)> {
    #[expect(clippy::cast_precision_loss, reason = "a handful of members")]
    let count = members.len() as f64;
    let perimeter = members.iter().map(|m| m.perimeter).sum::<f64>() / count;
    fuse(members.into_iter().map(|m| m.solid).collect()).map(|solid| (solid, perimeter))
}

/// A door or window in an exterior wall, the one source for the floorplan's
/// opening and the joinery, frame and plinth around it.
#[derive(Clone, Copy, Debug)]
struct Opening {
    id: &'static str,
    face: Face,
    storey: usize,
    centre: f64,
    width: f64,
    door: bool,
}

impl Opening {
    const fn door(id: &'static str, face: Face, centre: f64, width: f64) -> Self {
        Self {
            id,
            face,
            storey: 0,
            centre,
            width,
            door: true,
        }
    }

    const fn window(id: &'static str, face: Face, storey: usize, centre: f64, width: f64) -> Self {
        Self {
            id,
            face,
            storey,
            centre,
            width,
            door: false,
        }
    }

    fn u(&self) -> [f64; 2] {
        [
            self.centre - self.width * 0.5,
            self.centre + self.width * 0.5,
        ]
    }

    fn floor(&self) -> f64 {
        if self.storey == 0 { GROUND_Y } else { UPPER_Y }
    }

    fn sill_above_floor(&self) -> f64 {
        if self.storey == 0 {
            GROUND_SILL
        } else {
            UPPER_SILL
        }
    }

    fn height(&self) -> f64 {
        match (self.door, self.storey) {
            (true, _) => DOOR_H,
            (false, 0) => GROUND_WIN_H,
            (false, _) => UPPER_WIN_H,
        }
    }

    fn v(&self) -> [f64; 2] {
        let bottom = if self.door {
            self.floor()
        } else {
            self.floor() + self.sill_above_floor()
        };
        [bottom, bottom + self.height()]
    }

    /// Where the floorplan wants it: on the room line of its wall.
    fn at(&self) -> [f64; 2] {
        match self.face {
            Face::Front => [self.centre, 0.0],
            Face::Back => [self.centre, D],
            Face::West => [0.0, self.centre],
            Face::East => [W, self.centre],
        }
    }
}

/// Every exterior opening. Ground windows share a 1.22 m sill and the 2.42 m
/// door head; upper windows share a 4.32 m sill and the 5.67 m wall plate.
const OPENINGS: [Opening; 14] = [
    Opening::door("front-door", Face::Front, 2.30, 1.00),
    Opening::door("back-door", Face::Back, 3.60, 0.95),
    Opening::window("win-hall-front", Face::Front, 0, 4.25, 1.20),
    Opening::window("win-parlour-front", Face::Front, 0, 7.50, 1.40),
    Opening::window("win-pantry-east", Face::East, 0, 5.60, 1.10),
    Opening::window("win-pantry-back", Face::Back, 0, 7.50, 1.30),
    Opening::window("win-hall-west", Face::West, 0, 5.95, 1.00),
    Opening::window("win-landing-front", Face::Front, 1, 2.30, 1.20),
    Opening::window("win-chamber-front-a", Face::Front, 1, 5.95, 1.20),
    Opening::window("win-chamber-front-b", Face::Front, 1, 8.35, 1.20),
    Opening::window("win-landing-back", Face::Back, 1, 2.30, 1.20),
    Opening::window("win-garret-back", Face::Back, 1, 7.10, 1.30),
    Opening::window("win-garret-east", Face::East, 1, 5.60, 1.10),
    Opening::window("win-landing-west", Face::West, 1, 5.95, 1.00),
];

/// The chimney breast in front of the east wall: `(storey, [z0, z1])`. The
/// frame stops at posts either side of it.
const CHIMNEY_Z: f64 = 2.10;
const CHIMNEY_BLANKS: [(usize, [f64; 2]); 2] = [(0, [1.24, 2.96]), (1, [1.46, 2.74])];

fn pitch() -> (f64, f64, f64) {
    let theta = PITCH_DEGREES.to_radians();
    (theta.sin(), theta.cos(), theta.tan())
}

/// Height of the deck's underside over the plaster line, so the rafters seat
/// on the wall plate's outer edge.
fn rise_under() -> f64 {
    let (_, _, tan) = pitch();
    (RIDGE_Z - Z0) * tan
}

/// Height of the tile surface at the ridge.
fn ridge_top() -> f64 {
    let (_, cos, _) = pitch();
    EAVE_Y + (TILE_T + DECK_T) / cos + rise_under()
}

/// Build the two-storey walkable timber-framed cottage with interior furnishings.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "the whole cottage: plan, envelope parts, roof, porch and room furnishings; \
              stair-well corners named by axis"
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

    let mut ground = StoreyPlan::new("ground", 0, GROUND_Y, GROUND_CLEAR)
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
        .door(DoorSpec::new("door-hall-parlour", [5.4, 2.10]).size(1.05, 2.15))
        .door(DoorSpec::new("door-hall-pantry", [5.4, 5.60]).size(0.95, 2.15))
        .door(DoorSpec::new("door-parlour-pantry", [7.50, 4.2]).size(1.00, 2.15));

    let mut upper = StoreyPlan::new("upper", 1, UPPER_Y, UPPER_CLEAR)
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
        .door(DoorSpec::new("door-landing-garret", [4.5, 5.60]).size(0.95, 2.08));

    // The exterior openings: the plan cuts them and publishes their portals;
    // the oak frame, joinery and doors below dress them.
    for op in &OPENINGS {
        if op.door {
            let door = DoorSpec::new(op.id, op.at())
                .size(op.width, op.height())
                .with_casing(false);
            ground = ground.door(door);
        } else {
            let window = WindowSpec::new(op.id, op.at())
                .dimensions(op.width, op.height(), op.sill_above_floor())
                .with_glazing(false);
            if op.storey == 0 {
                ground = ground.window(window);
            } else {
                upper = upper.window(window);
            }
        }
    }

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

    // Interior furniture: the household catalogue's pieces, interior and bound to their
    // room zones, standing where the cottage's first furniture stood.
    let hall_table = catalogue_piece("table-set", "cottage:hall-table", "hall")?;
    let hall_chest = catalogue_piece("chest", "cottage:hall-chest", "hall")?;
    let parlour_hearth = hearth_fireplace("cottage:parlour-hearth", "parlour")?;
    let parlour_shelf = catalogue_piece("bookshelf", "cottage:parlour-shelf", "parlour")?;
    let pantry_chest = catalogue_piece("chest", "cottage:pantry-chest", "pantry")?;
    let landing_shelf = catalogue_piece("bookshelf", "cottage:landing-shelf", "landing")?;
    let chamber_bed = catalogue_piece("bed", "cottage:chamber-bed", "chamber")?;
    let chamber_chest = catalogue_piece("chest", "cottage:chamber-chest", "chamber")?;
    let garret_shelf = catalogue_piece("bookshelf", "cottage:garret-shelf", "garret")?;

    let (sin, cos, tan) = pitch();
    let eave_y = EAVE_Y + (TILE_T + DECK_T) / cos - EAVES * tan;
    let slope_len = (RIDGE_Z - Z0 + EAVES) / cos;
    let roof_len = X1 - X0 + 2.0 * VERGE;
    let front_slope = Pose::at([X0 - VERGE, eave_y, Z0 - EAVES])
        .rotated(slope_frame(DVec3::X, DVec3::new(0.0, sin, cos)));
    let back_slope = Pose::at([X1 + VERGE, eave_y, Z1 + EAVES])
        .rotated(slope_frame(DVec3::NEG_X, DVec3::new(0.0, sin, -cos)));
    let roof_slope = roof_slope(&SlopeSpec {
        id: "cottage:roof-slope",
        length: roof_len,
        slope: slope_len,
        rafters: [VERGE + 0.12, roof_len - VERGE - 0.12],
        rafter_spacing: 0.45,
        rafter_length: EAVES / cos + 0.30,
        barges: [true, true],
        barge_depth: 0.26,
    })?;

    let porch = Porch::new();

    let mut builder = Floorplan::new("showcase:timber-cottage")
        .wall_thicknesses(EXT_WALL, PART_WALL)
        .slab_thickness(SLAB)
        .material("facade", "showcase:lime-wash")
        .material("structure", "library:ashlar-blocks")
        .material("stone_plinth", "library:ashlar-blocks")
        .material("chimney_brick", "library:brick")
        // `timber_frame` is the joinery and furniture boards the furnishings
        // and the stair bind by that name; the frame itself, the porch, the
        // barge boards and the casement frames are `frame_oak`.
        .material("timber_frame", "showcase:dark-oak")
        .material("frame_oak", "showcase:beam-oak")
        .material("door", "showcase:dark-oak")
        .material("plaster", "showcase:interior-plaster")
        .material("ceiling", "showcase:interior-plaster")
        .material("wood_floor", "library:wood-floor")
        .material("stone_floor", "library:paving-slabs")
        .material("trim", "showcase:dark-oak")
        .material("sill", "showcase:trim-stone")
        .material("reveal", "showcase:lime-wash")
        .material("metal", "showcase:dark-metal")
        .material("glass", "showcase:leaded-glass")
        .material("glass_far", "showcase:cottage-glass")
        .material("roof", "library:clay-roof-tiles")
        .material("linen", "showcase:linen")
        .material("book_red", "showcase:book-red")
        .material("book_blue", "showcase:book-blue")
        .material("embers", "showcase:embers")
        .material("coals", "showcase:coals")
        .material("lamp", "showcase:lamp-glow");
    // The things' own materials, where the cottage binds the slot to nothing of its own.
    for (slot, key) in crate::things::bindings() {
        if !COTTAGE_SLOTS.contains(&slot) {
            builder = builder.material(slot, key);
        }
    }
    let mut builder = builder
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
        .part(build_stone_plinth()?)
        .instance(
            Instance::new("stone_plinth", "cottage:plinth")
                .placed(Pose::default())
                .group("ground"),
        )
        .part(build_doors()?)
        .instance(
            Instance::new("doors", "cottage:doors")
                .placed(Pose::default())
                .group("ground"),
        )
        .part(build_back_step()?)
        .instance(
            Instance::new("back_step", "cottage:back-step")
                .placed(Pose::at([3.60, 0.0, Z1]))
                .group("ground"),
        )
        .part(porch.frame()?)
        .instance(
            Instance::new("entry_porch", "cottage:porch")
                .placed(Pose::at([porch.x, 0.0, Z0]))
                .group("ground"),
        )
        .part(porch.slope(true)?)
        .part(porch.slope(false)?);
    for (storey, group) in [(0, "ground"), (1, "upper")] {
        builder = builder
            .part(build_oak_frame(storey)?)
            .instance(
                Instance::new(
                    format!("timber_framing_{group}"),
                    format!("cottage:framing-{storey}"),
                )
                .placed(Pose::default())
                .group(group),
            )
            .part(build_windows(storey)?)
            .instance(
                Instance::new(
                    format!("windows_{group}"),
                    format!("cottage:windows-{storey}"),
                )
                .placed(Pose::default())
                .group(group),
            );
    }
    // The gable framing stands above the wall plate, so a storey cut that
    // lifts the roof takes it too.
    builder = builder.part(build_oak_frame(2)?).instance(
        Instance::new("timber_framing_gables", "cottage:framing-2")
            .placed(Pose::default())
            .group("roof"),
    );
    for (id, part, pose) in porch.slope_poses() {
        builder = builder.instance(Instance::new(id, part).placed(pose).group("ground"));
    }
    builder = builder
        .part(build_chimney_stack()?)
        .instance(
            Instance::new("chimney", "cottage:chimney")
                .placed(Pose::at([X1, 0.0, CHIMNEY_Z]))
                .group("roof"),
        )
        .part(build_chimney_pot()?);
    for (id, dz) in [("chimney_pot_a", -0.19), ("chimney_pot_b", 0.19)] {
        builder = builder.instance(
            Instance::new(id, "cottage:chimney-pot")
                .placed(Pose::at([X1 + 0.27, CHIMNEY_TOP, CHIMNEY_Z + dz]))
                .group("roof"),
        );
    }
    builder = builder
        .part(roof_slope)
        .instance(
            Instance::new("roof_front", "cottage:roof-slope")
                .placed(front_slope)
                .group("roof"),
        )
        .instance(
            Instance::new("roof_back", "cottage:roof-slope")
                .placed(back_slope)
                .group("roof"),
        )
        .part(build_roof_body(eave_y)?)
        .instance(
            Instance::new("roof", "cottage:roof")
                .placed(Pose::default())
                .group("roof"),
        )
        // Ground-floor interior furnishings
        .part(hall_table)
        .instance(
            Instance::new("hall_table", "cottage:hall-table")
                .placed(table_where(
                    Pose::at([3.35, GROUND_Y, 3.05]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                ))
                .group("ground"),
        )
        .part(hall_chest)
        .instance(
            Instance::new("hall_chest", "cottage:hall-chest")
                .placed(chest_where(Pose::at([1.85, GROUND_Y, 6.55])))
                .group("ground"),
        )
        .part(parlour_hearth)
        .instance(
            Instance::new("parlour_hearth", "cottage:parlour-hearth")
                .placed(
                    Pose::at([W - 0.58, GROUND_Y, 2.10]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                )
                .group("ground"),
        )
        .part(parlour_shelf)
        .instance(
            Instance::new("parlour_shelf", "cottage:parlour-shelf")
                .placed(bookcase_where(Pose::at([6.35, GROUND_Y, 3.60])))
                .group("ground"),
        )
        .part(pantry_chest)
        .instance(
            Instance::new("pantry_chest", "cottage:pantry-chest")
                .placed(chest_where(
                    Pose::at([8.85, GROUND_Y, 4.75]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                ))
                .group("ground"),
        )
        // Upper-floor interior furnishings
        .part(landing_shelf)
        .instance(
            Instance::new("landing_shelf", "cottage:landing-shelf")
                .placed(bookcase_where(Pose::at([3.55, UPPER_Y, 6.50])))
                .group("upper"),
        )
        .part(chamber_bed)
        .instance(
            Instance::new("chamber_bed", "cottage:chamber-bed")
                .placed(
                    Pose::at([W - 0.08, UPPER_Y, 2.05]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)),
                )
                .group("upper"),
        )
        .part(chamber_chest)
        .instance(
            Instance::new("chamber_chest", "cottage:chamber-chest")
                .placed(chest_where(Pose::at([7.15, UPPER_Y, 3.74])))
                .group("upper"),
        )
        .part(garret_shelf)
        .instance(
            Instance::new("garret_shelf", "cottage:garret-shelf")
                .placed(bookcase_where(
                    Pose::at([6.10, UPPER_Y, 4.54]).rotated(DQuat::from_rotation_y(PI)),
                ))
                .group("upper"),
        );

    dressed(builder.build()?)
}

/// The slots the cottage binds to materials of its own; every other slot a thing wears takes
/// the things' binding.
const COTTAGE_SLOTS: [&str; 24] = [
    "facade",
    "structure",
    "stone_plinth",
    "chimney_brick",
    "timber_frame",
    "frame_oak",
    "door",
    "plaster",
    "ceiling",
    "wood_floor",
    "stone_floor",
    "trim",
    "sill",
    "reveal",
    "metal",
    "glass",
    "glass_far",
    "roof",
    "linen",
    "book_red",
    "book_blue",
    "embers",
    "coals",
    "lamp",
];

/// A square stool a candlestick stands on: its seat's top 0.42 m up, 0.32 m across.
const STOOL: [(&str, Param); 3] = [
    ("form", Param::Choice("square")),
    ("height", Param::Float(0.42)),
    ("seat", Param::Float(0.32)),
];

/// Ground floor, upper floor.
const G: f64 = GROUND_Y;
const U: f64 = UPPER_Y;

/// What the cottage's rooms are dressed with by hand, room by room: a peg rail with a cloak
/// and a bench under it, a basket and a broom in the hall; fire irons and a log basket by the
/// parlour's hearth, candlesticks on its mantel, a picture, a stool and a rug; a shelf of
/// crocks, a barrel with a cheese on its lid, a churn, onion strings and herbs in the pantry; a
/// picture on the landing; a rug, a peg rail, a stool and a candlestick in the chamber; a
/// spinning wheel, a crate and a basket in the garret. Each stands in its room's frame of the
/// building, its back to the wall it names.
pub const COTTAGE_THINGS: [Hand; 25] = [
    // The hall: a peg rail and a bench under it on the back wall, east of the back door.
    Hand::new(
        "hall-pegs",
        "village:peg-rail",
        "hall",
        [4.67, G + 1.6, 7.0],
        180.0,
        3,
    ),
    Hand::new(
        "hall-bench",
        "village:bench",
        "hall",
        [4.67, G, 7.0],
        180.0,
        4,
    )
    .params(&[("length", Param::Float(1.0))]),
    Hand::new(
        "hall-basket",
        "village:basket",
        "hall",
        [2.75, G, 6.97],
        190.0,
        5,
    ),
    // The parlour: the hearth's irons and logs, two candlesticks on its mantel's ledge.
    Hand::new(
        "parlour-irons",
        "village:fire-irons",
        "parlour",
        [9.56, G, 0.85],
        -90.0,
        6,
    ),
    Hand::new(
        "parlour-logs",
        "village:log-basket",
        "parlour",
        [9.58, G, 3.55],
        -90.0,
        7,
    ),
    Hand::new(
        "parlour-candle-0",
        "village:candlestick",
        "parlour",
        [9.01, G + 1.18, 1.55],
        -90.0,
        8,
    ),
    Hand::new(
        "parlour-candle-1",
        "village:candlestick",
        "parlour",
        [9.01, G + 1.18, 2.65],
        -90.0,
        9,
    ),
    Hand::new(
        "parlour-picture",
        "village:picture",
        "parlour",
        [8.6, G + 1.45, 4.13],
        180.0,
        10,
    )
    .params(&[("cell", Param::Int(1))]),
    Hand::new(
        "parlour-stool",
        "village:stool",
        "parlour",
        [8.2, G, 3.3],
        15.0,
        11,
    ),
    Hand::new(
        "parlour-rug",
        "village:rug",
        "parlour",
        [7.55, G, 1.475],
        0.0,
        12,
    )
    .params(&[("width", Param::Float(1.8)), ("depth", Param::Float(1.25))]),
    // The pantry: a shelf over a barrel on the back wall, a churn in the corner, herbs and
    // onions hung up, a cheese on the barrel's lid.
    Hand::new(
        "pantry-shelf",
        "village:shelf",
        "pantry",
        [6.1, G + 1.55, 7.0],
        180.0,
        13,
    ),
    Hand::new(
        "pantry-barrel",
        "village:barrel",
        "pantry",
        [6.35, G, 7.0],
        180.0,
        14,
    )
    .params(&[
        ("size", Param::Choice("barrel")),
        ("weathered", Param::Bool(false)),
    ]),
    Hand::new(
        "pantry-cheese",
        "village:cheese",
        "pantry",
        [0.0; 3],
        180.0,
        15,
    )
    .params(&[("diameter", Param::Float(0.22))])
    .states(&[("cut", "wedge")])
    .on("pantry-barrel", "top"),
    Hand::new(
        "pantry-churn",
        "village:butter-churn",
        "pantry",
        [5.72, G, 7.0],
        180.0,
        16,
    ),
    Hand::new(
        "pantry-herbs",
        "village:herb-bundle",
        "pantry",
        [6.74, G + 1.3, 7.0],
        180.0,
        17,
    ),
    Hand::new(
        "pantry-onions-0",
        "village:onion-string",
        "pantry",
        [9.6, G + 1.25, 6.42],
        -90.0,
        18,
    ),
    Hand::new(
        "pantry-onions-1",
        "village:onion-string",
        "pantry",
        [9.6, G + 1.25, 6.66],
        -90.0,
        19,
    ),
    // The landing: a picture on the partition.
    Hand::new(
        "landing-picture",
        "village:picture",
        "landing",
        [4.43, U + 1.5, 3.9],
        -90.0,
        20,
    )
    .params(&[("cell", Param::Int(4))]),
    // The chamber: a rug, a peg rail on the partition, a stool by the bed with a candlestick.
    Hand::new(
        "chamber-rug",
        "village:rug",
        "chamber",
        [6.5, U, 1.375],
        0.0,
        21,
    )
    .params(&[("width", Param::Float(1.8)), ("depth", Param::Float(1.25))]),
    Hand::new(
        "chamber-pegs",
        "village:peg-rail",
        "chamber",
        [4.57, U + 1.6, 3.4],
        90.0,
        22,
    ),
    Hand::new(
        "chamber-stool",
        "village:stool",
        "chamber",
        [7.2, U, 2.98],
        0.0,
        23,
    )
    .params(&STOOL),
    Hand::new(
        "chamber-candle",
        "village:candlestick",
        "chamber",
        [7.2, U + 0.421, 3.08],
        0.0,
        24,
    ),
    // The garret: a spinning wheel by the back wall, a crate, a basket.
    Hand::new(
        "garret-wheel",
        "village:spinning-wheel",
        "garret",
        [5.3, U, 7.0],
        180.0,
        25,
    ),
    Hand::new(
        "garret-crate",
        "village:crate",
        "garret",
        [9.1, U, 7.0],
        180.0,
        26,
    )
    .params(&[
        ("width", Param::Float(0.8)),
        ("depth", Param::Float(0.6)),
        ("height", Param::Float(0.5)),
        ("stack", Param::Int(1)),
    ]),
    Hand::new(
        "garret-basket",
        "village:basket",
        "garret",
        [8.0, U, 4.62],
        0.0,
        27,
    ),
];

/// What the cottage piles and leans by hand: sacks in two piles in the pantry, a broom in the
/// hall's corner by the front door.
pub const COTTAGE_HEAPS: [HandHeap; 3] = [
    HandHeap {
        id: "pantry-sacks-0",
        room: "pantry",
        roles: &[("sack", 1.0)],
        count: [3, 3],
        how: "pile",
        at: [8.79, G, 6.7],
        yaw: 180.0,
        size: [1.6, 0.6],
        seed: 31,
    },
    HandHeap {
        id: "pantry-sacks-1",
        room: "pantry",
        roles: &[("sack", 1.0)],
        count: [2, 3],
        how: "pile",
        at: [9.3, G, 5.72],
        yaw: -90.0,
        size: [0.9, 0.6],
        seed: 32,
    },
    HandHeap {
        id: "hall-broom",
        room: "hall",
        roles: &[("broom", 1.0)],
        count: [1, 1],
        how: "lean",
        at: [5.15, G, 0.15],
        yaw: 0.0,
        size: [0.3, 0.3],
        seed: 33,
    },
];

/// The cottage's rooms as the things see them: plan rings (room lines), floors and the merge
/// group each storey's things go in.
#[must_use]
pub fn rooms() -> Vec<ashlar::furnish::FurnishRoom> {
    use ashlar::furnish::{FurnishRoom, RoomKind};
    let room = |id: &str, kind, [x0, z0]: [f64; 2], [x1, z1]: [f64; 2], upper: bool| FurnishRoom {
        id: id.into(),
        kind,
        group: Some(if upper { "upper" } else { "ground" }.into()),
        ring: vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]],
        floor: if upper { UPPER_Y } else { GROUND_Y },
        height: if upper { UPPER_CLEAR } else { GROUND_CLEAR },
        openings: Vec::new(),
    };
    vec![
        room("hall", RoomKind::Hall, [0.0, 0.0], [5.4, D], false),
        room("parlour", RoomKind::Living, [5.4, 0.0], [W, 4.2], false),
        room("pantry", RoomKind::Store, [5.4, 4.2], [W, D], false),
        room("landing", RoomKind::Hall, [0.0, 0.0], [4.5, D], true),
        room("chamber", RoomKind::Bedroom, [4.5, 0.0], [W, 4.2], true),
        room("garret", RoomKind::Store, [4.5, 4.2], [W, D], true),
    ]
}

/// Every thing the cottage is dressed with, before it is merged: the hand table and heaps,
/// books on the parlour's and the landing's shelves, the hall table laid, and what the things
/// hold.
///
/// # Errors
///
/// What a family, an arrangement or a socket refuses.
pub fn things(building: &Building) -> Result<Vec<ashlar_things::Placement>, ValidationError> {
    use crate::things::{self, Style};
    use ashlar_things::{Dressing, SurfaceRequest, dress_contents, on_surface};
    let kit = things::kit(Style::Village);
    let rules = things::rules(Style::Village);
    let arrangement = |id: &str| {
        rules
            .iter()
            .find(|rule| rule.id == id)
            .map(|rule| rule.arrangement.clone())
            .expect("a reference rule")
    };
    let mut placements = crate::furnishings::hand_placements(&COTTAGE_THINGS, &kit);
    for heap in &COTTAGE_HEAPS {
        placements.extend(heap.placements(&kit)?);
    }
    let mut seed = 50;
    let mut surface = |host: &str, socket: &str, rule: &str| -> Result<Vec<_>, ValidationError> {
        seed += 1;
        on_surface(
            building,
            &SurfaceRequest {
                id: rule.into(),
                host: host.into(),
                socket: socket.into(),
                arrangement: arrangement(rule),
                tidiness: 0.6,
                seed,
            },
            &kit,
        )
    };
    // Books on the shelves at eye height: a full bookcase is two hundred books, and the
    // cottage's triangles are better spent on its rooms.
    for (shelf, k) in [
        ("parlour_shelf", 1),
        ("parlour_shelf", 2),
        ("landing_shelf", 2),
    ] {
        placements.extend(surface(shelf, &format!("shelf-{k}"), "shelf-books")?);
    }
    placements.extend(surface("hall_table", "top", "table-settings")?);
    let household = ashlar_things::Household::new("weaver", 0.5, 0.55, 12);
    let dressing = Dressing {
        density: 1.0,
        tidiness: 0.6,
        seed: 12,
    };
    let contents = dress_contents(
        &placements,
        &things::rules::content_rules(Style::Village, &household),
        &kit,
        &dressing,
    )?;
    placements.extend(contents);
    Ok(crate::parametric::uncrowded(placements, &rooms(), &kit))
}

/// The cottage with its things merged into it.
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

/// The rotation that lays a slope part's `+X` along the eave (`eave`) and its
/// `+Z` up the slope (`up_slope`), with `+Y` its outward normal. A slope part
/// is authored flat, so box UVs lay tile courses along the eave in metres
/// whatever the pitch.
fn slope_frame(eave: DVec3, up_slope: DVec3) -> DQuat {
    let normal = up_slope.cross(eave);
    DQuat::from_mat3(&DMat3::from_cols(eave, normal, up_slope))
}

/// A roof slope authored flat: `x` along the eave from `0` to `length`, `z` up
/// the slope from the eave edge to `slope`, the tile surface at `y = 0`.
struct SlopeSpec {
    id: &'static str,
    length: f64,
    slope: f64,
    /// First and last rafter position along the eave.
    rafters: [f64; 2],
    rafter_spacing: f64,
    rafter_length: f64,
    /// A bargeboard at `x = 0` and at `x = length`.
    barges: [bool; 2],
    barge_depth: f64,
}

fn roof_slope(spec: &SlopeSpec) -> Result<Part, ValidationError> {
    let SlopeSpec { length, slope, .. } = *spec;
    let tiles = Geometry::cuboid([length, TILE_T, slope]).placed(Pose::at([0.0, -TILE_T, 0.0]));

    // The deck runs into a bargeboard, or stops 10 mm short of an end
    // without one, so its end never shares the tiles' end plane.
    let deck_x0 = if spec.barges[0] {
        TILE_LAP + 0.015
    } else {
        0.01
    };
    let deck_x1 = if spec.barges[1] {
        length - TILE_LAP - 0.015
    } else {
        length - 0.01
    };
    let deck = Geometry::cuboid([deck_x1 - deck_x0, DECK_T, slope - TILE_LAP]).placed(Pose::at([
        deck_x0,
        -TILE_T - DECK_T,
        TILE_LAP,
    ]));

    // Rafter feet: 75 x 130 mm at about 0.45 m centres.
    let rafter_h = 0.13;
    let [r0, r1] = spec.rafters;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive rafter count"
    )]
    let count = ((r1 - r0) / spec.rafter_spacing).round().max(1.0) as u32 + 1;
    let step = (r1 - r0) / f64::from(count - 1);
    // Swept down the slope with their arrises chamfered 8 mm, so the beam
    // oak's grain runs along each (see [`Oak`]), from the end buried in the
    // wall to the foot under the eave, each its own stretch of timber.
    let mid_y = -TILE_T - DECK_T - rafter_h * 0.5;
    let rafters: Vec<Oak> = (0..count)
        .map(|i| {
            let x = r0 + step * f64::from(i);
            let top = DVec3::new(x, mid_y, TILE_LAP + spec.rafter_length);
            Oak::swept(
                &chamfered_section(top, DVec3::X, DVec3::Y, [0.075, rafter_h], 0.008),
                top,
                DVec3::new(x, mid_y, TILE_LAP),
            )
        })
        .collect();

    // Barge boards, swept down the verge from the ridge so their grain runs
    // along them, 3 mm short of the slope's ends so neither end face lies on
    // the end planes of the deck and the tiles.
    let barge = |x: f64| {
        let top = DVec3::new(
            x + 0.0175,
            -TILE_T - spec.barge_depth * 0.5 + 0.005,
            slope - 0.003,
        );
        Oak::swept(
            &chamfered_section(top, DVec3::X, DVec3::Y, [0.035, spec.barge_depth], 0.006),
            top,
            DVec3::new(top.x, top.y, 0.003),
        )
    };
    let barges: Vec<Oak> = [
        spec.barges[0].then(|| barge(TILE_LAP)),
        spec.barges[1].then(|| barge(length - TILE_LAP - 0.035)),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut part = Part::builder(spec.id)
        .element(
            Element::new("tiles", tiles, "roof")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("deck", deck, "timber_frame")
                .uv(UvMode::Box)
                .standalone(),
        );
    if let Some((geometry, perimeter)) = fuse_oak(rafters) {
        part = part.element(
            Element::new("rafter_feet", geometry, "frame_oak")
                .uv(UvMode::Intrinsic)
                .uv_transform(UvTransform::default().scaled([1.0, perimeter]))
                .standalone(),
        );
    }
    if let Some((geometry, perimeter)) = fuse_oak(barges) {
        part = part.element(
            Element::new("bargeboards", geometry, "frame_oak")
                .uv(UvMode::Intrinsic)
                .uv_transform(UvTransform::default().scaled([1.0, perimeter]))
                .standalone()
                .far(),
        );
    }
    part.build()
}

/// Weathered stone plinth, 0.50 m high and 75 mm proud, run round the house
/// as two sweeps that stop at the door reveals.
fn build_stone_plinth() -> Result<Part, ValidationError> {
    // Profile `x` points out of the wall (the paths run clockwise seen from
    // above, so the sweep's right hand is outward) and `y` up.
    let profile = [
        [0.0, 0.0],
        [PLINTH_OUT, 0.0],
        [PLINTH_OUT, PLINTH_TOP - 0.08],
        [PROUD + 0.005, PLINTH_TOP],
        [0.0, PLINTH_TOP],
    ];
    let front = OPENINGS[0].u();
    let back = OPENINGS[1].u();
    let west_run = Geometry::sweep(
        profile,
        [
            [front[0], 0.0, Z0],
            [X0, 0.0, Z0],
            [X0, 0.0, Z1],
            [back[0], 0.0, Z1],
        ],
    );
    let east_run = Geometry::sweep(
        profile,
        [
            [back[1], 0.0, Z1],
            [X1, 0.0, Z1],
            [X1, 0.0, Z0],
            [front[1], 0.0, Z0],
        ],
    );

    Part::builder("cottage:plinth")
        .element(
            Element::new("plinth", west_run.union(east_run), "stone_plinth")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Which way a framing member runs on its face.
#[derive(Clone, Copy)]
enum Run {
    /// Posts and studs.
    Up,
    /// Plates and rails.
    Along,
}

/// Members of the oak frame, by the way their grain runs.
#[derive(Default)]
struct Frame {
    /// Horizontal: sole plates, rails, collars.
    beams: Vec<Oak>,
    /// Vertical: corner, jamb, bay and king posts. They stand at every level
    /// of detail.
    posts: Vec<Oak>,
    /// Studs, one [`member_plate`] per row of a bay. They go at the far
    /// level, where a stud is under a pixel.
    studs: Vec<Oak>,
    /// Rails, one [`member_plate`] each. They go at the far level too.
    rails: Vec<Oak>,
    /// Braces and struts falling left to right along `u`, and rising.
    braces_down: Vec<Oak>,
    braces_up: Vec<Oak>,
    /// Lime-plaster infill panels between the members.
    infill: Vec<Geometry>,
}

/// One storey of framing: the posts stand from `bottom` to `top`, the rails
/// divide them into rows and each row has its stud pitch.
struct Tier {
    storey: usize,
    bottom: f64,
    top: f64,
    rails: &'static [[f64; 2]],
    pitches: &'static [f64],
    /// The row whose corner bays carry a brace instead of studs.
    braced_row: Option<usize>,
}

/// Ground storey: close studding on a sole plate, with a sill rail under the
/// windows and a head rail over windows and doors.
const GROUND_TIER: Tier = Tier {
    storey: 0,
    bottom: SOLE[1],
    top: GIRT[0],
    rails: &[[1.04, 1.22], [2.42, 2.60]],
    pitches: &[0.50, 0.55, 0.50],
    braced_row: None,
};

/// Upper storey: close studding under a sill rail, square panels with corner
/// braces above it up to the wall plate.
const UPPER_TIER: Tier = Tier {
    storey: 1,
    bottom: GIRT[1],
    top: PLATE[0],
    rails: &[[4.14, 4.32]],
    pitches: &[0.55, 1.15],
    braced_row: Some(1),
};

/// What occupies a bay between two posts.
#[derive(Clone, Copy)]
enum Bay {
    Wall,
    Door(f64),
    Window([f64; 2]),
    Blank,
}

/// A post on a face: `[u0, u1]`, the height it starts at, and whether it is
/// a corner post.
#[derive(Clone, Copy)]
struct Post {
    u: [f64; 2],
    bottom: f64,
    corner: bool,
}

#[allow(
    clippy::too_many_lines,
    reason = "one storey of one face: posts, bay posts, rails, studs, braces and infill in one pass"
)]
fn frame_tier(face: Face, tier: &Tier, frame: &mut Frame) {
    let [umin, umax] = face.span();
    let mut posts = vec![
        Post {
            u: [umin - PROUD, umin + CORNER],
            bottom: tier.bottom,
            corner: true,
        },
        Post {
            u: [umax - CORNER, umax + PROUD],
            bottom: tier.bottom,
            corner: true,
        },
    ];
    let openings: Vec<&Opening> = OPENINGS
        .iter()
        .filter(|op| op.face == face && op.storey == tier.storey)
        .collect();
    let blanks: Vec<[f64; 2]> = CHIMNEY_BLANKS
        .iter()
        .filter(|(storey, _)| face == Face::East && *storey == tier.storey)
        .map(|(_, span)| *span)
        .collect();
    for op in &openings {
        let [u0, u1] = op.u();
        let bottom = if op.door { PLINTH_TOP } else { tier.bottom };
        for u in [[u0 - JAMB, u0], [u1, u1 + JAMB]] {
            posts.push(Post {
                u,
                bottom,
                corner: false,
            });
        }
    }
    for [b0, b1] in &blanks {
        for u in [[b0 - JAMB, *b0], [*b1, b1 + JAMB]] {
            posts.push(Post {
                u,
                bottom: tier.bottom,
                corner: false,
            });
        }
    }
    posts.sort_by(|a, b| a.u[0].total_cmp(&b.u[0]));
    let mut merged: Vec<Post> = Vec::new();
    for post in posts {
        match merged.last_mut() {
            Some(last) if post.u[0] <= last.u[1] + 0.12 => {
                last.u[1] = last.u[1].max(post.u[1]);
                last.bottom = last.bottom.min(post.bottom);
                last.corner |= post.corner;
            }
            _ => merged.push(post),
        }
    }

    let classify = |a: f64, b: f64| -> Bay {
        for op in &openings {
            let [u0, u1] = op.u();
            if (a - u0).abs() < 1e-6 && (b - u1).abs() < 1e-6 {
                return if op.door {
                    Bay::Door(op.v()[1])
                } else {
                    Bay::Window(op.v())
                };
            }
        }
        if blanks
            .iter()
            .any(|[b0, b1]| (a - b0).abs() < 1e-6 && (b - b1).abs() < 1e-6)
        {
            return Bay::Blank;
        }
        Bay::Wall
    };

    // Intermediate posts where a plain wall bay runs too long.
    let mut all = Vec::new();
    for pair in merged.windows(2) {
        all.push(pair[0]);
        let (a, b) = (pair[0].u[1], pair[1].u[0]);
        if matches!(classify(a, b), Bay::Wall) && b - a > MAX_BAY {
            let n = ((b - a) / MAX_BAY).ceil();
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a handful of bay posts"
            )]
            for k in 1..n as u32 {
                let c = a + (b - a) * f64::from(k) / n;
                all.push(Post {
                    u: [c - BAY_POST * 0.5, c + BAY_POST * 0.5],
                    bottom: tier.bottom,
                    corner: false,
                });
            }
        }
    }
    if let Some(last) = merged.last() {
        all.push(*last);
    }

    for post in &all {
        frame
            .posts
            .push(face.member(Run::Up, post.u, [post.bottom, tier.top]));
    }

    let mut bounds = vec![tier.bottom];
    for rail in tier.rails {
        bounds.extend_from_slice(rail);
    }
    bounds.push(tier.top);
    let rows: Vec<[f64; 2]> = bounds.chunks(2).map(|pair| [pair[0], pair[1]]).collect();

    for pair in all.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        let (a, b) = (left.u[1], right.u[0]);
        if b - a < 0.05 {
            continue;
        }
        let bay = classify(a, b);
        if matches!(bay, Bay::Blank) {
            continue;
        }
        // Infill panels behind every member of the bay, round the opening if
        // it has one: their corners sit in the corners of posts, plates and
        // reveals, never under a rail or stud, so their baked sky visibility
        // is never read in the dark under a member.
        let panels: Vec<[f64; 2]> = match bay {
            Bay::Wall | Bay::Blank => vec![[tier.bottom, tier.top]],
            Bay::Window(v) => vec![[tier.bottom, v[0]], [v[1], tier.top]],
            Bay::Door(head) => vec![[head, tier.top]],
        };
        for panel in panels.into_iter().filter(|v| v[1] - v[0] > 0.05) {
            frame.infill.push(face.block(
                [a + INFILL_GAP, b - INFILL_GAP],
                [panel[0] + INFILL_GAP, panel[1] - INFILL_GAP],
                INFILL_W,
                0.0,
            ));
        }
        for rail in tier.rails {
            if let Bay::Door(head) = bay
                && rail[0] < head - 1e-6
            {
                continue;
            }
            if b - a < RAIL_PLATE_MIN {
                // Too short to stand as a plate through level 1.
                frame.beams.push(face.member(Run::Along, [a, b], *rail));
            } else {
                frame.rails.push(member_plate(
                    face,
                    Run::Along,
                    &[*rail],
                    [rail[0] - 0.10, rail[1] + 0.10],
                    [a, b],
                ));
            }
        }
        for (index, row) in rows.iter().enumerate() {
            match bay {
                Bay::Door(head) if row[0] < head - 1e-6 => continue,
                Bay::Window(v) if row[0] >= v[0] - 1e-6 && row[1] <= v[1] + 1e-6 => continue,
                _ => {}
            }
            if tier.braced_row == Some(index)
                && matches!(bay, Bay::Wall)
                && (left.corner || right.corner)
            {
                let braced = brace(face, [a, b], *row, left.corner);
                if left.corner {
                    frame.braces_down.push(braced);
                } else {
                    frame.braces_up.push(braced);
                }
                continue;
            }
            let pitch = tier.pitches[index];
            let panels = ((b - a + STUD) / pitch).round().max(1.0);
            let mut studs = Vec::new();
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a handful of studs"
            )]
            for k in 1..panels as u32 {
                // Hand-cut oak: each stud moves up to 25 mm off its mark and
                // is 140 to 180 mm wide, the same way every build.
                let seed = [
                    face as u64,
                    tier.storey as u64,
                    a.to_bits(),
                    row[0].to_bits(),
                    u64::from(k),
                ];
                let c = a + (b - a) * f64::from(k) / panels + 0.025 * jitter(seed, 0);
                let half = STUD * 0.5 + 0.01 * jitter(seed, 1);
                studs.push([c - half, c + half]);
            }
            if !studs.is_empty() {
                frame
                    .studs
                    .push(member_plate(face, Run::Up, &studs, [a, b], *row));
            }
        }
    }
}

/// The shortest bay whose rails stand as a [`member_plate`]: a shorter one
/// would be thinner than level 1's 35 cm along the rail.
const RAIL_PLATE_MIN: f64 = 0.40;

/// Members of one bay as a single solid: a plate over `across` (`u` for
/// studs, `v` for rails) and `along`, with the gaps between `members` cut
/// out. Each cutter flares at the front, so every member keeps the chamfered
/// arrises of a [`Face::member`].
///
/// Levels of detail judge a union member by its own size, and a lone stud or
/// rail is thinner than level 1's 35 cm. As one plate the members are judged
/// by the plate's narrower side: a row of studs by the row (0.36 to 1.35 m
/// tall, at least 0.59 m wide), a rail by the 0.38 m band it is cut from.
/// So they stand through level 1 and go at level 2's 1.5 m. Every gap cutter
/// is 0.545 m deep and at least 0.45 m along, so level 1 never drops one and
/// fills a gap.
fn member_plate(
    face: Face,
    run: Run,
    members: &[[f64; 2]],
    across: [f64; 2],
    along: [f64; 2],
) -> Oak {
    let point = |a: f64, l: f64, w: f64| match run {
        Run::Up => face.point(a, l, w),
        Run::Along => face.point(l, a, w),
    };
    // Swept along the members, so each one cut from it keeps U along its
    // length and its own stretch of the plate's V across it.
    let at = |a: f64, l: f64, w: f64| DVec3::from(point(a, l, w));
    let mid = f64::midpoint(across[0], across[1]);
    let plate = Oak::swept(
        &[
            at(across[0], along[0], 0.0),
            at(across[1], along[0], 0.0),
            at(across[1], along[0], PROUD),
            at(across[0], along[0], PROUD),
        ],
        at(mid, along[0], PROUD * 0.5),
        at(mid, along[1], PROUD * 0.5),
    );
    let mut gaps = Vec::with_capacity(members.len() + 1);
    let mut cursor = across[0] - 0.05;
    for [m0, m1] in members {
        gaps.push([cursor, *m0]);
        cursor = *m1;
    }
    gaps.push([cursor, across[1] + 0.05]);
    // The gaps are swept along the members from the plate's own grain
    // origin, so the reveals they cut, a stud's sides, carry the same U as
    // its face.
    let start = plate.origin - at(mid, along[0], PROUD * 0.5);
    let high = along[1] + 0.05;
    let flare = ARRIS + 0.01;
    let cutters = gaps.into_iter().map(|[g0, g1]| {
        // Widening slightly towards the front, so a stud's sides lean in a
        // degree or so and catch the light at its arrises.
        let section = [
            (g0, -0.5),
            (g1, -0.5),
            (g1 + flare, PROUD + 0.01),
            (g0 - flare, PROUD + 0.01),
        ]
        .map(|(a, w)| at(a, along[0], w) + start);
        let run = at(mid, high, 0.0) - at(mid, along[0], 0.0) - start;
        Geometry::sweep_section(section.map(|p| p.to_array()), run.to_array())
    });
    Oak {
        solid: plate.solid.subtract(Geometry::union_all(cutters)),
        ..plate
    }
}

/// A deterministic value in `[-1, 1]` from a few words of seed and a channel.
fn jitter(seed: [u64; 5], channel: u64) -> f64 {
    let mut h = 0x9e37_79b9_7f4a_7c15_u64 ^ channel;
    for word in seed {
        h = (h ^ word).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 31;
    }
    #[expect(clippy::cast_precision_loss, reason = "53 bits of a hash")]
    let unit = (h >> 11) as f64 / (1_u64 << 53) as f64;
    unit * 2.0 - 1.0
}

/// A straight brace across a bay, corner to corner, cut square against the
/// post at its top and the rail at its foot. `from_left` puts the top at the
/// bay's left post. With the angle `atan(h / w)` the two long sides are
/// parallel and `BRACE` apart.
fn brace(face: Face, u: [f64; 2], v: [f64; 2], from_left: bool) -> Oak {
    let width = u[1] - u[0];
    let height = v[1] - v[0];
    let angle = height.atan2(width);
    let along_rail = BRACE / angle.sin();
    let along_post = BRACE / angle.cos();
    // Both cut ends run 5 mm on into the post and rail they meet, so no end
    // face lies on the edge of the infill panel behind.
    let e = 0.005;
    let rise = e * height / width;
    let run = e * width / height;
    let outline = if from_left {
        [
            [u[0] - e, v[1] + rise],
            [u[0] - e, v[1] - along_post + rise],
            [u[1] - along_rail + run, v[0] - e],
            [u[1] + run, v[0] - e],
        ]
    } else {
        [
            [u[1] + e, v[1] + rise],
            [u[1] + e, v[1] - along_post + rise],
            [u[0] + along_rail - run, v[0] - e],
            [u[0] - run, v[0] - e],
        ]
    };
    // Bedded on the infill and 3 mm short of the post faces, so it shares no
    // face plane with the panel behind it or the members it runs into.
    let w = [INFILL_W[1] - 0.005, PROUD - 0.003];
    let cut = face.prism(&outline, w);
    // Swept down its centre line, which runs through the middles of its two
    // cut ends, from 0.1 m past one to 0.1 m past the other, and cut by the
    // outline. The sweep is a millimetre inside the outline all round, so
    // its long faces, front and back are the sweep's and only the cut ends
    // are the outline's.
    let middle = |a: [f64; 2], b: [f64; 2]| [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
    let top = middle(outline[0], outline[1]);
    let foot = middle(outline[2], outline[3]);
    let length = (foot[0] - top[0]).hypot(foot[1] - top[1]);
    let dir = [(foot[0] - top[0]) / length, (foot[1] - top[1]) / length];
    let side = [-dir[1], dir[0]];
    let half = BRACE * 0.5 - 0.001;
    let start = [top[0] - dir[0] * 0.1, top[1] - dir[1] * 0.1];
    let end = [foot[0] + dir[0] * 0.1, foot[1] + dir[1] * 0.1];
    let at = |p: [f64; 2], s: f64, depth: f64| {
        DVec3::from(face.point(p[0] + side[0] * s, p[1] + side[1] * s, depth))
    };
    let (w0, w1) = (w[0] + 0.001, w[1] - 0.001);
    let mid_w = f64::midpoint(w0, w1);
    Oak::swept(
        &[
            at(start, -half, w0),
            at(start, half, w0),
            at(start, half, w1),
            at(start, -half, w1),
        ],
        at(start, 0.0, mid_w),
        at(end, 0.0, mid_w),
    )
    .intersect(cut)
}

/// The east gable's chimney seen from the wall: the stone middle stage to
/// 6.15 m, its set-off to 6.50 m and the brick shaft above, each 2 mm
/// fuller than the stack so the gable infill stops on the stack's faces.
fn chimney_envelope(face: Face) -> Geometry {
    let w = [-0.02, 0.70];
    let band = |half: f64, v: [f64; 2]| {
        face.block(
            [CHIMNEY_Z - half - 0.002, CHIMNEY_Z + half + 0.002],
            v,
            w,
            0.0,
        )
    };
    Geometry::union_all([
        band(0.64, [EAVE_Y - 0.1, 6.15]),
        face.prism(
            &[
                [CHIMNEY_Z - 0.642, 6.149],
                [CHIMNEY_Z + 0.642, 6.149],
                [CHIMNEY_Z + 0.462, 6.501],
                [CHIMNEY_Z - 0.462, 6.501],
            ],
            w,
        ),
        band(0.46, [6.50, 10.5]),
    ])
}

/// The gable framing above the wall plate: king post, collar, studs and
/// raking struts, all clipped to the triangle under the roof deck.
fn frame_gable(face: Face, frame: &mut Frame) {
    let apex = EAVE_Y + rise_under();
    let clip = || {
        face.prism(
            &[[Z0, EAVE_Y], [Z1, EAVE_Y], [RIDGE_Z, apex]],
            [-0.01, PROUD + 0.01],
        )
    };
    let (_, _, tan) = pitch();
    let collar = [EAVE_Y + 1.62, EAVE_Y + 1.80];
    let king = [RIDGE_Z - 0.11, RIDGE_Z + 0.11];
    let chimney = face == Face::East;

    let mut plates = Vec::new();
    let mut verticals = vec![king];
    for k in 1..6 {
        for side in [-1.0, 1.0] {
            let c = RIDGE_Z + side * f64::from(k) * 0.62;
            // Height of the rake over the stud's outer edge.
            let outer = (c - RIDGE_Z).abs() + STUD * 0.5;
            if (RIDGE_Z - Z0 - outer) * tan < 0.35 {
                continue;
            }
            let stud = [c - STUD * 0.5, c + STUD * 0.5];
            // A stud wholly behind the chimney shaft is never seen.
            if chimney && (c - CHIMNEY_Z).abs() + STUD * 0.5 < 0.46 {
                continue;
            }
            // Each gable stud is its own plate, 0.5 m wide: through level 1,
            // gone at level 2 (see `member_plate`).
            plates.push(member_plate(
                face,
                Run::Up,
                &[stud],
                [c - 0.25, c + 0.25],
                [EAVE_Y, collar[0]],
            ));
            verticals.push(stud);
        }
    }
    // Infill between the studs under the collar, and either side of the
    // king post above it, all clipped to the triangle with the members. On
    // the east gable it stops on the chimney's faces: a panel running behind
    // the stack has corners under it, baked black.
    verticals.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut cells = Vec::new();
    let mut cursor = Z0;
    for [s0, s1] in &verticals {
        cells.push(face.block([cursor, *s0], [EAVE_Y, collar[0]], INFILL_W, 0.0));
        cursor = *s1;
    }
    cells.push(face.block([cursor, Z1], [EAVE_Y, collar[0]], INFILL_W, 0.0));
    cells.push(face.block([Z0, king[0]], [collar[1], apex], INFILL_W, 0.0));
    cells.push(face.block([king[1], Z1], [collar[1], apex], INFILL_W, 0.0));
    let mut infill = Geometry::union_all(cells).intersect(clip());
    if chimney {
        infill = infill.subtract(chimney_envelope(face));
    }
    frame.infill.push(infill);
    frame
        .posts
        .push(face.member(Run::Up, king, [EAVE_Y, apex]).intersect(clip()));
    if let Some(studs) = Oak::union(plates) {
        frame.studs.push(studs.intersect(clip()));
    }
    // The collar is tenoned into the king post either side, so the two never
    // share a face plane with their grain crossed.
    for span in [[Z0, king[0]], [king[1], Z1]] {
        frame
            .beams
            .push(face.member(Run::Along, span, collar).intersect(clip()));
    }
    let strut_top = collar[1] + 0.80;
    frame.braces_up.push(
        brace(
            face,
            [RIDGE_Z - 0.95, king[0]],
            [collar[1], strut_top],
            false,
        )
        .intersect(clip()),
    );
    frame.braces_down.push(
        brace(
            face,
            [king[1], RIDGE_Z + 0.95],
            [collar[1], strut_top],
            true,
        )
        .intersect(clip()),
    );
}

/// Moulded bressummer and wall plate, each one closed sweep round the house
/// with its corners mitred, standing further proud than the studs.
fn girt_and_plate() -> [Oak; 2] {
    // Clockwise seen from above: the sweep's right hand, profile `+x`, is
    // outward on every side.
    let ring = |y: f64| [[X1, y, Z0], [X0, y, Z0], [X0, y, Z1], [X1, y, Z1]];
    let closed = |profile: &[[f64; 2]], y: f64| Oak {
        solid: Geometry::sweep_closed(profile.iter().copied(), ring(y)),
        perimeter: outline_length(profile.iter().map(|&[x, y]| DVec3::new(x, y, 0.0))),
        origin: DVec3::from(ring(y)[0]),
    };
    let girt_h = GIRT[1] - GIRT[0];
    let girt = closed(
        &[
            [0.0, 0.0],
            [0.040, 0.0],
            [0.052, 0.008],
            [0.058, 0.022],
            [0.060, 0.040],
            [0.060, girt_h - 0.012],
            [0.048, girt_h],
            [0.0, girt_h],
        ],
        GIRT[0],
    );
    let plate_h = PLATE[1] - PLATE[0];
    let plate = closed(
        &[
            [0.0, 0.0],
            [0.038, 0.0],
            [0.050, 0.012],
            [0.050, plate_h],
            [0.0, plate_h],
        ],
        PLATE[0],
    );
    [girt, plate]
}

/// The oak frame of one storey on all four faces: the ground storey (`0`)
/// with its sole plates and the bressummer, the upper one (`1`) with the
/// wall plate, and the two gables (`2`), which go with the roof.
fn build_oak_frame(storey: usize) -> Result<Part, ValidationError> {
    let mut frame = Frame::default();
    let [girt, plate] = girt_and_plate();
    match storey {
        0 => {
            for face in Face::ALL {
                frame_tier(face, &GROUND_TIER, &mut frame);
                // Sole plate on the plinth, broken where a door comes down to the floor.
                let [umin, umax] = face.span();
                let mut cursor = umin - PROUD;
                for op in OPENINGS.iter().filter(|op| op.face == face && op.door) {
                    let [u0, u1] = op.u();
                    frame
                        .beams
                        .push(face.member(Run::Along, [cursor, u0 - JAMB], SOLE));
                    cursor = u1 + JAMB;
                }
                frame
                    .beams
                    .push(face.member(Run::Along, [cursor, umax + PROUD], SOLE));
            }
            frame.beams.push(girt);
        }
        1 => {
            for face in Face::ALL {
                frame_tier(face, &UPPER_TIER, &mut frame);
            }
            frame.beams.push(plate);
        }
        _ => {
            frame_gable(Face::West, &mut frame);
            frame_gable(Face::East, &mut frame);
        }
    }

    // Every member is swept along its length, so its intrinsic U is the
    // grain's direction; V is scaled to metres (see [`Oak`]). The posts,
    // plates, girt and braces are the frame's pattern and stand at every
    // level of detail; the studs and rails go at the far level by their
    // plates' size.
    let mut part = Part::builder(format!("cottage:framing-{storey}"));
    for (id, members, far) in [
        ("oak_beams", frame.beams, true),
        ("oak_posts", frame.posts, true),
        ("oak_studs", frame.studs, false),
        ("oak_rails", frame.rails, false),
        ("oak_braces_down", frame.braces_down, true),
        ("oak_braces_up", frame.braces_up, true),
    ] {
        if let Some((geometry, perimeter)) = fuse_oak(members) {
            let element = Element::new(id, geometry, "frame_oak")
                .uv(UvMode::Intrinsic)
                .uv_transform(UvTransform::default().scaled([1.0, perimeter]))
                .standalone();
            part = part.element(if far { element.far() } else { element });
        }
    }
    // The infill stands at every level: the cooked file bakes sky visibility
    // from level 0's occluders, so a bare wall face whose corners lie under
    // posts would bake dark once the panels were gone.
    if let Some(infill) = fuse(frame.infill) {
        part = part.element(
            Element::new("infill", infill, "facade")
                .uv(UvMode::Box)
                .standalone()
                .far(),
        );
    }
    part.build()
}

/// One solid from any number of members, or none.
fn fuse(mut members: Vec<Geometry>) -> Option<Geometry> {
    match members.len() {
        0 => None,
        1 => members.pop(),
        _ => Some(Geometry::union_all(members)),
    }
}

/// Leaded casements: an oak frame set back in the reveal, mullions (and a
/// transom on the tall upper lights), lead cames over 0.16 x 0.21 m quarries,
/// glass between the cames, and a weathered oak sill with horns.
#[allow(
    clippy::too_many_lines,
    reason = "a casement's frame, mullions, transom, cames, sill and glass together"
)]
fn build_windows(storey: usize) -> Result<Part, ValidationError> {
    let mut joinery = Vec::new();
    let mut frames = Vec::new();
    let mut leading = Vec::new();
    let mut glazing = Vec::new();
    for op in OPENINGS.iter().filter(|op| !op.door && op.storey == storey) {
        let face = op.face;
        let [u0, u1] = op.u();
        let [v0, v1] = op.v();
        let f = CASE_F;
        // Frame ring, let 10 mm into the reveal so no face lies on the plaster:
        // oak members swept along their length, as the frame's are.
        frames.push(face.timber(
            Run::Up,
            [u0 - 0.01, u0 + f],
            [v0 - 0.01, v1 + 0.01],
            CASE_W,
            0.006,
        ));
        frames.push(face.timber(
            Run::Up,
            [u1 - f, u1 + 0.01],
            [v0 - 0.01, v1 + 0.01],
            CASE_W,
            0.006,
        ));
        frames.push(face.timber(
            Run::Along,
            [u0 + f, u1 - f],
            [v1 - f, v1 + 0.01],
            CASE_W,
            0.006,
        ));
        frames.push(face.timber(
            Run::Along,
            [u0 + f, u1 - f],
            [v0 - 0.01, v0 + f],
            CASE_W,
            0.006,
        ));

        let lights = if op.width >= 1.25 { 3.0 } else { 2.0 };
        let mullion = 0.06;
        let (iu0, iu1) = (u0 + f, u1 - f);
        let light_w = (iu1 - iu0 - (lights - 1.0) * mullion) / lights;
        let mut columns = Vec::new();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "two or three lights"
        )]
        for k in 0..lights as u32 {
            let a = iu0 + f64::from(k) * (light_w + mullion);
            columns.push([a, a + light_w]);
            if k > 0 {
                frames.push(face.timber(
                    Run::Up,
                    [a - mullion, a],
                    [v0 + f - 0.02, v1 - f + 0.02],
                    MULLION_W,
                    0.004,
                ));
            }
        }
        let (iv0, iv1) = (v0 + f, v1 - f);
        let rows = if op.height() > 1.25 {
            let transom = [iv1 - 0.38 - 0.06, iv1 - 0.38];
            frames.push(face.timber(
                Run::Along,
                [iu0 - 0.02, iu1 + 0.02],
                transom,
                TRANSOM_W,
                0.004,
            ));
            vec![[iv0, transom[0]], [transom[1], iv1]]
        } else {
            vec![[iv0, iv1]]
        };
        for [a, b] in &columns {
            for [c, d] in &rows {
                let across = ((b - a) / 0.16).round().max(1.0);
                let up = ((d - c) / 0.21).round().max(1.0);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a handful of cames"
                )]
                for k in 1..across as u32 {
                    let x = a + (b - a) * f64::from(k) / across;
                    leading.push(face.block(
                        [x - CAME * 0.5, x + CAME * 0.5],
                        [c - 0.008, d + 0.008],
                        LEAD_W,
                        0.0,
                    ));
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a handful of cames"
                )]
                for k in 1..up as u32 {
                    let y = c + (d - c) * f64::from(k) / up;
                    leading.push(face.block(
                        [a - 0.008, b + 0.008],
                        [y - CAME * 0.5, y + CAME * 0.5],
                        [LEAD_W[0] + 0.001, LEAD_W[1] - 0.001],
                        0.0,
                    ));
                }
            }
        }

        // Weathered sill: 75 mm out past the plaster, falling 25 mm to the
        // front, horns running 60 mm past the opening onto the jamb posts.
        joinery.push(sill(face, [u0 - 0.06, u1 + 0.06], v0));

        // The pane's size as a level judges it: the middle of its three
        // extents, which is the lesser of its width and height.
        let pane_size = (u1 - u0 - 0.02).min(v1 - v0 - 0.02);
        glazing.push((
            op.id,
            face.block([u0 + 0.01, u1 - 0.01], [v0 + 0.01, v1 - 0.01], GLASS_W, 0.0),
            pane_size,
        ));
    }

    let mut part = Part::builder(format!("cottage:windows-{storey}"))
        .element(
            Element::new("casements", Geometry::union_all(joinery), "timber_frame")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("leading", Geometry::union_all(leading), "metal")
                .uv(UvMode::Box)
                .standalone(),
        );
    if let Some(frames) = Oak::union(frames) {
        part = part.element(oak_element("casement_frames", frames));
    }
    // The clear pane is level 0's alone. From level 1 the same pane in slot
    // `glass_far` stands in for it, interior mapped, because the rooms behind
    // it are dropped there and clear glass would show an empty shell. The far
    // pane ends where the clear pane used to, at its own size.
    for (id, glass, pane_size) in glazing {
        part = part
            .element(
                Element::new(format!("glass_{id}"), glass.clone(), "glass")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .standalone()
                    .lod_size(0.0),
            )
            .element(
                Element::new(format!("glass_far_{id}"), glass, "glass_far")
                    .uv(UvMode::Box)
                    .standalone()
                    .stand_in(StandIn::from_size(0.0))
                    .lod_size(pane_size),
            );
    }
    part.build()
}

/// A weathered oak sill under a casement: a wedge in section, `u` across.
fn sill(face: Face, u: [f64; 2], v0: f64) -> Geometry {
    let section = [
        // (w, v): back top, front top, front bottom, back bottom.
        [-0.075, v0 + 0.012],
        [0.075, v0 - 0.013],
        [0.075, v0 - 0.05],
        [-0.075, v0 - 0.05],
    ];
    Geometry::hull(
        section
            .iter()
            .flat_map(|&[w, v]| [face.point(u[0], v, w), face.point(u[1], v, w)]),
    )
}

/// How far an exterior door opens into the house, in radians: past square,
/// so the leaf lies back toward the wall inside.
const DOOR_OPEN: f64 = 1.75;

/// Ledged plank doors set 65 mm back in their reveals, with strap hinges on
/// pintles, a ring handle and a latch plate.
///
/// Each door is two elements, `leaf_<id>` and `iron_<id>`, on a hinge named
/// after its opening. The leaves are authored shut, so a shut door blocks
/// its doorway and shuts its portal; the hinge opens it inward by
/// [`DOOR_OPEN`]. The plan's own shut leaf stands in for the doorway from the
/// first coarse level, so both elements end at level zero.
fn build_doors() -> Result<Part, ValidationError> {
    let mut part = Part::builder("cottage:doors");
    for op in OPENINGS.iter().filter(|op| op.door) {
        let mut boards = Vec::new();
        let mut iron = Vec::new();
        let face = op.face;
        let [u0, u1] = op.u();
        let [v0, v1] = op.v();
        let leaf_w = [-0.115, -0.065];
        let (a, b) = (u0 + 0.004, u1 - 0.004);
        let planks = ((b - a) / 0.19).round().max(2.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "five planks"
        )]
        for k in 0..planks as u32 {
            let p0 = a + (b - a) * f64::from(k) / planks;
            let p1 = a + (b - a) * f64::from(k + 1) / planks;
            boards.push(face.block([p0, p1], [v0 + 0.004, v1 - 0.004], leaf_w, 0.007));
        }
        // Ledges on the inside face.
        for y in [v0 + 0.22, v0 + 1.05, v1 - 0.30] {
            boards.push(face.block([a + 0.05, b - 0.05], [y, y + 0.14], [-0.145, -0.114], 0.008));
        }

        let iron_w = [-0.065, -0.058];
        let reach = a + (b - a) * 0.74;
        for y in [v0 + 0.30, v1 - 0.36] {
            iron.push(face.block([a + 0.01, reach], [y - 0.024, y + 0.024], iron_w, 0.0));
            iron.push(face.prism(
                &[
                    [reach - 0.03, y - 0.04],
                    [reach + 0.07, y],
                    [reach - 0.03, y + 0.04],
                    [reach - 0.05, y],
                ],
                iron_w,
            ));
            let [px, _, pz] = face.point(u0 + 0.006, 0.0, -0.05);
            iron.push(Geometry::cylinder(0.016, 0.09, 10).placed(Pose::at([px, y - 0.045, pz])));
        }
        // Ring handle on a back plate.
        let hu = b - 0.13;
        let hv = v0 + 1.02;
        iron.push(face.block(
            [hu - 0.035, hu + 0.035],
            [hv - 0.07, hv + 0.07],
            iron_w,
            0.0,
        ));
        let ring: Vec<[f64; 3]> = (0..12)
            .map(|k| {
                let t = f64::from(k) / 12.0 * std::f64::consts::TAU;
                face.point(hu + 0.045 * t.sin(), hv - 0.05 + 0.045 * t.cos(), -0.052)
            })
            .collect();
        iron.push(Geometry::sweep_curve_closed(
            Profile2D::circle(0.006, 6),
            Spine3D::Polyline { points: ring },
        ));

        // The hinge stands on the pintles' line, at the leaf's inner face
        // (the ledges' back), so the leaf turns into the room clear of the
        // reveal behind it.
        let hinge = DVec3::from(face.point(u0 + 0.006, v0, -0.145));
        let along = DVec3::from(face.point(1.0, 0.0, 0.0)) - DVec3::from(face.point(0.0, 0.0, 0.0));
        let outward =
            DVec3::from(face.point(0.0, 0.0, 1.0)) - DVec3::from(face.point(0.0, 0.0, 0.0));
        // A positive turn about Y moves the free edge, which lies along the
        // face from the hinge, along `Y x along`; inward is against `outward`.
        let limits = if DVec3::Y.cross(along).dot(outward) < 0.0 {
            [0.0, DOOR_OPEN]
        } else {
            [-DOOR_OPEN, 0.0]
        };
        part = part
            .element(
                Element::new(
                    format!("leaf_{}", op.id),
                    Geometry::union_all(boards),
                    "door",
                )
                .uv(UvMode::Box)
                .uv_transform(UvTransform::default().rotated(90.0))
                .collision(Collision::Bounds)
                .lod_size(0.0)
                .on_joint(op.id),
            )
            .element(
                Element::new(
                    format!("iron_{}", op.id),
                    Geometry::union_all(iron),
                    "metal",
                )
                .uv(UvMode::Box)
                .lod_size(0.0)
                .on_joint(op.id),
            )
            .joint(Joint::hinge(op.id, Pose::at(hinge.to_array()), Axis::Y, limits).closing(op.id));
    }
    part.build()
}

/// Two stone steps up to the back door's threshold, `+Z` outward.
fn build_back_step() -> Result<Part, ValidationError> {
    let upper =
        Geometry::chamfered_cuboid([1.30, 0.11, 0.42], 0.012).placed(Pose::at([-0.65, 0.11, 0.0]));
    let lower =
        Geometry::chamfered_cuboid([1.50, 0.11, 0.78], 0.012).placed(Pose::at([-0.75, 0.0, 0.0]));
    Part::builder("cottage:back-step")
        .element(
            Element::new("steps", upper.union(lower), "stone_floor")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .build()
}

/// The open gabled porch over the front door. Local frame: `x` across the
/// door centred on it, `z` negative away from the wall face at `z = 0`.
struct Porch {
    /// Door centre along the front.
    x: f64,
    /// Post centres either side of the door.
    half_span: f64,
    /// Post centre out from the wall.
    depth: f64,
    post: f64,
    plate: [f64; 2],
    eaves: f64,
    verge: f64,
}

impl Porch {
    fn new() -> Self {
        Self {
            x: OPENINGS[0].centre,
            half_span: 0.90,
            depth: 1.20,
            post: 0.16,
            plate: [2.46, 2.64],
            eaves: 0.25,
            verge: 0.25,
        }
    }

    /// Outer face of the side plates.
    fn wall_line(&self) -> f64 {
        self.half_span + self.post * 0.5
    }

    fn front_tie(&self) -> [f64; 2] {
        [-self.depth - self.post * 0.5, -self.depth + self.post * 0.5]
    }

    fn eave_y(&self) -> f64 {
        let (_, cos, tan) = porch_pitch();
        self.plate[1] + (TILE_T + DECK_T) / cos - self.eaves * tan
    }

    /// Height of the tile surface at the ridge.
    fn ridge_y(&self) -> f64 {
        let (_, cos, tan) = porch_pitch();
        self.plate[1] + (TILE_T + DECK_T) / cos + self.wall_line() * tan
    }

    fn slope_len(&self) -> f64 {
        let (_, cos, _) = porch_pitch();
        (self.wall_line() + self.eaves) / cos
    }

    fn roof_len(&self) -> f64 {
        -self.front_tie()[0] + self.verge + 0.02
    }

    /// One porch slope. The left slope's `x` runs from the wall out to the
    /// front verge, the right one's from the front verge in to the wall, so
    /// each carries its bargeboard at the front end only and its rafters
    /// between the wall and the tie beam.
    fn slope(&self, left: bool) -> Result<Part, ValidationError> {
        let length = self.roof_len();
        let (rafters, barges) = if left {
            ([0.12, length - self.verge - 0.12], [false, true])
        } else {
            ([self.verge + 0.12, length - 0.12], [true, false])
        };
        roof_slope(&SlopeSpec {
            id: if left {
                "cottage:porch-slope-left"
            } else {
                "cottage:porch-slope-right"
            },
            length,
            slope: self.slope_len(),
            rafters,
            rafter_spacing: 0.40,
            rafter_length: self.slope_len() - TILE_LAP - 0.06,
            barges,
            barge_depth: 0.18,
        })
    }

    /// The two slopes in building space, with the part each one places.
    fn slope_poses(&self) -> [(&'static str, &'static str, Pose); 2] {
        let (s, c, _) = porch_pitch();
        let reach = self.wall_line() + self.eaves;
        let y = self.eave_y();
        let wall_z = Z0 + 0.02;
        let front_z = wall_z - self.roof_len();
        [
            (
                "porch_roof_left",
                "cottage:porch-slope-left",
                Pose::at([self.x - reach, y, wall_z])
                    .rotated(slope_frame(DVec3::NEG_Z, DVec3::new(c, s, 0.0))),
            ),
            (
                "porch_roof_right",
                "cottage:porch-slope-right",
                Pose::at([self.x + reach, y, front_z])
                    .rotated(slope_frame(DVec3::Z, DVec3::new(-c, s, 0.0))),
            ),
        ]
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one porch: steps, pads, posts, plates, braces, gable, ridge and lantern"
    )]
    fn frame(&self) -> Result<Part, ValidationError> {
        let hs = self.half_span;
        let p = self.post;
        let [tie0, tie1] = self.front_tie();
        // Steps: a platform at the threshold and one step below it.
        let platform = Geometry::chamfered_cuboid([2.30, 0.11, 1.50], 0.012)
            .placed(Pose::at([-1.15, 0.11, -1.50]));
        let step = Geometry::chamfered_cuboid([2.50, 0.11, 1.88], 0.012)
            .placed(Pose::at([-1.25, 0.0, -1.88]));

        let pad = |x: f64| {
            Geometry::chamfered_cuboid([0.30, 0.12, 0.30], 0.02).placed(Pose::at([
                x - 0.15,
                GROUND_Y,
                -self.depth - 0.15,
            ]))
        };
        // The frame is oak members swept along their own axes, as the
        // house's is (see [`Oak`]): each post from its foot on the pad.
        let post = |x: f64| {
            let foot = DVec3::new(x, GROUND_Y + 0.12, -self.depth);
            Oak::swept(
                &chamfered_section(foot, DVec3::X, DVec3::Z, [p, p], 0.025),
                foot,
                DVec3::new(x, self.plate[0], -self.depth),
            )
        };

        // Side plates back to the wall frame, a front tie beam carrying the
        // gable, a king post to the ridge.
        let plate_h = self.plate[1] - self.plate[0];
        let plate_y = f64::midpoint(self.plate[0], self.plate[1]);
        let side_plate = |x: f64| {
            let back = DVec3::new(x, plate_y, -PROUD);
            Oak::swept(
                &chamfered_section(back, DVec3::X, DVec3::Y, [p, plate_h], ARRIS),
                back,
                DVec3::new(x, plate_y, tie0),
            )
        };
        let tie = {
            let left = DVec3::new(-hs - p * 0.5 - 0.04, plate_y, f64::midpoint(tie0, tie1));
            Oak::swept(
                &chamfered_section(left, DVec3::Z, DVec3::Y, [tie1 - tie0, plate_h], ARRIS),
                left,
                DVec3::new(hs + p * 0.5 + 0.04, plate_y, left.z),
            )
        };
        let under_ridge = self.plate[1] + self.wall_line() * porch_pitch().2;
        let king = {
            let foot = DVec3::new(0.0, self.plate[1], -self.depth);
            Oak::swept(
                &chamfered_section(foot, DVec3::X, DVec3::Z, [0.12, 0.12], 0.01),
                foot,
                DVec3::new(0.0, under_ridge, -self.depth),
            )
        };

        // Arched braces from each post to the tie beam and to the side plate.
        let brace_profile = || Profile2D::centered_rect([0.08, 0.08]);
        let arch = |start: [f64; 3], control: [f64; 3], end: [f64; 3]| {
            Geometry::sweep_curve(
                brace_profile(),
                Spine3D::QuadBezier {
                    start,
                    control,
                    end,
                    segments: 8,
                },
            )
        };
        let foot = self.plate[0] - 0.55;
        let mut braces = Vec::new();
        for side in [-1.0, 1.0] {
            let x_in = side * (hs - p * 0.5 + 0.02);
            braces.push(arch(
                [x_in, foot, -self.depth],
                [
                    side * (hs - p * 0.5 - 0.04),
                    self.plate[0] - 0.04,
                    -self.depth,
                ],
                [side * (hs - 0.55), self.plate[0] + 0.02, -self.depth],
            ));
            let z_in = -self.depth + p * 0.5 - 0.02;
            braces.push(arch(
                [side * hs, foot, z_in],
                [side * hs, self.plate[0] - 0.04, z_in + 0.06],
                [side * hs, self.plate[0] + 0.02, z_in + 0.52],
            ));
        }

        // Ridge tiles along the porch ridge and a turned finial at the gable.
        let ridge_y = self.ridge_y();
        let ridge = ridge_tiles(
            [0.0, ridge_y, tie0 - self.verge - 0.02],
            DVec3::Z,
            self.roof_len(),
            porch_pitch().2,
        );
        let finial = finial().placed(Pose::at([0.0, ridge_y - 0.5, tie0 - self.verge + 0.05]));

        // Lantern on the left door post: a wrought bracket, a glazed box
        // with its light, and a pyramid cap.
        let lx = -(OPENINGS[0].width * 0.5 + JAMB * 0.5);
        let bracket = Geometry::sweep(
            [
                [-0.008, -0.008],
                [0.008, -0.008],
                [0.008, 0.008],
                [-0.008, 0.008],
            ],
            [
                [lx, 2.02, -PROUD + 0.01],
                [lx, 2.30, -PROUD - 0.02],
                [lx, 2.33, -0.25],
            ],
        );
        let cap = Geometry::hull([
            [lx - 0.085, 2.22, -0.335],
            [lx + 0.085, 2.22, -0.335],
            [lx - 0.085, 2.22, -0.165],
            [lx + 0.085, 2.22, -0.165],
            [lx, 2.31, -0.25],
        ]);
        let base = Geometry::chamfered_cuboid([0.15, 0.025, 0.15], 0.006).placed(Pose::at([
            lx - 0.075,
            2.0,
            -0.325,
        ]));
        let frame_bars = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(sx, sz)| {
            Geometry::cuboid([0.012, 0.20, 0.012]).placed(Pose::at([
                lx + sx * 0.062 - 0.006,
                2.02,
                -0.25 + sz * 0.062 - 0.006,
            ]))
        });
        let glow = Geometry::chamfered_cuboid([0.11, 0.19, 0.11], 0.01).placed(Pose::at([
            lx - 0.055,
            2.025,
            -0.305,
        ]));

        Part::builder("cottage:porch")
            .element(
                Element::new("steps", platform.union(step), "stone_floor")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .standalone(),
            )
            .element(
                Element::new("post_pads", pad(-hs).union(pad(hs)), "stone_plinth")
                    .uv(UvMode::Box)
                    .standalone(),
            )
            .element(oak_element("post_left", post(-hs)).collision(Collision::Bounds))
            .element(oak_element("post_right", post(hs)).collision(Collision::Bounds))
            .element(oak_element(
                "plates",
                side_plate(-hs).with(vec![side_plate(hs), tie]),
            ))
            .element(oak_element("king_post", king))
            // The arched braces are curves swept along their own spines
            // already, so their U runs round the arch.
            .element(
                Element::new("braces", Geometry::union_all(braces), "frame_oak")
                    .uv(UvMode::Intrinsic)
                    .uv_transform(UvTransform::default().scaled([1.0, 0.32]))
                    .standalone(),
            )
            .element(
                Element::new("ridge", ridge, "roof")
                    .uv(UvMode::Box)
                    .standalone(),
            )
            .element(
                Element::new("finial", finial, "timber_frame")
                    .uv(UvMode::Box)
                    .standalone(),
            )
            // The bracket is fixed to the post. The lantern hangs from its tip
            // and swings there, about the bracket's arm, so it moves along the
            // wall and never into it.
            .element(
                Element::new("lantern_iron", bracket, "metal")
                    .uv(UvMode::Box)
                    .standalone(),
            )
            .element(
                Element::new(
                    "lantern_cage",
                    Geometry::union_all([cap, base].into_iter().chain(frame_bars)),
                    "metal",
                )
                .uv(UvMode::Box)
                .on_joint("lantern"),
            )
            .element(
                Element::new("lantern_light", glow, "embers")
                    .uv(UvMode::Box)
                    .on_joint("lantern")
                    .far(),
            )
            .joint(Joint::swing(
                "lantern",
                // The swing frame's +X along the arm, out from the wall.
                Pose::at([lx, 2.31, -0.25]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
                0.12,
            ))
            .build()
    }
}

/// The porch roof's pitch. Not 45 degrees: there one slope's end face at the
/// ridge would lie exactly in the other slope's tile plane.
const PORCH_PITCH_DEGREES: f64 = 50.0;

fn porch_pitch() -> (f64, f64, f64) {
    let theta = PORCH_PITCH_DEGREES.to_radians();
    (theta.sin(), theta.cos(), theta.tan())
}

/// Half-round clay ridge tiles, 0.40 m long with a 10 mm joint, along
/// `direction` from `start`, sitting on slopes of `tan` either side.
fn ridge_tiles(start: [f64; 3], direction: DVec3, length: f64, tan: f64) -> Geometry {
    let radius = 0.12;
    let mut profile = Vec::new();
    for k in 0..=8 {
        let a = PI * f64::from(k) / 8.0;
        profile.push([radius * a.cos(), radius * a.sin()]);
    }
    // Under the arc, an inverted V following both slopes 12 mm down, so the
    // tile beds onto the roof without a gap at its edges.
    profile.push([-radius, -radius * tan - 0.012]);
    profile.push([0.0, -0.012]);
    profile.push([radius, -radius * tan - 0.012]);
    let tile = 0.40;
    let joint = 0.01;
    let count = ((length + joint) / (tile + joint)).ceil().max(1.0);
    let tile_len = (length + joint) / count - joint;
    let start = DVec3::from(start);
    let one = Geometry::sweep(
        profile,
        [start.to_array(), (start + direction * tile_len).to_array()],
    );
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen ridge tiles"
    )]
    let count = count as u32;
    one.arrayed(count, Pose::at((direction * (tile_len + joint)).to_array()))
}

/// A turned oak finial with a pendant, `0.92 m` overall, standing on its
/// axis at the origin.
fn finial() -> Geometry {
    Geometry::revolve(
        [
            [0.0, 0.0],
            [0.025, 0.02],
            [0.045, 0.09],
            [0.032, 0.17],
            [0.05, 0.24],
            [0.05, 0.56],
            [0.065, 0.60],
            [0.04, 0.66],
            [0.058, 0.74],
            [0.03, 0.84],
            [0.0, 0.92],
        ],
        12,
    )
}

/// Brackets for a downpipe 115 mm off the plaster at `x` along `face`: a
/// collar round the pipe on a lug back to the wall, at about 1.3 m centres up
/// the straight run.
fn pipe_brackets(x: f64, face: Face) -> [Geometry; 4] {
    [0.95, 2.25, 3.55, 4.75].map(|y| {
        let [px, _, pz] = face.point(x, y, 0.115);
        let collar = Geometry::cylinder(0.046, 0.035, 8).placed(Pose::at([px, y, pz]));
        let lug = face.block(
            [x - 0.012, x + 0.012],
            [y + 0.003, y + 0.032],
            [0.012, 0.115],
            0.0,
        );
        collar.union(lug)
    })
}

/// The roof body: the attic mass under both slopes with its plastered gable
/// triangles, ridge tiles, finials, cast-iron gutters and downpipes.
fn build_roof_body(eave_y: f64) -> Result<Part, ValidationError> {
    let (sin, cos, tan) = pitch();
    let apex = EAVE_Y + rise_under();
    // Raised 20 mm at the ridge so the gable faces end inside the deck.
    let attic = Geometry::hull([
        [X0, EAVE_Y, Z0],
        [X1, EAVE_Y, Z0],
        [X0, EAVE_Y, Z1],
        [X1, EAVE_Y, Z1],
        [X0, apex + 0.02, RIDGE_Z],
        [X1, apex + 0.02, RIDGE_Z],
    ]);

    let top = ridge_top();
    let ridge = ridge_tiles(
        [X0 - VERGE - 0.02, top, RIDGE_Z],
        DVec3::X,
        X1 - X0 + 2.0 * VERGE + 0.04,
        tan,
    );
    let barge_x = TILE_LAP + 0.0175;
    let finials = finial()
        .placed(Pose::at([X0 - VERGE + barge_x, top - 0.55, RIDGE_Z]))
        .union(finial().placed(Pose::at([X1 + VERGE - barge_x, top - 0.55, RIDGE_Z])));

    // Half-round gutters under the tile edge, with stop ends, on both eaves.
    let gutter = |z: f64| {
        let y = eave_y - TILE_T * cos - 0.06;
        let (outer, inner) = (0.065, 0.058);
        // The lower half of a disc, raised by `lift` above its diameter.
        let half_disc = |r: f64, lift: f64| {
            let mut pts: Vec<[f64; 2]> = (0..=8)
                .map(|k| {
                    let a = PI + PI * f64::from(k) / 8.0;
                    [r * a.cos(), r * a.sin()]
                })
                .collect();
            if lift > 0.0 {
                pts.extend([[r, lift], [-r, lift]]);
            }
            pts
        };
        let x0 = X0 - VERGE + 0.05;
        let x1 = X1 + VERGE - 0.05;
        Geometry::sweep(half_disc(outer, 0.0), [[x0, y, z], [x1, y, z]]).subtract(Geometry::sweep(
            half_disc(inner, 0.02),
            [[x0 + 0.008, y, z], [x1 - 0.008, y, z]],
        ))
    };
    let front_gz = Z0 - EAVES + TILE_T * sin;
    let back_gz = Z1 + EAVES - TILE_T * sin;
    let gutter_y = eave_y - TILE_T * cos - 0.06;
    let downpipe = |x: f64, gz: f64, wall_z: f64, out: f64| {
        Geometry::sweep_curve(
            Profile2D::circle(0.035, 10),
            Spine3D::Polyline {
                points: vec![
                    [x, gutter_y - 0.02, gz],
                    [x, gutter_y - 0.22, gz],
                    [x, gutter_y - 0.58, wall_z],
                    [x, 0.12, wall_z],
                    [x, 0.05, wall_z + out],
                ],
            },
        )
    };
    let rainwater = Geometry::union_all([
        gutter(front_gz),
        gutter(back_gz),
        downpipe(X0 + 0.42, front_gz, Z0 - 0.115, -0.10),
        downpipe(X1 - 0.42, back_gz, Z1 + 0.115, 0.10),
    ]);
    // Their own element, so the kernel does not cut the pipe at every collar.
    let pipe_brackets = Geometry::union_all(
        pipe_brackets(X0 + 0.42, Face::Front)
            .into_iter()
            .chain(pipe_brackets(X1 - 0.42, Face::Back)),
    );

    Part::builder("cottage:roof")
        .element(
            Element::new("attic", attic, "facade")
                .uv(UvMode::Box)
                .collision(Collision::Hull),
        )
        .element(
            Element::new("ridge_tiles", ridge, "roof")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("finials", finials, "timber_frame")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("rainwater", rainwater, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("pipe_brackets", pipe_brackets, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// Height of the chimney's top, where the pots stand.
const CHIMNEY_TOP: f64 = 10.12;

/// External chimney on the east gable, part origin on the wall face at the
/// breast's centre: an ashlar breast on a chamfered footing, two sloped
/// set-offs, a brick shaft through the verge, a corbelled oversailing cap and
/// mortar flaunching.
fn build_chimney_stack() -> Result<Part, ValidationError> {
    let back = -0.06;
    let rect = |out: f64, half: f64, y: f64| {
        [
            [back, y, -half],
            [out, y, -half],
            [back, y, half],
            [out, y, half],
        ]
    };
    let frustum =
        |lower: [[f64; 3]; 4], upper: [[f64; 3]; 4]| Geometry::hull(lower.into_iter().chain(upper));
    let block = |out: f64, half: f64, y: [f64; 2], bevel: f64| {
        boxed(
            DVec3::new(back, y[0], -half),
            DVec3::new(out, y[1], half),
            bevel,
        )
    };

    let footing = block(0.86, 0.90, [0.0, 0.28], 0.02)
        .union(frustum(rect(0.86, 0.90, 0.28), rect(0.80, 0.84, 0.36)));
    let breast = block(0.80, 0.84, [0.36, 3.05], 0.02);
    let set_off_1 = frustum(rect(0.80, 0.84, 3.05), rect(0.64, 0.64, 3.45));
    let middle = block(0.64, 0.64, [3.45, 6.15], 0.02);
    let set_off_2 = frustum(rect(0.64, 0.64, 6.15), rect(0.56, 0.46, 6.50));
    let stone = Geometry::union_all([footing, breast, set_off_1, middle, set_off_2]);

    // Brick shaft and a three-course corbel: out, further out, back.
    let shaft = block(0.56, 0.46, [6.50, 9.80], 0.01);
    let corbel = Geometry::union_all([
        block(0.61, 0.51, [9.80, 9.89], 0.008),
        block(0.66, 0.56, [9.89, 9.98], 0.008),
        block(0.61, 0.51, [9.98, 10.07], 0.008),
    ]);
    let flaunching = frustum(
        rect(0.61, 0.51, 10.07),
        rect(0.46, 0.36, CHIMNEY_TOP + 0.04),
    );

    // Lead flashing where the front slope's verge runs into the shaft: an
    // apron dressed over the tiles below it and a back gutter above, each
    // turned 150 mm up the brick and tucked 4 mm into a joint.
    let (_, cos, tan) = pitch();
    let tiles_at = |z: f64| EAVE_Y + (TILE_T + DECK_T) / cos + (CHIMNEY_Z + z - Z0) * tan;
    let lead = 0.006;
    let flashing = |face_z: f64, away: f64| {
        let z_far = face_z + away;
        let z_in = face_z - away.signum() * 0.004;
        let [x0, x1] = [-0.10, VERGE + 0.012];
        let lying = Geometry::hull([x0, x1].into_iter().flat_map(|x| {
            [z_in, z_far].into_iter().flat_map(move |z| {
                let y = tiles_at(z) + 0.003;
                [[x, y, z], [x, y + lead, z]]
            })
        }));
        let [z_lo, z_hi] = if away > 0.0 {
            [z_in, face_z + lead]
        } else {
            [face_z - lead, z_in]
        };
        let foot = tiles_at(face_z) + 0.003;
        let upstand = boxed(
            DVec3::new(back + 0.01, foot, z_lo),
            DVec3::new(x1, foot + 0.15, z_hi),
            0.0,
        );
        lying.union(upstand)
    };
    let lead_work = flashing(-0.46, -0.16).union(flashing(0.46, 0.20));

    Part::builder("cottage:chimney")
        .element(
            Element::new("stack_stone", stone, "stone_plinth")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            // The stack is the cottage's silhouette above the ridge line, so
            // it stands at the far level although the shaft is under 1.5 m.
            Element::new("stack_brick", shaft.union(corbel), "chimney_brick")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .far(),
        )
        .element(
            Element::new("flaunching", flaunching, "stone_plinth")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("flashing", lead_work, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .build()
}

/// A tapered clay chimney pot with a rolled rim, hollow at the top.
fn build_chimney_pot() -> Result<Part, ValidationError> {
    let pot = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.135, 0.0],
            [0.115, 0.40],
            [0.138, 0.42],
            [0.138, 0.47],
            [0.122, 0.50],
            [0.09, 0.50],
            [0.09, 0.22],
            [0.0, 0.22],
        ],
        14,
    );
    Part::builder("cottage:chimney-pot")
        .element(
            Element::new("pot", pot, "roof")
                .uv(UvMode::Cylindrical {
                    axis: ashlar::Axis::Y,
                })
                .standalone(),
        )
        .build()
}
