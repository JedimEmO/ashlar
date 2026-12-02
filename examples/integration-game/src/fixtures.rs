//! What lights a building's rooms, read from its cooked furniture and its
//! portals.
//!
//! A generated house is furnished from the household catalogue, and the cooked
//! file keeps every placement by id: `<house>:furniture:<room>-<item>-<n>`.
//! [`fixtures`] reads those ids and the building's [`AshlarSpaces`] and answers
//! where each light goes and which way it points. A pendant is lit at its bulb,
//! which is the part's origin. A hearth, a range and a candle are lit at their
//! fire or flame, an offset in the part's frame. A showcase fireplace, a part
//! whose name ends `-hearth`, is a hearth too, lit over its ember bed, and so
//! is a brazier in a room; a torch in its sconce is a candle that reaches
//! further. A room with no pendant gets a lamp under the middle of its
//! ceiling, and a window, a portal with a room on one side and the outside on
//! the other, gets a cone of daylight into its room. Outside every room,
//! [`street_lights`] lights the lamp posts and the braziers by night.
//!
//! A station's rooms are lit by kit parts whose instance ids say what they
//! are: `light-strip-{room}-{n}` a strip in a ceiling chamfer, lit at the
//! part's origin and tipped [`STRIP_TIP`] from straight down towards the
//! room's centre line; `light-panel-` a ceiling panel pointing down;
//! `light-glow-` a screen's or a console's glow out of the part's `+Z`,
//! but `light-glow-hydro-` a grow light over a rack ([`FixtureKind::Grow`]);
//! `light-guide-` a floor guide; `light-canopy-` a grow lamp high under a
//! garden's dome, pointing down ([`FixtureKind::Canopy`]); and
//! `light-lamp-` a cabin's warm reading
//! lamp on a wall, a [`FixtureKind::Lamp`] lit under its lens
//! ([`LAMP_LENS`]) and tipped [`LAMP_TIP`] down from the part's `+Z`. A room
//! with a strip, a panel or a canopy lamp gets no lamp of its own.
//!
//! A strip casts no shadow unless it is one of the few nearest the camera,
//! so its reach ends [`STRIP_SPARE`] past where its cone leaves its room
//! ([`cone_reach`]), and it does not light the room next door. Bevy fades a
//! light to nothing at its reach, so a strip cut short gains back the light
//! of the pool under it ([`Fixture::gain`]). A grow room's ceiling panels
//! burn low ([`GROW_ROOM_PANELS`]), so the grow lights' magenta holds it.
//!
//! It is a pure function of its inputs, so a test can feed it a few made-up
//! placements and rooms.
use ashlar_bevy::{
    ashlar::{CookedInstance, Room, ThingRef, glam::DVec3},
    prelude::AshlarSpaces,
};
use bevy::prelude::*;

use crate::lights::{FixtureKind, inside, light_point, range as lamp_range};

/// One light of a room, in its building's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixture {
    /// What it is.
    pub kind: FixtureKind,
    /// The room it lights, an index into [`AshlarSpaces::rooms`].
    pub room: usize,
    /// Where the light is, building frame.
    pub at: Vec3,
    /// The way a spot points, a unit vector, building frame.
    pub aim: Vec3,
    /// How far it reaches, metres.
    pub range: f32,
    /// Whether it is a station strip that fails now and then: the id of
    /// [`station::FAULTY_STRIP`](crate::lights::station::FAULTY_STRIP),
    /// which the lights hold to that strip's structure.
    pub fault: bool,
    /// What its light is multiplied by: 1, but for a strip whose reach its
    /// room cuts short ([`cone_reach`]), which keeps the light of its pool.
    pub gain: f32,
}

