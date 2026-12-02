//! The arboretum: a round module south of the hab's mess, larger than any
//! other on the station, under a glazed dome, with a garden in it.
//!
//! The mess's south wall has a doorway and a back frame, and a lobby 3.7 m
//! long runs south from it to the dome, with the junction's bulkhead at its
//! north end; the lobby is the section's one planned room. Through the
//! lobby's south doorway is a walkway that rings the dome at deck height,
//! [`RING`] to [`R_IN`] from its axis, edged on its inner side by a planter
//! that is its parapet. Inside the planter the garden lies about 2 m lower in a
//! well walled by [`RETAIN`], and a stair goes down to it on the north side.
//!
//! The drum stands [`DRUM_TOP`] over the deck and the glazing rises from it
//! [`RISE`] to a crown, in panes between 24 ribs and two rings. The ground,
//! the water, the rocks and the plants are not this building's: they are
//! the garden, [`super::garden`], generated as the settlement's are and set
//! down in the station by the cook. What this building gives them is the
//! well they lie in, the outlet the water leaves and the sump it goes to.
//!
//! The section's frame is the station's; the dome's parts are authored about
//! its axis, at [`CENTRE`], and placed there.

use anyhow::Result;
use ashlar::furnish::{FurnishRoom, RoomKind};
use ashlar::glam::{DQuat, DVec3};
use ashlar::sdf::Sdf;
use ashlar::{
    Building, Collision, Element, Floorplan, Geometry, LoftStation, Part, Pose, Profile2D, Room,
    UvMode,
};
use ashlar_showcase::scifi::station::{doors, structure};

use super::dock::{RoomPlan, Shell, dressed, plan_of, rooms_of, yaw};
use super::{Section, garden};

/// The section's key.
pub const ID: &str = "station-arboretum";
/// Whether the arboretum is built: what the hab asks before it cuts the
/// mess's south doorway.
pub const BUILT: bool = true;
/// The lobby's clear height, the hab's.
pub const CLEAR: f64 = 2.8;
/// The dome's axis, station `[x, z]`: the garden's origin.
pub const CENTRE: [f64; 2] = [garden::OFFSET[0], garden::OFFSET[2]];
/// The drum's inner face, metres from the axis.
pub const R_IN: f64 = 13.8;
/// The drum's wall.
pub const WALL: f64 = 0.3;
/// The walkway's inner edge, metres from the axis: the planter's and the
/// well's wall.
pub const RING: f64 = 9.6;
/// The well's wall's thickness, inward of [`RING`].
pub const RETAIN: f64 = 0.25;
/// The planter's width on the walkway, outward of [`RING`], and its height.
pub const PLANTER: [f64; 2] = [0.7, 0.5];
/// The drum's top over the deck, where the glazing starts.
pub const DRUM_TOP: f64 = 4.4;
/// How high the glazing rises over the drum's top.
pub const RISE: f64 = 8.0;
/// The top of the plate under the module.
pub const BELLY: f64 = -3.8;
/// The plates' thickness.
pub const PLATE: f64 = 0.3;
/// Segments of a full turn of anything round.
pub const SEGMENTS: u32 = 96;
/// How many runs a ring of wall, walkway or planter is cut into, each its
/// own convex collider.
pub const RUNS: u32 = 24;
/// The stair's width, and the rise and run of a step.
pub const STAIR: [f64; 3] = [1.6, 0.2, 0.3];
/// The lobby's ring, station `[x, z]`: from the mess's south wall, 0.6 m off
/// its ring, to the drum's outer face.
pub const LOBBY: [[f64; 2]; 2] = [[1.9, -12.35], [5.7, -7.8]];
/// The lobby's axis, station `x`: the mess's doorway.
pub const DOOR_X: f64 = 3.8;

/// The storey every instance joins.
const STOREY: &str = super::dock::STOREY;

/// The lobby.
const ROOMS: [RoomPlan; 1] = [("lobby", LOBBY[0], LOBBY[1], RoomKind::Hall, "panel", "deck")];

/// The doorways: the junction with the mess, and the way out onto the
/// walkway.
pub const DOORS: [(&str, [f64; 2], f64, f64); 2] = [
    ("bulkhead-north", [DOOR_X, LOBBY[1][1]], 1.6, 2.2),
    ("garden-door", [DOOR_X, LOBBY[0][1]], 2.4, 2.4),
];

/// The slots the arboretum binds over the station's palette.
const SLOTS: [(&str, &str); 5] = [
    ("hull-panel", "station:hull-panel"),
    ("soil", "showcase:riverbed"),
    ("dome-glass", "station:dome-glass"),
    ("rock", "showcase:cliff-rock"),
    ("garden-glow", GARDEN_GLOW),
];

/// The material the dome's far glow wears: a lit pane's, green.
pub const GARDEN_GLOW: &str = "station:garden-glow";

/// The lobby's plan.
pub fn plan() -> Floorplan {
    plan_of(ID, CLEAR, &ROOMS, &DOORS, &[], &SLOTS)
}

/// The garden's room's id.
pub const GARDEN_ROOM: &str = "garden";

/// Where the garden's room starts, under the deck: the eye of anyone
/// standing in the well is in it. It is less than a storey under the
/// lobby's floor, so a game that tells storeys apart by a room's floor, as
/// the template's lights do, takes the lobby and the garden for one storey.
pub const ROOM_FLOOR: f64 = -0.95;

/// The garden's room: the dome from a little under the deck to its crown,
/// its plan the drum's inner face.
#[must_use]
pub fn room() -> Room {
    let top = crown();
    let outline: Vec<[f64; 2]> = (0..48)
        .map(|k| {
            let a = f64::from(k) / 48.0 * std::f64::consts::TAU;
            [R_IN + R_IN * a.cos(), R_IN + R_IN * a.sin()]
        })
        .collect();
    Room::new("garden", [2.0 * R_IN, top - ROOM_FLOOR, 2.0 * R_IN])
        .placed(Pose::at([CENTRE[0] - R_IN, ROOM_FLOOR, CENTRE[1] - R_IN]))
        .group(STOREY)
        .portal("garden-door")
        .with_outline(outline)
}

