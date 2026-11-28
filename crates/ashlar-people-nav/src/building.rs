//! Automatic 3D navigation graph derivation from `ashlar` building [`Room`]s and portals.
//!
//! Eliminates hand-authored waypoint tables for interiors: every walkable room receives a
//! central hub node, every walkable doorway portal receives a narrow threshold node plus
//! approach nodes on each side, room perimeter walls (excluding portal openings) become
//! LOS obstacles, and multi-storey stairs connect floors cleanly.

use std::collections::BTreeMap;

use ashlar::{CookedBuilding, CookedPortal, Portal, Room};
use glam::{DQuat, DVec3, Vec2, Vec3};

use crate::{Ways, WaysError};

/// Minimum portal height (metres) to be considered a walkable doorway rather than a window
/// or hatch.
const MIN_DOOR_HEIGHT: f32 = 1.5;
/// Minimum portal width (metres) to be considered walkable.
const MIN_DOOR_WIDTH: f32 = 0.5;
/// Maximum vertical gap between portal sill and room floor (metres) for a walkable doorway.
const MAX_SILL_ABOVE_FLOOR: f32 = 0.55;
/// Distance from a portal centre to its approach nodes along the portal normal (metres).
const PORTAL_APPROACH: f32 = 0.55;

/// A doorway/opening portal in building-local or world space.
#[derive(Clone, Debug, PartialEq)]
pub struct NavPortal {
    /// Portal identifier.
    pub id: String,
    /// Four corners of the opening rectangle.
    pub corners: [Vec3; 4],
    /// Unit normal of the opening plane.
    pub normal: Vec3,
    /// Optional storey index.
    pub storey: Option<i32>,
}

impl NavPortal {
    /// Converts an [`ashlar::CookedPortal`] in building space to a [`NavPortal`].
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "building coordinates fit f32 metres"
    )]
    pub fn from_cooked(portal: &CookedPortal) -> Self {
        Self {
            id: portal.id.clone(),
            corners: portal
                .corners
                .map(|[x, y, z]| Vec3::new(x as f32, y as f32, z as f32)),
            normal: Vec3::new(
                portal.normal[0] as f32,
                portal.normal[1] as f32,
                portal.normal[2] as f32,
            )
            .normalize_or(Vec3::Z),
            storey: portal.storey,
        }
    }

    /// Converts an [`ashlar::Portal`] to a [`NavPortal`].
    #[must_use]
    pub fn from_meshed(portal: &Portal) -> Self {
        Self {
            id: portal.id.clone(),
            corners: portal.corners.map(DVec3::as_vec3),
            normal: portal.normal.as_vec3().normalize_or(Vec3::Z),
            storey: portal.storey,
        }
    }

    /// Bottom centre of the portal, plus width and height.
    fn metrics(&self) -> (Vec3, f32, f32) {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut sum_xz = Vec2::ZERO;
        for c in self.corners {
            min_y = min_y.min(c.y);
            max_y = max_y.max(c.y);
            sum_xz += Vec2::new(c.x, c.z);
        }
        let center_xz = sum_xz * 0.25;
        let height = (max_y - min_y).max(0.0);
        // Horizontal span across corners perpendicular to Y.
        let mut width = 0.0_f32;
        for i in 0..4 {
            for j in (i + 1)..4 {
                let a = Vec2::new(self.corners[i].x, self.corners[i].z);
                let b = Vec2::new(self.corners[j].x, self.corners[j].z);
                width = width.max(a.distance(b));
            }
        }
        (Vec3::new(center_xz.x, min_y, center_xz.y), width, height)
    }
}

/// An explicit vertical stair/ramp/lift link connecting two rooms (often on different
/// storeys) via intermediate 3D waypoints.
#[derive(Clone, Debug, PartialEq)]
pub struct StairLink {
    /// Starting room id.
    pub from_room: String,
    /// Destination room id.
    pub to_room: String,
    /// Ordered 3D intermediate waypoints (landings, stair run ends), marked narrow.
    pub waypoints: Vec<Vec3>,
}

