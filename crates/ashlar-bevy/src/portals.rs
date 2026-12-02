//! Recursive screen-space portal culling for multi-room [`AshlarBuilding`]s.
//!
//! Each spawned building carries declared [`Room`](ashlar::Room) volumes and
//! placed [`Portal`](ashlar::Portal) quads on [`AshlarSpaces`],
//! while every room-interior [`AshlarPiece`] carries
//! `zone: ZoneId::Room(room_id)`.
//!
//! Each frame in [`PostUpdate`], [`PortalCullingPlugin`] classifies active 3D
//! cameras against each building's rooms and recursively clips portal quads in
//! homogeneous clip / NDC space (`[-1, 1]^2`). Any [`ZoneId::Room`] not
//! reachable through a non-empty chained screen-space portal rectangle is not
//! drawn, saving indoor and exterior draw calls without binary space
//! partitions or baked PVS tables.
//!
//! Culling is meant to be conservative: a room the camera might see is drawn.
//! Where the graph cannot tell (a room no authored portal reaches, a portal
//! whose sides cannot be told apart, a wall too thick to say which rooms a door
//! joins) it errs toward drawing. A floor slab thin enough to be a stairwell is
//! looked through, but it does not make a room with no portal of its own
//! cullable.
//!
//! A room with a plan [`outline`](ashlar::Room::outline) is its prism, not
//! its box. A camera in the notch of an L room's box is outdoors, and a window
//! there joins the room whose outline it pierces, not every room whose box
//! reaches it. Behind clear glass a room the culler got wrong shows as a void,
//! so this matters for every window, not only for doors.
//!
//! # What it writes
//!
//! The culler never writes [`Visibility`]. That component is the game's: a
//! storey cut, a hidden exterior or a scripted reveal sets it, and a culler
//! that rewrote it every frame would undo them. It runs instead between Bevy's
//! visibility propagation and its per-view checks, and clears the
//! [`InheritedVisibility`] propagation computed for the pieces of rooms no
//! camera can see. It only ever hides: a piece of a room in view keeps what
//! its own `Visibility` and its root's gave it, and a piece it stops hiding is
//! given back exactly what propagation would have computed.
//!
//! A hidden room still casts shadows. A piece no camera can see may stand
//! between a light and a room one can: the floor of the storey above, with
//! the sun coming in at its window, or the wall of the next room. Left out of
//! the shadow maps, it let that sun fall through the ceiling onto the walls
//! below and into the haze as a shaft with no window behind it. So the pieces
//! are hidden for the cameras' visibility check only. Bevy's lights check
//! what they see after the cameras do, and between the two the culler gives
//! each hidden piece its propagated value back, then hides it again once the
//! lights have looked. At the end of the frame a hidden piece reads hidden,
//! as before; its `ViewVisibility` is set where a light's shadow needs it.
//!
//! A view that opens a building up (a storey cut, a hidden exterior) shows
//! rooms through walls and floors the culler takes to be solid, and the
//! culler would hide them. Put [`NoPortalCulling`] on the camera, or on the
//! building, while such a view is on.
//!
//! [`AshlarLevelHold`](crate::levels::AshlarLevelHold) takes pieces out of play
//! with `Disabled`. A disabled piece is not drawn whatever the culler decides;
//! when the hold brings it back it re-inserts the piece's `Visibility`,
//! propagation recomputes the piece, and the culler hides it again in the same
//! frame if its room is out of view.
//!
//! A door that stands shut closes its doorway. The culler does not look
//! through a portal the root's
//! [`AshlarShutPortals`](crate::joints::AshlarShutPortals) marks as shut, and it
//! walks the graph again when a door opens or shuts. The pieces of joints and
//! shards hang under entities of their own below the root, and are filed with
//! the root's own, except the pieces of a joint that shuts a portal: those are
//! never hidden, whatever room they are in. Shut, a door in room A fills the
//! doorway seen from room B, and room A is out of view from B because the
//! door shut it.
//!
//! A loose thing ([`AshlarThing`]) is a root of its own under its building's
//! root, and its file has no rooms. The culler files its pieces, and those of
//! its joints, under the room [`AshlarThing::room`] names in the building, so
//! a book on a table in a room out of view is hidden with the table, and is
//! lent to the lights with it. It files them again when the thing's pieces
//! arrive or go, or its room changes. A thing with no room is never hidden.
//!
//! # Cost
//!
//! A building's room graph (which portal joins which rooms, and the stairwell
//! links between storeys) is built once, when its spaces arrive or change, and
//! its pieces are filed by room when its children change. A frame walks the
//! graph again only when a camera or the building has moved, and touches only
//! the pieces of rooms it is hiding.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use ashlar::ZoneId;
use bevy::{
    camera::{
        Camera3d,
        visibility::{InheritedVisibility, VisibilitySystems},
    },
    ecs::entity_disabling::Disabled,
    light::SimulationLightSystems,
    math::{DVec3, Mat4, Vec2, Vec3, Vec4},
    prelude::*,
};

use crate::baked::{AshlarBuilding, AshlarPiece, AshlarSpaces, AshlarSpawned};
use crate::things::AshlarThing;

/// Maximum portal recursion hops (for example `Exterior -> foyer -> hall -> kitchen`).
/// A room further along a chain of open doors than this is not drawn, which
/// trades a long enfilade's far end for a bounded walk.
const MAX_PORTAL_DEPTH: u32 = 5;

/// Near-plane clip `w` epsilon in homogeneous clip space so portals straddling
/// the camera lens clip cleanly without flipping NDC signs.
const NEAR_W_EPS: f32 = 0.05;

/// Room bounding-box expansion (metres) when testing whether a camera stands
/// inside a room or inside a doorway threshold.
const CAMERA_ROOM_MARGIN: f32 = 0.28;

/// Room bounding-box expansion (metres) when matching placed wall portals
/// (doors and windows) to the rooms on either side of the wall. A portal lies
/// at the middle of its wall, so this matches walls up to twice as thick.
const PORTAL_WALL_MARGIN: f32 = 0.42;

/// How far either side of a portal's plane, metres, rooms are looked for when
/// fewer than two lie within [`PORTAL_WALL_MARGIN`] of it: half the thickest
/// wall a door is expected to pierce.
const PORTAL_WALL_REACH: f32 = 1.5;

/// The step that search takes along the portal's normal, metres.
const PORTAL_WALL_STEP: f32 = 0.25;

/// How far past a portal's plane, on the side of the zone it leads to, a camera
/// may stand and still be taken to look through it, metres. A camera that far
/// in is either in that zone already or cannot see into it through this
/// portal, since every ray through the portal heads back the other way.
const HALF_SPACE_SLACK: f32 = 0.25;

/// A room centre closer than this to a portal's plane, metres, says nothing
/// about which side of the portal the room is on.
const SIDE_EPSILON: f32 = 1e-3;

/// The step, metres, an outlined room is probed at either side of a portal
/// to tell which side it lies on: a few to cross the thinnest wall.
const SIDE_PROBE_STEP: f32 = 0.05;

/// Opt-out marker disabling portal culling on either a [`Camera3d`] entity (for
/// example top-down cutaway views) or a specific [`AshlarBuilding`] root entity.
///
/// A view that hides storeys or the exterior to open a building up should put
/// it on its camera while it does: such a view sees rooms through walls the
/// culler takes to be solid.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NoPortalCulling;

/// Axis-aligned 2D rectangle in Normalized Device Coordinates (`[-1, 1]^2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    /// Minimum `(x, y)` in NDC.
    pub min: Vec2,
    /// Maximum `(x, y)` in NDC.
    pub max: Vec2,
}

impl ScreenRect {
    /// The full viewport `[-1, -1] .. [1, 1]`.
    pub const FULL: Self = Self {
        min: Vec2::splat(-1.0),
        max: Vec2::splat(1.0),
    };

    /// Intersect two NDC rectangles, returning `None` when the overlap has
    /// zero or negative area.
    #[must_use]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let min = self.min.max(other.min);
        let max = self.max.min(other.max);
        (max.x > min.x + 1e-4 && max.y > min.y + 1e-4).then_some(Self { min, max })
    }

    /// Whether `other` lies wholly inside this rectangle.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.min.cmple(other.min).all() && self.max.cmpge(other.max).all()
    }

    /// Area of the NDC rectangle (`0.0 ..= 4.0`).
    #[must_use]
    pub fn area(self) -> f32 {
        (self.max.x - self.min.x).max(0.0) * (self.max.y - self.min.y).max(0.0)
    }
}

