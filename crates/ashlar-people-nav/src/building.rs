//! The ways of an `ashlar` building, derived from what the building says of itself: its
//! rooms, the storeys of their merge groups, its portals and its collision proxies.
//!
//! - A room gets a node where it is most open, its hub. A corridor, a room at least 2.5
//!   times as long as it is wide, has its ways down its middle instead, its hub halfway
//!   along.
//! - A portal is a doorway when a body can pass through it on a room's floor: its bottom
//!   is within a step of the floor, and no collision proxy crosses it at the shin, the hip,
//!   the chest or the head of the [`Walker`] the ways are for. A window has its wall's proxy under the sill, and a pane may
//!   have its own. A doorway gets a node on the wall's middle plane, which a walker goes
//!   straight over, and a node a step in on each side. Two portals facing the same way
//!   within 0.8 m of each other are one doorway through a thick wall.
//! - A joint that shuts a portal is a door, which people open as they come to it: its
//!   leaf stands where it is open furthest, in the way of anybody walking past it.
//! - A flight of stairs or a ramp is a proxy whose top rises from one floor or landing to
//!   another. It joins the node at its foot to the node at its head.
//! - Inside a room every node is joined to the hub, or to the corridor's middle, straight
//!   or round whatever stands in the way, and to each other node it can be walked to in a
//!   straight line.
//!
//! What stands in the way is every collision proxy cut at the shin, the hip, the chest and
//! the head above each floor, at the heights of the [`Walker`] the ways are for, and on an upper floor wherever no proxy holds the floor up,
//! as over a stair's well. Those cuts are also the walls the ways hold, so a walk that
//! leaves or joins the ways does not cut through one. A doorway is the gap the proxies
//! leave and is never a wall.

use std::collections::{BTreeMap, BinaryHeap};

use ashlar::{CookedBuilding, CookedPortal, Pose, Room, prop::PropCollider};
use glam::{DQuat, DVec3, Vec2, Vec3, Vec3Swizzles};

use crate::{
    KEEP_RIGHT, Ways, WaysError,
    plane::{area, convex_outline, cut_at, inside, segment_to_outline, to_edges, to_outline},
};

/// How much further than a walker's half width a node keeps from what stands in the way,
/// metres.
const CLEAR: f32 = 0.02;
/// How far below a floor a proxy's cut is taken to find what holds the floor up.
const UNDERFOOT: f32 = 0.03;
/// How much further than a walker's half width the nodes either side of a doorway stand
/// in from its middle, metres.
const APPROACH: f32 = 0.35;
/// How far past each end of a flight its nodes stand, on the floor it meets, metres.
const STAIR_OFF: f32 = 0.3;
/// The side of a cell of the grid a room's insides are searched over, metres.
const CELL: f32 = 0.05;
/// How many times as long as it is wide a room is to be a corridor, whose ways run down
/// its middle.
const CORRIDOR: f64 = 2.5;
/// How far apart two portals facing the same way may be and still be one doorway through
/// a thick wall, as a bulkhead's two hatches are, metres.
const THROUGH: f32 = 0.8;
/// How much further than a walker's half width a way round what stands in a room keeps
/// from it where the room lets it, metres.
const ROOMY: f32 = 0.4;
/// How much further than a walker's half width a way that bends keeps from what it bends
/// round, metres: a walker cuts the inside of a bend a little.
const BEND: f32 = 0.15;

/// Who walks a building's ways: how wide they are, the heights at which they meet what
/// stands in the way, and the highest step they take.
///
/// The ways are derived for one walker. A game whose people are of very different sizes
/// derives the ways once for each, and walks each person on the ways of their size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// Half their width at the hips and shoulders, metres: how far a way keeps from
    /// anything that stands in it.
    pub half_width: f32,
    /// Heights above a floor at which their body meets what stands in the way, metres:
    /// the shin, the hip, the chest and the top of the head. A doorway is one where
    /// nothing crosses it at any of them.
    pub heights: [f32; 4],
    /// How far a doorway's bottom, a flight's end or a room's floor may be above or below
    /// the floor they meet and still be stepped onto, metres.
    pub step: f32,
}

impl Walker {
    /// A person 1.75 m tall: 0.2 m half across, met at 0.25, 0.9, 1.45 and 1.75 m, who
    /// steps 0.3 m.
    pub const PERSON: Self = Self {
        half_width: 0.2,
        heights: [0.25, 0.9, 1.45, 1.75],
        step: 0.3,
    };

    /// A walker `height` metres tall and `half_width` metres half across, met at the
    /// same shares of their height as [`PERSON`](Self::PERSON), and stepping the same
    /// share of it.
    #[must_use]
    pub fn sized(height: f32, half_width: f32) -> Self {
        let scale = height / Self::PERSON.heights[3];
        Self {
            half_width,
            heights: Self::PERSON.heights.map(|rise| rise * scale),
            step: Self::PERSON.step * scale,
        }
    }
}

impl Default for Walker {
    fn default() -> Self {
        Self::PERSON
    }
}

/// A portal of a building: an opening's rectangle in the building's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct NavPortal {
    /// The cutter's portal id.
    pub id: String,
    /// The rectangle's corners.
    pub corners: [Vec3; 4],
    /// The rectangle's normal.
    pub normal: Vec3,
    /// The storey of the group its wall is in.
    pub storey: Option<i32>,
}

impl NavPortal {
    /// The portal as a cooked building has it.
    #[must_use]
    pub fn from_cooked(portal: &CookedPortal) -> Self {
        Self {
            id: portal.id.clone(),
            corners: portal.corners.map(|c| DVec3::from_array(c).as_vec3()),
            normal: DVec3::from_array(portal.normal)
                .as_vec3()
                .normalize_or(Vec3::Z),
            storey: portal.storey,
        }
    }
}

/// A collision proxy of a building that stands in the way, as the corners of a convex
/// solid in its frame.
#[derive(Clone, Debug, PartialEq)]
pub struct NavSolid {
    /// The solid's corners.
    pub points: Vec<Vec3>,
}

/// The ways of a building, from [`RoomNavBuilder`] or
/// [`from_cooked_building`](Self::from_cooked_building).
#[derive(Clone, Debug)]
pub struct BuildingNav {
    /// The ways, with the walls they hold.
    pub ways: Ways,
    /// Each room's hub, by the room's id.
    pub room_nodes: BTreeMap<String, u16>,
    /// The node on each doorway's middle plane, by its portal's id. A portal that is not a
    /// doorway has none.
    pub portal_nodes: Vec<(String, u16)>,
    /// The node a step outside each doorway that leads out of the building.
    pub exterior_nodes: Vec<u16>,
    /// The node at the foot and the node at the head of each flight or ramp.
    pub flights: Vec<[u16; 2]>,
    /// The node of each point added with [`RoomNavBuilder::point`], in their order:
    /// `None` for a point in no room, or nowhere clear of what stands there.
    pub points: Vec<Option<u16>>,
}

impl BuildingNav {
    /// The ways of `building` for a [`Walker::PERSON`], placed in the world at
    /// `world_offset` and turned by `world_yaw` radians about `+Y`.
    ///
    /// The proxies are the building's own. Its loose things stand in nobody's way unless
    /// they are added with [`RoomNavBuilder::thing`].
    ///
    /// # Errors
    ///
    /// [`WaysError`] when the building has more nodes than a `u16` counts.
    pub fn from_cooked_building(
        building: &CookedBuilding,
        world_offset: Vec3,
        world_yaw: f32,
    ) -> Result<Self, WaysError> {
        RoomNavBuilder::from_cooked(building)
            .world_transform(world_offset, world_yaw)
            .build()
    }
}

/// Derives a [`BuildingNav`] from a building's rooms, portals, group storeys and proxies.
#[derive(Clone, Debug)]
pub struct RoomNavBuilder {
    rooms: Vec<Room>,
    storeys: BTreeMap<String, i32>,
    portals: Vec<NavPortal>,
    solids: Vec<NavSolid>,
    points: Vec<Vec3>,
    left_out: Vec<String>,
    world_offset: Vec3,
    world_yaw: f32,
    lane: f32,
    walker: Walker,
}