/// The glazing's sphere: its radius and the height of its middle.
#[must_use]
pub fn sphere() -> (f64, f64) {
    let base = R_IN + WALL;
    let radius = (base * base + RISE * RISE) / (2.0 * RISE);
    (radius, DRUM_TOP + RISE - radius)
}

/// The crown's height.
#[must_use]
pub fn crown() -> f64 {
    DRUM_TOP + RISE
}

/// The way out from the axis at `angle` degrees, garden `[x, z]`: the angle
/// a revolve's arc is measured by, from `+X` towards `-Z`.
fn out(angle: f64) -> [f64; 2] {
    let a = angle.to_radians();
    [a.cos(), -a.sin()]
}

/// The angle, as [`out`] measures it, of garden `[x, z]`.
fn angle_of([x, z]: [f64; 2]) -> f64 {
    (-z).atan2(x).to_degrees().rem_euclid(360.0)
}

/// `profile`, `[radius, height]` pairs, turned from `from` to `to` degrees,
/// at [`SEGMENTS`] a full turn.
///
/// The kernel cuts a partial revolve into as many segments as it is given
/// for the arc itself and not for a full turn, whatever
/// `Geometry::revolve_arc` says: a wedge of 15 degrees at 96 segments was
/// 772 triangles. So the arc's own share of the turn is given.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of 96 segments"
)]
fn arc(profile: &[[f64; 2]], from: f64, to: f64) -> Geometry {
    let segments = (f64::from(SEGMENTS) * (to - from) / 360.0).ceil().max(3.0) as u32;
    Geometry::revolve_arc(profile.to_vec(), segments, to - from)
        .placed(Pose::default().rotated(DQuat::from_rotation_y(from.to_radians())))
}

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// A rectangle `[r0, r1]` by `[y0, y1]`, as a revolve's profile.
fn band([r0, r1]: [f64; 2], [y0, y1]: [f64; 2]) -> Vec<[f64; 2]> {
    vec![[r0, y0], [r1, y0], [r1, y1], [r0, y1]]
}