/// The hearth's fire in the hearth part's frame: over the embers, under the
/// pot's trivet, a little in front of the logs.
pub const HEARTH_FIRE: [f32; 3] = [0.0, 0.30, 0.40];
/// How far a hearth's light tips down from level, radians.
pub const HEARTH_TIP: f32 = 0.15;
/// How far a hearth's fire reaches, metres.
pub const HEARTH_RANGE: f32 = 3.5;
/// The range's fire in the range part's frame: just out of its fire door.
pub const RANGE_FIRE: [f32; 3] = [-0.25, 0.42, 0.72];
/// How far a range's fire reaches, metres.
pub const RANGE_RANGE: f32 = 2.5;
/// The fire of a showcase fireplace (`cottage:parlour-hearth`,
/// `keep:guard-hearth`, `keep:solar-hearth`), in its part's frame: over the
/// ember bed, which lies at y 0.125 to 0.195 and z 0.10 to 0.34. Its opening
/// faces `-Z`, the other way from a household hearth's.
pub const FIREPLACE_FIRE: [f32; 3] = [0.0, 0.25, 0.20];
/// A candle's flame in the candle part's frame.
pub const CANDLE_FLAME: [f32; 3] = [0.0, 0.283, 0.06];
/// A torch's flame in its sconce's frame, over its pitched head.
pub const TORCH_FLAME: [f32; 3] = [0.0, 0.66, 0.26];
/// How far a torch reaches, metres.
pub const TORCH_RANGE: f32 = 4.0;
/// A brazier's fire in its frame: over the bed of coals in its bowl.
pub const BRAZIER_FIRE: [f32; 3] = [0.0, 0.98, 0.278];
/// How far a brazier in the open reaches, metres.
pub const BRAZIER_RANGE: f32 = 6.0;
/// A lamp post's lantern in its frame: under the end of its arm.
pub const LAMP_POST_LANTERN: [f32; 3] = [0.0, 2.45, 0.65];
/// How far a lamp post reaches, metres.
pub const LAMP_POST_RANGE: f32 = 9.0;
/// The room a street light stands in: none.
pub const NO_ROOM: usize = usize::MAX;
/// How far a candle reaches, metres.
pub const CANDLE_RANGE: f32 = 2.0;
/// How far a window's light stands inside its room, metres.
pub const WINDOW_INSET: f32 = 0.20;
/// How far a window's light tips down from level, radians.
pub const WINDOW_TIP: f32 = 0.35;
/// How far past its room's far wall a window's light may reach, metres.
pub const WINDOW_SPARE: f32 = 0.15;
/// How far a pendant reaches past the farthest corner of its room's floor:
/// this times the way there, and [`PENDANT_SPARE`] more. Bevy fades a light
/// to nothing at its range, by `(1 - (d / range)^4)^2`, so a range that only
/// just reaches the corners leaves the walls near them at a third of their
/// light; at 1.4 times they keep about four fifths.
pub const PENDANT_REACH: f32 = 1.4;
/// See [`PENDANT_REACH`], metres.
pub const PENDANT_SPARE: f32 = 0.5;
/// A lamp's reach as a share of [`lamp_range`]: it hangs in a room with no
/// pendant and no shade, and lights it whole.
pub const LAMP_REACH: f32 = 0.9;

/// How far a station strip tips from straight down towards its room's
/// centre line, radians.
pub const STRIP_TIP: f32 = 0.5;
/// The farthest a station strip or panel reaches, metres.
pub const STRIP_RANGE: f32 = 6.0;
/// How far past the farthest point of its room its cone takes in a strip
/// reaches, metres ([`cone_reach`]).
pub const STRIP_SPARE: f32 = 0.1;
/// The most a strip whose reach is cut gains back ([`Fixture::gain`]).
pub const STRIP_GAIN: f32 = 1.5;
/// What a ceiling panel in a room with grow lights gives of its light.
pub const GROW_ROOM_PANELS: f32 = 0.3;
/// The id a hydroponics grow light starts with, a glow part over a rack.
pub const GROW_PREFIX: &str = "light-glow-hydro-";
/// The id a garden's grow lamp starts with: a lamp part hung under a dome,
/// lit at its origin and pointing down its `-Y`.
pub const CANOPY_PREFIX: &str = "light-canopy-";
/// How far out of its lens a strip's or a panel's light stands, metres.
pub const LENS_CLEAR: f32 = 0.06;
/// How far in front of its part's face a glow stands, metres.
pub const GLOW_OUT: f32 = 0.05;
/// Where a station reading lamp's light stands in its part's frame: under
/// its lens, clear of the shade, the part's origin being on the wall.
pub const LAMP_LENS: [f32; 3] = [0.0, -0.06, 0.105];
/// How far a reading lamp tips down from the way its part faces, radians.
pub const LAMP_TIP: f32 = 1.0;

/// How far a light may stand outside a room's prism and still be in it,
/// metres: a pendant's bulb hangs in the room, a fire stands in a breast set
/// into the wall.
const IN_ROOM: f32 = -0.05;