impl RoomNavBuilder {
    /// A builder over `rooms` and `portals`, with no proxies and no storeys yet.
    #[must_use]
    pub fn new(rooms: &[Room], portals: &[NavPortal]) -> Self {
        Self {
            rooms: rooms.to_vec(),
            storeys: BTreeMap::new(),
            portals: portals.to_vec(),
            solids: Vec::new(),
            points: Vec::new(),
            left_out: Vec::new(),
            world_offset: Vec3::ZERO,
            world_yaw: 0.0,
            lane: KEEP_RIGHT,
            walker: Walker::PERSON,
        }
    }

    /// A builder over everything `building` says: its rooms, the storeys of its merge
    /// groups, its portals and its proxies, a door's where it stands open.
    #[must_use]
    pub fn from_cooked(building: &CookedBuilding) -> Self {
        Self::new(&[], &[]).building(building, Pose::default(), "")
    }

    /// Adds everything `building` says, as [`from_cooked`](Self::from_cooked) reads it,
    /// for a building standing at `pose` beside the others: a section of a station, a
    /// house in a street. Its rooms', groups' and portals' ids are given `prefix`, so two
    /// buildings may both have a `hall`.
    #[must_use]
    pub fn building(mut self, building: &CookedBuilding, pose: Pose, prefix: &str) -> Self {
        let named = |id: &str| format!("{prefix}{id}");
        for room in &building.rooms {
            let mut room = room.clone();
            room.id = named(&room.id);
            room.group = room.group.as_deref().map(named);
            room.portals = room.portals.iter().map(|id| named(id)).collect();
            room.pose = pose.compose(room.pose);
            self.rooms.push(room);
        }
        for level in building.levels.iter().take(1) {
            for group in &level.groups {
                if let Some(storey) = group.storey {
                    self.storeys.insert(named(&group.id), storey);
                }
            }
        }
        for portal in &building.portals {
            let mut portal = NavPortal::from_cooked(portal);
            portal.id = named(&portal.id);
            portal.corners = portal
                .corners
                .map(|c| pose.transform_point(c.as_dvec3()).as_vec3());
            portal.normal = (pose.rotation * portal.normal.as_dvec3()).as_vec3();
            self.portals.push(portal);
        }
        self.solids.extend(cooked_solids(building, pose));
        self
    }

    /// Puts the group `group` on `storey`, for a building whose groups are not merged and
    /// so not in its levels.
    #[must_use]
    pub fn group_storey(mut self, group: impl Into<String>, storey: i32) -> Self {
        self.storeys.insert(group.into(), storey);
        self
    }

    /// Adds a proxy that stands in the way.
    #[must_use]
    pub fn solid(mut self, solid: NavSolid) -> Self {
        self.solids.push(solid);
        self
    }

    /// Adds a point the ways must reach, a spot somebody stands at: it is joined into the
    /// ways of the room it stands in like a doorway's step.
    /// [`BuildingNav::points`] has its node, in the order the points were added.
    #[must_use]
    pub fn point(mut self, at: Vec3) -> Self {
        self.points.push(at);
        self
    }

    /// Leaves the room `id` out of the ways: nobody goes into it, and a doorway onto it is
    /// no way. Who goes where is the game's to say; the building does not.
    #[must_use]
    pub fn without_room(mut self, id: impl Into<String>) -> Self {
        self.left_out.push(id.into());
        self
    }

    /// Adds the proxies of a loose thing's cooked file, standing at `pose` in the
    /// building's frame.
    #[must_use]
    pub fn thing(mut self, pose: Pose, thing: &CookedBuilding) -> Self {
        self.solids.extend(cooked_solids(thing, pose));
        self
    }

    /// Places the building in the world at `offset`, turned by `yaw` radians about `+Y`.
    #[must_use]
    pub const fn world_transform(mut self, offset: Vec3, yaw: f32) -> Self {
        self.world_offset = offset;
        self.world_yaw = yaw;
        self
    }

    /// How far to the right of a way its walkers keep, metres ([`KEEP_RIGHT`] by default).
    /// A node with less room than that about it is one they go straight over.
    #[must_use]
    pub const fn lane(mut self, metres: f32) -> Self {
        self.lane = metres;
        self
    }

    /// Derives the ways for `walker`: how wide a way is kept, at which heights what
    /// stands in the way is met, and how high a step is taken ([`Walker::PERSON`] by
    /// default).
    #[must_use]
    pub const fn walker(mut self, walker: Walker) -> Self {
        self.walker = walker;
        self
    }

    /// Derives the ways.
    ///
    /// # Errors
    ///
    /// [`WaysError`] when the building has more nodes than a `u16` counts.
    pub fn build(self) -> Result<BuildingNav, WaysError> {
        Derivation::new(&self).run(&self)
    }
}

/// The proxies of `building`, placed by `pose` in the frame it stands in. A joint that
/// shuts a portal is a door, which people open as they come to it: its proxies stand where
/// it is open furthest. Any other joint's stand where the building puts them.
fn cooked_solids(building: &CookedBuilding, pose: Pose) -> Vec<NavSolid> {
    let placed = |points: &[DVec3]| NavSolid {
        points: points
            .iter()
            .map(|p| pose.transform_point(*p).as_vec3())
            .collect(),
    };
    let mut out: Vec<NavSolid> = building
        .colliders()
        .iter()
        .map(|collider| placed(&collider.solid.vertices))
        .collect();
    out.extend(
        building
            .root_colliders
            .iter()
            .filter_map(collider_corners)
            .map(|points| placed(&points)),
    );
    for (k, joint) in building.joints.iter().enumerate() {
        let position = match joint.kind.limits() {
            Some([low, high]) if !joint.closes.is_empty() => {
                if high.abs() >= low.abs() {
                    high
                } else {
                    low
                }
            }
            _ => joint.initial,
        };
        let at = building.joint_pose(k, position);
        for collider in building.joint_colliders(k) {
            let points: Vec<DVec3> = collider
                .solid
                .vertices
                .iter()
                .map(|p| at.transform_point(*p))
                .collect();
            out.push(placed(&points));
        }
    }
    out
}

/// The corners of a convex solid holding `collider`, or `None` for a mesh or a height
/// field, which are ground and stand in nobody's way.
fn collider_corners(collider: &PropCollider) -> Option<Vec<DVec3>> {
    let cube = |centre: DVec3, half: DVec3, turn: DQuat| -> Vec<DVec3> {
        (0..8)
            .map(|k| {
                let sign = DVec3::new(
                    if k & 1 == 0 { -1.0 } else { 1.0 },
                    if k & 2 == 0 { -1.0 } else { 1.0 },
                    if k & 4 == 0 { -1.0 } else { 1.0 },
                );
                centre + turn * (half * sign)
            })
            .collect()
    };
    match collider {
        PropCollider::Box {
            center,
            half_extents,
            rotation,
        } => Some(cube(*center, *half_extents, *rotation)),
        PropCollider::Sphere { center, radius } => {
            Some(cube(*center, DVec3::splat(*radius), DQuat::IDENTITY))
        }
        PropCollider::Capsule { a, b, radius } => {
            let (low, high) = (a.min(*b) - *radius, a.max(*b) + *radius);
            Some(cube(
                (low + high) * 0.5,
                (high - low) * 0.5,
                DQuat::IDENTITY,
            ))
        }
        PropCollider::Cylinder {
            base,
            height,
            radius,
        } => {
            let half = DVec3::new(*radius, *height * 0.5, *radius);
            Some(cube(
                *base + DVec3::Y * (*height * 0.5),
                half,
                DQuat::IDENTITY,
            ))
        }
        PropCollider::ConvexHull(solid) => Some(solid.vertices.clone()),
        _ => None,
    }
}

/// A room as the derivation works with it, in the world.
struct Space {
    id: String,
    ring: Vec<Vec2>,
    floor: f32,
    storey: Option<i32>,
    /// Whether nobody goes in: it has no ways, and a doorway onto it is none.
    off: bool,
    /// For a corridor, its middle: the point halfway along, the way along it, and half
    /// its length.
    corridor: Option<(Vec2, Vec2, f32)>,
    /// Nodes the room's ways join: a step in from each doorway, the ends of flights, the
    /// points the ways must reach.
    anchors: Vec<u16>,
}

/// A flat top a flight lands on that is not a room's floor: a half landing.
struct Deck {
    ring: Vec<Vec2>,
    top: f32,
    nodes: Vec<u16>,
}

/// Where a node stands: on a room's floor, a deck, or outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Room(usize),
    Deck(usize),
}