/// A circle of `radius` in `segments`, as a sweep's profile.
fn circle(radius: f64, segments: u32) -> Vec<[f64; 2]> {
    (0..segments)
        .map(|k| {
            let a = f64::from(k) / f64::from(segments) * std::f64::consts::TAU;
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// A rectangle `[w, h]` about its middle, as a sweep's profile.
fn square([w, h]: [f64; 2]) -> Vec<[f64; 2]> {
    let (a, b) = (w * 0.5, h * 0.5);
    vec![[-a, -b], [a, -b], [a, b], [-a, b]]
}

/// `[from, to]` cut into `runs` equal runs.
fn runs(from: f64, to: f64, runs: u32) -> Vec<[f64; 2]> {
    let step = (to - from) / f64::from(runs);
    (0..runs)
        .map(|k| {
            let a = from + step * f64::from(k);
            [a, a + step]
        })
        .collect()
}

/// The arc of the drum the lobby comes through, degrees: the lobby's outer
/// wall faces where they meet the drum.
fn lobby_gap() -> [f64; 2] {
    let r = R_IN + WALL * 0.5;
    let x = [
        LOBBY[0][0] - super::hull::EXTERIOR_WALL - CENTRE[0],
        LOBBY[1][0] + super::hull::EXTERIOR_WALL - CENTRE[0],
    ];
    let z = |x: f64| (r * r - x * x).sqrt();
    let a = [angle_of([x[0], z(x[0])]), angle_of([x[1], z(x[1])])];
    [a[0].min(a[1]), a[0].max(a[1])]
}

/// The arc of the planter the stair goes through, degrees.
fn stair_gap() -> [f64; 2] {
    let half = (STAIR[0] * 0.5 + 0.12) / RING;
    let mid = angle_of([0.0, 1.0]);
    [mid - half.to_degrees(), mid + half.to_degrees()]
}

/// The arc of the well's wall the stream leaves through, degrees.
fn sump_gap() -> [f64; 2] {
    let mid = angle_of(garden::SUMP);
    let half = (0.75 / RING).to_degrees();
    [mid - half, mid + half]
}

/// A ring of `profile` from `from` round to `to`, a run an element called
/// `{id}-{k}` in `slot`, each colliding as its hull when `solid`.
fn ring_runs(
    id: &str,
    profile: &[[f64; 2]],
    [from, to]: [f64; 2],
    count: u32,
    slot: &str,
    solid: bool,
) -> Vec<Element> {
    runs(from, to, count)
        .into_iter()
        .enumerate()
        .map(|(k, [a, b])| {
            let element = Element::new(format!("{id}-{k}"), arc(profile, a, b), slot).interior();
            if solid {
                element.collision(Collision::Hull)
            } else {
                element
            }
        })
        .collect()
}

/// The well, the walkway and its parapet: the round floor of the module and
/// what bounds the garden.
///
/// # Errors
///
/// What the part refuses.
#[expect(
    clippy::too_many_lines,
    reason = "the round floor's pieces, from the deck down, one after the other"
)]
fn well() -> Result<Part> {
    let mut part = Part::builder("station-arboretum:well");
    let full = [0.0, 360.0];
    // The walkway, a deck plate over the service space round the well.
    for element in ring_runs(
        "walkway",
        &band([RING - RETAIN, R_IN], [-super::hull::SLAB, 0.0]),
        full,
        RUNS,
        "deck",
        true,
    ) {
        part = part.element(element);
    }
    // The planter on its inner edge, broken where the stair goes down, and
    // the soil in it.
    let [s0, s1] = stair_gap();
    let planter = [s1, s0 + 360.0];
    let [width, height] = PLANTER;
    let trough = vec![
        [RING, 0.0],
        [RING + width, 0.0],
        [RING + width, height],
        [RING + width - 0.06, height],
        [RING + width - 0.06, height - 0.08],
        [RING + 0.06, height - 0.08],
        [RING + 0.06, height],
        [RING, height],
    ];
    for element in ring_runs("planter", &trough, planter, RUNS, "panel", true) {
        part = part.element(element);
    }
    part = part.element(
        Element::new(
            "soil",
            arc(
                &band([RING + 0.06, RING + width - 0.06], [0.0, height - 0.1]),
                planter[0],
                planter[1],
            ),
            "soil",
        )
        .interior()
        .uv(UvMode::Triplanar),
    );
    // The well's wall from the plate up to the walkway, broken where the
    // stream goes under: a lintel over the opening and a sill under it.
    let [c0, c1] = sump_gap();
    let wall = band([RING - RETAIN, RING], [BELLY, -super::hull::SLAB]);
    for element in ring_runs("well", &wall, [c1, c0 + 360.0], RUNS, "panel", true) {
        part = part.element(element);
    }
    let (water, head) = sump_heights();
    part = part
        .element(
            Element::new(
                "sump-lintel",
                arc(
                    &band([RING - RETAIN, RING], [head, -super::hull::SLAB]),
                    c0,
                    c1,
                ),
                "panel",
            )
            .interior()
            .collision(Collision::Hull),
        )
        .element(
            Element::new(
                "sump-sill",
                arc(&band([RING - RETAIN, RING], [BELLY, water - 0.5]), c0, c1),
                "panel",
            )
            .interior(),
        )
        // The sump: dark behind the grate, where the water goes.
        .element(
            Element::new(
                "sump-dark",
                arc(
                    &band([RING + 0.9, RING + 1.0], [BELLY, -super::hull::SLAB]),
                    c0 - 4.0,
                    c1 + 4.0,
                ),
                "dark",
            )
            .interior(),
        );
    // The grate: bars across the opening.
    let mid = f64::midpoint(c0, c1);
    let across = {
        let [x, z] = out(mid);
        [-z, x]
    };
    let [mx, mz] = out(mid);
    let mut bars = Vec::new();
    for k in -3..=3 {
        let t = f64::from(k) * 0.2;
        let at = [
            mx * (RING - RETAIN * 0.5) + across[0] * t,
            mz * (RING - RETAIN * 0.5) + across[1] * t,
        ];
        bars.push(boxed(
            [at[0] - 0.02, water - 0.5, at[1] - 0.02],
            [at[0] + 0.02, head, at[1] + 0.02],
        ));
    }
    part = part.element(
        Element::new("sump-grate", Geometry::union_all(bars), "rib")
            .interior()
            .lod_size(0.5),
    );
    Ok(part.build()?)
}

/// The water's level at the sump and the head of the opening over it,
/// station `Y`.
fn sump_heights() -> (f64, f64) {
    let water = garden::POOL_LEVEL - 0.22 + garden::OFFSET[1];
    (water, water + 0.55)
}

/// The stair down from the walkway to the garden on the north side: steps
/// of [`STAIR`] from the well's wall inward, the last onto the landing the
/// garden levels for it, with a cheek and a rail either side.
///
/// # Errors
///
/// What the part refuses.
fn stair() -> Result<Part> {
    let [width, rise, run] = STAIR;
    let half = width * 0.5;
    let top = RING - RETAIN;
    let foot = garden::STAIR_FOOT.1 + garden::OFFSET[1];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few steps down to a floor under the deck"
    )]
    let count = ((0.0 - foot) / rise).round().max(2.0) as u32;
    let rise = -foot / f64::from(count);
    let mut part = Part::builder("station-arboretum:stair");
    for k in 1..count {
        let tread = -rise * f64::from(k);
        let z1 = top - run * f64::from(k - 1);
        let z0 = z1 - run;
        part = part.element(
            Element::new(
                format!("step-{k}"),
                boxed([-half, foot - 0.3, z0], [half, tread, z1]),
                "deck",
            )
            .interior()
            .collision(Collision::Bounds),
        );
    }
    let end = top - run * f64::from(count - 1);
    for (side, x) in [("west", -half - 0.08), ("east", half)] {
        let cheek = Geometry::hull([0.0, 0.08].into_iter().flat_map(|dx| {
            [
                [top, 0.0],
                [top, foot - 0.3],
                [end - 0.05, foot - 0.3],
                [end - 0.05, foot + 0.1],
            ]
            .map(|[z, y]| [x + dx, y, z])
        }));
        part = part.element(
            Element::new(format!("cheek-{side}"), cheek, "rib")
                .interior()
                .collision(Collision::Hull),
        );
        let rail = Geometry::sweep(
            circle(0.022, 10),
            [
                [x + 0.04, 0.95, top + 0.05],
                [x + 0.04, foot + 0.95, end + 0.1],
            ],
        );
        let posts = Geometry::union_all([
            Geometry::cylinder(0.025, 0.95, 10).placed(Pose::at([x + 0.04, 0.0, top + 0.05])),
            Geometry::cylinder(0.025, 0.95, 10).placed(Pose::at([x + 0.04, foot, end + 0.1])),
        ]);
        part = part
            .element(Element::new(format!("rail-{side}"), rail, "pipe-yellow").interior())
            .element(Element::new(format!("posts-{side}"), posts, "rib").interior());
    }
    Ok(part.build()?)
}