/// Project a 3D convex quad (`corners` in building-local space) through
/// `clip_from_local`, clipping against `w >= NEAR_W_EPS`, and return its
/// tightened NDC bounding rectangle intersected with `viewport`.
#[must_use]
pub fn project_portal_quad(
    corners: [Vec3; 4],
    clip_from_local: &Mat4,
    viewport: ScreenRect,
) -> Option<ScreenRect> {
    let clip: [Vec4; 4] = corners.map(|p| *clip_from_local * p.extend(1.0));

    // Sutherland-Hodgman clip of the 4-gon against `w >= NEAR_W_EPS`.
    let mut clipped = [Vec4::ZERO; 8];
    let mut count = 0usize;
    for i in 0..4 {
        let a = clip[i];
        let b = clip[(i + 1) % 4];
        let a_in = a.w >= NEAR_W_EPS;
        let b_in = b.w >= NEAR_W_EPS;
        if a_in {
            clipped[count] = a;
            count += 1;
        }
        if a_in != b_in {
            let denom = b.w - a.w;
            if denom.abs() > 1e-7 {
                let t = ((NEAR_W_EPS - a.w) / denom).clamp(0.0, 1.0);
                clipped[count] = a.lerp(b, t);
                count += 1;
            }
        }
    }
    if count < 3 {
        return None;
    }

    let mut min_xy = Vec2::splat(f32::INFINITY);
    let mut max_xy = Vec2::splat(f32::NEG_INFINITY);
    let mut any_in_front_of_far = false;
    for v in &clipped[..count] {
        let inv_w = 1.0 / v.w.max(NEAR_W_EPS);
        let ndc = Vec2::new(v.x * inv_w, v.y * inv_w);
        let ndc_z = v.z * inv_w;
        // Bevy uses reverse-Z (`ndc_z` in `[0, 1]` for perspective).
        if ndc_z >= -1.0 {
            any_in_front_of_far = true;
        }
        min_xy = min_xy.min(ndc);
        max_xy = max_xy.max(ndc);
    }
    if !any_in_front_of_far {
        return None;
    }

    let raw = ScreenRect {
        min: min_xy,
        max: max_xy,
    };
    viewport.intersect(raw)
}

/// A room's box in the building's frame, and its plan outline when it has one.
#[derive(Clone, Debug)]
struct LocalRoom {
    inv_pose_rot: Quat,
    pose_trans: Vec3,
    size: Vec3,
    /// The bounds of its eight corners.
    min: Vec3,
    max: Vec3,
    /// The room's plan in its own frame, `[x, z]`, or empty for a box room.
    /// An L room's box covers its notch, and a camera in the notch, or a
    /// window of the room in the notch, is not in the room.
    outline: Vec<Vec2>,
}

impl LocalRoom {
    fn from_room(room: &ashlar::Room) -> Self {
        let pose_trans = room.pose.translation.as_vec3();
        let rot = room.pose.rotation.as_quat();
        let size = DVec3::from_array(room.size).as_vec3();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a room's plan in metres, which f32 holds to well under a millimetre"
        )]
        let outline = room
            .outline
            .iter()
            .map(|&[x, z]| Vec2::new(x as f32, z as f32))
            .collect::<Vec<_>>();
        let outline = if outline.len() >= 3 {
            outline
        } else {
            Vec::new()
        };
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for corner in 0..8 {
            let local = Vec3::new(
                if corner & 1 == 0 { 0.0 } else { size.x },
                if corner & 2 == 0 { 0.0 } else { size.y },
                if corner & 4 == 0 { 0.0 } else { size.z },
            );
            let p = pose_trans + rot * local;
            min = min.min(p);
            max = max.max(p);
        }
        Self {
            inv_pose_rot: rot.inverse(),
            pose_trans,
            size,
            min,
            max,
            outline,
        }
    }

    fn centre(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Whether `p_building` is in the room grown by `margin`: in its box, or,
    /// for a room with an outline, in its prism: within the box's height and
    /// inside the outline or within `margin` of it.
    fn contains(&self, p_building: Vec3, margin: f32) -> bool {
        let local = self.inv_pose_rot * (p_building - self.pose_trans);
        let in_box = local.x >= -margin
            && local.y >= -margin
            && local.z >= -margin
            && local.x <= self.size.x + margin
            && local.y <= self.size.y + margin
            && local.z <= self.size.z + margin;
        if !in_box || self.outline.is_empty() {
            return in_box;
        }
        let plan = Vec2::new(local.x, local.z);
        inside_ring(&self.outline, plan) || distance_to_ring(&self.outline, plan) <= margin
    }

    /// Which side of a portal's plane, through `centre` with normal `n`, the
    /// room lies on: `n` or `-n`, or `None` where that cannot be told.
    ///
    /// A box room's centre says. An outlined room's box centre can lie in its
    /// notch, across the very window it is asked about, so the room is
    /// probed instead, a step at a time either side of the portal, and the
    /// first side found inside it, and not the other, is its side.
    fn side_of(&self, centre: Vec3, n: Vec3) -> Option<Vec3> {
        if !self.outline.is_empty() {
            let mut step = SIDE_PROBE_STEP;
            while step <= PORTAL_WALL_REACH + 1e-4 {
                let ahead = self.contains(centre + n * step, 0.0);
                let behind = self.contains(centre - n * step, 0.0);
                if ahead != behind {
                    return Some(if ahead { n } else { -n });
                }
                step += SIDE_PROBE_STEP;
            }
        }
        let distance = n.dot(self.centre() - centre);
        (distance.abs() > SIDE_EPSILON).then(|| n * distance.signum())
    }
}

/// Whether `p` lies inside the closed `ring`, by the even-odd rule.
fn inside_ring(ring: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// How far `p` lies from the nearest edge of the closed `ring`.
fn distance_to_ring(ring: &[Vec2], p: Vec2) -> f32 {
    let mut nearest = f32::INFINITY;
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let edge = b - a;
        let t = ((p - a).dot(edge) / edge.length_squared().max(1e-12)).clamp(0.0, 1.0);
        nearest = nearest.min(p.distance(a + edge * t));
    }
    nearest
}

/// The exterior, as a zone of a [`PortalGraph`]; room `i` of the spaces is
/// zone `i + 1`.
const EXTERIOR: usize = 0;

#[derive(Clone, Debug)]
struct PortalEdge {
    target: usize,
    corners: [Vec3; 4],
    centre: Vec3,
    /// The portal's normal, signed toward `target`, so a camera standing on
    /// the target's side (the windowless back of a house whose front door
    /// faces away, say) does not look back through it. `None` where the
    /// sides cannot be told apart, which keeps the edge.
    into_target: Option<Vec3>,
    /// The index of the portal in [`AshlarSpaces::portals`] the edge goes
    /// through, which a shut door closes; `None` for a stairwell link.
    portal: Option<usize>,
}

/// Which zones open onto which, through which quads. Built once per set of
/// spaces: nothing in it depends on the camera.
#[derive(Clone, Debug, Default)]
struct PortalGraph {
    rooms: Vec<LocalRoom>,
    /// The edges out of each zone.
    edges: Vec<Vec<PortalEdge>>,
    /// Per room, whether an authored wall portal opens onto it. A room none
    /// does is always drawn, so a cutaway room nobody gave a door does not
    /// vanish. The stairwell links [`Self::join_storeys`] guesses at do not
    /// count: a storey whose windows nobody marked as portals would otherwise
    /// be culled from the street.
    reached: Vec<bool>,
    /// The rooms by height, so a point is tested against the rooms of its
    /// own storeys and not every room of a tower block.
    levels: Levels,
}

/// The slack a room's box is given in [`Levels`], metres: more than any
/// margin a room is grown by when a point is looked for in it, along any
/// axis of a turned room.
const LEVEL_SLACK: f32 = 1.0;

/// Rooms in rows a metre high. A room is in every row its bounds, grown by
/// [`LEVEL_SLACK`], reach, in the order of its index.
#[derive(Clone, Debug, Default)]
struct Levels {
    base: f32,
    rows: Vec<Vec<usize>>,
}

impl Levels {
    fn new(rooms: &[LocalRoom]) -> Self {
        let base = rooms
            .iter()
            .map(|room| room.min.y)
            .fold(f32::INFINITY, f32::min)
            - LEVEL_SLACK;
        let mut levels = Self {
            base,
            rows: Vec::new(),
        };
        for (index, room) in rooms.iter().enumerate() {
            let (Some(low), Some(high)) = (
                levels.row(room.min.y - LEVEL_SLACK),
                levels.row(room.max.y + LEVEL_SLACK),
            ) else {
                continue;
            };
            if levels.rows.len() <= high {
                levels.rows.resize(high + 1, Vec::new());
            }
            for row in &mut levels.rows[low..=high] {
                row.push(index);
            }
        }
        levels
    }