/// What stands in the way on one floor: the cuts of every still proxy at the body's
/// heights, and what holds the floor up.
struct Level {
    floor: f32,
    blocks: Vec<Vec<Vec2>>,
    under: Vec<Vec<Vec2>>,
}

impl Level {
    fn new(floor: f32, solids: &[&[Vec3]], heights: [f32; 4]) -> Self {
        let mut blocks = Vec::new();
        for solid in solids {
            for rise in heights {
                if let Some(cut) = cut_at(solid, floor + rise)
                    && !blocks.contains(&cut)
                {
                    blocks.push(cut);
                }
            }
        }
        let under = solids
            .iter()
            .filter_map(|solid| cut_at(solid, floor - UNDERFOOT))
            .filter(|cut| cut.len() >= 3)
            .collect();
        Self {
            floor,
            blocks,
            under,
        }
    }

    /// Whether a body can walk the line `a`-`b` without meeting anything in the way.
    fn clear(&self, a: Vec2, b: Vec2, half: f32) -> bool {
        self.blocks
            .iter()
            .all(|block| segment_to_outline(a, b, block) >= half)
    }

    /// Whether the floor holds up a foot at `p` and a hand's breadth round it, on one
    /// slab or on two that meet.
    fn held_up(&self, p: Vec2) -> bool {
        [Vec2::ZERO, Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y]
            .iter()
            .all(|towards| {
                let q = p + *towards * 0.1;
                self.under.iter().any(|under| inside(q, under))
            })
    }
}

/// The free cells of a room: where a body stands clear of everything, on the floor.
struct Grid {
    origin: Vec2,
    size: [usize; 2],
    /// The room about each cell, or `None` for a cell nobody stands in.
    room: Vec<Option<f32>>,
    /// How far from what stands in the room a way round it keeps where the room lets it.
    roomy: f32,
}

impl Grid {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a room is a few hundred cells a side"
    )]
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over a room's cells, and one over the holes in its floor"
    )]
    fn new(space: &Space, level: &Level, half: f32) -> Self {
        let (mut low, mut high) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for p in &space.ring {
            low = low.min(*p);
            high = high.max(*p);
        }
        let span = (high - low).max(Vec2::ZERO);
        let size = [
            ((span.x / CELL).ceil() as usize).clamp(1, 600),
            ((span.y / CELL).ceil() as usize).clamp(1, 600),
        ];
        let near: Vec<&Vec<Vec2>> = level
            .blocks
            .iter()
            .filter(|block| {
                block.iter().any(|p| {
                    p.x > low.x - 1.0
                        && p.x < high.x + 1.0
                        && p.y > low.y - 1.0
                        && p.y < high.y + 1.0
                }) || block.iter().any(|p| inside(*p, &space.ring))
                    || space.ring.iter().any(|p| inside(*p, block))
            })
            .collect();
        let centre =
            |x: usize, z: usize| low + Vec2::new((x as f32 + 0.5) * CELL, (z as f32 + 0.5) * CELL);
        let mut cells = vec![None; size[0] * size[1]];
        let mut any_held = false;
        let mut held = vec![false; size[0] * size[1]];
        for z in 0..size[1] {
            for x in 0..size[0] {
                let p = centre(x, z);
                if !inside(p, &space.ring) {
                    continue;
                }
                let edge = to_edges(p, &space.ring);
                if edge < half {
                    continue;
                }
                let blocked = near
                    .iter()
                    .map(|block| to_outline(p, block))
                    .fold(f32::INFINITY, f32::min);
                if blocked < half + CLEAR {
                    continue;
                }
                let k = z * size[0] + x;
                held[k] = level.held_up(p);
                any_held |= held[k];
                cells[k] = Some(edge.min(blocked));
            }
        }
        // A floor no proxy holds up, a deck outside the building's own proxies, is taken
        // as whole. Where one does, a cell over a hole in it, a stair's well, is nobody's,
        // and how open a cell is counts the hole's edge too.
        if any_held {
            // How far each cell is from the nearest hole, by two sweeps over the grid.
            let [w, h] = size;
            let mut far: Vec<f32> = (0..cells.len())
                .map(|k| {
                    if cells[k].is_some() && !held[k] {
                        0.0
                    } else {
                        f32::INFINITY
                    }
                })
                .collect();
            let diagonal = CELL * std::f32::consts::SQRT_2;
            let mut sweep = |order: &mut dyn Iterator<Item = usize>, back: bool| {
                for k in order {
                    let (x, z) = (k % w, k / w);
                    let mut best = far[k];
                    for (dx, dz, step) in [
                        (-1_isize, 0_isize, CELL),
                        (0, -1, CELL),
                        (-1, -1, diagonal),
                        (1, -1, diagonal),
                    ] {
                        let (dx, dz) = if back { (-dx, -dz) } else { (dx, dz) };
                        if let (Some(nx), Some(nz)) =
                            (x.checked_add_signed(dx), z.checked_add_signed(dz))
                            && nx < w
                            && nz < h
                        {
                            best = best.min(far[nz * w + nx] + step);
                        }
                    }
                    far[k] = best;
                }
            };
            sweep(&mut (0..w * h), false);
            sweep(&mut (0..w * h).rev(), true);
            for (k, cell) in cells.iter_mut().enumerate() {
                if !held[k] {
                    *cell = None;
                } else if let Some(room) = cell {
                    *room = room.min(far[k] + half - CELL * 0.5);
                }
            }
        }
        Self {
            origin: low,
            size,
            room: cells,
            roomy: half + ROOMY,
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "a room is a few hundred cells a side"
    )]
    fn centre(&self, k: usize) -> Vec2 {
        let (x, z) = (k % self.size[0], k / self.size[0]);
        self.origin + Vec2::new((x as f32 + 0.5) * CELL, (z as f32 + 0.5) * CELL)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point inside the room's bounds"
    )]
    fn cell(&self, p: Vec2) -> Option<usize> {
        let rel = (p - self.origin) / CELL;
        if rel.x < 0.0 || rel.y < 0.0 {
            return None;
        }
        let (x, z) = (rel.x as usize, rel.y as usize);
        (x < self.size[0] && z < self.size[1]).then_some(z * self.size[0] + x)
    }

    fn free(&self, p: Vec2) -> bool {
        self.cell(p).is_some_and(|k| self.room[k].is_some())
    }

    /// Whether every point of the line `a`-`b`, but the first and last `skip` metres, is
    /// on a free cell.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a line across one room, sampled every few centimetres"
    )]
    fn walkable(&self, a: Vec2, b: Vec2, skip: f32) -> bool {
        let length = a.distance(b);
        let steps = ((length / (CELL * 0.5)).ceil() as usize).max(1);
        (0..=steps).all(|k| {
            let along = length * k as f32 / steps as f32;
            along < skip || along > length - skip || self.free(a.lerp(b, k as f32 / steps as f32))
        })
    }

    /// The most open free cell, the one nearest `towards` among those about as open.
    fn hub(&self, towards: Vec2) -> Option<usize> {
        let best = self
            .room
            .iter()
            .flatten()
            .fold(0.0_f32, |best, room| best.max(room.min(0.9)));
        (0..self.room.len())
            .filter(|&k| self.room[k].is_some_and(|room| room.min(0.9) >= best - 0.05))
            .min_by(|&a, &b| {
                self.centre(a)
                    .distance(towards)
                    .total_cmp(&self.centre(b).distance(towards))
                    .then(a.cmp(&b))
            })
    }

    /// The free cell nearest `p` within `reach`, nearest first and then by index.
    fn nearest_free(&self, p: Vec2, reach: f32) -> Option<usize> {
        (0..self.room.len())
            .filter(|&k| self.room[k].is_some() && self.centre(k).distance(p) <= reach)
            .min_by(|&a, &b| {
                self.centre(a)
                    .distance(p)
                    .total_cmp(&self.centre(b).distance(p))
                    .then(a.cmp(&b))
            })
    }

    /// The cells of the shortest way over free cells from `from` to `to`.
    #[allow(clippy::many_single_char_names, reason = "a grid's cells and steps")]
    fn path(&self, from: usize, to: usize) -> Option<Vec<usize>> {
        #[derive(PartialEq)]
        struct Open(f32, usize);
        impl Eq for Open {}
        impl PartialOrd for Open {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for Open {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
            }
        }
        let n = self.room.len();
        let goal = self.centre(to);
        let mut cost = vec![f32::INFINITY; n];
        let mut came = vec![usize::MAX; n];
        let mut open = BinaryHeap::new();
        cost[from] = 0.0;
        open.push(Open(self.centre(from).distance(goal), from));
        let [w, h] = self.size;
        while let Some(Open(_, k)) = open.pop() {
            if k == to {
                let mut out = vec![to];
                let mut at = to;
                while at != from {
                    at = came[at];
                    out.push(at);
                }
                out.reverse();
                return Some(out);
            }
            let (x, z) = (k % w, k / w);
            for (dx, dz) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ] {
                let (Some(nx), Some(nz)) = (x.checked_add_signed(dx), z.checked_add_signed(dz))
                else {
                    continue;
                };
                if nx >= w || nz >= h {
                    continue;
                }
                let next = nz * w + nx;
                if self.room[next].is_none() {
                    continue;
                }
                let step = if dx != 0 && dz != 0 {
                    CELL * std::f32::consts::SQRT_2
                } else {
                    CELL
                };
                // A way keeps off what stands in the room where the room lets it: a walk
                // sampled every half second cuts the inside of each bend.
                let tight = ((self.roomy - self.room[next].unwrap_or(0.0)) / self.roomy).max(0.0);
                let reached = cost[k] + step * (1.0 + 3.0 * tight);
                if reached < cost[next] {
                    cost[next] = reached;
                    came[next] = k;
                    open.push(Open(reached + self.centre(next).distance(goal), next));
                }
            }
        }
        None
    }
}