/// The drum and the dome: the plate under the module, the drum's plating
/// outside and its panels inside, the glazing and its ribs, rings and
/// crown.
///
/// # Errors
///
/// What the part refuses.
#[expect(
    clippy::too_many_lines,
    reason = "the module's shell outside, inside and over, one piece after the other"
)]
fn dome() -> Result<Part> {
    let mut part = Part::builder("station-arboretum:dome");
    let [g0, g1] = lobby_gap();
    let drum = [g1, g0 + 360.0];
    let outer = R_IN + WALL;
    // Outside: plating from the plate to the glazing, open where the lobby
    // comes through above its belly plates.
    let lobby_floor = -super::hull::SLAB - super::hull::PLATE - 0.2;
    part = part
        .element(
            Element::new(
                "drum",
                arc(
                    &band([R_IN + 0.12, outer], [BELLY - PLATE, DRUM_TOP]),
                    drum[0],
                    drum[1],
                ),
                "hull-panel",
            )
            .far()
            .uv(UvMode::Cylindrical {
                axis: ashlar::Axis::Y,
            })
            .uv_scale(super::skin::PANEL_SCALE),
        )
        .element(
            Element::new(
                "drum-under-lobby",
                arc(
                    &band([R_IN + 0.12, outer], [BELLY - PLATE, lobby_floor]),
                    g0,
                    g1,
                ),
                "hull-panel",
            )
            .far()
            .uv(UvMode::Cylindrical {
                axis: ashlar::Axis::Y,
            })
            .uv_scale(super::skin::PANEL_SCALE),
        )
        .element(
            // The gap's corners over the lobby's tube, which is an ellipse
            // and leaves them open to space under the drum's top.
            Element::new(
                "drum-over-lobby",
                arc(&band([R_IN + 0.12, outer], [lobby_floor, DRUM_TOP]), g0, g1)
                    .subtract(lobby_bore()),
                "hull-panel",
            )
            .far()
            .uv(UvMode::Cylindrical {
                axis: ashlar::Axis::Y,
            })
            .uv_scale(super::skin::PANEL_SCALE),
        )
        .element(
            Element::new(
                "belly",
                Geometry::revolve(band([0.0, outer], [BELLY - PLATE, BELLY]), SEGMENTS),
                "hull",
            )
            .far()
            .uv(UvMode::Box)
            .uv_scale(super::skin::PANEL_SCALE),
        );
    // Outside, the drum's frames: a pilaster at every rib of the glazing and
    // rings at the belly, the deck and the top, where the drum's plating
    // alone read as a tank.
    let mut outside = Vec::new();
    for k in 0..24 {
        let phi = f64::from(k) * 15.0 + 7.5;
        if phi > g0 - 2.0 && phi < g1 + 2.0 {
            continue;
        }
        outside.push(arc(
            &band([outer - 0.02, outer + 0.14], [BELLY - PLATE, DRUM_TOP]),
            phi - 0.45,
            phi + 0.45,
        ));
    }
    for (y0, y1) in [
        (BELLY - PLATE, BELLY - PLATE + 0.3),
        (-0.15, 0.15),
        (DRUM_TOP - 0.3, DRUM_TOP),
    ] {
        outside.push(arc(
            &band([outer - 0.02, outer + 0.18], [y0, y1]),
            drum[0],
            drum[1],
        ));
    }
    part = part
        .element(Element::new("drum-frames", Geometry::union_all(outside), "rib").lod_size(1.0));
    // Inside: the panels from the walkway to the glazing, the walls a walker
    // on the walkway meets.
    for element in ring_runs(
        "liner",
        &band([R_IN, R_IN + 0.12], [-super::hull::SLAB, DRUM_TOP]),
        drum,
        RUNS,
        "panel",
        true,
    ) {
        part = part.element(element);
    }
    // The glazing: a cap of the sphere from the drum's top to the crown's
    // ring, and the ribs and rings its panes stand between.
    let (radius, middle) = sphere();
    let at = |theta: f64, r: f64| [r * theta.sin(), middle + r * theta.cos()];
    let base = (outer / radius).asin();
    let hub = 0.14;
    let steps = 24;
    let glass_profile: Vec<[f64; 2]> = (0..=steps)
        .map(|k| {
            at(
                base * (1.0 - f64::from(k) / f64::from(steps))
                    + hub * f64::from(k) / f64::from(steps),
                radius,
            )
        })
        .chain((0..=steps).map(|k| {
            at(
                hub + (base - hub) * f64::from(k) / f64::from(steps),
                radius - 0.03,
            )
        }))
        .collect();
    part = part.element(
        Element::new(
            "glazing",
            Geometry::revolve(glass_profile, SEGMENTS),
            "dome-glass",
        )
        .far()
        .standalone()
        .uv(UvMode::Triplanar),
    );
    let mut frames = Vec::new();
    // Ribs from the drum's top to the crown's ring.
    for k in 0..24 {
        let phi = f64::from(k) * 15.0 + 7.5;
        let [ox, oz] = out(phi);
        let path: Vec<[f64; 3]> = (0..=16)
            .map(|j| {
                let theta = base + (hub - base) * f64::from(j) / 16.0;
                let [r, y] = at(theta, radius + 0.04);
                [ox * r, y, oz * r]
            })
            .collect();
        frames.push(Geometry::sweep(square([0.12, 0.16]), path));
    }
    // Two rings between them, and one on the drum's top.
    for theta in [base, base * RINGS[0], base * RINGS[1]] {
        let profile = vec![
            at(theta + 0.004, radius - 0.05),
            at(theta + 0.004, radius + 0.13),
            at(theta - 0.004, radius + 0.13),
            at(theta - 0.004, radius - 0.05),
        ];
        frames.push(Geometry::revolve(profile, SEGMENTS));
    }
    part = part.element(Element::new("frames", Geometry::union_all(frames), "rib").far());
    // The glow seen from far off: a skin of panes just under the glazing,
    // facing out, lit as the garden under the lamps shows through glass. It
    // stands in from the first coarse level, as a viewport's does (ADR 0033),
    // where the garden itself is no longer drawn; facing out, it is never
    // seen from inside.
    let mut panes = Vec::new();
    let (rows, columns) = (6_u32, 32_u32);
    let skin = radius - 0.12;
    let corner = |row: u32, column: u32| {
        let theta = base + (hub - base) * f64::from(row) / f64::from(rows);
        let phi = f64::from(column) / f64::from(columns) * std::f64::consts::TAU;
        let [r, y] = at(theta, skin);
        [r * phi.cos(), y, -r * phi.sin()]
    };
    for row in 0..rows {
        for column in 0..columns {
            panes.push([
                corner(row, column),
                corner(row, column + 1),
                corner(row + 1, column + 1),
                corner(row + 1, column),
            ]);
        }
    }
    part = part.element(
        Element::new("glow", Geometry::facets(panes), "garden-glow")
            .stand_in(ashlar::StandIn::from_size(0.0))
            .far()
            .standalone(),
    );
    // The crown: a plated cap over the ribs' ends.
    let cap: Vec<[f64; 2]> = vec![
        [0.0, middle + radius - 0.1],
        at(hub + 0.01, radius - 0.1),
        at(hub + 0.01, radius + 0.2),
        [0.0, middle + radius + 0.45],
    ];
    part = part.element(
        Element::new("crown", Geometry::revolve(cap, 48), "hull")
            .far()
            .uv(UvMode::Box),
    );
    Ok(part.build()?)
}