    /// The row a height falls in, or `None` under the lowest room.
    fn row(&self, y: f32) -> Option<usize> {
        let row = (y - self.base).floor();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a row of a building, not negative"
        )]
        (row >= 0.0 && row.is_finite()).then_some(row as usize)
    }

    /// The rooms that may hold a point at height `y`, in the order of their
    /// indexes.
    fn at(&self, y: f32) -> &[usize] {
        self.row(y)
            .and_then(|row| self.rows.get(row))
            .map_or(&[], Vec::as_slice)
    }
}

impl PortalGraph {
    fn new(spaces: &AshlarSpaces) -> Self {
        let rooms: Vec<LocalRoom> = spaces.rooms.iter().map(LocalRoom::from_room).collect();
        let mut graph = Self {
            edges: vec![Vec::new(); rooms.len() + 1],
            reached: vec![false; rooms.len()],
            levels: Levels::new(&rooms),
            rooms,
        };
        for (index, portal) in spaces.portals.iter().enumerate() {
            graph.join_portal(index, portal);
        }
        graph.join_storeys();
        graph
    }

    /// Two edges, `a` to `b` and back, through one quad. `into_b` is the
    /// quad's normal signed toward `b`; `portal` is the portal it is, if any.
    fn link(
        &mut self,
        (a, b): (usize, usize),
        corners: [Vec3; 4],
        into_b: Option<Vec3>,
        portal: Option<usize>,
    ) {
        let centre = (corners[0] + corners[1] + corners[2] + corners[3]) * 0.25;
        self.edges[a].push(PortalEdge {
            target: b,
            corners,
            centre,
            into_target: into_b,
            portal,
        });
        self.edges[b].push(PortalEdge {
            target: a,
            corners,
            centre,
            into_target: into_b.map(|v| -v),
            portal,
        });
    }

    /// Whether none of `eyes`, in the building's frame, stands in a room, by
    /// the margin [`Self::mark_visible`] places a camera with. A camera in a
    /// doorway between two rooms is within that margin of one of them, so
    /// walking through a door is not a step out of doors and back.
    fn outdoors(&self, mut eyes: impl Iterator<Item = Vec3>) -> bool {
        !eyes.any(|eye| {
            self.rooms_containing(eye, CAMERA_ROOM_MARGIN)
                .next()
                .is_some()
        })
    }

    fn rooms_containing(&self, p: Vec3, margin: f32) -> impl Iterator<Item = usize> + '_ {
        debug_assert!(
            margin < LEVEL_SLACK * 0.5,
            "a margin the levels' slack covers"
        );
        self.levels
            .at(p.y)
            .iter()
            .copied()
            .filter(move |&index| self.rooms[index].contains(p, margin))
    }

    /// Join the rooms a wall portal opens onto. Two or more within
    /// [`PORTAL_WALL_MARGIN`] of its centre are joined to each other. Fewer
    /// means a door in an outside wall, or a wall thicker than the margin
    /// reaches across; then the nearest room along the normal on each side, up
    /// to [`PORTAL_WALL_REACH`], is joined too, and since a thick wall and a
    /// gap of open air look the same from here, so is the exterior.
    fn join_portal(&mut self, index: usize, portal: &ashlar::Portal) {
        let corners = portal.corners.map(DVec3::as_vec3);
        let centre = (corners[0] + corners[1] + corners[2] + corners[3]) * 0.25;
        let normal = portal.normal.as_vec3().try_normalize().or_else(|| {
            (corners[1] - corners[0])
                .cross(corners[3] - corners[0])
                .try_normalize()
        });
        let mut beside: BTreeSet<usize> =
            self.rooms_containing(centre, PORTAL_WALL_MARGIN).collect();
        let open = beside.len() < 2;
        if let (true, Some(n)) = (open, normal) {
            for direction in [n, -n] {
                let mut step = PORTAL_WALL_STEP;
                while step <= PORTAL_WALL_REACH + 1e-4 {
                    let found: Vec<usize> = self
                        .rooms_containing(centre + direction * step, 0.0)
                        .collect();
                    if !found.is_empty() {
                        beside.extend(found);
                        break;
                    }
                    step += PORTAL_WALL_STEP;
                }
            }
        }
        let beside: Vec<usize> = beside.into_iter().collect();
        // The side of the portal's plane a room lies on.
        let side = |room: usize| self.rooms[room].side_of(centre, normal?);
        let sides: Vec<Option<Vec3>> = beside.iter().map(|&room| side(room)).collect();
        for (i, &a) in beside.iter().enumerate() {
            for (j, &b) in beside.iter().enumerate().skip(i + 1) {
                let into_b = match (sides[i], sides[j]) {
                    (Some(toward_a), Some(toward_b)) if toward_a != toward_b => Some(toward_b),
                    _ => None,
                };
                self.link((a + 1, b + 1), corners, into_b, Some(index));
            }
        }
        if open {
            // The exterior is across the plane from the rooms only when they
            // all lie on one side of it.
            let common = sides
                .iter()
                .copied()
                .reduce(|x, y| if x == y { x } else { None })
                .flatten();
            for &room in &beside {
                self.link((EXTERIOR, room + 1), corners, common, Some(index));
            }
        }
        for &room in &beside {
            self.reached[room] = true;
        }
    }

    /// Link rooms on adjacent storeys whose footprints overlap across a thin
    /// floor slab (`<= 0.40 m` vertical separation, e.g. open stairwells and
    /// double-height mezzanines) via their horizontal overlap quad.
    fn join_storeys(&mut self) {
        // Only a room whose floor or ceiling is within the slab of another's
        // can join it, so each room is set against the rooms of the rows its
        // floor and ceiling are in, later ones only and each once, in the
        // order of their indexes.
        let mut above: Vec<usize> = Vec::new();
        for i in 0..self.rooms.len() {
            above.clear();
            for y in [self.rooms[i].min.y, self.rooms[i].max.y] {
                above.extend(self.levels.at(y).iter().filter(|&&j| j > i));
            }
            above.sort_unstable();
            above.dedup();
            for &j in &above {
                let (a, b) = (&self.rooms[i], &self.rooms[j]);
                let x0 = a.min.x.max(b.min.x);
                let x1 = a.max.x.min(b.max.x);
                let z0 = a.min.z.max(b.min.z);
                let z1 = a.max.z.min(b.max.z);
                if x1 - x0 <= 0.35 || z1 - z0 <= 0.35 {
                    continue;
                }
                let slab_y = if (b.min.y - a.max.y).abs() <= 0.40 {
                    f32::midpoint(a.max.y, b.min.y)
                } else if (a.min.y - b.max.y).abs() <= 0.40 {
                    f32::midpoint(b.max.y, a.min.y)
                } else {
                    continue;
                };
                let into_b = if b.centre().y > slab_y {
                    Vec3::Y
                } else {
                    Vec3::NEG_Y
                };
                let corners = [
                    Vec3::new(x0, slab_y, z0),
                    Vec3::new(x1, slab_y, z0),
                    Vec3::new(x1, slab_y, z1),
                    Vec3::new(x0, slab_y, z1),
                ];
                self.link((i + 1, j + 1), corners, Some(into_b), None);
            }
        }
    }

    /// Set `visible[room]` for every room a camera at `eye` sees through
    /// `clip_from_local`, both in the building's frame, never through a
    /// portal `shut` says is shut. Flags already set are left set, so several
    /// cameras can be marked into one buffer.
    fn mark_visible(&self, eye: Vec3, clip_from_local: &Mat4, visible: &mut [bool], shut: &[bool]) {
        for (flag, reached) in visible.iter_mut().zip(&self.reached) {
            if !reached {
                *flag = true;
            }
        }
        let mut walk = Walk {
            graph: self,
            eye,
            clip_from_local,
            visible,
            shut,
            seen: vec![Vec::new(); self.edges.len()],
        };
        let mut inside = false;
        for (room, bounds) in self.rooms.iter().enumerate() {
            if bounds.contains(eye, CAMERA_ROOM_MARGIN) {
                inside = true;
                walk.enter(room + 1, ScreenRect::FULL, 0);
            }
        }
        if !inside {
            walk.enter(EXTERIOR, ScreenRect::FULL, 0);
        }
    }
}