/// The lights of a building: one per pendant, hearth, range and candle among
/// `instances`, a lamp in every room of `spaces` that has no pendant, and one
/// per window. A placement in no room is left out.
#[must_use]
pub fn fixtures(instances: &[CookedInstance], spaces: &AshlarSpaces) -> Vec<Fixture> {
    let rooms = &spaces.rooms;
    let mut out = Vec::new();
    for instance in instances {
        let id = instance.id.as_str();
        // A thing the rules stood on a piece is named by its path from the
        // piece, `{piece}/{socket}/{rule}#{k}`: a kettle on the range or a
        // jar on its shelf is not the range's fire.
        if id.contains('/') {
            continue;
        }
        if let Some(fixture) = station_fixture(instance, rooms) {
            out.push(fixture);
            continue;
        }
        let (kind, offset, ahead, tip) = if id.contains("pendant") {
            (FixtureKind::Pendant, [0.0; 3], Vec3::NEG_Y, 0.0)
        } else if id.contains("-hearth-") {
            (FixtureKind::Hearth, HEARTH_FIRE, Vec3::Z, HEARTH_TIP)
        } else if instance.part.ends_with("-hearth") {
            (FixtureKind::Hearth, FIREPLACE_FIRE, Vec3::NEG_Z, HEARTH_TIP)
        } else if id.contains("-range-") {
            (FixtureKind::Range, RANGE_FIRE, Vec3::Z, 0.0)
        } else if id.contains("candle-on-") {
            (FixtureKind::Candle, CANDLE_FLAME, Vec3::Z, 0.0)
        } else if id.contains("-torch-") {
            (FixtureKind::Candle, TORCH_FLAME, Vec3::Z, 0.0)
        } else if id.contains("-brazier") {
            (FixtureKind::Hearth, BRAZIER_FIRE, Vec3::Z, 0.0)
        } else {
            continue;
        };
        let pose = instance.pose;
        let at = pose
            .transform_point(Vec3::from_array(offset).as_dvec3())
            .as_vec3();
        let Some(room) = room_of(rooms, at) else {
            continue;
        };
        let aim = if kind == FixtureKind::Pendant {
            Vec3::NEG_Y
        } else {
            let turned = (pose.rotation * ahead.as_dvec3()).as_vec3();
            let flat = Vec3::new(turned.x, 0.0, turned.z).normalize_or(Vec3::Z);
            (flat * tip.cos() - Vec3::Y * tip.sin()).normalize()
        };
        let range = match kind {
            FixtureKind::Pendant => pendant_range(rooms, room, at),
            FixtureKind::Hearth => HEARTH_RANGE,
            FixtureKind::Range => RANGE_RANGE,
            _ if id.contains("-torch-") => TORCH_RANGE,
            _ => CANDLE_RANGE,
        };
        out.push(Fixture {
            kind,
            room,
            at,
            aim,
            range,
            fault: false,
            gain: 1.0,
        });
    }
    // A grow room's ceiling panels are its work lights, turned low, so the
    // grow lights' magenta holds the room.
    let grown: Vec<usize> = out
        .iter()
        .filter(|fixture| fixture.kind == FixtureKind::Grow)
        .map(|fixture| fixture.room)
        .collect();
    for fixture in &mut out {
        if fixture.kind == FixtureKind::Panel && grown.contains(&fixture.room) {
            fixture.gain = GROW_ROOM_PANELS;
        }
    }
    for (index, room) in rooms.iter().enumerate() {
        let lit = out.iter().any(|fixture| {
            fixture.room == index
                && matches!(
                    fixture.kind,
                    FixtureKind::Pendant
                        | FixtureKind::Strip
                        | FixtureKind::Panel
                        | FixtureKind::Canopy
                )
        });
        if !lit {
            out.push(Fixture {
                kind: FixtureKind::Lamp,
                room: index,
                at: light_point(room),
                aim: Vec3::NEG_Y,
                range: lamp_range(room) * LAMP_REACH,
                fault: false,
                gain: 1.0,
            });
        }
    }
    out.extend(
        spaces
            .portals
            .iter()
            .filter_map(|portal| window(rooms, portal)),
    );
    out
}