/// Where the lobby's tube stands: an ellipse across the lobby's axis, swept
/// along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LobbyTube {
    /// The ellipse's middle, station `[x, y]`.
    pub centre: [f64; 2],
    /// Its half axes, across the lobby and up, `[x, y]`.
    pub radii: [f64; 2],
    /// Its span along the lobby, station `z`, `[south, north]`: from inside
    /// the drum to the hab's tube.
    pub z: [f64; 2],
    /// The underside of the lobby's belly plate and the top of its roof
    /// plate, which the tube is drawn round.
    pub heights: [f64; 2],
}

impl LobbyTube {
    /// Whether station `[x, y]` is inside the ellipse.
    #[must_use]
    pub fn holds(&self, [x, y]: [f64; 2]) -> bool {
        let [a, b] = self.radii;
        ((x - self.centre[0]) / a).powi(2) + ((y - self.centre[1]) / b).powi(2) <= 1.0
    }
}

/// The lobby's tube: the ellipse through the corners of the lobby's room
/// grown to its hull plates' overhang, as the skin draws the station's, and
/// the skin's margin more.
#[must_use]
pub fn lobby_tube_frame() -> LobbyTube {
    let wall = super::hull::EXTERIOR_WALL;
    let p = (LOBBY[1][0] - LOBBY[0][0]) * 0.5 + wall + super::hull::OVERHANG;
    let belly = -super::hull::SLAB - super::hull::PLATE;
    let roof = CLEAR + super::hull::CEILING + super::hull::PLATE;
    let q = (roof - belly) * 0.5;
    let ratio = (p / q).sqrt().max(1.0);
    let b = ((p / ratio).powi(2) + q * q).sqrt();
    LobbyTube {
        centre: [DOOR_X, f64::midpoint(belly, roof)],
        radii: [ratio * b + super::skin::MARGIN, b + super::skin::MARGIN],
        z: [CENTRE[1] + R_IN - 1.0, LOBBY[1][1] + 0.6],
        heights: [belly, roof],
    }
}

/// The lobby tube's ellipse, 5 cm in, swept through the drum's wall in the
/// dome's frame: what the drum's plating over the lobby is cut by, so the
/// plating and the tube overlap and no sliver opens between them.
fn lobby_bore() -> Geometry {
    let frame = lobby_tube_frame();
    let station = |z: f64| {
        LoftStation::frame(
            [frame.centre[0] - CENTRE[0], frame.centre[1], z],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            Profile2D::ellipse([frame.radii[0] - 0.05, frame.radii[1] - 0.05], 48),
        )
    };
    Geometry::loft([station(R_IN + WALL + 1.0), station(R_IN - 1.0)])
}

/// The tube round the lobby, from the hab's tube to the drum: an ellipse
/// round its room grown as the skin grows the station's, cut back from every
/// room and from the dome's inside.
///
/// # Errors
///
/// What the part refuses.
fn lobby_tube(sections: &[Section]) -> Result<Part> {
    let wall = super::hull::EXTERIOR_WALL;
    let frame = lobby_tube_frame();
    let [belly, roof] = frame.heights;
    let station = |z: f64| {
        LoftStation::frame(
            [frame.centre[0], frame.centre[1], z],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            Profile2D::ellipse(frame.radii, 48),
        )
    };
    let tube = Geometry::loft([station(frame.z[1]), station(frame.z[0])]);
    let inside = Geometry::cylinder(R_IN + 0.12, 20.0, SEGMENTS).placed(Pose::at([
        CENTRE[0],
        BELLY - 1.0,
        CENTRE[1],
    ]));
    // The lobby's own room, walls and plates, as the skin cuts every
    // section's.
    let grow = wall + super::hull::OVERHANG;
    let own = boxed(
        [
            LOBBY[0][0] - grow,
            belly - super::hull::RIB_HEIGHT,
            LOBBY[0][1] - grow,
        ],
        [
            LOBBY[1][0] + grow,
            roof + super::hull::RIB_HEIGHT,
            LOBBY[1][1] + grow,
        ],
    );
    let rooms = super::skin::rooms_of(sections)?;
    let solid = tube.subtract(rooms).subtract(own).subtract(inside);
    Ok(Part::builder("station-arboretum:lobby-tube")
        .element(
            Element::new("tube", solid, "hull-panel")
                .far()
                .uv(UvMode::Cylindrical {
                    axis: ashlar::Axis::Z,
                })
                .uv_scale(super::skin::PANEL_SCALE),
        )
        .build()?)
}