/// Navigation graph automatically derived from a building's rooms, portals, and stairs.
#[derive(Clone, Debug)]
pub struct BuildingNav {
    /// The derived 3D [`Ways`] graph (ready to pass to `Life::with_navigator`).
    pub ways: Ways,
    /// Central hub node index for each room, by [`Room::id`].
    pub room_nodes: BTreeMap<String, u16>,
    /// Doorway narrow node indices, paired with portal ids.
    pub portal_nodes: Vec<(String, u16)>,
    /// Exterior entry nodes attached to exterior-facing doorways.
    pub exterior_nodes: Vec<u16>,
}

impl BuildingNav {
    /// Derives a 3D navigation graph directly from an [`ashlar::CookedBuilding`] placed at
    /// `world_offset` with Y-axis rotation `world_yaw` (radians).
    ///
    /// # Errors
    ///
    /// Returns [`WaysError`] if the derived graph exceeds `u16::MAX` nodes.
    pub fn from_cooked_building(
        building: &CookedBuilding,
        world_offset: Vec3,
        world_yaw: f32,
    ) -> Result<Self, WaysError> {
        let portals: Vec<NavPortal> = building
            .portals
            .iter()
            .map(NavPortal::from_cooked)
            .collect();
        RoomNavBuilder::new(&building.rooms, &portals)
            .world_transform(world_offset, world_yaw)
            .build()
    }
}

/// Builder for deriving a [`BuildingNav`] from `ashlar` [`Room`]s, [`NavPortal`]s, and
/// optional [`StairLink`]s or exterior waypoints.
pub struct RoomNavBuilder<'a> {
    rooms: &'a [Room],
    portals: &'a [NavPortal],
    stairs: Vec<StairLink>,
    world_offset: Vec3,
    world_yaw: f32,
    approach_distance: f32,
}

impl<'a> RoomNavBuilder<'a> {
    /// Starts a navigation builder over `rooms` and `portals`.
    #[must_use]
    pub fn new(rooms: &'a [Room], portals: &'a [NavPortal]) -> Self {
        Self {
            rooms,
            portals,
            stairs: Vec::new(),
            world_offset: Vec3::ZERO,
            world_yaw: 0.0,
            approach_distance: PORTAL_APPROACH,
        }
    }

    /// Places the building in world space by `offset` and Y-axis rotation `yaw` (radians).
    #[must_use]
    pub const fn world_transform(mut self, offset: Vec3, yaw: f32) -> Self {
        self.world_offset = offset;
        self.world_yaw = yaw;
        self
    }

    /// Overrides the approach offset either side of a doorway portal (default `0.55` m).
    #[must_use]
    pub const fn approach_distance(mut self, metres: f32) -> Self {
        self.approach_distance = metres;
        self
    }

    /// Adds an explicit stair or lift link between two rooms.
    #[must_use]
    pub fn stair(mut self, link: StairLink) -> Self {
        self.stairs.push(link);
        self
    }