/// The light of a station kit part, by its id (see the module docs), or
/// `None` for anything else and for a part in no room.
fn station_fixture(instance: &CookedInstance, rooms: &[Room]) -> Option<Fixture> {
    let id = instance.id.as_str();
    let kind = [
        ("light-strip-", FixtureKind::Strip),
        ("light-panel-", FixtureKind::Panel),
        (GROW_PREFIX, FixtureKind::Grow),
        (CANOPY_PREFIX, FixtureKind::Canopy),
        ("light-glow-", FixtureKind::Glow),
        ("light-guide-", FixtureKind::Guide),
        ("light-lamp-", FixtureKind::Lamp),
    ]
    .into_iter()
    .find_map(|(prefix, kind)| id.contains(prefix).then_some(kind))?;
    let pose = instance.pose;
    let ahead = (pose.rotation * DVec3::Z).as_vec3();
    let offset = match kind {
        FixtureKind::Glow | FixtureKind::Grow => ahead * GLOW_OUT,
        FixtureKind::Lamp => (pose.rotation * Vec3::from_array(LAMP_LENS).as_dvec3()).as_vec3(),
        _ => Vec3::ZERO,
    };
    let at = pose.transform_point(DVec3::ZERO).as_vec3() + offset;
    let room = room_of(rooms, at)?;
    let (aim, range) = match kind {
        FixtureKind::Strip => (
            strip_aim(&rooms[room], at),
            pendant_range(rooms, room, at).min(STRIP_RANGE),
        ),
        FixtureKind::Grow => (
            ahead.normalize_or(Vec3::Z),
            crate::lights::station::GROW_RANGE,
        ),
        FixtureKind::Canopy => (
            (pose.rotation * DVec3::NEG_Y)
                .as_vec3()
                .normalize_or(Vec3::NEG_Y),
            crate::lights::station::CANOPY_RANGE,
        ),
        FixtureKind::Panel => (Vec3::NEG_Y, pendant_range(rooms, room, at).min(STRIP_RANGE)),
        FixtureKind::Glow => (
            ahead.normalize_or(Vec3::Z),
            crate::lights::station::GLOW_RANGE,
        ),
        FixtureKind::Lamp => {
            let flat = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::Z);
            (
                (flat * LAMP_TIP.cos() - Vec3::Y * LAMP_TIP.sin()).normalize(),
                crate::lights::station::ACCENT_RANGE,
            )
        }
        _ => (Vec3::NEG_Y, crate::lights::station::GUIDE_RANGE),
    };
    // A strip's or a panel's light stands a little out of its lens, so the
    // lens and the bay round it cast no shadow of their own.
    let at = match kind {
        FixtureKind::Strip | FixtureKind::Panel => at + aim * LENS_CLEAR,
        _ => at,
    };
    // A strip casts no shadow but for the few nearest the camera, so its
    // reach ends where its cone leaves its room, and lights no room through
    // a wall.
    // Bevy fades a light to nothing at its range, so a reach cut to a small
    // room would halve the light under the strip as well as at the walls:
    // the strip gains back what its pool, where its axis leaves the room,
    // had at the longest reach.
    let (range, gain) = if kind == FixtureKind::Strip {
        let outer = crate::lights::station::STRIP
            .cone
            .map_or(STRIP_TIP, |cone| cone.0);
        let cut = range.min(cone_reach(&rooms[room], at, aim, outer) + STRIP_SPARE);
        let pool = cone_reach(&rooms[room], at, aim, 0.0);
        let gain = (fade(pool, STRIP_RANGE) / fade(pool, cut).max(1e-3)).clamp(1.0, STRIP_GAIN);
        (cut, gain)
    } else {
        (range, 1.0)
    };
    Some(Fixture {
        kind,
        room,
        at,
        aim,
        range,
        fault: kind == FixtureKind::Strip && id == crate::lights::station::FAULTY_STRIP.1,
        gain,
    })
}

/// What Bevy leaves of a light `d` metres away with its range `range`:
/// `(1 - (d / range)^4)^2`, and none past it.
#[must_use]
pub fn fade(d: f32, range: f32) -> f32 {
    let x = (d / range.max(1e-3)).clamp(0.0, 1.0);
    let w = 1.0 - x.powi(4);
    w * w
}