/// One bed of a cliff's mass: a block `[x0, x1]` across, `[y0, y1]` up and
/// `[z0, z1]` deep, rounded a little at its arrises, a thin one less.
fn bed([x0, x1]: [f64; 2], [y0, y1]: [f64; 2], [z0, z1]: [f64; 2]) -> Sdf {
    let half = [(x1 - x0) * 0.5, (y1 - y0) * 0.5, (z1 - z0) * 0.5];
    let rounding = 0.08_f64.min(half[0].min(half[1]).min(half[2]) * 0.8);
    Sdf::round_box(
        [
            f64::midpoint(x0, x1),
            f64::midpoint(y0, y1),
            f64::midpoint(z0, z1),
        ],
        half,
        rounding,
    )
}

/// The cliff the cascade comes down, in the garden's frame: one face across
/// the back of the garden, wider than the falls, in two tiers that stand
/// either side of the water and leave it a slot between buttresses.
///
/// Each tier is beds of unequal depth, so its face steps in and out: the
/// upper beds overhang the lower, and the top of the lower tier is a ledge
/// before the upper tier rises behind it. Vertical joints are cut into the
/// face, blocks lie broken at its foot, and the whole is roughened. The
/// ground the falls raise stands behind it, and the water runs in the slot
/// over the river's own bed.
fn cliff_field() -> Sdf {
    // The west half; the east is its mirror, roughened apart.
    let gap = 1.62;
    let mut beds = Vec::new();
    // The lower tier, from the pool's floor to the ledge the upper fall
    // lands on, its face at the lower brink.
    for (k, (y0, y1, front)) in [(-0.6, 0.5, -3.15), (0.5, 1.3, -3.4), (1.3, 2.35, -3.25)]
        .into_iter()
        .enumerate()
    {
        let reach = 6.3 - 0.4 * f64::from(u8::try_from(k).unwrap_or(0));
        beds.push(bed([gap, reach], [y0, y1], [-5.3, front]));
    }
    // The upper tier, set back to leave the ledge, from the ledge to the
    // top, the upper beds overhanging.
    for (y0, y1, front) in [(2.0, 3.1, -4.85), (3.1, 4.1, -4.7), (4.1, 5.15, -4.55)] {
        beds.push(bed([gap, 5.3], [y0, y1], [-7.6, front]));
    }
    // The back of the slot, behind the outlet.
    beds.push(bed([0.0, gap + 0.2], [1.9, 5.15], [-7.6, -6.0]));
    // Buttresses either side of the slot, standing out from both tiers.
    beds.push(bed([gap, gap + 0.9], [-0.6, 2.6], [-4.0, -2.85]));
    beds.push(bed([gap, gap + 0.8], [2.0, 5.3], [-6.0, -4.35]));
    let mass = Sdf::smooth_union(beds, 0.06);
    // Bedding planes and joints, cut into the face.
    let mut cuts = Vec::new();
    for y in [0.5, 1.3, 3.1, 4.1] {
        cuts.push(bed([gap - 0.5, 7.0], [y - 0.03, y + 0.03], [-3.6, -2.5]));
    }
    for (x, low, high) in [
        (2.9, -0.6, 2.4),
        (4.4, 0.4, 2.4),
        (3.4, 2.0, 5.3),
        (4.6, 2.0, 4.2),
    ] {
        cuts.push(bed([x - 0.04, x + 0.04], [low, high], [-5.0, -2.6]));
    }
    let face = mass.minus(cuts, 0.02).folded(ashlar::Axis::X, 0.0);
    // Blocks broken off and lying at the foot, not mirrored.
    let blocks = [
        ([3.0, -0.25, -2.7], [0.55, 0.38, 0.42]),
        ([-3.7, -0.2, -2.8], [0.62, 0.42, 0.5]),
        ([5.1, -0.1, -3.0], [0.45, 0.5, 0.4]),
        ([-5.4, -0.25, -3.1], [0.5, 0.35, 0.45]),
        ([2.3, -0.35, -2.55], [0.32, 0.26, 0.3]),
    ]
    .map(|(centre, half)| Sdf::round_box(centre, half, 0.12));
    Sdf::smooth_union(std::iter::once(face).chain(blocks), 0.04)
        .displaced(0.16, 1.2, 3, 61)
        .displaced(0.05, 0.35, 2, 67)
}

/// The cliff as a part, a sculpted solid in the cliff rock, at
/// [`CLIFF_EDGE`] at its nearest level.
///
/// # Errors
///
/// What the part refuses.
fn cliff() -> Result<Part> {
    Ok(Part::builder("station-arboretum:cliff")
        .element(
            Element::new("cliff", Geometry::sdf(cliff_field(), CLIFF_EDGE), "rock")
                .interior()
                .uv(UvMode::Triplanar)
                .collision(Collision::Bounds),
        )
        .build()?)
}

/// The cliff's lattice at its nearest level, metres.
pub const CLIFF_EDGE: f64 = 0.16;

/// The outlet the water leaves the rock by: a duct's square mouth with a
/// lip, its floor at the water's level and its throat dark.
///
/// # Errors
///
/// What the part refuses.
fn outlet() -> Result<Part> {
    let level = garden::POOL_LEVEL + 0.03 + garden::FALL_DROP + garden::OFFSET[1];
    let [w, h, d] = [1.1, 0.42, 0.9];
    let mouth = boxed([-w * 0.5, level - 0.1, -d], [w * 0.5, level + h, 0.0]).subtract(
        boxed(
            [-w * 0.5 + 0.08, level, -d - 0.1],
            [w * 0.5 - 0.08, level + h - 0.08, 0.1],
        )
        .cut_material("dark"),
    );
    let lip = boxed(
        [-w * 0.5 - 0.06, level + h - 0.02, 0.0],
        [w * 0.5 + 0.06, level + h + 0.06, 0.08],
    );
    Ok(Part::builder("station-arboretum:outlet")
        .element(Element::new("mouth", mouth, "rib").interior())
        .element(Element::new("lip", lip, "pipe-blue").interior())
        .build()?)
}