    /// Builds the 3D [`BuildingNav`].
    ///
    /// # Errors
    ///
    /// Returns [`WaysError`] if the generated graph has more than `u16::MAX` nodes.
    #[allow(
        clippy::too_many_lines,
        reason = "single pass deriving room hubs, doorway nodes, wall obstacles and stair links"
    )]
    pub fn build(self) -> Result<BuildingNav, WaysError> {
        struct WorldRoom {
            poly: Vec<Vec2>,
            floor_y: f32,
            ceiling_y: f32,
            storey: Option<i32>,
            hub: u16,
            portal_entries: Vec<u16>,
        }

        let world_rot = DQuat::from_rotation_y(f64::from(self.world_yaw));
        let world_off = self.world_offset.as_dvec3();
        let to_world = |local: DVec3| -> Vec3 { (world_off + world_rot * local).as_vec3() };
        let rot_dir = |local: Vec3| -> Vec3 { (world_rot * local.as_dvec3()).as_vec3() };

        let mut nodes: Vec<[f32; 3]> = Vec::new();
        let mut storeys: Vec<Option<i32>> = Vec::new();
        let mut edges: Vec<[u16; 2]> = Vec::new();
        let mut narrows: Vec<u16> = Vec::new();
        let mut room_nodes: BTreeMap<String, u16> = BTreeMap::new();
        let mut portal_nodes: Vec<(String, u16)> = Vec::new();
        let mut exterior_nodes: Vec<u16> = Vec::new();

        // Precompute world-space 2D polygons, floor heights, and storeys for every room.

        let mut push_node = |pos: Vec3, storey: Option<i32>, is_narrow: bool| -> u16 {
            #[allow(clippy::cast_possible_truncation, reason = "checked by Ways::new_3d")]
            let id = nodes.len() as u16;
            nodes.push(pos.to_array());
            storeys.push(storey);
            if is_narrow {
                narrows.push(id);
            }
            id
        };

        let mut world_rooms: Vec<WorldRoom> = Vec::with_capacity(self.rooms.len());
        for room in self.rooms {
            let local_outline: Vec<[f64; 2]> = if room.outline.len() >= 3 {
                room.outline.clone()
            } else {
                vec![
                    [0.0, 0.0],
                    [room.size[0], 0.0],
                    [room.size[0], room.size[2]],
                    [0.0, room.size[2]],
                ]
            };
            let poly: Vec<Vec2> = local_outline
                .iter()
                .map(|&[lx, lz]| {
                    let bldg = room.pose.translation + room.pose.rotation * DVec3::new(lx, 0.0, lz);
                    let w = to_world(bldg);
                    Vec2::new(w.x, w.z)
                })
                .collect();
            let floor_y = to_world(room.pose.translation).y;
            #[allow(
                clippy::cast_possible_truncation,
                reason = "room height fits f32 metres"
            )]
            let ceiling_y = floor_y + room.size[1] as f32;
            let centre_xz = interior_point(&poly);
            let storey = infer_storey(room.group.as_deref(), floor_y);
            let hub = push_node(Vec3::new(centre_xz.x, floor_y, centre_xz.y), storey, false);
            room_nodes.insert(room.id.clone(), hub);
            world_rooms.push(WorldRoom {
                poly,
                floor_y,
                ceiling_y,
                storey,
                hub,
                portal_entries: Vec::new(),
            });
        }

        // Collect walkable portal doorways in world space and link adjacent rooms.
        let mut door_openings: Vec<(Vec2, f32, Option<i32>)> = Vec::new();
        for portal in self.portals {
            let (local_base, width, height) = portal.metrics();
            if height < MIN_DOOR_HEIGHT || width < MIN_DOOR_WIDTH {
                continue;
            }
            let base = to_world(local_base.as_dvec3());
            let normal_3d = rot_dir(portal.normal);
            let normal_xz = Vec2::new(normal_3d.x, normal_3d.z).normalize_or(Vec2::Y);
            let base_xz = Vec2::new(base.x, base.z);
            let side_a = base_xz + normal_xz * self.approach_distance;
            let side_b = base_xz - normal_xz * self.approach_distance;

            let find_room = |pt: Vec2| -> Option<usize> {
                world_rooms.iter().position(|r| {
                    base.y >= r.floor_y - 0.35
                        && base.y <= r.floor_y + MAX_SILL_ABOVE_FLOOR
                        && base.y < r.ceiling_y
                        && point_in_polygon(pt, &r.poly)
                })
            };
            let room_a = find_room(side_a);
            let room_b = find_room(side_b);
            if room_a.is_none() && room_b.is_none() {
                continue;
            }
            let storey = portal
                .storey
                .or_else(|| room_a.and_then(|i| world_rooms[i].storey))
                .or_else(|| room_b.and_then(|i| world_rooms[i].storey));
            let floor_y = room_a
                .map(|i| world_rooms[i].floor_y)
                .or_else(|| room_b.map(|i| world_rooms[i].floor_y))
                .unwrap_or(base.y);

            let door_node = push_node(Vec3::new(base.x, floor_y, base.z), storey, true);
            portal_nodes.push((portal.id.clone(), door_node));
            door_openings.push((base_xz, width * 0.5 + 0.15, storey));

            for (side_pt, room_idx) in [(side_a, room_a), (side_b, room_b)] {
                let approach_y = room_idx.map_or(floor_y, |i| world_rooms[i].floor_y);
                let approach =
                    push_node(Vec3::new(side_pt.x, approach_y, side_pt.y), storey, false);
                edges.push([door_node, approach]);
                if let Some(ri) = room_idx {
                    let hub = world_rooms[ri].hub;
                    edges.push([approach, hub]);
                    // Also connect directly to any other doorway inside the same convex-ish
                    // room if clear, avoiding unnecessary detours through the centre.
                    for &prev_entry in &world_rooms[ri].portal_entries {
                        edges.push([approach, prev_entry]);
                    }
                    world_rooms[ri].portal_entries.push(approach);
                } else {
                    exterior_nodes.push(approach);
                }
            }
        }

        // Link explicit stairs / vertical transitions between rooms.
        for stair in &self.stairs {
            let (Some(&from_hub), Some(&to_hub)) = (
                room_nodes.get(&stair.from_room),
                room_nodes.get(&stair.to_room),
            ) else {
                continue;
            };
            let mut prev = from_hub;
            for &wp in &stair.waypoints {
                let w = to_world(wp.as_dvec3());
                let node = push_node(w, None, true);
                edges.push([prev, node]);
                prev = node;
            }
            edges.push([prev, to_hub]);
        }

        // Convert room perimeter walls (skipping segments punched by walkable doors) into
        // LOS obstacle segments so off-graph rejoin never shortcuts through a solid wall.
        let mut obstacles: Vec<(Vec2, Vec2, Option<i32>)> = Vec::new();
        for room in &world_rooms {
            let len = room.poly.len();
            for i in 0..len {
                let a = room.poly[i];
                let b = room.poly[(i + 1) % len];
                let clipped = clip_wall_by_openings(a, b, &door_openings, room.storey);
                for (s0, s1) in clipped {
                    obstacles.push((s0, s1, room.storey));
                }
            }
        }

        let ways = Ways::new_3d(&nodes, &storeys, &edges, &narrows)?.with_obstacles(obstacles);
        Ok(BuildingNav {
            ways,
            room_nodes,
            portal_nodes,
            exterior_nodes,
        })
    }
}