/// One camera's walk through a [`PortalGraph`].
struct Walk<'a> {
    graph: &'a PortalGraph,
    eye: Vec3,
    clip_from_local: &'a Mat4,
    visible: &'a mut [bool],
    /// Per portal, whether a joint shuts it now.
    shut: &'a [bool],
    /// The screen rectangles each zone has been entered through. A zone
    /// entered again through a rectangle one of these contains can show
    /// nothing new; any other can, even a smaller one off to the side.
    seen: Vec<Vec<ScreenRect>>,
}

impl Walk<'_> {
    fn enter(&mut self, zone: usize, rect: ScreenRect, depth: u32) {
        let seen = &mut self.seen[zone];
        if seen.iter().any(|earlier| earlier.contains(rect)) {
            return;
        }
        seen.retain(|earlier| !rect.contains(*earlier));
        seen.push(rect);
        if zone != EXTERIOR {
            self.visible[zone - 1] = true;
        }
        if depth >= MAX_PORTAL_DEPTH {
            return;
        }
        let graph = self.graph;
        for edge in &graph.edges[zone] {
            if edge
                .into_target
                .is_some_and(|into| (self.eye - edge.centre).dot(into) > HALF_SPACE_SLACK)
            {
                continue;
            }
            if edge
                .portal
                .is_some_and(|portal| self.shut.get(portal).copied().unwrap_or(false))
            {
                continue;
            }
            if let Some(next) = project_portal_quad(edge.corners, self.clip_from_local, rect) {
                self.enter(edge.target, next, depth + 1);
            }
        }
    }
}

/// Evaluate visible room IDs of `spaces` for one camera (`cam_local` in
/// building-local metres and `clip_from_local` = `clip_from_world * world_from_local`).
///
/// Pure function so portal visibility can be tested deterministically without
/// a GPU window. It builds the room graph each call; the plugin builds it once
/// per building.
#[must_use]
pub fn visible_rooms_for_view(
    spaces: &AshlarSpaces,
    cam_local: Vec3,
    clip_from_local: &Mat4,
) -> HashSet<String> {
    visible_rooms_with_shut(spaces, cam_local, clip_from_local, &[])
}

/// [`visible_rooms_for_view`], never looking through a portal `shut` marks,
/// by its index in [`AshlarSpaces::portals`], as shut by a door. A portal
/// past the end of `shut` is open.
#[must_use]
pub fn visible_rooms_with_shut(
    spaces: &AshlarSpaces,
    cam_local: Vec3,
    clip_from_local: &Mat4,
    shut: &[bool],
) -> HashSet<String> {
    let graph = PortalGraph::new(spaces);
    let mut visible = vec![false; graph.rooms.len()];
    graph.mark_visible(cam_local, clip_from_local, &mut visible, shut);
    spaces
        .rooms
        .iter()
        .zip(visible)
        .filter(|(_, visible)| *visible)
        .map(|(room, _)| room.id.clone())
        .collect()
}

/// What the culler keeps on a building root.
#[derive(Component)]
struct RoomCulling {
    graph: PortalGraph,
    /// Per room, the first room with its id: the one its pieces are filed
    /// under, and drawn if any room of that id is seen.
    slot: Vec<usize>,
    /// The building's room pieces, filed by slot, each with the joint or
    /// shard entity it hangs under, if not the root. A piece of a room the
    /// spaces do not declare is filed nowhere and never culled.
    pieces: Vec<Vec<Filed>>,
    /// Per slot, whether its pieces are hidden now.
    hidden: Vec<bool>,
    /// The views `hidden` was worked out for, in the building's frame. The
    /// graph is walked again only when these change.
    views: Vec<(Vec3, Mat4)>,
    /// The shut portals `hidden` was worked out for; a door that opens or
    /// shuts walks the graph again too.
    shut: Vec<bool>,
    /// Whether a root that stands in a room ([`AshlarRoomOf`]) hangs under
    /// the building. Only then is it asked each frame where the cameras
    /// stand: a building with none, which is every building of an app with
    /// no such root, is filed as it always was.
    roomed: bool,
    /// Whether those roots were left unfiled, because no camera stood in a
    /// room of this building.
    outdoors: bool,
}

/// A filed piece, and what it hangs under if it does not hang under the root:
/// an [`AshlarNode`](crate::joints::AshlarNode), a loose thing's root, or a
/// node under a loose thing's root.
type Filed = (Entity, Option<Entity>);

impl RoomCulling {
    fn new(spaces: &AshlarSpaces) -> Self {
        let mut first: BTreeMap<&str, usize> = BTreeMap::new();
        let slot = spaces
            .rooms
            .iter()
            .enumerate()
            .map(|(index, room)| *first.entry(room.id.as_str()).or_insert(index))
            .collect();
        Self {
            graph: PortalGraph::new(spaces),
            slot,
            pieces: vec![Vec::new(); spaces.rooms.len()],
            hidden: vec![false; spaces.rooms.len()],
            views: Vec::new(),
            shut: Vec::new(),
            roomed: false,
            outdoors: false,
        }
    }

    /// File the room pieces among `children`, and among the children of the
    /// joint and shard entities among them, by slot, and forget the views so
    /// the next frame walks the graph for them.
    ///
    /// A loose thing among `children` is filed whole under its own room,
    /// whatever zone its file gave its pieces: its root's pieces and those of
    /// its joints. A thing with no room, or with one the spaces do not
    /// declare, is filed nowhere and never culled.
    ///
    /// A root that stands in a room ([`AshlarRoomOf`]) is filed the same way
    /// while one of `eyes`, the cameras in the building's frame, stands in a
    /// room of this building, and is left unfiled, and so drawn, while none
    /// does.
    fn file(
        &mut self,
        spaces: &AshlarSpaces,
        children: Option<&Children>,
        (filing, nodes, things): (&Query<&AshlarPiece, Allow<Disabled>>, &Nodes, &Things),
        eyes: &[(Vec3, Mat4)],
    ) {
        let outdoors = self.graph.outdoors(eyes.iter().map(|(eye, _)| *eye));
        self.outdoors = outdoors;
        self.roomed = false;
        let by_id: BTreeMap<&str, usize> = spaces
            .rooms
            .iter()
            .enumerate()
            .rev()
            .map(|(index, room)| (room.id.as_str(), index))
            .collect();
        for pieces in &mut self.pieces {
            pieces.clear();
        }
        // The pieces of a joint that shuts a portal are never filed. Shut,
        // such a door fills the doorway seen from the far room, and its own
        // room is out of view from there because the door shut it.
        let walked = children.into_iter().flatten().flat_map(|&child| {
            let under = nodes
                .get(child)
                .ok()
                .filter(|(_, _, joint)| joint.is_none_or(|joint| joint.closes.is_empty()));
            std::iter::once((child, None)).chain(under.into_iter().flat_map(
                move |(pieces, _, _)| pieces.iter().map(move |piece| (piece, Some(child))),
            ))
        });
        for (child, node) in walked {
            if let Ok(piece) = filing.get(child)
                && let ZoneId::Room(id) = &piece.zone
                && let Some(&room) = by_id.get(id.as_str())
            {
                self.pieces[room].push((child, node));
            }
        }
        for &child in children.into_iter().flatten() {
            let Ok((thing, roomed, below)) = things.get(child) else {
                continue;
            };
            // From outside the building a room is seen through glass the
            // portals do not know of, a dome's, and what stands in it is
            // drawn.
            if thing.is_none() {
                self.roomed = true;
                if outdoors {
                    continue;
                }
            }
            let named = thing
                .and_then(|thing| thing.room.as_deref())
                .or_else(|| roomed.map(|roomed| roomed.0.as_str()));
            let Some(&room) = named.and_then(|room| by_id.get(room)) else {
                continue;
            };
            for &piece in below.into_iter().flatten() {
                if filing.contains(piece) {
                    self.pieces[room].push((piece, Some(child)));
                } else if let Ok((under, _, _)) = nodes.get(piece) {
                    for held in under.iter().filter(|held| filing.contains(*held)) {
                        self.pieces[room].push((held, Some(piece)));
                    }
                }
            }
        }
        self.views.clear();
    }

    /// Give every piece this has hidden back what propagation gave it.
    fn show_all(&mut self, root: InheritedVisibility, pieces: &mut Pieces, parents: &Parents) {
        for slot in 0..self.hidden.len() {
            if self.hidden[slot] {
                self.hidden[slot] = false;
                restore(&self.pieces[slot], (root, parents), pieces);
            }
        }
        self.views.clear();
    }