/// The lobby's kit: the junction's bulkhead at its north end, a rib, lit
/// chamfers on both walls and the guides by the garden's door.
fn lobby_kit(shell: &mut Shell) -> Result<()> {
    shell.add(
        "door-bulkhead-north",
        doors::bulkhead("station:bulkhead", "bulkhead-north", doors::Bulkhead::Door)?,
        Pose::at([DOOR_X, 0.0, LOBBY[1][1]]).rotated(yaw(180.0)),
    );
    let mid = f64::midpoint(LOBBY[0][1], LOBBY[1][1]);
    shell.add(
        "rib-lobby-1",
        structure::rib(
            "station-arboretum:rib",
            (LOBBY[1][0] - LOBBY[0][0]) * 0.5,
            CLEAR,
        )?,
        Pose::at([DOOR_X, 0.0, mid]).rotated(yaw(90.0)),
    );
    let r = structure::RIB * 0.5;
    let bays = [
        [LOBBY[0][1] + 0.05, mid - r],
        [mid + r, LOBBY[1][1] - doors::BULKHEAD_FRAME[2] - 0.05],
    ];
    let mut strip = 0;
    for (k, [a, b]) in bays.into_iter().enumerate() {
        let (length, middle) = (b - a, f64::midpoint(a, b));
        for (side, x, turn) in [("w", LOBBY[0][0], 90.0), ("e", LOBBY[1][0], -90.0)] {
            let pose = Pose::at([x, 0.0, middle]).rotated(yaw(turn));
            shell.add(
                format!("chamfer-lobby-{}-{side}", k + 1),
                structure::chamfer(
                    &format!("station-arboretum:chamfer-{}", (length * 1000.0).round()),
                    length,
                    CLEAR,
                    true,
                )?,
                pose,
            );
            strip += 1;
            shell.add(
                format!("light-strip-lobby-{strip}"),
                structure::light_strip("station:light-strip")?,
                pose.compose(structure::strip_pose(CLEAR)),
            );
        }
    }
    let guide = structure::light_guide("station:light-guide")?;
    for (k, (x, turn)) in [(LOBBY[0][0], 90.0), (LOBBY[1][0], -90.0)]
        .into_iter()
        .enumerate()
    {
        shell.add(
            format!("light-guide-lobby-{}", k + 1),
            guide.clone(),
            Pose::at([x, 0.16, LOBBY[0][1] + 0.4]).rotated(yaw(turn)),
        );
    }
    Ok(())
}

/// Where the glazing's rings stand, as shares of the angle from the crown
/// to the drum's top.
pub const RINGS: [f64; 2] = [0.68, 0.36];
/// The grow lamps under the dome, each where it hangs, garden `[x, z]` and
/// height over the deck, and where it points, garden `[x, y, z]` with the
/// deck's heights: five on a ring hung from the inner of the glazing's
/// rings over the garden, five from the outer over the walkway's planter and
/// the garden's edge, and one under the crown on the cascade, its key light.
#[must_use]
pub fn lamps() -> Vec<([f64; 3], [f64; 3])> {
    let floor = garden::STAIR_FOOT.1 + garden::OFFSET[1];
    let mut lamps: Vec<([f64; 3], [f64; 3])> = Vec::new();
    for (count, radius, y, turn) in [(5, 5.2, 8.0, 18.0), (5, 10.4, 6.6, 54.0)] {
        for k in 0..count {
            let [x, z] = out(f64::from(k) * 360.0 / f64::from(count) + turn);
            // The outer ones lean in, onto the garden's edge below them.
            let lean = if radius > 8.0 { 0.75 } else { 1.0 };
            lamps.push((
                [x * radius, y, z * radius],
                [x * radius * lean, floor, z * radius * lean],
            ));
        }
    }
    let [fx, fz] = garden::FALL_FOOT;
    lamps.push(([0.0, 9.4, 1.6], [fx, floor + 1.6, fz - 0.6]));
    lamps
}

/// A grow lamp: a round housing with its lens facing down at the part's
/// origin, hung on a rod `drop` metres long.
///
/// # Errors
///
/// What the part refuses.
fn lamp(id: &str, drop: f64) -> Result<Part> {
    Ok(Part::builder(id)
        .element(
            Element::new(
                "lens",
                Geometry::cylinder(0.42, 0.02, 32).placed(Pose::at([0.0, 0.0, 0.0])),
                "light",
            )
            .interior()
            .standalone()
            .far(),
        )
        .element(
            Element::new(
                "housing",
                Geometry::revolve(
                    vec![
                        [0.0, 0.02],
                        [0.46, 0.02],
                        [0.48, 0.09],
                        [0.24, 0.3],
                        [0.0, 0.3],
                    ],
                    32,
                ),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "rod",
                Geometry::cylinder(0.018, drop, 8).placed(Pose::at([0.0, 0.3, 0.0])),
                "rib",
            )
            .interior()
            .lod_size(1.0),
        )
        .build()?)
}

/// The dome's lights: its grow lamps, each hung on a rod from the glazing's
/// ring over it and turned to point where [`lamps`] says.
fn lights_kit(shell: &mut Shell) -> Result<()> {
    let (radius, middle) = sphere();
    for (k, ([x, y, z], [tx, ty, tz])) in lamps().into_iter().enumerate() {
        // Up to the glazing over it, along the sphere.
        let r = x.hypot(z);
        let top = middle + (radius * radius - r * r).max(0.0).sqrt() - 0.15;
        let aim = DVec3::new(tx - x, ty - y, tz - z).normalize();
        let turn = DQuat::from_rotation_arc(DVec3::NEG_Y, aim);
        shell.add(
            format!("light-canopy-{}", k + 1),
            lamp(
                &format!("station-arboretum:lamp-{}", ((top - y) * 10.0).round()),
                (top - y - 0.3).max(0.2),
            )?,
            Pose::at([CENTRE[0] + x, y, CENTRE[1] + z]).rotated(turn),
        );
    }
    Ok(())
}