/// Best-effort storey extraction from a room's group name (e.g. `"deck-1"`, `"floor_2"`,
/// `"storey0"`), or `None` when ambiguous.
fn infer_storey(group: Option<&str>, _floor_y: f32) -> Option<i32> {
    let group = group?;
    let digits: String = group
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    digits.parse::<i32>().ok()
}

/// Computes an interior point for a 2D polygon: the vertex centroid if it lies inside
/// (always true for convex rooms), otherwise the midpoint of the longest interior chord.
fn interior_point(poly: &[Vec2]) -> Vec2 {
    if poly.is_empty() {
        return Vec2::ZERO;
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "room outlines have few vertices"
    )]
    let centroid = poly.iter().copied().sum::<Vec2>() / poly.len() as f32;
    if point_in_polygon(centroid, poly) {
        return centroid;
    }
    // Non-convex (e.g. L-shaped) room: test diagonal midpoints between non-adjacent vertices.
    let mut best = centroid;
    let mut best_dist = -1.0_f32;
    for i in 0..poly.len() {
        for j in (i + 2)..poly.len() {
            let mid = (poly[i] + poly[j]) * 0.5;
            if point_in_polygon(mid, poly) {
                let d = min_edge_distance(mid, poly);
                if d > best_dist {
                    best_dist = d;
                    best = mid;
                }
            }
        }
    }
    best
}

fn min_edge_distance(p: Vec2, poly: &[Vec2]) -> f32 {
    let mut best = f32::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let ab = b - a;
        let len_sq = ab.length_squared();
        let t = if len_sq > 1e-6 {
            ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        best = best.min(p.distance(a + ab * t));
    }
    best
}