    /// Hide the pieces of rooms none of `views` sees through portals `shut`
    /// leaves open, and show those of rooms that came back into view.
    fn cull(
        &mut self,
        (views, shut): (Vec<(Vec3, Mat4)>, &[bool]),
        (root, parents): (InheritedVisibility, &Parents),
        pieces: &mut Pieces,
    ) {
        if views != self.views || shut != self.shut.as_slice() {
            let mut seen = vec![false; self.slot.len()];
            for (eye, clip_from_local) in &views {
                self.graph
                    .mark_visible(*eye, clip_from_local, &mut seen, shut);
            }
            let mut slot_seen = vec![false; self.slot.len()];
            for (room, &slot) in self.slot.iter().enumerate() {
                slot_seen[slot] |= seen[room];
            }
            for (slot, &seen) in slot_seen.iter().enumerate() {
                if self.hidden[slot] && seen {
                    restore(&self.pieces[slot], (root, parents), pieces);
                }
                self.hidden[slot] = !seen;
            }
            self.views = views;
            shut.clone_into(&mut self.shut);
        }
        // Every frame: propagation gives a hidden piece its value back
        // whenever the piece's or its root's `Visibility` changes.
        self.hide(pieces);
    }

    /// Hide every piece of a room that is out of view.
    fn hide(&self, pieces: &mut Pieces) {
        for (slot, &hidden) in self.hidden.iter().enumerate() {
            if hidden {
                for &(piece, _) in &self.pieces[slot] {
                    if let Ok((_, mut inherited)) = pieces.get_mut(piece) {
                        inherited.set_if_neq(InheritedVisibility::HIDDEN);
                    }
                }
            }
        }
    }

    /// Give every hidden piece what propagation gave it, and keep it filed
    /// as hidden: the lights' check then takes it as a shadow caster.
    fn lend(&self, root: InheritedVisibility, pieces: &mut Pieces, parents: &Parents) {
        for (slot, &hidden) in self.hidden.iter().enumerate() {
            if hidden {
                restore(&self.pieces[slot], (root, parents), pieces);
            }
        }
    }
}

type Pieces<'w, 's> = Query<
    'w,
    's,
    (&'static Visibility, &'static mut InheritedVisibility),
    (With<AshlarPiece>, Without<AshlarBuilding>, Allow<Disabled>),
>;

/// The joint and shard entities under a building root, with their pieces.
type Nodes<'w, 's> = Query<
    'w,
    's,
    (
        &'static Children,
        &'static InheritedVisibility,
        Option<&'static crate::joints::AshlarJoint>,
    ),
    (
        With<crate::joints::AshlarNode>,
        Without<AshlarPiece>,
        Allow<Disabled>,
    ),
>;

/// What a filed piece hangs under, when not the root: a joint or shard entity,
/// a loose thing's root, or a joint under one.
type Parents<'w, 's> =
    Query<'w, 's, &'static InheritedVisibility, (Without<AshlarPiece>, Allow<Disabled>)>;

/// On a root under a building root that is not a loose thing of it: the
/// room of that building it stands in, by id. The culler hides its pieces
/// with the room, as it does a loose thing's, while a camera stands in a room
/// of that building. While none does, out of doors or in a room of another
/// building, it draws them, since the room may be seen through glass no
/// portal stands for. A room id the building does not declare is never
/// culled. A world's prop placed in a
/// structure's room ([`ashlar::world::PlacedWorldAsset::room`]) gets one:
/// a garden's ground and trees under a dome a portal looks into.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AshlarRoomOf(pub String);

/// The loose things under a building root, and the roots standing in one of
/// its rooms, with their children.
type Things<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static AshlarThing>,
        Option<&'static AshlarRoomOf>,
        Option<&'static Children>,
    ),
    (
        Or<(With<AshlarThing>, With<AshlarRoomOf>)>,
        Without<AshlarPiece>,
        Allow<Disabled>,
    ),
>;

/// Set each piece's [`InheritedVisibility`] to what Bevy's propagation would:
/// its own [`Visibility`], or its parent's where it inherits. A piece hangs
/// under the root, under a joint or shard entity, under a loose thing's root
/// or under a joint of one. Nothing under a piece is set: the one child a
/// piece may have, a water piece's motion mesh (`water::AshlarWaterMotion`),
/// keeps what propagation gave it and is hidden by the depth it is tested
/// against.
fn restore(
    entities: &[Filed],
    (root, parents): (InheritedVisibility, &Parents),
    pieces: &mut Pieces,
) {
    for &(entity, node) in entities {
        let parent = node
            .and_then(|node| parents.get(node).ok())
            .map_or(root, |inherited| *inherited);
        if let Ok((visibility, mut inherited)) = pieces.get_mut(entity) {
            let shown = match visibility {
                Visibility::Visible => true,
                Visibility::Hidden => false,
                Visibility::Inherited => parent.get(),
            };
            inherited.set_if_neq(if shown {
                InheritedVisibility::VISIBLE
            } else {
                InheritedVisibility::HIDDEN
            });
        }
    }
}

/// Hide the room pieces of each spawned building that no active [`Camera3d`]
/// sees through its portals.
fn cull_building_portals(
    mut commands: Commands,
    cameras: Query<(&GlobalTransform, &Camera, Has<NoPortalCulling>), With<Camera3d>>,
    mut buildings: Query<
        (
            Entity,
            &GlobalTransform,
            &InheritedVisibility,
            Ref<AshlarSpaces>,
            Option<Ref<Children>>,
            Has<NoPortalCulling>,
            Option<&mut RoomCulling>,
            Option<&crate::joints::AshlarShutPortals>,
        ),
        (With<AshlarBuilding>, With<AshlarSpawned>),
    >,
    filing: Query<&AshlarPiece, Allow<Disabled>>,
    (nodes, parents, things): (Nodes, Parents, Things),
    moved: Query<
        &ChildOf,
        (
            Or<(With<AshlarThing>, With<AshlarRoomOf>)>,
            Or<(
                Changed<Children>,
                Changed<AshlarThing>,
                Changed<AshlarRoomOf>,
            )>,
        ),
    >,
    mut pieces: Pieces,
) {
    // Buildings a loose thing of which got its pieces, lost them, or moved
    // to another room: each is filed again.
    let refile: HashSet<Entity> = moved.iter().map(ChildOf::parent).collect();
    // Collect active culling cameras; if any active 3D camera opts out via
    // `NoPortalCulling`, every room is drawn.
    let mut active_cams: Vec<(Vec3, Mat4)> = Vec::new();
    let mut any_uncullable_cam = false;
    for (cam_tf, cam, opt_out) in &cameras {
        if !cam.is_active {
            continue;
        }
        if opt_out {
            any_uncullable_cam = true;
            break;
        }
        let view_from_world = cam_tf.to_matrix().inverse();
        active_cams.push((cam_tf.translation(), cam.clip_from_view() * view_from_world));
    }
    if active_cams.is_empty() && !any_uncullable_cam {
        return;
    }

    for (root, b_tf, root_visibility, spaces, children, building_opt_out, state, shut) in
        &mut buildings
    {
        if spaces.rooms.is_empty() || spaces.portals.is_empty() {
            // Nothing to cull (a prop, or a cutaway with no doors); give back
            // whatever earlier spaces on this root had hidden.
            if let Some(mut state) = state {
                state.show_all(*root_visibility, &mut pieces, &parents);
            }
            continue;
        }
        let shut = shut.map_or(&[][..], |shut| shut.0.as_slice());
        // The cameras in the building's frame. Union visible rooms across all
        // active 3D cameras (e.g. main camera + minimap).
        let world_from_local = b_tf.to_matrix();
        let local_from_world = world_from_local.inverse();
        let views: Vec<(Vec3, Mat4)> = active_cams
            .iter()
            .map(|(eye, clip_from_world)| {
                (
                    local_from_world.transform_point3(*eye),
                    *clip_from_world * world_from_local,
                )
            })
            .collect();
        let mut fresh = None;
        let state = if let Some(state) = state {
            let state = state.into_inner();
            if spaces.is_changed() {
                state.show_all(*root_visibility, &mut pieces, &parents);
                *state = RoomCulling::new(&spaces);
                state.file(
                    &spaces,
                    children.as_deref(),
                    (&filing, &nodes, &things),
                    &views,
                );
            } else if children.as_ref().is_some_and(Ref::is_changed)
                || refile.contains(&root)
                // A camera came into the building's rooms or left them, and
                // a root stands in one: only such a building asks.
                || (state.roomed
                    && state.outdoors
                        != state.graph.outdoors(views.iter().map(|(eye, _)| *eye)))
            {
                state.show_all(*root_visibility, &mut pieces, &parents);
                state.file(
                    &spaces,
                    children.as_deref(),
                    (&filing, &nodes, &things),
                    &views,
                );
            }
            state
        } else {
            let mut state = RoomCulling::new(&spaces);
            state.file(
                &spaces,
                children.as_deref(),
                (&filing, &nodes, &things),
                &views,
            );
            fresh.insert(state)
        };

        if any_uncullable_cam || building_opt_out {
            state.show_all(*root_visibility, &mut pieces, &parents);
        } else {
            state.cull((views, shut), (*root_visibility, &parents), &mut pieces);
        }
        if let Some(state) = fresh {
            commands.entity(root).insert(state);
        }
    }
}