/// How far a light at `at` in `room`, building frame, reaches before it
/// leaves the room's prism, the farthest of the rays within `outer` radians
/// of `aim`. Rays are marched in [`REACH_STEP`]s, so the answer is long by
/// at most a step. A ray from a light a little outside the prism, as a lens
/// set in a chamfer is, counts once it enters it.
#[must_use]
pub fn cone_reach(room: &Room, at: Vec3, aim: Vec3, outer: f32) -> f32 {
    let aim = aim.normalize_or(Vec3::NEG_Y);
    let side = aim.any_orthonormal_vector();
    let up = aim.cross(side);
    let mut farthest: f32 = 0.0;
    for ring in 0..=REACH_RINGS {
        #[expect(clippy::cast_precision_loss, reason = "a few rings")]
        let off = outer * ring as f32 / REACH_RINGS as f32;
        let around = if ring == 0 { 1 } else { REACH_SPOKES };
        for spoke in 0..around {
            #[expect(clippy::cast_precision_loss, reason = "a few spokes")]
            let turn = std::f32::consts::TAU * spoke as f32 / around as f32;
            let way = aim * off.cos() + (side * turn.cos() + up * turn.sin()) * off.sin();
            #[expect(clippy::cast_precision_loss, reason = "a few hundred steps")]
            let along = |step: u32| step as f32 * REACH_STEP;
            let within = |step: u32| inside(room, in_room(room, at + way * along(step)), 0.0);
            let mut step = 0;
            while along(step) < REACH_ENTER && !within(step) {
                step += 1;
            }
            if along(step) >= REACH_ENTER {
                continue;
            }
            // In strides while the stride's end is in the room, then step by
            // step to the wall: a tenth of the tests, and the same answer
            // unless the room has a notch narrower than a stride.
            while along(step + REACH_STRIDE) < REACH_MOST && within(step + REACH_STRIDE) {
                step += REACH_STRIDE;
            }
            while along(step) < REACH_MOST && within(step) {
                step += 1;
            }
            farthest = farthest.max(along(step));
        }
    }
    farthest
}

/// The step [`cone_reach`] marches its rays in, metres.
pub const REACH_STEP: f32 = 0.02;
/// The steps in a stride of [`cone_reach`]'s march: 0.2 m.
const REACH_STRIDE: u32 = 10;
/// The rings of rays [`cone_reach`] takes from the axis to the cone's edge.
const REACH_RINGS: u32 = 6;
/// The rays on each ring.
const REACH_SPOKES: u32 = 24;
/// The farthest [`cone_reach`] marches, metres.
const REACH_MOST: f32 = 12.0;
/// How far a ray may go before it enters the room and still count, metres.
const REACH_ENTER: f32 = 0.3;

/// Straight down, tipped [`STRIP_TIP`] towards the centre line of `room`,
/// the line along its longer side through its middle. A strip on that line,
/// as one on a cabin's end wall is, tips along it towards the room's middle
/// instead, so it lights the room and not the wall under it; one in the
/// middle points straight down.
fn strip_aim(room: &Room, at: Vec3) -> Vec3 {
    let [x, _, z] = room.size;
    let p = in_room(room, at);
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let (across, along) = {
        let to_x = Vec3::new((x * 0.5) as f32 - p.x, 0.0, 0.0);
        let to_z = Vec3::new(0.0, 0.0, (z * 0.5) as f32 - p.z);
        if x >= z { (to_z, to_x) } else { (to_x, to_z) }
    };
    let way = if across.length() >= 0.05 {
        across
    } else if along.length() >= 0.05 {
        along
    } else {
        return Vec3::NEG_Y;
    };
    let towards = (room.pose.rotation * way.as_dvec3()).as_vec3().normalize();
    (Vec3::NEG_Y * STRIP_TIP.cos() + towards * STRIP_TIP.sin()).normalize()
}