/// Even-odd ray-casting point-in-polygon test in 2D.
fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let crosses = (pi.y > p.y) != (pj.y > p.y);
        if crosses {
            let x_hit = (pj.x - pi.x) * (p.y - pi.y) / (pj.y - pi.y) + pi.x;
            if p.x < x_hit {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Splits wall segment `a -> b` around any nearby doorway openings so doorways stay open
/// for LOS checks while solid wall spans remain obstacles.
fn clip_wall_by_openings(
    a: Vec2,
    b: Vec2,
    openings: &[(Vec2, f32, Option<i32>)],
    storey: Option<i32>,
) -> Vec<(Vec2, Vec2)> {
    let ab = b - a;
    let len = ab.length();
    if len < 0.05 {
        return Vec::new();
    }
    let dir = ab / len;
    let mut gaps: Vec<(f32, f32)> = Vec::new();
    for &(center, half_w, op_storey) in openings {
        if let (Some(s), Some(os)) = (storey, op_storey)
            && s != os
        {
            continue;
        }
        let rel = center - a;
        let proj = rel.dot(dir);
        let perp = rel.perp_dot(dir).abs();
        if perp < 0.55 && proj + half_w > 0.0 && proj - half_w < len {
            gaps.push(((proj - half_w).max(0.0), (proj + half_w).min(len)));
        }
    }
    if gaps.is_empty() {
        return vec![(a, b)];
    }
    gaps.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out = Vec::new();
    let mut cursor = 0.0_f32;
    for (g0, g1) in gaps {
        if g0 > cursor + 0.05 {
            out.push((a + dir * cursor, a + dir * g0));
        }
        cursor = cursor.max(g1);
    }
    if len > cursor + 0.05 {
        out.push((a + dir * cursor, b));
    }
    out
}

#[cfg(test)]
mod tests {
    use ashlar::Pose;

    use super::*;
    use crate::{End, Navigator};

    #[test]
    fn derives_connected_two_room_and_multi_storey_nav_from_ashlar_rooms() {
        let hall = Room::new("hall", [6.0, 3.0, 4.0]).placed(Pose::at([0.0, 0.0, 0.0]));
        let kitchen = Room::new("kitchen", [4.0, 3.0, 4.0]).placed(Pose::at([6.0, 0.0, 0.0]));
        let loft = Room::new("loft", [6.0, 3.0, 4.0])
            .placed(Pose::at([0.0, 3.2, 0.0]))
            .group("floor-1");

        // Walkable doorway between hall and kitchen at x=6, z=2.
        let door = NavPortal {
            id: "hall_kitchen".to_owned(),
            corners: [
                Vec3::new(6.0, 0.0, 1.5),
                Vec3::new(6.0, 0.0, 2.5),
                Vec3::new(6.0, 2.1, 2.5),
                Vec3::new(6.0, 2.1, 1.5),
            ],
            normal: Vec3::X,
            storey: None,
        };
        // High window (sill at y=1.1m) must be ignored as non-walkable.
        let window = NavPortal {
            id: "front_window".to_owned(),
            corners: [
                Vec3::new(2.0, 1.1, 0.0),
                Vec3::new(3.2, 1.1, 0.0),
                Vec3::new(3.2, 2.1, 0.0),
                Vec3::new(2.0, 2.1, 0.0),
            ],
            normal: Vec3::NEG_Z,
            storey: None,
        };

        let nav = RoomNavBuilder::new(&[hall, kitchen, loft], &[door, window])
            .stair(StairLink {
                from_room: "hall".to_owned(),
                to_room: "loft".to_owned(),
                waypoints: vec![Vec3::new(1.0, 0.0, 1.0), Vec3::new(1.0, 3.2, 3.0)],
            })
            .build()
            .expect("building nav");

        assert_eq!(nav.portal_nodes.len(), 1, "window must be excluded");
        let hall_n = nav.room_nodes["hall"];
        let kitchen_n = nav.room_nodes["kitchen"];
        let loft_n = nav.room_nodes["loft"];
        assert!(nav.ways.nodes_joined(hall_n, kitchen_n));
        assert!(nav.ways.nodes_joined(kitchen_n, loft_n));

        // Walk from hall into kitchen must pass through the narrow doorway node at x=6, z=2.
        let walk = nav.ways.walk(
            End::by_3d(Vec3::new(2.0, 0.0, 2.0), hall_n),
            End::by_3d(Vec3::new(8.0, 0.0, 2.0), kitchen_n),
            0.4,
        );
        assert!(
            walk.points()
                .iter()
                .any(|p| p.distance(Vec2::new(6.0, 2.0)) < 0.05),
            "walk must go straight through doorway narrow: {:?}",
            walk.points()
        );

        // Walk to upper floor climbs y=0 -> y=3.2 smoothly.
        let climb = nav.ways.walk(
            End::by_3d(Vec3::new(8.0, 0.0, 2.0), kitchen_n),
            End::by_3d(Vec3::new(3.0, 3.2, 2.0), loft_n),
            0.2,
        );
        assert!((climb.height_at(0.0) - 0.0).abs() < 1e-3);
        assert!((climb.height_at(climb.length()) - 3.2).abs() < 1e-3);
    }
}
