//! Recursive screen-space portal culling for multi-room [`AshlarBuilding`]s.
//!
//! Each spawned building carries declared [`Room`](ashlar::Room) volumes and
//! placed [`Portal`](ashlar::Portal) quads on [`AshlarSpaces`],
//! while every room-interior [`AshlarPiece`] carries
//! `zone: ZoneId::Room(room_id)`.
//!
//! Each frame in [`PostUpdate`] (after transform propagation),
//! [`PortalCullingPlugin`] classifies active 3D cameras against each building's
//! rooms and recursively clips portal quads in homogeneous clip / NDC space
//! (`[-1, 1]^2`). Any [`ZoneId::Room`] not reachable
//! through a non-empty chained screen-space portal rectangle is set to
//! [`Visibility::Hidden`], saving indoor and exterior draw calls without binary
//! space partitions or baked PVS tables.

use std::collections::{HashMap, HashSet};

use ashlar::ZoneId;
use bevy::{
    camera::Camera3d,
    math::{Mat4, Vec2, Vec3, Vec4},
    prelude::*,
};

use crate::baked::{AshlarBuilding, AshlarPiece, AshlarSpaces, AshlarSpawned};

/// Maximum portal recursion hops (for example `Exterior -> foyer -> hall -> kitchen`).
const MAX_PORTAL_DEPTH: u32 = 5;

/// Near-plane clip `w` epsilon in homogeneous clip space so portals straddling
/// the camera lens clip cleanly without flipping NDC signs.
const NEAR_W_EPS: f32 = 0.05;

/// Room bounding-box expansion (metres) when testing whether a camera stands
/// inside a room or inside a doorway threshold.
const CAMERA_ROOM_MARGIN: f32 = 0.28;

/// Room bounding-box expansion (metres) when matching placed wall portals
/// (doors and windows) to the rooms on either side of the wall.
const PORTAL_WALL_MARGIN: f32 = 0.42;

/// Opt-out marker disabling portal culling on either a [`Camera3d`] entity (for
/// example top-down cutaway views) or a specific [`AshlarBuilding`] root entity.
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
        // Bevy uses reverse-Z (`ndc_z` in `[0, 1]` for perspective, `[-1, 1]` on WebGL2).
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

#[derive(Clone, Debug)]
struct LocalRoom {
    id: String,
    inv_pose_rot: Quat,
    pose_trans: Vec3,
    size: Vec3,
    world_min: Vec3,
    world_max: Vec3,
}

impl LocalRoom {
    fn from_room(room: &ashlar::Room) -> Self {
        let pose_trans = room.pose.translation.as_vec3();
        let rot = room.pose.rotation.as_quat();
        let size = bevy::math::DVec3::from_array(room.size).as_vec3();
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(size.x, 0.0, 0.0),
            Vec3::new(0.0, size.y, 0.0),
            Vec3::new(size.x, size.y, 0.0),
            Vec3::new(0.0, 0.0, size.z),
            Vec3::new(size.x, 0.0, size.z),
            Vec3::new(0.0, size.y, size.z),
            size,
        ];
        let mut world_min = Vec3::splat(f32::INFINITY);
        let mut world_max = Vec3::splat(f32::NEG_INFINITY);
        for c in corners {
            let p = pose_trans + rot * c;
            world_min = world_min.min(p);
            world_max = world_max.max(p);
        }
        Self {
            id: room.id.clone(),
            inv_pose_rot: rot.inverse(),
            pose_trans,
            size,
            world_min,
            world_max,
        }
    }

    fn contains(&self, p_building: Vec3, margin: f32) -> bool {
        let local = self.inv_pose_rot * (p_building - self.pose_trans);
        local.x >= -margin
            && local.y >= -margin
            && local.z >= -margin
            && local.x <= self.size.x + margin
            && local.y <= self.size.y + margin
            && local.z <= self.size.z + margin
    }
}