type Culled<'w, 's> = Query<
    'w,
    's,
    (&'static InheritedVisibility, &'static RoomCulling),
    (With<AshlarBuilding>, Without<AshlarPiece>),
>;

/// After the cameras' visibility check and before the lights': the pieces of
/// hidden rooms read as propagation left them, so they cast shadows.
fn lend_hidden_rooms_to_lights(buildings: Culled, parents: Parents, mut pieces: Pieces) {
    for (root, state) in &buildings {
        state.lend(*root, &mut pieces, &parents);
    }
}

/// After the lights' check: hidden rooms read hidden again.
fn hide_rooms_after_lights(buildings: Culled, mut pieces: Pieces) {
    for (_, state) in &buildings {
        state.hide(&mut pieces);
    }
}

#[derive(Resource)]
struct PortalCullingInstalled;

/// Plugin installing recursive screen-space portal culling for [`AshlarBuilding`]s.
///
/// Added automatically by [`AshlarPlugin`](crate::baked::AshlarPlugin); safe to
/// add multiple times.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortalCullingPlugin;

impl Plugin for PortalCullingPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<PortalCullingInstalled>() {
            app.insert_resource(PortalCullingInstalled).add_systems(
                PostUpdate,
                (
                    cull_building_portals
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(VisibilitySystems::VisibilityPropagate)
                        .before(VisibilitySystems::CheckVisibility),
                    lend_hidden_rooms_to_lights
                        .after(VisibilitySystems::CheckVisibility)
                        .before(SimulationLightSystems::CheckLightVisibility),
                    hide_rooms_after_lights.after(SimulationLightSystems::CheckLightVisibility),
                ),
            );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::{Portal, Pose, Room, glam::DVec3};

    fn three_room_suite() -> AshlarSpaces {
        // Three rooms in a row along +X (`r0`: 0..4, `r1`: 4.2..8.2, `r2`: 8.4..12.4, z: 0..4, y: 0..3).
        // Door `d01` at `x = 4.1, z = 1.5..2.5` (aligned), door `d12` at `x = 8.3, z = 1.5..2.5` (aligned),
        // plus a side room `r_side` (`x: 4.2..8.2, z: 4.2..8.2`) connected at `z = 4.1, x = 5.5..6.5`.
        let rooms = vec![
            Room::new("r0", [4.0, 3.0, 4.0]).placed(Pose::at([0.0, 0.0, 0.0])),
            Room::new("r1", [4.0, 3.0, 4.0]).placed(Pose::at([4.2, 0.0, 0.0])),
            Room::new("r2", [4.0, 3.0, 4.0]).placed(Pose::at([8.4, 0.0, 0.0])),
            Room::new("r_side", [4.0, 3.0, 4.0]).placed(Pose::at([4.2, 0.0, 4.2])),
        ];
        let door_yz = |id: &str, x: f64, z0: f64, z1: f64| Portal {
            id: id.into(),
            instance: "wall".into(),
            element: "w".into(),
            corners: [
                DVec3::new(x, 0.0, z0),
                DVec3::new(x, 0.0, z1),
                DVec3::new(x, 2.1, z1),
                DVec3::new(x, 2.1, z0),
            ],
            normal: DVec3::X,
            storey: Some(0),
        };
        let portals = vec![
            // Exterior front door into `r0` at `x = 0.0`
            door_yz("front_door", 0.0, 1.5, 2.5),
            door_yz("d01", 4.1, 1.5, 2.5),
            door_yz("d12", 8.3, 1.5, 2.5),
            Portal {
                id: "d_side".into(),
                instance: "wall".into(),
                element: "w".into(),
                corners: [
                    DVec3::new(5.5, 0.0, 4.1),
                    DVec3::new(6.5, 0.0, 4.1),
                    DVec3::new(6.5, 2.1, 4.1),
                    DVec3::new(5.5, 2.1, 4.1),
                ],
                normal: DVec3::Z,
                storey: Some(0),
            },
        ];
        AshlarSpaces { rooms, portals }
    }

    /// A tower: `storeys` of 3 m with a 0.3 m slab between, four rooms a
    /// storey, the first of every other storey turned a quarter and one
    /// storey's a mezzanine at half height.
    fn tower(storeys: u32) -> AshlarSpaces {
        let mut rooms = Vec::new();
        for storey in 0..storeys {
            let y = f64::from(storey) * 3.3;
            for k in 0..4_u32 {
                let (x, z) = (f64::from(k % 2) * 5.2, f64::from(k / 2) * 5.2);
                let mut pose = Pose::at([x, y, z]);
                if k == 0 && storey % 2 == 1 {
                    pose = Pose::at([x + 5.0, y, z]).rotated(ashlar::glam::DQuat::from_rotation_y(
                        std::f64::consts::FRAC_PI_2,
                    ));
                }
                rooms.push(Room::new(format!("s{storey}-r{k}"), [5.0, 3.0, 5.0]).placed(pose));
            }
        }
        rooms.push(Room::new("mezzanine", [5.0, 1.4, 5.0]).placed(Pose::at([0.0, 1.6, 0.0])));
        AshlarSpaces {
            rooms,
            portals: Vec::new(),
        }
    }

    #[test]
    fn the_rooms_by_height_answer_as_every_room_does() {
        let graph = PortalGraph::new(&tower(9));
        // A point's rooms are the ones a look at every room finds.
        for step in 0..400_u32 {
            #[expect(clippy::cast_precision_loss, reason = "a few hundred probes")]
            let t = step as f32;
            let p = Vec3::new(
                (t * 0.37).rem_euclid(11.0) - 0.4,
                (t * 0.083).rem_euclid(31.0) - 0.6,
                (t * 0.53).rem_euclid(11.0) - 0.4,
            );
            for margin in [0.0, CAMERA_ROOM_MARGIN, PORTAL_WALL_MARGIN] {
                let all: Vec<usize> = (0..graph.rooms.len())
                    .filter(|&room| graph.rooms[room].contains(p, margin))
                    .collect();
                let found: Vec<usize> = graph.rooms_containing(p, margin).collect();
                assert_eq!(found, all, "at {p} grown {margin}");
            }
        }
        // And the storeys joined are the ones every pair of rooms gives, in
        // the same order.
        let mut pairs = Vec::new();
        for i in 0..graph.rooms.len() {
            for j in (i + 1)..graph.rooms.len() {
                let (a, b) = (&graph.rooms[i], &graph.rooms[j]);
                let over = a.max.x.min(b.max.x) - a.min.x.max(b.min.x) > 0.35
                    && a.max.z.min(b.max.z) - a.min.z.max(b.min.z) > 0.35;
                let slab = (b.min.y - a.max.y).abs() <= 0.40 || (a.min.y - b.max.y).abs() <= 0.40;
                if over && slab {
                    pairs.push((i + 1, j + 1));
                }
            }
        }
        assert!(pairs.len() > 20, "{} pairs", pairs.len());
        let joined: Vec<(usize, usize)> = graph
            .edges
            .iter()
            .enumerate()
            .flat_map(|(from, edges)| edges.iter().map(move |edge| (from, edge.target)))
            .filter(|(from, to)| from < to)
            .collect();
        let mut wanted = pairs.clone();
        wanted.sort_unstable();
        let mut got = joined.clone();
        got.sort_unstable();
        assert_eq!(got, wanted);
        // Each room's edges up are in the order of the rooms they reach.
        for (from, edges) in graph.edges.iter().enumerate() {
            let up: Vec<usize> = edges
                .iter()
                .map(|e| e.target)
                .filter(|&to| to > from)
                .collect();
            assert!(up.is_sorted(), "room {from}: {up:?}");
        }
    }