/// The lights of a structure in the open: a [`FixtureKind::Street`] point
/// light at each lamp post's lantern (an instance whose id holds
/// `-lamp-post-`) and over each brazier's coals (`-brazier`) that stands in
/// no room. They belong to no room, so their [`Fixture::room`] is
/// [`NO_ROOM`], and they are lit by night only. A lamp post that is a loose
/// thing of the structure, in `things`, has its light as a merged one has.
#[must_use]
pub fn street_lights(instances: &[CookedInstance], things: &[ThingRef]) -> Vec<Fixture> {
    instances
        .iter()
        .map(|instance| (instance.id.as_str(), instance.pose))
        .chain(things.iter().map(|thing| (thing.id.as_str(), thing.pose)))
        .filter_map(|(id, pose)| {
            let (offset, range) = if id.contains("-lamp-post-") {
                (LAMP_POST_LANTERN, LAMP_POST_RANGE)
            } else if id.contains("-brazier") {
                (BRAZIER_FIRE, BRAZIER_RANGE)
            } else {
                return None;
            };
            let at = pose
                .transform_point(Vec3::from_array(offset).as_dvec3())
                .as_vec3();
            Some(Fixture {
                kind: FixtureKind::Street,
                room: NO_ROOM,
                at,
                aim: Vec3::NEG_Y,
                range,
                fault: false,
                gain: 1.0,
            })
        })
        .collect()
}

/// `point`, building frame, in `room`'s own frame.
fn in_room(room: &Room, point: Vec3) -> Vec3 {
    room.pose
        .inverse()
        .transform_point(point.as_dvec3())
        .as_vec3()
}

/// The room whose prism holds `point`, building frame, the first if several
/// do, allowing 5 cm outside it for a fire set into a wall.
#[must_use]
pub fn room_of(rooms: &[Room], point: Vec3) -> Option<usize> {
    rooms
        .iter()
        .position(|room| inside(room, in_room(room, point), IN_ROOM))
}

/// The corners of `room`'s floor, building frame.
fn floor_corners(room: &Room) -> Vec<Vec3> {
    let ring: Vec<[f64; 2]> = if room.outline.len() >= 3 {
        room.outline.clone()
    } else {
        let [x, _, z] = room.size;
        vec![[0.0, 0.0], [x, 0.0], [x, z], [0.0, z]]
    };
    ring.iter()
        .map(|&[x, z]| room.pose.transform_point(DVec3::new(x, 0.0, z)).as_vec3())
        .collect()
}

/// A pendant's reach: [`PENDANT_REACH`] times the way from its bulb to the
/// farthest corner of its room's floor and [`PENDANT_SPARE`] more, kept to
/// 3..7 m, and short of the floor of any room under it, which it would light
/// through its own floor.
fn pendant_range(rooms: &[Room], room: usize, at: Vec3) -> f32 {
    let farthest = floor_corners(&rooms[room])
        .into_iter()
        .map(|corner| corner.distance(at))
        .fold(0.0, f32::max);
    let mut range = (farthest * PENDANT_REACH + PENDANT_SPARE).clamp(3.0, 7.0);
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let own_floor = rooms[room].pose.translation.y as f32;
    for (index, below) in rooms.iter().enumerate() {
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let floor = below.pose.translation.y as f32;
        if index == room || floor >= own_floor - 0.5 {
            continue;
        }
        let over = in_room(below, Vec3::new(at.x, floor + 1.0, at.z));
        if inside(below, over, -0.5) {
            range = range.min(at.y - floor - 0.05);
        }
    }
    range
}

/// How far to look for a room either side of a portal, metres, in steps.
const PROBES: [f32; 4] = [0.3, 0.6, 0.9, 1.2];