/// The dome's parts, placed about its axis.
fn dome_kit(shell: &mut Shell, sections: &[Section]) -> Result<()> {
    let axis = Pose::at([CENTRE[0], 0.0, CENTRE[1]]);
    shell.add("well", well()?, axis);
    shell.add("dome", dome()?, axis);
    shell.add("stair", stair()?, axis);
    shell.add(
        "cliff",
        cliff()?,
        Pose::at([CENTRE[0], garden::OFFSET[1], CENTRE[1]]),
    );
    lights_kit(shell)?;
    shell.add(
        "outlet",
        outlet()?,
        Pose::at([
            CENTRE[0] + garden::OUTLET[0],
            0.0,
            CENTRE[1] + garden::OUTLET[1] - 0.05,
        ]),
    );
    shell.add("lobby-tube", lobby_tube(sections)?, Pose::default());
    shell.room(room());
    Ok(())
}

/// The arboretum's shell with its kit, before its things. `sections` are
/// the others, whose rooms the lobby's tube is cut back from.
///
/// # Errors
///
/// What the plan or a kit part refuses.
pub fn shell(sections: &[Section]) -> Result<Building> {
    let mut shell = Shell::new(&plan())?;
    lobby_kit(&mut shell)?;
    dome_kit(&mut shell, sections)?;
    shell.build(&SLOTS)
}

/// The arboretum's rooms as the furnisher reads them: the lobby. The garden
/// is not a room things stand in.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<FurnishRoom>> {
    rooms_of(&plan(), &ROOMS)
}

/// The arboretum, built beside `sections`.
///
/// # Errors
///
/// What the shell or the checks refuse.
pub fn build(sections: &[Section]) -> Result<Option<Section>> {
    if !BUILT {
        return Ok(None);
    }
    let shell = shell(sections)?;
    let rooms = rooms()?;
    let kit = super::crew::kit();
    let dressed = dressed(shell, &rooms, Vec::new(), &kit)?;
    Ok(Some(Section {
        id: ID,
        plan: plan(),
        rooms,
        crew: Vec::new(),
        placements: dressed.placements,
        things: dressed.things,
        building: dressed.building,
    }))
}

/// The stratum the planters' plants are filed in.
pub const PLANTERS: &str = "planters";
/// The planters' lattice: a cell a plant, fine enough that a plant snapped
/// to the middle of its cell stays on the soil.
pub const PLANTER_FOOTPRINT: f64 = 0.3;

/// What grows in the walkway's planter: ferns, low shrubs and tufts of the
/// tall grass, one every 1.1 m round the ring, each standing in the middle of
/// its cell of [`PLANTER_FOOTPRINT`] on the soil, as points of the station's
/// chunk (`chunk_size` metres at the origin). They are not placed by a
/// stratum, since a planter is not ground; a game may bring its own points
/// to the instance path, and these are the station's.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a plant's place and turn narrow to the file's f32 and u16"
)]
pub fn planter_layers(stratum: u32) -> Vec<ashlar::scatter::ScatterFileLayer> {
    use ashlar::scatter::{ScatterFileLayer, ScatterInstance};
    let [s0, s1] = stair_gap();
    let (from, to) = (s1 + 1.5, s0 + 360.0 - 1.5);
    let r = RING + PLANTER[0] * 0.5;
    let count = ((to - from).to_radians() * r / 0.55).floor() as u32;
    let species = [
        ("planter-fern", "fern", [0.55, 0.8]),
        ("planter-shrub", "shrub", [0.35, 0.5]),
        ("planter-tuft", "dry-tuft", [1.1, 1.5]),
        ("planter-blossom", "blossom", [0.3, 0.45]),
        ("planter-gold", "gold", [0.28, 0.4]),
    ];
    let mut layers: Vec<ScatterFileLayer> = species
        .iter()
        .map(|(id, species, scale_range)| ScatterFileLayer {
            stratum,
            id: (*id).to_owned(),
            species: (*species).to_owned(),
            scale_range: *scale_range,
            points: Vec::new(),
        })
        .collect();
    let snap = |v: f64| ((v / PLANTER_FOOTPRINT).floor() + 0.5) * PLANTER_FOOTPRINT;
    let mut used = std::collections::BTreeSet::new();
    for k in 0..count {
        let a = from + (to - from) * (f64::from(k) + 0.5) / f64::from(count);
        let [dx, dz] = out(a);
        let at = [snap(CENTRE[0] + dx * r), snap(CENTRE[1] + dz * r)];
        let cell = [
            (at[0] / PLANTER_FOOTPRINT).floor() as i64,
            (at[1] / PLANTER_FOOTPRINT).floor() as i64,
        ];
        if !used.insert(cell) {
            continue;
        }
        // Ferns most, then shrubs, the two in flower, and a tall tuft.
        let hash = super::dock::seed_of(&format!("planter-{k}"));
        let which = match k % 8 {
            0 | 3 | 6 => 0,
            1 | 5 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        };
        let unit = |shift: u32| ((hash >> shift) & 0xffff) as f64 / 65_535.0;
        let [lo, hi] = species[which].2;
        layers[which].points.push(ScatterInstance {
            position: [at[0] as f32, (PLANTER[1] - 0.1) as f32, at[1] as f32],
            yaw: (unit(0) * std::f64::consts::TAU) as f32,
            scale: (lo + (hi - lo) * unit(16)) as f32,
            rank: unit(32) as f32,
            seed: (hash >> 48) as u16,
            normal: [0.0, 1.0, 0.0],
        });
    }
    for layer in &mut layers {
        layer.points.sort_by(|a, b| a.rank.total_cmp(&b.rank));
    }
    layers
}

/// Garden `[x, z]` to station `[x, y, z]` at garden height `y`.
#[must_use]
pub fn station_point([x, z]: [f64; 2], y: f64) -> DVec3 {
    DVec3::new(
        x + garden::OFFSET[0],
        y + garden::OFFSET[1],
        z + garden::OFFSET[2],
    )
}