#[derive(Clone, Debug)]
struct PortalEdge {
    target: ZoneId,
    corners: [Vec3; 4],
    /// Unit vector pointing from portal centre toward `target` so cameras on
    /// the wrong side of the portal plane (e.g. viewing the windowless back of
    /// a house whose front windows face away) are half-space culled.
    into_target: Option<Vec3>,
}

/// Evaluate visible room IDs of `spaces` for one camera (`cam_local` in
/// building-local metres and `clip_from_local` = `clip_from_world * world_from_local`).
///
/// Pure function so portal visibility can be tested deterministically without
/// a GPU window.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "builds room-portal adjacency, links multi-storey stairwells and runs recursive scissor clipping"
)]
pub fn visible_rooms_for_view(
    spaces: &AshlarSpaces,
    cam_local: Vec3,
    clip_from_local: &Mat4,
) -> HashSet<String> {
    if spaces.rooms.is_empty() {
        return HashSet::new();
    }
    // If the building declared rooms without any portals at all (e.g. a
    // cutaway-only architectural diagram), keep every room visible.
    if spaces.portals.is_empty() {
        return spaces.rooms.iter().map(|r| r.id.clone()).collect();
    }

    let rooms: Vec<LocalRoom> = spaces.rooms.iter().map(LocalRoom::from_room).collect();
    let mut adj: HashMap<ZoneId, Vec<PortalEdge>> = HashMap::new();
    let mut rooms_with_portals: HashSet<String> = HashSet::new();

    for portal in &spaces.portals {
        let corners = portal.corners.map(bevy::math::DVec3::as_vec3);
        let center = (corners[0] + corners[1] + corners[2] + corners[3]) * 0.25;
        let touching: Vec<usize> = rooms
            .iter()
            .enumerate()
            .filter(|(_, r)| r.contains(center, PORTAL_WALL_MARGIN))
            .map(|(idx, _)| idx)
            .collect();

        if touching.len() >= 2 {
            for i in 0..touching.len() {
                rooms_with_portals.insert(rooms[touching[i]].id.clone());
                for j in (i + 1)..touching.len() {
                    let ca = (rooms[touching[i]].world_min + rooms[touching[i]].world_max) * 0.5;
                    let cb = (rooms[touching[j]].world_min + rooms[touching[j]].world_max) * 0.5;
                    let a = ZoneId::Room(rooms[touching[i]].id.clone());
                    let b = ZoneId::Room(rooms[touching[j]].id.clone());
                    adj.entry(a.clone()).or_default().push(PortalEdge {
                        target: b.clone(),
                        corners,
                        into_target: (cb - center).try_normalize(),
                    });
                    adj.entry(b).or_default().push(PortalEdge {
                        target: a,
                        corners,
                        into_target: (ca - center).try_normalize(),
                    });
                }
            }
        } else if touching.len() == 1 {
            let r = &rooms[touching[0]];
            let r_center = (r.world_min + r.world_max) * 0.5;
            let into_room = (r_center - center).try_normalize();
            rooms_with_portals.insert(r.id.clone());
            let r_zone = ZoneId::Room(r.id.clone());
            adj.entry(ZoneId::Exterior).or_default().push(PortalEdge {
                target: r_zone.clone(),
                corners,
                into_target: into_room,
            });
            adj.entry(r_zone).or_default().push(PortalEdge {
                target: ZoneId::Exterior,
                corners,
                into_target: into_room.map(|v| -v),
            });
        }
    }

    // Also link rooms on adjacent storeys whose footprints overlap across a
    // thin floor slab (`<= 0.40 m` vertical separation, e.g. open stairwells
    // and double-height mezzanines) via their horizontal overlap quad.
    for i in 0..rooms.len() {
        for j in (i + 1)..rooms.len() {
            let a = &rooms[i];
            let b = &rooms[j];
            let x0 = a.world_min.x.max(b.world_min.x);
            let x1 = a.world_max.x.min(b.world_max.x);
            let z0 = a.world_min.z.max(b.world_min.z);
            let z1 = a.world_max.z.min(b.world_max.z);
            if x1 - x0 <= 0.35 || z1 - z0 <= 0.35 {
                continue;
            }
            let gap_ab = (b.world_min.y - a.world_max.y).abs();
            let gap_ba = (a.world_min.y - b.world_max.y).abs();
            let slab_y = if gap_ab <= 0.40 {
                Some(f32::midpoint(a.world_max.y, b.world_min.y))
            } else if gap_ba <= 0.40 {
                Some(f32::midpoint(b.world_max.y, a.world_min.y))
            } else {
                None
            };
            if let Some(y) = slab_y {
                let corners = [
                    Vec3::new(x0, y, z0),
                    Vec3::new(x1, y, z0),
                    Vec3::new(x1, y, z1),
                    Vec3::new(x0, y, z1),
                ];
                let center = Vec3::new(f32::midpoint(x0, x1), y, f32::midpoint(z0, z1));
                let ca = (a.world_min + a.world_max) * 0.5;
                let cb = (b.world_min + b.world_max) * 0.5;
                let za = ZoneId::Room(a.id.clone());
                let zb = ZoneId::Room(b.id.clone());
                adj.entry(za.clone()).or_default().push(PortalEdge {
                    target: zb.clone(),
                    corners,
                    into_target: (cb - center).try_normalize(),
                });
                adj.entry(zb).or_default().push(PortalEdge {
                    target: za,
                    corners,
                    into_target: (ca - center).try_normalize(),
                });
            }
        }
    }

    let mut visible_rooms = HashSet::new();
    // Keep any room that has zero portals at all unconditionally visible so
    // non-portalized cutaway rooms never disappear unexpectedly.
    for r in &rooms {
        if !rooms_with_portals.contains(&r.id) {
            visible_rooms.insert(r.id.clone());
        }
    }

    let containing: Vec<ZoneId> = rooms
        .iter()
        .filter(|r| r.contains(cam_local, CAMERA_ROOM_MARGIN))
        .map(|r| ZoneId::Room(r.id.clone()))
        .collect();

    let mut best_area_visited: HashMap<ZoneId, f32> = HashMap::new();
    let start_zones: Vec<ZoneId> = if containing.is_empty() {
        vec![ZoneId::Exterior]
    } else {
        containing
    };

    for start in start_zones {
        traverse_zone(
            &start,
            ScreenRect::FULL,
            0,
            cam_local,
            &adj,
            clip_from_local,
            &mut visible_rooms,
            &mut best_area_visited,
        );
    }

    visible_rooms
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal recursive portal traversal state"
)]
fn traverse_zone(
    zone: &ZoneId,
    rect: ScreenRect,
    depth: u32,
    cam_local: Vec3,
    adj: &HashMap<ZoneId, Vec<PortalEdge>>,
    clip_from_local: &Mat4,
    visible_rooms: &mut HashSet<String>,
    best_area_visited: &mut HashMap<ZoneId, f32>,
) {
    let area = rect.area();
    if best_area_visited
        .get(zone)
        .is_some_and(|&prev| prev >= area - 1e-4)
    {
        return;
    }
    best_area_visited.insert(zone.clone(), area);

    if let ZoneId::Room(id) = zone {
        visible_rooms.insert(id.clone());
    }
    if depth >= MAX_PORTAL_DEPTH {
        return;
    }
    let Some(edges) = adj.get(zone) else {
        return;
    };
    for edge in edges {
        if let Some(into_target) = edge.into_target {
            let p_center =
                (edge.corners[0] + edge.corners[1] + edge.corners[2] + edge.corners[3]) * 0.25;
            if (cam_local - p_center).dot(into_target) > 0.25 {
                continue;
            }
        }
        if let Some(next_rect) = project_portal_quad(edge.corners, clip_from_local, rect) {
            traverse_zone(
                &edge.target,
                next_rect,
                depth + 1,
                cam_local,
                adj,
                clip_from_local,
                visible_rooms,
                best_area_visited,
            );
        }
    }
}