    fn perspective_clip(eye: Vec3, target: Vec3) -> Mat4 {
        let proj = bevy::math::proj::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_3,
            16.0 / 9.0,
            0.1,
        );
        let view = Transform::from_translation(eye)
            .looking_at(target, Vec3::Y)
            .to_matrix()
            .inverse();
        proj * view
    }

    #[test]
    fn indoor_camera_sees_chained_aligned_doors_and_culls_hidden_side_rooms() {
        let spaces = three_room_suite();

        // Looking straight along +X from `r0` (`[2.0, 1.6, 2.0]` -> `[12.0, 1.6, 2.0]`):
        // sees `r0`, through `d01` into `r1`, and through `d12` into `r2`, while `r_side`
        // (`d_side` at `z = 4.1`) is clipped out by `d01`'s narrow scissor rect.
        let eye = Vec3::new(1.5, 1.6, 2.0);
        let clip = perspective_clip(eye, Vec3::new(12.0, 1.6, 2.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("r0"));
        assert!(vis.contains("r1"), "r1 visible through d01");
        assert!(
            vis.contains("r2"),
            "r2 visible recursively through d01 -> d12"
        );
        assert!(
            !vis.contains("r_side"),
            "r_side cannot be seen through d01 scissor rect: {vis:?}"
        );

        // Turn 180° inside `r0` to face `-Z` (solid wall at `z = 0`):
        // only `r0` is visible (`3` of `4` rooms culled).
        let clip_wall = perspective_clip(eye, Vec3::new(1.5, 1.6, 0.0));
        let vis_wall = visible_rooms_for_view(&spaces, eye, &clip_wall);
        assert_eq!(
            vis_wall,
            HashSet::from(["r0".to_owned()]),
            "facing a solid wall inside r0 culls all other rooms"
        );
    }

    #[test]
    fn outdoor_camera_behind_building_culls_all_windowless_rooms() {
        let spaces = three_room_suite();
        // Camera behind `r2`'s windowless back wall (`x = 16.0`) looking toward the
        // building (`x = 6.0`): `front_door` at `x = 0.0` is in the camera frustum,
        // but half-space portal culling sees it faces `-X` (away from the camera),
        // so no room is drawn.
        let eye_back = Vec3::new(16.0, 1.6, 2.0);
        let clip_back = perspective_clip(eye_back, Vec3::new(6.0, 1.6, 2.0));
        let vis_back = visible_rooms_for_view(&spaces, eye_back, &clip_back);
        assert!(
            vis_back.is_empty(),
            "viewing windowless back of building culls all interior rooms: {vis_back:?}"
        );

        // Standing outside the front door (`x = -3.0`) looking straight in along `+X`
        // reveals `r0 -> r1 -> r2` through the open front door.
        let eye_front = Vec3::new(-3.0, 1.6, 2.0);
        let clip_front = perspective_clip(eye_front, Vec3::new(10.0, 1.6, 2.0));
        let vis_front = visible_rooms_for_view(&spaces, eye_front, &clip_front);
        assert!(vis_front.contains("r0") && vis_front.contains("r1") && vis_front.contains("r2"));
        assert!(!vis_front.contains("r_side"));
    }

    /// A portal in a wall of constant `x`, from `z0` to `z1`, two metres tall.
    fn wall_door(id: &str, x: f64, z0: f64, z1: f64) -> Portal {
        Portal {
            id: id.into(),
            instance: "wall".into(),
            element: "w".into(),
            corners: [
                DVec3::new(x, 0.0, z0),
                DVec3::new(x, 0.0, z1),
                DVec3::new(x, 2.1, z1),
                DVec3::new(x, 2.1, z0),
            ],
            normal: DVec3::X,
            storey: Some(0),
        }
    }

    #[test]
    fn a_door_near_the_end_of_a_long_room_is_looked_through_by_its_normal_not_the_rooms_centre() {
        // Two twelve-metre rooms side by side, joined by a door near one end;
        // the gallery's centre is five metres down the wall from the door.
        let spaces = AshlarSpaces {
            rooms: vec![
                Room::new("hall", [4.0, 3.0, 12.0]),
                Room::new("gallery", [4.0, 3.0, 12.0]).placed(Pose::at([4.2, 0.0, 0.0])),
            ],
            portals: vec![
                wall_door("front", 0.0, 5.5, 6.5),
                wall_door("hall-gallery", 4.1, 0.5, 1.5),
            ],
        };
        // From the hall's other end, looking at the door.
        let eye = Vec3::new(2.0, 1.6, 10.0);
        let clip = perspective_clip(eye, Vec3::new(4.1, 1.2, 1.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("gallery"), "{vis:?}");

        // From inside the gallery, the hall seen back through the door.
        let eye = Vec3::new(6.2, 1.6, 10.0);
        let clip = perspective_clip(eye, Vec3::new(4.1, 1.2, 1.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("hall"), "{vis:?}");
    }

    #[test]
    fn a_door_through_a_wall_thicker_than_the_margin_still_joins_its_rooms() {
        // A 1.2 m wall between `x = 4.0` and `x = 5.2`; the portal lies at its
        // middle, 0.6 m from either room. Each room has a door of its own to
        // the street, so neither is drawn just for having no portal.
        let spaces = AshlarSpaces {
            rooms: vec![
                Room::new("keep", [4.0, 3.0, 4.0]),
                Room::new("hall", [4.0, 3.0, 4.0]).placed(Pose::at([5.2, 0.0, 0.0])),
            ],
            portals: vec![
                wall_door("keep-front", 0.0, 1.5, 2.5),
                wall_door("thick", 4.6, 1.5, 2.5),
                wall_door("hall-back", 9.2, 1.5, 2.5),
            ],
        };
        let eye = Vec3::new(1.0, 1.6, 2.0);
        let clip = perspective_clip(eye, Vec3::new(9.0, 1.2, 2.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("hall"), "{vis:?}");
    }

    #[test]
    fn a_room_seen_through_a_smaller_second_door_still_shows_what_lies_beyond_it() {
        // `a` opens onto `b` through a wide door and a narrow one; `c` lies
        // beyond `b`, in line with the narrow door only. The wide door is
        // listed first, so `b` is first entered through the larger rectangle.
        let spaces = AshlarSpaces {
            rooms: vec![
                Room::new("a", [4.0, 3.0, 8.0]),
                Room::new("b", [4.0, 3.0, 8.0]).placed(Pose::at([4.2, 0.0, 0.0])),
                Room::new("c", [4.0, 3.0, 8.0]).placed(Pose::at([8.4, 0.0, 0.0])),
            ],
            portals: vec![
                wall_door("wide", 4.1, 0.5, 5.0),
                wall_door("narrow", 4.1, 6.0, 7.0),
                wall_door("b-c", 8.3, 6.3, 6.7),
            ],
        };
        let eye = Vec3::new(2.0, 1.6, 6.5);
        let clip = perspective_clip(eye, Vec3::new(8.0, 1.6, 4.0));
        let area = |portal: &Portal| {
            project_portal_quad(portal.corners.map(DVec3::as_vec3), &clip, ScreenRect::FULL)
                .map_or(0.0, ScreenRect::area)
        };
        let (wide, narrow) = (area(&spaces.portals[0]), area(&spaces.portals[1]));
        assert!(
            wide > narrow && narrow > 0.0,
            "the fixture needs both doors in view, the wide one the larger: {wide} {narrow}"
        );
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("c"), "{vis:?}");
    }

    #[test]
    fn a_stairwell_is_looked_through_from_below_and_from_above() {
        // Two storeys with the same footprint across a 0.2 m slab, each with
        // a portal of its own to the street, so neither is drawn just for
        // having none and the slab link is what shows the other storey.
        let mut window = wall_door("upper-window", 0.0, 1.5, 2.5);
        for corner in &mut window.corners {
            corner.y += 4.2;
        }
        let spaces = AshlarSpaces {
            rooms: vec![
                Room::new("ground", [4.0, 3.0, 4.0]),
                Room::new("upper", [4.0, 3.0, 4.0]).placed(Pose::at([0.0, 3.2, 0.0])),
            ],
            portals: vec![wall_door("front", 0.0, 1.5, 2.5), window],
        };
        let eye = Vec3::new(2.0, 1.6, 2.0);
        let up = perspective_clip(eye, Vec3::new(2.5, 9.0, 2.0));
        assert!(visible_rooms_for_view(&spaces, eye, &up).contains("upper"));
        let eye = Vec3::new(2.0, 4.8, 2.0);
        let down = perspective_clip(eye, Vec3::new(2.5, -9.0, 2.0));
        assert!(visible_rooms_for_view(&spaces, eye, &down).contains("ground"));
    }

    #[test]
    fn a_storey_no_wall_portal_reaches_is_drawn_from_every_view() {
        // The ground room has the only door; the upper room sits on it across
        // a 0.2 m slab with no door or window marked. The slab link is a guess
        // at a stairwell, not an authored portal, so it must not make the
        // upper room cullable: its glazing may be unmarked.
        let rooms = vec![
            Room::new("ground", [4.0, 3.0, 4.0]),
            Room::new("upper", [4.0, 3.0, 4.0]).placed(Pose::at([0.0, 3.2, 0.0])),
        ];
        let spaces = AshlarSpaces {
            rooms: rooms.clone(),
            portals: vec![wall_door("front", 0.0, 1.5, 2.5)],
        };
        // Behind the house, looking at its doorless back.
        let eye = Vec3::new(10.0, 4.0, 2.0);
        let clip = perspective_clip(eye, Vec3::new(2.0, 3.0, 2.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("upper"), "from behind: {vis:?}");
        // From the street, looking up at the upper storey.
        let eye = Vec3::new(-8.0, 1.6, 2.0);
        let clip = perspective_clip(eye, Vec3::new(0.0, 4.7, 2.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("upper"), "from the street: {vis:?}");
        // In the ground room, facing a solid wall.
        let eye = Vec3::new(2.0, 1.6, 2.0);
        let clip = perspective_clip(eye, Vec3::new(2.0, 1.6, 0.0));
        let vis = visible_rooms_for_view(&spaces, eye, &clip);
        assert!(vis.contains("upper"), "facing a wall: {vis:?}");

        // With no portals at all, every room is drawn, stacked or not.
        let bare = AshlarSpaces {
            rooms,
            portals: Vec::new(),
        };
        let eye = Vec3::new(10.0, 4.0, 2.0);
        let clip = perspective_clip(eye, Vec3::new(2.0, 3.0, 2.0));
        assert_eq!(
            visible_rooms_for_view(&bare, eye, &clip),
            HashSet::from(["ground".to_owned(), "upper".to_owned()])
        );
    }

    #[test]
    fn a_screen_rect_contains_only_rects_wholly_inside_it() {
        let outer = ScreenRect {
            min: Vec2::new(-0.5, -0.5),
            max: Vec2::new(0.5, 0.5),
        };
        let inner = ScreenRect {
            min: Vec2::new(-0.2, -0.1),
            max: Vec2::new(0.4, 0.5),
        };
        let beside = ScreenRect {
            min: Vec2::new(0.3, -0.1),
            max: Vec2::new(0.6, 0.1),
        };
        assert!(outer.contains(inner));
        assert!(outer.contains(outer));
        assert!(!outer.contains(beside));
        assert!(!inner.contains(outer));
    }

    #[test]
    fn portal_straddling_near_plane_clips_without_inverting_ndc() {
        // Vertical doorway at `x = -0.5` spanning `z = -2.0 .. +2.0` while camera
        // sits at origin looking down `-Z`.
        let clip = perspective_clip(Vec3::ZERO, Vec3::NEG_Z);
        let corners = [
            Vec3::new(-0.5, -1.0, 2.0),
            Vec3::new(-0.5, -1.0, -2.0),
            Vec3::new(-0.5, 1.0, -2.0),
            Vec3::new(-0.5, 1.0, 2.0),
        ];
        let rect = project_portal_quad(corners, &clip, ScreenRect::FULL)
            .expect("straddling portal still projects its front half");
        assert!(rect.area() > 0.05);
        assert!(rect.min.x >= -1.0 && rect.max.x <= 1.0);
    }

    /// A spawned building of `spaces` at `x` metres along `X`.
    fn standing(world: &mut World, spaces: AshlarSpaces, x: f32) -> Entity {
        world
            .spawn((
                AshlarBuilding {
                    building: Handle::default(),
                    materials: Handle::default(),
                },
                AshlarSpawned,
                spaces,
                GlobalTransform::from(Transform::from_xyz(x, 0.0, 0.0)),
                InheritedVisibility::VISIBLE,
            ))
            .id()
    }

    /// A piece of `zone` under `parent`, as propagation would leave it.
    fn piece_under(world: &mut World, parent: Entity, zone: ZoneId) -> Entity {
        world
            .spawn((
                AshlarPiece {
                    level: 0,
                    label: "piece".to_owned(),
                    storey: None,
                    side: ashlar::Side::Interior,
                    zone,
                    binding: ashlar::Binding::new("test:piece"),
                },
                Visibility::Inherited,
                InheritedVisibility::VISIBLE,
                ChildOf(parent),
            ))
            .id()
    }

    /// A prop's root under `building`, standing in its room `room`, with one
    /// piece, which is returned.
    fn roomed_prop(world: &mut World, building: Entity, room: &str) -> Entity {
        let prop = world
            .spawn((
                AshlarBuilding {
                    building: Handle::default(),
                    materials: Handle::default(),
                },
                AshlarRoomOf(room.to_owned()),
                InheritedVisibility::VISIBLE,
                ChildOf(building),
            ))
            .id();
        piece_under(world, prop, ZoneId::Exterior)
    }

    /// A root that stands in a room is hidden with the room while a camera
    /// stands in a room of its building, and drawn while none does: out of
    /// doors, and in a room of another building, from where the room may be
    /// seen through glass no portal stands for. One in a room the building
    /// does not declare is never hidden.
    #[test]
    fn a_root_in_a_room_is_hidden_with_it_only_from_inside_its_own_building() {
        let mut world = World::new();
        let dome = standing(&mut world, three_room_suite(), 0.0);
        let other = standing(&mut world, three_room_suite(), 100.0);
        let fern = roomed_prop(&mut world, dome, "r_side");
        let stray = roomed_prop(&mut world, dome, "no such room");
        // A piece of the room itself, filed as it always was.
        let wall = piece_under(&mut world, dome, ZoneId::Room("r_side".into()));

        let mut lens = Camera::default();
        lens.computed.clip_from_view = bevy::math::proj::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_3,
            16.0 / 9.0,
            0.1,
        );
        let camera = world
            .spawn((Camera3d::default(), lens, GlobalTransform::IDENTITY))
            .id();
        let cull = world.register_system(cull_building_portals);
        let look = |world: &mut World, eye: Vec3, target: Vec3| {
            *world
                .get_mut::<GlobalTransform>(camera)
                .expect("the camera") =
                GlobalTransform::from(Transform::from_translation(eye).looking_at(target, Vec3::Y));
            world.run_system(cull).expect("the culler runs");
        };
        let shown = |world: &World, piece: Entity| {
            world
                .get::<InheritedVisibility>(piece)
                .expect("a piece")
                .get()
        };

        // In `r0`, looking along the row of doors: `r_side` is out of view.
        look(
            &mut world,
            Vec3::new(1.5, 1.6, 2.0),
            Vec3::new(12.0, 1.6, 2.0),
        );
        assert!(!shown(&world, wall), "the room is out of view");
        assert!(!shown(&world, fern), "and what stands in it goes with it");
        assert!(shown(&world, stray), "an undeclared room is never culled");
        let state = world.get::<RoomCulling>(dome).expect("the dome is filed");
        assert!(state.roomed && !state.outdoors);
        let state = world.get::<RoomCulling>(other).expect("the other is filed");
        assert!(!state.roomed, "a building with no such root does not ask");

        // In `r1`, looking through `d_side`: the room is seen, and the fern.
        look(
            &mut world,
            Vec3::new(6.0, 1.6, 2.0),
            Vec3::new(6.0, 1.6, 8.0),
        );
        assert!(shown(&world, wall) && shown(&world, fern));

        // In the doorway between `r0` and `r1`, which is in neither room's
        // box, looking back the way it came: still indoors, so nothing is
        // filed again for the step through.
        look(
            &mut world,
            Vec3::new(4.1, 1.6, 2.0),
            Vec3::new(-5.0, 1.6, 2.0),
        );
        assert!(!world.get::<RoomCulling>(dome).expect("filed").outdoors);
        assert!(!shown(&world, fern));

        // Behind the building, out of doors: no room is seen through a
        // portal, and the fern is drawn all the same.
        look(
            &mut world,
            Vec3::new(16.0, 1.6, 2.0),
            Vec3::new(6.0, 1.6, 2.0),
        );
        assert!(!shown(&world, wall), "no portal looks into the room");
        assert!(shown(&world, fern), "from out of doors it is drawn");
        assert!(world.get::<RoomCulling>(dome).expect("filed").outdoors);

        // Back inside and out of view, then into a room of the other
        // building: the fern's own building has no camera in it.
        look(
            &mut world,
            Vec3::new(1.5, 1.6, 2.0),
            Vec3::new(12.0, 1.6, 2.0),
        );
        assert!(!shown(&world, fern));
        look(
            &mut world,
            Vec3::new(101.5, 1.6, 2.0),
            Vec3::new(112.0, 1.6, 2.0),
        );
        assert!(shown(&world, fern), "seen from another building's room");
        assert!(shown(&world, stray));
    }
}