/// One flight or ramp: where a walker steps on and off it.
struct Flight {
    low: Vec3,
    high: Vec3,
}

/// The ways being laid.
struct Derivation {
    nodes: Vec<[f32; 3]>,
    storeys: Vec<Option<i32>>,
    edges: Vec<[u16; 2]>,
    narrows: Vec<u16>,
    spaces: Vec<Space>,
    decks: Vec<Deck>,
    levels: Vec<Level>,
    statics: Vec<Vec<Vec3>>,
    walker: Walker,
}

impl Derivation {
    #[allow(
        clippy::too_many_lines,
        reason = "one pass placing the rooms, the proxies, the floors and the landings"
    )]
    fn new(from: &RoomNavBuilder) -> Self {
        let turn = DQuat::from_rotation_y(f64::from(from.world_yaw));
        let offset = from.world_offset.as_dvec3();
        let world = |p: DVec3| (offset + turn * p).as_vec3();
        let statics: Vec<Vec<Vec3>> = from
            .solids
            .iter()
            .filter(|solid| solid.points.len() >= 2)
            .map(|solid| solid.points.iter().map(|p| world(p.as_dvec3())).collect())
            .collect();
        let spaces: Vec<Space> = from
            .rooms
            .iter()
            .map(|room| {
                let plan: Vec<[f64; 2]> = if room.outline.len() >= 3 {
                    room.outline.clone()
                } else {
                    vec![
                        [0.0, 0.0],
                        [room.size[0], 0.0],
                        [room.size[0], room.size[2]],
                        [0.0, room.size[2]],
                    ]
                };
                let mut ring: Vec<Vec2> = plan
                    .iter()
                    .map(|&[x, z]| {
                        let p = world(room.pose.transform_point(DVec3::new(x, 0.0, z)));
                        Vec2::new(p.x, p.z)
                    })
                    .collect();
                if area(&ring) < 0.0 {
                    ring.reverse();
                }
                let storey = room
                    .group
                    .as_ref()
                    .and_then(|group| from.storeys.get(group).copied())
                    .or_else(|| {
                        from.portals
                            .iter()
                            .filter(|portal| room.portals.contains(&portal.id))
                            .find_map(|portal| portal.storey)
                    });
                let [x, _, z] = room.size;
                let corridor = (x.max(z) >= CORRIDOR * x.min(z)).then(|| {
                    let centre = world(room.pose.transform_point(DVec3::new(x, 0.0, z) * 0.5));
                    let along = if x >= z { DVec3::X } else { DVec3::Z };
                    let tip = world(
                        room.pose
                            .transform_point(DVec3::new(x, 0.0, z) * 0.5 + along),
                    );
                    #[allow(clippy::cast_possible_truncation, reason = "a room fits f32 metres")]
                    let half = (x.max(z) * 0.5) as f32;
                    (centre.xz(), (tip - centre).xz().normalize_or(Vec2::X), half)
                });
                Space {
                    id: room.id.clone(),
                    ring,
                    floor: world(room.pose.translation).y,
                    storey,
                    off: from.left_out.contains(&room.id),
                    corridor,
                    anchors: Vec::new(),
                }
            })
            .collect();
        let mut floors: Vec<f32> = spaces.iter().map(|space| space.floor).collect();
        floors.sort_by(f32::total_cmp);
        floors.dedup_by(|a, b| (*a - *b).abs() < 0.02);
        let solids: Vec<&[Vec3]> = statics.iter().map(Vec::as_slice).collect();
        let levels = floors
            .iter()
            .map(|floor| Level::new(*floor, &solids, from.walker.heights))
            .collect();
        let decks = statics
            .iter()
            .filter_map(|solid| {
                let (low, top) = solid
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                        (lo.min(p.y), hi.max(p.y))
                    });
                if top - low > 0.25 {
                    return None;
                }
                let ring = convex_outline(solid.iter().map(|p| Vec2::new(p.x, p.z)).collect());
                (ring.len() >= 3 && area(&ring) >= 0.36).then_some(Deck {
                    ring,
                    top,
                    nodes: Vec::new(),
                })
            })
            .collect();
        Self {
            nodes: Vec::new(),
            storeys: Vec::new(),
            edges: Vec::new(),
            narrows: Vec::new(),
            spaces,
            decks,
            levels,
            statics,
            walker: from.walker,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "the count is checked against u16 when the ways are built"
    )]
    fn node(&mut self, at: Vec3, storey: Option<i32>, narrow: bool) -> u16 {
        let id = self.nodes.len() as u16;
        self.nodes.push(at.to_array());
        self.storeys.push(storey);
        if narrow {
            self.narrows.push(id);
        }
        id
    }

    fn join(&mut self, a: u16, b: u16) {
        if a != b && !self.edges.iter().any(|e| *e == [a, b] || *e == [b, a]) {
            self.edges.push([a, b]);
        }
    }

    fn at(&self, node: u16) -> Vec3 {
        Vec3::from(self.nodes[usize::from(node)])
    }

    fn level_of(&self, floor: f32) -> Option<usize> {
        self.levels
            .iter()
            .position(|level| (level.floor - floor).abs() < 0.02)
    }

    /// The room whose floor at `p` is within `below` under and `above` over `y`, the
    /// nearest to `y`; or failing that a deck.
    fn standing(&self, p: Vec2, y: f32, below: f32, above: f32) -> Option<(On, f32)> {
        let within = |floor: f32| floor >= y - below && floor <= y + above;
        let room = self
            .spaces
            .iter()
            .enumerate()
            .filter(|(_, space)| within(space.floor) && inside(p, &space.ring))
            .min_by(|(_, a), (_, b)| (a.floor - y).abs().total_cmp(&(b.floor - y).abs()))
            .map(|(k, space)| (On::Room(k), space.floor));
        room.or_else(|| {
            self.decks
                .iter()
                .enumerate()
                .filter(|(_, deck)| within(deck.top) && inside(p, &deck.ring))
                .min_by(|(_, a), (_, b)| (a.top - y).abs().total_cmp(&(b.top - y).abs()))
                .map(|(k, deck)| (On::Deck(k), deck.top))
        })
    }

    fn storey_on(&self, on: On) -> Option<i32> {
        match on {
            On::Room(k) => self.spaces[k].storey,
            On::Deck(_) => None,
        }
    }

    fn anchor(&mut self, on: On, node: u16) {
        match on {
            On::Room(k) => self.spaces[k].anchors.push(node),
            On::Deck(k) => self.decks[k].nodes.push(node),
        }
    }

    /// Whether nothing that stands still crosses the line `a`-`b` at a body's heights
    /// over `floor`, keeping `half` metres either side.
    fn passable(&self, a: Vec2, b: Vec2, floor: f32, half: f32) -> bool {
        self.statics.iter().all(|solid| {
            self.walker.heights.iter().all(|rise| {
                cut_at(solid, floor + rise).is_none_or(|cut| segment_to_outline(a, b, &cut) >= half)
            })
        })
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the doorways, the flights, the points and the rooms, in the order they need"
    )]
    fn run(mut self, from: &RoomNavBuilder) -> Result<BuildingNav, WaysError> {
        let mut portal_nodes = Vec::new();
        let mut exterior_nodes = Vec::new();
        let turn = DQuat::from_rotation_y(f64::from(from.world_yaw));
        let offset = from.world_offset.as_dvec3();
        let world = |p: Vec3| (offset + turn * p.as_dvec3()).as_vec3();
        let Walker {
            half_width,
            step: climb,
            ..
        } = self.walker;
        let approach = half_width + APPROACH;

        // Doorways. Two portals facing the same way close together are one, through a
        // thick wall.
        let openings: Vec<(Vec2, f32, Vec2)> = from
            .portals
            .iter()
            .map(|portal| {
                let corners = portal.corners.map(world);
                let normal = world(portal.normal) - world(Vec3::ZERO);
                let bottom = corners.iter().map(|c| c.y).fold(f32::INFINITY, f32::min);
                let middle = corners.iter().map(|c| c.xz()).sum::<Vec2>() * 0.25;
                (middle, bottom, normal.xz().normalize_or_zero())
            })
            .collect();
        let mut paired = vec![false; openings.len()];
        for (i, portal) in from.portals.iter().enumerate() {
            let (middle, bottom, across) = openings[i];
            if paired[i] || across == Vec2::ZERO {
                continue;
            }
            let twin = (i + 1..openings.len()).find(|&j| {
                let (other, low, way) = openings[j];
                !paired[j]
                    && other.distance(middle) < THROUGH
                    && way.dot(across).abs() > 0.95
                    && (low - bottom).abs() < 0.1
            });
            let (centre, sides) = match twin {
                Some(j) => {
                    paired[j] = true;
                    let other = openings[j].0;
                    let to = across * (other - middle).dot(across).signum();
                    (
                        middle.midpoint(other),
                        [middle - to * approach, other + to * approach],
                    )
                }
                None => (
                    middle,
                    [middle + across * approach, middle - across * approach],
                ),
            };
            let rooms = sides.map(|side| self.standing(side, bottom, climb, climb));
            let Some((_, floor)) = rooms[0].or(rooms[1]) else {
                continue;
            };
            let off = |on: &Option<(On, f32)>| matches!(on, Some((On::Room(k), _)) if self.spaces[*k].off);
            if off(&rooms[0])
                || off(&rooms[1])
                || !self.passable(sides[0], sides[1], floor, half_width)
            {
                continue;
            }
            let storey = portal.storey.or_else(|| {
                rooms
                    .iter()
                    .flatten()
                    .find_map(|(on, _)| self.storey_on(*on))
            });
            let door = self.node(Vec3::new(centre.x, floor, centre.y), storey, true);
            portal_nodes.push((portal.id.clone(), door));
            if let Some(j) = twin {
                portal_nodes.push((from.portals[j].id.clone(), door));
            }
            for (side, room) in sides.into_iter().zip(rooms) {
                let y = room.map_or(floor, |(_, floor)| floor);
                let step = self.node(
                    Vec3::new(side.x, y, side.y),
                    room.map_or(storey, |(on, _)| self.storey_on(on)),
                    false,
                );
                self.join(door, step);
                match room {
                    Some((on, _)) => self.anchor(on, step),
                    None => exterior_nodes.push(step),
                }
            }
        }

        // Flights and ramps.
        let mut flights = Vec::new();
        for flight in self
            .statics
            .iter()
            .filter_map(|solid| flight_of(solid))
            .collect::<Vec<_>>()
        {
            let low = self.standing(flight.low.xz(), flight.low.y, climb + 0.15, 0.05);
            let high = self.standing(flight.high.xz(), flight.high.y, 0.15, climb);
            let (Some((low_on, low_y)), Some((high_on, high_y))) = (low, high) else {
                continue;
            };
            if high_y - low_y < 0.3 {
                continue;
            }
            let foot = self.node(
                Vec3::new(flight.low.x, low_y, flight.low.z),
                self.storey_on(low_on),
                true,
            );
            let head = self.node(
                Vec3::new(flight.high.x, high_y, flight.high.z),
                self.storey_on(high_on),
                true,
            );
            self.join(foot, head);
            self.anchor(low_on, foot);
            self.anchor(high_on, head);
            flights.push([foot, head]);
        }
        // A landing's nodes are joined to each other: it is the flights' own floor.
        for k in 0..self.decks.len() {
            let nodes = self.decks[k].nodes.clone();
            for (i, a) in nodes.iter().enumerate() {
                for b in &nodes[i + 1..] {
                    self.join(*a, *b);
                }
            }
        }

        // The spots the ways must reach.
        let mut points = Vec::new();
        for at in &from.points {
            let at = world(*at);
            let Some((on, floor)) = self
                .standing(at.xz(), at.y, climb, climb)
                .filter(|(on, _)| !matches!(on, On::Room(k) if self.spaces[*k].off))
            else {
                points.push(None);
                continue;
            };
            let node = self.node(Vec3::new(at.x, floor, at.z), self.storey_on(on), false);
            self.anchor(on, node);
            points.push(Some(node));
        }

        // Each room's insides.
        let mut room_nodes = BTreeMap::new();
        for k in 0..self.spaces.len() {
            if self.spaces[k].off {
                continue;
            }
            let hub = self.room_ways(k, from.lane);
            room_nodes.insert(self.spaces[k].id.clone(), hub);
        }
        // A point no way reached is none.
        for point in &mut points {
            if let Some(node) = *point
                && !self.edges.iter().any(|edge| edge.contains(&node))
            {
                *point = None;
            }
        }

        self.narrow_where_no_lane(from.lane);
        let walls = self.walls();
        let ways = Ways::new_3d(&self.nodes, &self.storeys, &self.edges, &self.narrows)?
            .with_obstacles(walls);
        Ok(BuildingNav {
            ways,
            room_nodes,
            portal_nodes,
            exterior_nodes,
            flights,
            points,
        })
    }

    /// Lays room `k`'s ways and gives its hub.
    fn room_ways(&mut self, k: usize, lane: f32) -> u16 {
        let floor = self.spaces[k].floor;
        let storey = self.spaces[k].storey;
        let ring = self.spaces[k].ring.clone();
        #[allow(
            clippy::cast_precision_loss,
            reason = "a room's outline has a few corners"
        )]
        let centroid = ring.iter().copied().sum::<Vec2>() / ring.len().max(1) as f32;
        let Some(level) = self.level_of(floor) else {
            return self.node(Vec3::new(centroid.x, floor, centroid.y), storey, false);
        };
        let half = self.walker.half_width;
        let grid = Grid::new(&self.spaces[k], &self.levels[level], half);
        let open = |grid: &Grid, at: Vec2| {
            grid.cell(at)
                .and_then(|cell| grid.room[cell])
                .unwrap_or(0.0)
        };
        let wide = half + 2.0 * lane;

        // Each anchor reaches the free cells, by a step of its own where it stands too
        // close to something.
        let mut reached: Vec<u16> = Vec::new();
        for anchor in self.spaces[k].anchors.clone() {
            let at = self.at(anchor).xz();
            if grid.free(at) {
                if open(&grid, at) < wide {
                    self.narrows.push(anchor);
                }
                reached.push(anchor);
                continue;
            }
            let Some(cell) = grid.nearest_free(at, 0.8) else {
                continue;
            };
            let step = grid.centre(cell);
            if !self.levels[level].clear(at, step, half) {
                continue;
            }
            let node = self.node(Vec3::new(step.x, floor, step.y), storey, true);
            self.join(anchor, node);
            reached.push(node);
        }

        if let Some((centre, along, half)) = self.spaces[k].corridor {
            return self.corridor_ways(&grid, level, (centre, along, half), &reached, wide);
        }

        let Some(hub_cell) = grid.hub(centroid) else {
            // Nowhere in the room is clear of what stands in it.
            return self.node(Vec3::new(centroid.x, floor, centroid.y), storey, true);
        };
        let hub_at = grid.centre(hub_cell);
        let hub = self.node(
            Vec3::new(hub_at.x, floor, hub_at.y),
            storey,
            open(&grid, hub_at) < wide,
        );
        // Each to the hub, straight or round what is in the way, and to each other one it
        // sees.
        for &node in &reached {
            self.route(&grid, level, node, hub, wide);
        }
        for (i, &a) in reached.iter().enumerate() {
            for &b in &reached[i + 1..] {
                let (pa, pb) = (self.at(a).xz(), self.at(b).xz());
                if grid.walkable(pa, pb, 0.0) && self.levels[level].clear(pa, pb, half) {
                    self.join(a, b);
                }
            }
        }
        hub
    }

    /// Lays a corridor's ways down its middle: a node there level with each anchor, and
    /// one halfway along, its hub, joined in a line. Something standing in the corridor
    /// moves a node off the middle to where a body passes it.
    fn corridor_ways(
        &mut self,
        grid: &Grid,
        level: usize,
        (centre, along, half): (Vec2, Vec2, f32),
        reached: &[u16],
        wide: f32,
    ) -> u16 {
        let floor = self.levels[level].floor;
        let storey = self.storeys[usize::from(*reached.first().unwrap_or(&0))].or(self
            .spaces
            .iter()
            .find(|s| (s.floor - floor).abs() < 0.02)
            .and_then(|s| s.storey));
        let across = along.perp();
        let reach = (half - self.walker.half_width).max(0.0);
        // The free point on the middle nearest `t` along it, or across from it.
        let middle = |t: f32| -> Option<Vec2> {
            let on = centre + along * t.clamp(-reach, reach);
            (0..=12).find_map(|k| {
                #[allow(clippy::cast_precision_loss, reason = "a dozen steps")]
                let off = k as f32 * 0.05;
                [on + across * off, on - across * off]
                    .into_iter()
                    .find(|p| grid.free(*p))
            })
        };
        let mut line: Vec<(f32, u16)> = Vec::new();
        let put = |this: &mut Self, line: &mut Vec<(f32, u16)>, at: Vec2| -> u16 {
            let t = (at - centre).dot(along);
            if let Some(&(_, known)) = line.iter().find(|(s, _)| (s - t).abs() < 0.15) {
                return known;
            }
            let open = grid
                .cell(at)
                .and_then(|cell| grid.room[cell])
                .unwrap_or(0.0);
            let node = this.node(Vec3::new(at.x, floor, at.y), storey, open < wide);
            line.push((t, node));
            node
        };
        let hub = match middle(0.0) {
            Some(at) => put(self, &mut line, at),
            None => return self.node(Vec3::new(centre.x, floor, centre.y), storey, true),
        };
        for &anchor in reached {
            let at = self.at(anchor).xz();
            let Some(on) = middle((at - centre).dot(along)) else {
                continue;
            };
            if on.distance(at) < 0.15 {
                line.push(((at - centre).dot(along), anchor));
                continue;
            }
            let node = put(self, &mut line, on);
            self.route(grid, level, anchor, node, wide);
        }
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in line.windows(2) {
            self.route(grid, level, pair[0].1, pair[1].1, wide);
        }
        hub
    }

    /// Joins `a` to `b`, straight where a body walks the line, and otherwise round what
    /// is in the way by the free cells, with a node at each bend. Whether it could.
    fn route(&mut self, grid: &Grid, level: usize, a: u16, b: u16, wide: f32) -> bool {
        let (from, to) = (self.at(a).xz(), self.at(b).xz());
        let half = self.walker.half_width;
        let seen = |this: &Self, p: Vec2, q: Vec2| {
            grid.walkable(p, q, 0.0) && this.levels[level].clear(p, q, half)
        };
        let seen_bending = |this: &Self, p: Vec2, q: Vec2| {
            grid.walkable(p, q, 0.0) && this.levels[level].clear(p, q, half + BEND)
        };
        if seen(self, from, to) {
            self.join(a, b);
            return true;
        }
        let (Some(start), Some(goal)) = (
            grid.cell(from).filter(|k| grid.room[*k].is_some()),
            grid.cell(to).filter(|k| grid.room[*k].is_some()),
        ) else {
            return false;
        };
        let Some(path) = grid.path(start, goal) else {
            return false;
        };
        let (floor, storey) = (self.levels[level].floor, self.storeys[usize::from(b)]);
        let mut last = a;
        let mut at = from;
        let mut i = 0;
        loop {
            if seen_bending(self, at, to) {
                self.join(last, b);
                return true;
            }
            // The furthest cell of the path seen straight from where the walk is, with room
            // to bend there if there is any, and without it where the room is tight.
            let furthest = |seen: &dyn Fn(&Self, Vec2, Vec2) -> bool| {
                let mut j = path.len() - 1;
                while j > i + 1 && !seen(self, at, grid.centre(path[j])) {
                    j -= 1;
                }
                j
            };
            let mut j = furthest(&seen_bending);
            if j <= i + 1 {
                j = furthest(&seen);
            }
            if j <= i {
                return false;
            }
            let bend_at = grid.centre(path[j]);
            let open = grid.room[path[j]].unwrap_or(0.0);
            let bend = self.node(Vec3::new(bend_at.x, floor, bend_at.y), storey, open < wide);
            self.join(last, bend);
            last = bend;
            at = bend_at;
            i = j;
            if i + 1 >= path.len() {
                self.join(last, b);
                return true;
            }
        }
    }

    /// Makes both ends of a way narrow where a walker keeping `lane` to the right of it,
    /// going either way, would meet something: past a crate in a corridor, round a
    /// console's corner. A walker goes straight over a narrow node, so the way is then
    /// walked down its middle.
    fn narrow_where_no_lane(&mut self, lane: f32) {
        if lane <= 0.0 {
            return;
        }
        for _ in 0..4 {
            let mut changed = false;
            for k in 0..self.edges.len() {
                let [a, b] = self.edges[k];
                let (pa, pb) = (self.at(a), self.at(b));
                let (keep_a, keep_b) = (!self.narrows.contains(&a), !self.narrows.contains(&b));
                if !(keep_a || keep_b) || (pa.y - pb.y).abs() > 0.05 {
                    continue;
                }
                let Some(level) = self.level_of(pa.y) else {
                    continue;
                };
                // At a bend a walker is set off by up to half as much again, along the
                // bend's middle.
                let across = (pb - pa).xz().perp().normalize_or_zero() * lane * 1.5;
                let lanes_clear = [1.0_f32, -1.0].iter().all(|side| {
                    let at_a = pa.xz() + across * *side * f32::from(u8::from(keep_a));
                    let at_b = pb.xz() + across * *side * f32::from(u8::from(keep_b));
                    self.levels[level].clear(at_a, at_b, self.walker.half_width + 0.05)
                });
                if !lanes_clear {
                    for node in [a, b] {
                        if !self.narrows.contains(&node) {
                            self.narrows.push(node);
                        }
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// The edges of everything in the way, floor by floor, for the ways to hold.
    fn walls(&self) -> Vec<(Vec2, Vec2, Option<i32>)> {
        let mut out = Vec::new();
        for level in &self.levels {
            let storey = self
                .spaces
                .iter()
                .find(|space| (space.floor - level.floor).abs() < 0.02)
                .and_then(|space| space.storey);
            for block in &level.blocks {
                let n = block.len();
                if n < 2 {
                    continue;
                }
                for i in 0..n {
                    if n == 2 && i == 1 {
                        break;
                    }
                    out.push((block[i], block[(i + 1) % n], storey));
                }
            }
        }
        out
    }
}

/// The flight or ramp a still proxy is, if its top rises from one end to the other: from
/// 0.4 m to a storey, no steeper than a stair.
fn flight_of(solid: &[Vec3]) -> Option<Flight> {
    let (low, top) = solid
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    if top - low < 0.4 {
        return None;
    }
    let plan = convex_outline(solid.iter().map(|p| Vec2::new(p.x, p.z)).collect());
    if plan.len() < 3 {
        return None;
    }
    let mut best: Option<(f32, Flight)> = None;
    for i in 0..plan.len() {
        // A flight runs along or across one of its sides, not a bevel's.
        let side = plan[(i + 1) % plan.len()] - plan[i];
        if side.length() < 0.25 {
            continue;
        }
        let edge = side.normalize();
        for along in [edge, -edge, edge.perp(), -edge.perp()] {
            let side = along.perp();
            let (mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut s0, mut s1) = (f32::INFINITY, f32::NEG_INFINITY);
            for p in &plan {
                t0 = t0.min(p.dot(along));
                t1 = t1.max(p.dot(along));
                s0 = s0.min(p.dot(side));
                s1 = s1.max(p.dot(side));
            }
            let run = t1 - t0;
            if run < 0.6 || s1 - s0 < 0.4 {
                continue;
            }
            let top_at = |near: f32| {
                solid
                    .iter()
                    .filter(|p| (p.xz().dot(along) - near).abs() <= 0.15)
                    .map(|p| p.y)
                    .fold(f32::NEG_INFINITY, f32::max)
            };
            let (start, end) = (top_at(t0), top_at(t1));
            let rise = end - start;
            if rise < 0.4 || rise / run > 1.1 || rise / run < 0.05 {
                continue;
            }
            if best.as_ref().is_some_and(|(known, _)| *known >= rise) {
                continue;
            }
            let middle = f32::midpoint(s0, s1);
            let point = |t: f32, y: f32| {
                let p = along * t + side * middle;
                Vec3::new(p.x, y, p.y)
            };
            best = Some((
                rise,
                Flight {
                    low: point(t0 - STAIR_OFF, start),
                    high: point(t1 + STAIR_OFF, end),
                },
            ));
        }
    }
    best.map(|(_, flight)| flight)
}

#[cfg(test)]
mod tests {
    use ashlar::Pose;

    use super::*;
    use crate::{End, Navigator};

    /// A box proxy from `min` to `max`.
    fn cube(min: [f32; 3], max: [f32; 3]) -> NavSolid {
        NavSolid {
            points: (0..8)
                .map(|k| {
                    Vec3::new(
                        if k & 1 == 0 { min[0] } else { max[0] },
                        if k & 2 == 0 { min[1] } else { max[1] },
                        if k & 4 == 0 { min[2] } else { max[2] },
                    )
                })
                .collect(),
        }
    }

    fn opening(id: &str, x: f32, z: [f32; 2], y: [f32; 2]) -> NavPortal {
        NavPortal {
            id: id.to_owned(),
            corners: [
                Vec3::new(x, y[0], z[0]),
                Vec3::new(x, y[0], z[1]),
                Vec3::new(x, y[1], z[1]),
                Vec3::new(x, y[1], z[0]),
            ],
            normal: Vec3::X,
            storey: None,
        }
    }

    /// Two rooms side by side, a wall between them at `x = 4` with a doorway from
    /// `z = 1.5` to `2.5`, a window of the same width in it further along with the wall's
    /// proxy under its sill, and walls round both.
    fn two_rooms() -> RoomNavBuilder {
        let hall = Room::new("hall", [4.0, 2.6, 4.0])
            .placed(Pose::at([0.0, 0.0, 0.0]))
            .group("ground");
        let kitchen = Room::new("kitchen", [4.0, 2.6, 4.0])
            .placed(Pose::at([4.0, 0.0, 0.0]))
            .group("ground");
        let door = opening("door", 4.0, [1.5, 2.5], [0.0, 2.1]);
        let window = opening("window", 4.0, [3.0, 3.8], [0.9, 2.1]);
        RoomNavBuilder::new(&[hall, kitchen], &[door, window])
            .group_storey("ground", 0)
            // The partition: either side of the doorway, under and over the window.
            .solid(cube([3.9, 0.0, -0.1], [4.1, 2.6, 1.5]))
            .solid(cube([3.9, 0.0, 2.5], [4.1, 2.6, 3.0]))
            .solid(cube([3.9, 0.0, 3.0], [4.1, 0.9, 3.8]))
            .solid(cube([3.9, 2.1, 3.0], [4.1, 2.6, 3.8]))
            .solid(cube([3.9, 0.0, 3.8], [4.1, 2.6, 4.1]))
            // The outer walls.
            .solid(cube([-0.2, 0.0, -0.2], [8.2, 2.6, 0.0]))
            .solid(cube([-0.2, 0.0, 4.0], [8.2, 2.6, 4.2]))
            .solid(cube([-0.2, 0.0, 0.0], [0.0, 2.6, 4.0]))
            .solid(cube([8.0, 0.0, 0.0], [8.2, 2.6, 4.0]))
    }

    #[test]
    fn a_doorway_is_a_way_and_a_window_is_not() {
        let nav = two_rooms().lane(0.3).build().expect("ways");
        let names: Vec<&str> = nav.portal_nodes.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(names, ["door"], "the window is no way through");
        let (hall, kitchen) = (nav.room_nodes["hall"], nav.room_nodes["kitchen"]);
        assert!(nav.ways.nodes_joined(hall, kitchen));
        let walk = nav.ways.walk(
            End::by_3d(Vec3::new(1.0, 0.0, 3.0), hall),
            End::by_3d(Vec3::new(7.0, 0.0, 3.0), kitchen),
            0.3,
        );
        assert!(
            walk.points()
                .iter()
                .any(|p| p.distance(Vec2::new(4.0, 2.0)) < 0.05),
            "the walk goes over the doorway's middle: {:?}",
            walk.points()
        );
        assert!(
            walk.points()
                .iter()
                .all(|p| (p.x - 4.0).abs() > 0.3 || (1.5..2.5).contains(&p.y)),
            "and through no wall: {:?}",
            walk.points()
        );
        assert_eq!(nav.ways.storeys()[usize::from(hall)], Some(0));
    }

    #[test]
    fn a_doorway_is_no_wall_to_its_own_room() {
        let nav = two_rooms().build().expect("ways");
        // From a step inside the hall, the kitchen's side of the doorway is in plain view.
        assert!(
            nav.ways
                .has_los(Vec2::new(3.0, 2.0), Vec2::new(5.0, 2.0), Some(0))
        );
        assert!(
            !nav.ways
                .has_los(Vec2::new(3.0, 0.8), Vec2::new(5.0, 0.8), Some(0))
        );
        assert!(
            !nav.ways
                .has_los(Vec2::new(3.0, 3.4), Vec2::new(5.0, 3.4), Some(0))
        );
    }

    /// Two rooms with a doorway between them at `x = 4`, from `z = 1.7` to `2.3` and up
    /// to `top`, the wall's proxy over it from there.
    fn low_door(top: f32) -> RoomNavBuilder {
        let hall = Room::new("hall", [4.0, 2.6, 4.0]).group("ground");
        let cellar = Room::new("cellar", [4.0, 2.6, 4.0])
            .placed(Pose::at([4.0, 0.0, 0.0]))
            .group("ground");
        let door = opening("door", 4.0, [1.7, 2.3], [0.0, top]);
        RoomNavBuilder::new(&[hall, cellar], &[door])
            .solid(cube([3.9, 0.0, -0.1], [4.1, 2.6, 1.7]))
            .solid(cube([3.9, 0.0, 2.3], [4.1, 2.6, 4.1]))
            .solid(cube([3.9, top, 1.7], [4.1, 2.6, 2.3]))
    }

    #[test]
    fn a_doorway_is_one_for_whoever_fits_through_it() {
        let dwarf = Walker::sized(1.2, 0.22);
        let ogre = Walker::sized(2.1, 0.32);
        assert!((dwarf.heights[3] - 1.2).abs() < 1e-6 && dwarf.step < Walker::PERSON.step);
        let ways = |top: f32, walker: Walker| {
            let nav = low_door(top).walker(walker).build().expect("ways");
            let joined = nav
                .ways
                .nodes_joined(nav.room_nodes["hall"], nav.room_nodes["cellar"]);
            (nav.portal_nodes.len(), joined)
        };
        // A door 1.4 m high is a way for a dwarf, and none for a person or an ogre, whose
        // heads meet its lintel.
        assert_eq!(ways(1.4, dwarf), (1, true));
        assert_eq!(ways(1.4, Walker::PERSON), (0, false));
        assert_eq!(ways(1.4, ogre), (0, false));
        // One 2.2 m high and 0.6 m wide lets a person through, and the ogre's shoulders
        // meet its jambs.
        assert_eq!(ways(2.2, Walker::PERSON), (1, true));
        assert_eq!(ways(2.2, ogre), (0, false));
        assert_eq!(Walker::default(), Walker::PERSON);
    }

    #[test]
    fn a_portal_is_a_door_by_its_proxies_not_its_height() {
        // A window as tall as the door, down to the floor, with a pane's proxy in it.
        let hall = Room::new("hall", [4.0, 2.6, 4.0]);
        let tall = opening("french-window", 4.0, [1.5, 2.5], [0.0, 2.1]);
        let shut = RoomNavBuilder::new(std::slice::from_ref(&hall), std::slice::from_ref(&tall))
            .solid(cube([3.98, 0.0, 1.5], [4.02, 2.1, 2.5]))
            .build()
            .expect("ways");
        assert!(shut.portal_nodes.is_empty(), "a pane stands in it");
        // The same opening with nothing in it: a door, out of the building.
        let open = RoomNavBuilder::new(&[hall], &[tall]).build().expect("ways");
        assert_eq!(open.portal_nodes.len(), 1);
        assert_eq!(open.exterior_nodes.len(), 1);
    }

    #[test]
    fn storeys_are_the_groups_and_a_hyphen_is_no_minus_sign() {
        let ground = Room::new("hall", [4.0, 2.6, 4.0]).group("floor-1");
        let up = Room::new("loft", [4.0, 2.6, 4.0])
            .placed(Pose::at([0.0, 2.9, 0.0]))
            .group("upper");
        let stray = Room::new("shed", [2.0, 2.6, 2.0])
            .placed(Pose::at([10.0, 0.0, 0.0]))
            .group("deck-2");
        let nav = RoomNavBuilder::new(&[ground, up, stray], &[])
            .group_storey("floor-1", 0)
            .group_storey("upper", 1)
            .build()
            .expect("ways");
        let storey = |room: &str| nav.ways.storeys()[usize::from(nav.room_nodes[room])];
        assert_eq!(storey("hall"), Some(0));
        assert_eq!(storey("loft"), Some(1));
        assert_eq!(storey("shed"), None, "a group with no storey gives none");
    }

    #[test]
    fn a_flight_joins_the_floor_below_to_the_floor_above_and_a_hub_keeps_clear() {
        // A hall on the ground and a loft over it, a flight up the hall's east side from
        // z = 0.6 to z = 3.6, rising 2.9 m, and a table in the hall's middle.
        let hall = Room::new("hall", [5.0, 2.7, 5.0]).group("s0");
        let loft = Room::new("loft", [5.0, 2.7, 5.0])
            .placed(Pose::at([0.0, 2.9, 0.0]))
            .group("s1");
        let mut flight = Vec::new();
        for (z, y) in [(0.6, 0.0), (0.6, 0.18), (3.6, 2.9), (3.6, 2.7)] {
            for x in [3.9, 4.9] {
                flight.push(Vec3::new(x, y, z));
            }
        }
        let nav = RoomNavBuilder::new(&[hall, loft], &[])
            .group_storey("s0", 0)
            .group_storey("s1", 1)
            .solid(NavSolid { points: flight })
            .solid(cube([1.5, 0.0, 1.5], [3.0, 0.75, 3.5]))
            // The loft's floor, open over the flight.
            .solid(cube([0.0, 2.7, 0.0], [3.85, 2.9, 5.0]))
            .solid(cube([3.85, 2.7, 3.6], [5.0, 2.9, 5.0]))
            .lane(0.3)
            .build()
            .expect("ways");
        assert_eq!(nav.flights.len(), 1, "{:?}", nav.ways.nodes_3d());
        let [foot, head] = nav.flights[0].map(|node| nav.ways.nodes_3d()[usize::from(node)]);
        assert!(foot.y.abs() < 1e-3 && (foot.z - 0.3).abs() < 1e-3, "{foot}");
        assert!(
            (head.y - 2.9).abs() < 1e-3 && (head.z - 3.9).abs() < 1e-3,
            "{head}"
        );
        let (hall, loft) = (nav.room_nodes["hall"], nav.room_nodes["loft"]);
        let hub = nav.ways.nodes_3d()[usize::from(hall)];
        assert!(
            !(1.2..3.3).contains(&hub.x) || !(1.2..3.8).contains(&hub.z),
            "the hall's hub stands clear of the table: {hub}"
        );
        let up = nav.ways.walk(
            End::by_3d(hub, hall),
            End::by_3d(nav.ways.nodes_3d()[usize::from(loft)], loft),
            0.3,
        );
        assert!((up.height_at(up.length()) - 2.9).abs() < 1e-3);
        assert!(
            up.points().iter().any(|p| p.distance(head.xz()) < 0.05),
            "up by the flight: {:?}",
            up.points()
        );
    }

    #[test]
    fn a_corridor_is_walked_down_its_middle_and_straight_past_a_crate() {
        // A corridor 8 m long and 2 m across, a crate against its south wall halfway, and a
        // spot at each end.
        let corridor = || {
            RoomNavBuilder::new(&[Room::new("corridor", [8.0, 2.6, 2.0])], &[])
                .solid(cube([3.6, 0.0, 0.0], [4.4, 0.8, 0.65]))
                .point(Vec3::new(0.6, 0.0, 1.0))
                .point(Vec3::new(7.4, 0.0, 1.0))
        };
        let nav = corridor().lane(0.35).build().expect("ways");
        let hub = nav.ways.nodes_3d()[usize::from(nav.room_nodes["corridor"])];
        assert!(
            (hub.z - 1.0).abs() < 0.1 && (hub.x - 4.0).abs() < 0.2,
            "{hub}"
        );
        let ends: Vec<u16> = nav
            .points
            .iter()
            .map(|node| node.expect("reached"))
            .collect();
        let walk = nav.ways.walk(
            End::by_3d(Vec3::new(0.6, 0.0, 1.0), ends[0]),
            End::by_3d(Vec3::new(7.4, 0.0, 1.0), ends[1]),
            0.35,
        );
        // Keeping right past the crate would put a shoulder on it: the way past it is
        // walked down the middle.
        assert!(nav.ways.is_narrow(nav.room_nodes["corridor"]));
        for p in walk.points() {
            assert!(
                p.y > 0.65 + Walker::PERSON.half_width || !(3.4..4.6).contains(&p.x),
                "{p}"
            );
        }
        // With nobody keeping right, nothing need be gone straight over.
        let free = corridor().lane(0.0).build().expect("ways");
        assert!(!free.ways.is_narrow(free.room_nodes["corridor"]));
    }

    #[test]
    fn a_way_round_a_corner_does_not_cut_it() {
        // An L-shaped room with its doorway at the top of its arm and its hub in its foot:
        // the way goes round the inner corner at (2, 2).
        let ell = Room::new("ell", [6.0, 2.6, 6.0]).with_outline([
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [0.0, 6.0],
        ]);
        let door = NavPortal {
            id: "door".to_owned(),
            corners: [
                Vec3::new(0.5, 0.0, 6.0),
                Vec3::new(1.4, 0.0, 6.0),
                Vec3::new(1.4, 2.1, 6.0),
                Vec3::new(0.5, 2.1, 6.0),
            ],
            normal: Vec3::Z,
            storey: None,
        };
        let nav = RoomNavBuilder::new(&[ell], &[door])
            // The walls of the inner corner.
            .solid(cube([2.0, 0.0, 2.0], [6.0, 2.6, 2.2]))
            .solid(cube([2.0, 0.0, 2.0], [2.2, 2.6, 6.0]))
            .build()
            .expect("ways");
        for [a, b] in nav.ways.ways() {
            let (pa, pb) = (
                nav.ways.nodes_3d()[usize::from(a)].xz(),
                nav.ways.nodes_3d()[usize::from(b)].xz(),
            );
            for block in [
                [Vec2::new(2.0, 2.0), Vec2::new(6.0, 2.2)],
                [Vec2::new(2.0, 2.0), Vec2::new(2.2, 6.0)],
            ] {
                let outline = convex_outline(vec![
                    block[0],
                    Vec2::new(block[1].x, block[0].y),
                    block[1],
                    Vec2::new(block[0].x, block[1].y),
                ]);
                assert!(
                    segment_to_outline(pa, pb, &outline) >= Walker::PERSON.half_width - 1e-4,
                    "the way {pa}-{pb} cuts the corner"
                );
            }
        }
        let room = nav.room_nodes["ell"];
        let hub = nav.ways.nodes_3d()[usize::from(room)];
        assert!(hub.z < 2.0, "the hub is in the L's foot: {hub}");
        assert!(nav.ways.nodes_joined(nav.portal_nodes[0].1, room));
        assert!(
            nav.ways.ways().len() >= 4,
            "door, step in, a bend and the hub: {:?}",
            nav.ways.ways()
        );
    }
}