/// System updating [`Visibility`] on `ZoneId::Room(...)` [`AshlarPiece`]
/// children from active [`Camera3d`] frustums and portal chains.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn cull_building_portals(
    cameras: Query<(&GlobalTransform, &Camera, Has<NoPortalCulling>), With<Camera3d>>,
    buildings: Query<
        (
            &GlobalTransform,
            &AshlarSpaces,
            &Children,
            Has<NoPortalCulling>,
        ),
        (With<AshlarBuilding>, With<AshlarSpawned>),
    >,
    mut pieces: Query<(&AshlarPiece, &mut Visibility)>,
) {
    // Collect active culling cameras; if any active 3D camera opts out via
    // `NoPortalCulling`, all rooms stay `Visibility::Inherited`.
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
        let world_from_view = cam_tf.to_matrix();
        let view_from_world = world_from_view.inverse();
        let clip_from_world = cam.clip_from_view() * view_from_world;
        active_cams.push((cam_tf.translation(), clip_from_world));
    }
    if active_cams.is_empty() && !any_uncullable_cam {
        return;
    }

    for (b_tf, spaces, children, building_opt_out) in &buildings {
        if spaces.rooms.is_empty() || spaces.portals.is_empty() {
            continue;
        }
        if any_uncullable_cam || building_opt_out {
            for child in children.iter() {
                if let Ok((piece, mut vis)) = pieces.get_mut(child)
                    && matches!(piece.zone, ZoneId::Room(_))
                    && *vis != Visibility::Inherited
                {
                    *vis = Visibility::Inherited;
                }
            }
            continue;
        }

        let world_from_local = b_tf.to_matrix();
        let local_from_world = world_from_local.inverse();

        // Union visible rooms across all active 3D cameras (e.g. main camera + minimap).
        let mut visible: HashSet<String> = HashSet::new();
        for (cam_world, clip_from_world) in &active_cams {
            let cam_local = local_from_world.transform_point3(*cam_world);
            let clip_from_local = *clip_from_world * world_from_local;
            visible.extend(visible_rooms_for_view(spaces, cam_local, &clip_from_local));
        }

        for child in children.iter() {
            if let Ok((piece, mut vis)) = pieces.get_mut(child)
                && let ZoneId::Room(room_id) = &piece.zone
            {
                let wanted = if visible.contains(room_id) {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                if *vis != wanted {
                    *vis = wanted;
                }
            }
        }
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
                cull_building_portals
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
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

    fn perspective_clip(eye: Vec3, target: Vec3) -> Mat4 {
        let proj =
            Mat4::perspective_infinite_reverse_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1);
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        proj * view
    }

    #[test]
    fn indoor_camera_sees_chained_aligned_doors_and_culls_hidden_side_rooms() {
        let spaces = three_room_suite();

        // Looking straight along +X from `r0` (`[2.0, 1.6, 2.0]` -> `[12.0, 1.6, 2.0]`):
        // sees `r0`, through `d01` into `r1`, and through `d12` into `r2`, while `r_side`
        // (`d_side` at `z = 4.1`) is clipped out by `d01`'s narrow scissor rect!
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
        // ONLY `r0` is visible (`3` of `4` rooms culled)!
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
        // so ZERO rooms are drawn!
        let eye_back = Vec3::new(16.0, 1.6, 2.0);
        let clip_back = perspective_clip(eye_back, Vec3::new(6.0, 1.6, 2.0));
        let vis_back = visible_rooms_for_view(&spaces, eye_back, &clip_back);
        assert!(
            vis_back.is_empty(),
            "viewing windowless back of building culls all interior rooms: {vis_back:?}"
        );

        // Standing outside the front door (`x = -3.0`) looking straight in along `+X`
        // reveals `r0 -> r1 -> r2` through the open front door!
        let eye_front = Vec3::new(-3.0, 1.6, 2.0);
        let clip_front = perspective_clip(eye_front, Vec3::new(10.0, 1.6, 2.0));
        let vis_front = visible_rooms_for_view(&spaces, eye_front, &clip_front);
        assert!(vis_front.contains("r0") && vis_front.contains("r1") && vis_front.contains("r2"));
        assert!(!vis_front.contains("r_side"));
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
}