/// The light of `portal` if it is a window: a room on one side, none on the
/// other, and its sill over the room's floor.
fn window(rooms: &[Room], portal: &ashlar_bevy::ashlar::Portal) -> Option<Fixture> {
    let centre = portal
        .corners
        .iter()
        .fold(DVec3::ZERO, |sum, corner| sum + *corner)
        .as_vec3()
        * 0.25;
    let normal = portal.normal.as_vec3();
    let flat = Vec3::new(normal.x, 0.0, normal.z);
    if flat.length() < 0.7 {
        return None;
    }
    let flat = flat.normalize();
    let side = |sign: f32| {
        PROBES
            .iter()
            .find_map(|&step| room_of(rooms, centre + flat * sign * step))
    };
    let (room, inward) = match (side(1.0), side(-1.0)) {
        (Some(room), None) => (room, flat),
        (None, Some(room)) => (room, -flat),
        _ => return None,
    };
    let shape = &rooms[room];
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let floor = shape.pose.translation.y as f32;
    let sill = portal
        .corners
        .iter()
        .map(|corner| corner.y)
        .fold(f64::INFINITY, f64::min);
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    if (sill as f32) - floor <= 0.3 {
        return None;
    }
    // Where the room starts behind the wall, then the light just inside it.
    let mut enter = 0.0;
    while enter < 2.0 && !inside(shape, in_room(shape, centre + inward * enter), 0.0) {
        enter += 0.05;
    }
    let at = centre + inward * (enter + WINDOW_INSET);
    let mut depth = 0.0;
    while depth < 12.0 && inside(shape, in_room(shape, at + inward * (depth + 0.1)), 0.0) {
        depth += 0.1;
    }
    let range = (depth + WINDOW_SPARE).clamp(2.0_f32.min(depth + 0.2), 7.0);
    Some(Fixture {
        kind: FixtureKind::Window,
        room,
        at,
        aim: (inward * WINDOW_TIP.cos() - Vec3::Y * WINDOW_TIP.sin()).normalize(),
        range,
        fault: false,
        gain: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use ashlar_bevy::ashlar::Pose;

    use super::*;

    fn placed(id: &str, at: [f64; 3]) -> CookedInstance {
        CookedInstance {
            id: id.into(),
            part: id.into(),
            pose: Pose::at(at),
            storey: None,
            palette: 0,
            replaces: Vec::new(),
            shadow: false,
        }
    }

    #[test]
    fn lamp_posts_are_street_lights_with_no_room() {
        let lights = street_lights(
            &[
                placed("street-0-1-lamp-post-0", [10.0, 0.0, 2.0]),
                placed("street-0-1-signpost-green", [12.0, 0.0, 2.0]),
                placed("yard-brazier", [0.0, 0.0, 0.0]),
            ],
            &[],
        );
        assert_eq!(lights.len(), 2, "{lights:?}");
        assert!(lights.iter().all(|light| light.kind == FixtureKind::Street));
        assert!(lights.iter().all(|light| light.room == NO_ROOM));
        let lamp = lights[0];
        assert!(
            (lamp.at - Vec3::new(10.0, 2.45, 2.65)).length() < 1e-5,
            "{lamp:?}"
        );
        // And no room's fixtures take them.
        let spaces = AshlarSpaces::default();
        let indoors = fixtures(
            &[placed("street-0-1-lamp-post-0", [10.0, 0.0, 2.0])],
            &spaces,
        );
        assert_eq!(indoors.len(), 0, "{indoors:?}");
    }

    #[test]
    fn braziers_light_as_hearths_and_torches_as_candles() {
        let room = Room::new("guardroom", [4.0, 3.0, 4.0]);
        let spaces = AshlarSpaces {
            rooms: vec![room],
            ..AshlarSpaces::default()
        };
        let lights = fixtures(
            &[
                placed("guard-torch-0", [1.0, 1.6, 0.0]),
                placed("guard-brazier-0", [2.0, 0.0, 2.0]),
            ],
            &spaces,
        );
        let torch = lights
            .iter()
            .find(|light| light.kind == FixtureKind::Candle)
            .expect("the torch is a candle");
        assert!((torch.range - TORCH_RANGE).abs() < 1e-6);
        assert!((torch.at - Vec3::new(1.0, 2.26, 0.26)).length() < 1e-5);
        let brazier = lights
            .iter()
            .find(|light| light.kind == FixtureKind::Hearth)
            .expect("the brazier is a hearth");
        assert!((brazier.at - Vec3::new(2.0, 0.98, 2.278)).length() < 1e-5);
    }

    #[test]
    fn a_thing_on_a_range_or_a_hearth_is_not_its_fire() {
        let room = Room::new("kitchen", [4.0, 3.0, 4.0]);
        let spaces = AshlarSpaces {
            rooms: vec![room],
            ..AshlarSpaces::default()
        };
        let lights = fixtures(
            &[
                placed("s0-kitchen-range-0", [1.0, 0.0, 0.5]),
                placed("s0-kitchen-range-0/top/range-kettle#0", [1.25, 0.84, 0.88]),
                placed("s0-kitchen-range-0/shelf/range-jars#2", [1.2, 1.37, 1.0]),
                placed("s0-living-hearth-0/hook/hearth-pot#0", [2.0, 0.8, 2.0]),
            ],
            &spaces,
        );
        let fires: Vec<&Fixture> = lights
            .iter()
            .filter(|light| matches!(light.kind, FixtureKind::Range | FixtureKind::Hearth))
            .collect();
        assert_eq!(fires.len(), 1, "{fires:?}");
        assert_eq!(fires[0].kind, FixtureKind::Range);
    }
}
