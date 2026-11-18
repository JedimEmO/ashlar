//! The surface ivy climbs and the boxes it keeps out of.

use ashlar::glam::{DMat3, DQuat, DVec3, Vec3};
use ashlar::occlusion::{OccluderBvh, append_world_triangles, is_transparent_slot};
use ashlar::{MeshedBuilding, Pose, Side};

/// A box the ivy must not enter: an opening, a portal's surround, a room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepOut {
    /// Centre and orientation of the box.
    pub pose: Pose,
    /// Positive half extents along the pose's local axes.
    pub half_extents: DVec3,
}

impl KeepOut {
    /// The box round a portal: the portal rectangle grown by `margin` in its
    /// plane on every side, and `depth` either way along its normal. The
    /// building default is `from_portal(p, 0.15, 0.6)`.
    #[must_use]
    pub fn from_portal(portal: &ashlar::Portal, margin: f64, depth: f64) -> Self {
        let centre = portal.corners.iter().copied().sum::<DVec3>() / 4.0;
        let normal = portal.normal.try_normalize().unwrap_or(DVec3::Z);
        let edge = portal.corners[1] - portal.corners[0];
        let across = edge - normal * normal.dot(edge);
        let x = across
            .try_normalize()
            .unwrap_or_else(|| normal.any_orthonormal_vector());
        let y = normal.cross(x);
        let half = |axis: DVec3| {
            portal
                .corners
                .iter()
                .map(|&corner| (corner - centre).dot(axis).abs())
                .fold(0.0, f64::max)
        };
        Self {
            pose: Pose {
                translation: centre,
                rotation: DQuat::from_mat3(&DMat3::from_cols(x, y, normal)),
            },
            half_extents: DVec3::new(half(x) + margin, half(y) + margin, depth),
        }
    }

    /// A room's own box, in building space. A room with an outline is held
    /// by its bounding box.
    #[must_use]
    pub fn from_room(room: &ashlar::Room) -> Self {
        let half = DVec3::from_array(room.size) * 0.5;
        Self {
            pose: room.pose.compose(Pose::at(half.to_array())),
            half_extents: half,
        }
    }

    /// Whether `point` is inside, faces included.
    #[must_use]
    pub fn contains(&self, point: DVec3) -> bool {
        self.contains_within(point, 0.0)
    }

    /// Whether `point` is inside the box grown by `margin` on every side.
    pub(crate) fn contains_within(&self, point: DVec3, margin: f64) -> bool {
        let local = self.pose.inverse().transform_point(point);
        (0..3).all(|axis| local[axis].abs() <= self.half_extents[axis] + margin)
    }
}

/// The surface ivy climbs, and where it may not go.
pub struct IvyHost {
    triangles: Vec<[Vec3; 3]>,
    bvh: OccluderBvh,
    keep_out: Vec<KeepOut>,
    bounds: [DVec3; 2],
}

impl IvyHost {
    /// A host of outward-wound triangles in one frame, and its keep-outs.
    #[must_use]
    pub fn new(triangles: Vec<[DVec3; 3]>, keep_out: Vec<KeepOut>) -> Self {
        Self::from_f32(
            triangles
                .iter()
                .map(|tri| tri.map(DVec3::as_vec3))
                .collect(),
            keep_out,
        )
    }

    /// Every [`Side::Exterior`] piece of `meshed` whose binding is not
    /// transparent ([`is_transparent_slot`]), posed into building space; one
    /// `KeepOut::from_portal(p, 0.15, 0.6)` per portal and one
    /// [`KeepOut::from_room`] per room. Props already appended are host too.
    #[must_use]
    pub fn from_meshed(meshed: &MeshedBuilding) -> Self {
        let mut triangles = Vec::new();
        for piece in meshed.pieces() {
            if piece.side == Side::Exterior && !is_transparent_slot(&piece.binding.material) {
                append_world_triangles(piece.mesh, piece.pose, &mut triangles);
            }
        }
        let mut keep_out: Vec<KeepOut> = meshed
            .portals()
            .iter()
            .map(|portal| KeepOut::from_portal(portal, 0.15, 0.6))
            .collect();
        keep_out.extend(meshed.building.rooms().iter().map(KeepOut::from_room));
        Self::from_f32(triangles, keep_out)
    }

    fn from_f32(triangles: Vec<[Vec3; 3]>, keep_out: Vec<KeepOut>) -> Self {
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for corner in triangles.iter().flatten() {
            min = min.min(corner.as_dvec3());
            max = max.max(corner.as_dvec3());
        }
        let bounds = if min.cmple(max).all() {
            [min, max]
        } else {
            [DVec3::ZERO; 2]
        };
        Self {
            bvh: OccluderBvh::build(&triangles),
            triangles,
            keep_out,
            bounds,
        }
    }

    /// The boxes the ivy keeps out of.
    #[must_use]
    pub fn keep_out(&self) -> &[KeepOut] {
        &self.keep_out
    }

    /// Host triangles, degenerate ones included.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// The box round every host triangle.
    #[must_use]
    pub fn bounds(&self) -> [DVec3; 2] {
        self.bounds
    }

    /// The nearest host face along unit `dir` within `max` metres: its distance
    /// and its unit normal as the face is wound, outward for an outward-wound
    /// host. A ray from inside a solid meets a face whose normal points along
    /// the ray.
    #[must_use]
    #[expect(clippy::cast_possible_truncation, reason = "the BVH works in f32")]
    pub fn hit(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(f64, DVec3)> {
        self.bvh
            .closest_hit_normal(origin.as_vec3(), dir.as_vec3(), max as f32)
            .map(|(t, normal)| (f64::from(t), normal.as_dvec3()))
    }

    /// The least distance to the host from `point` along the 26 lattice
    /// directions (axes, face and body diagonals), or `max` when none is closer.
    #[must_use]
    pub fn clearance(&self, point: DVec3, max: f64) -> f64 {
        lattice()
            .iter()
            .filter_map(|&dir| self.hit(point, dir, max))
            .map(|(t, _)| t)
            .fold(max, f64::min)
    }

    /// As [`clearance`](Self::clearance), but `0.0` when any of the rays
    /// meets a face from behind first within a metre: a point inside a
    /// solid, or behind an open sheet, is never clear of it however far its
    /// faces are.
    pub(crate) fn clearance_outside(&self, point: DVec3, max: f64) -> f64 {
        let mut least = max;
        for dir in lattice() {
            if let Some((t, normal)) = self.hit(point, dir, max.max(1.0)) {
                if normal.dot(dir) >= 0.0 {
                    return 0.0;
                }
                least = least.min(t);
            }
        }
        least
    }

    /// Whether `point` is in any keep-out grown by `margin`.
    pub(crate) fn kept_out(&self, point: DVec3, margin: f64) -> bool {
        self.keep_out
            .iter()
            .any(|keep| keep.contains_within(point, margin))
    }

    /// The host's own triangles, for an occluder built with more on top.
    pub(crate) fn triangles(&self) -> &[[Vec3; 3]] {
        &self.triangles
    }

    /// The BVH over the host alone.
    pub(crate) fn bvh(&self) -> &OccluderBvh {
        &self.bvh
    }
}

/// The 26 unit directions of a cube's faces, edges and corners, in a fixed order.
pub(crate) fn lattice() -> [DVec3; 26] {
    let mut dirs = [DVec3::ZERO; 26];
    let mut at = 0;
    for x in -1..=1_i32 {
        for y in -1..=1_i32 {
            for z in -1..=1_i32 {
                if x == 0 && y == 0 && z == 0 {
                    continue;
                }
                dirs[at] = DVec3::new(f64::from(x), f64::from(y), f64::from(z)).normalize();
                at += 1;
            }
        }
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_keep_out_holds_its_rectangle_and_margin() {
        // A door 1 m wide and 2 m tall in a wall facing -Z, turned a little
        // about Y so the box is not axis-aligned.
        let turn = DQuat::from_rotation_y(0.3);
        let place = |p: [f64; 3]| turn * DVec3::from_array(p) + DVec3::new(4.0, 0.0, 2.0);
        let portal = ashlar::Portal {
            id: "door".into(),
            instance: "house".into(),
            element: "wall".into(),
            corners: [
                place([0.0, 0.0, 0.0]),
                place([1.0, 0.0, 0.0]),
                place([1.0, 2.0, 0.0]),
                place([0.0, 2.0, 0.0]),
            ],
            normal: turn * DVec3::NEG_Z,
            storey: None,
        };
        let keep = KeepOut::from_portal(&portal, 0.15, 0.6);
        let centre = place([0.5, 1.0, 0.0]);
        assert!(keep.contains(centre));
        assert!(
            keep.contains(place([1.14, 1.0, 0.0])),
            "0.14 m past the jamb"
        );
        assert!(
            !keep.contains(place([1.16, 1.0, 0.0])),
            "0.16 m past the jamb"
        );
        assert!(
            keep.contains(place([0.5, 2.14, 0.0])),
            "0.14 m over the head"
        );
        assert!(
            !keep.contains(place([0.5, 2.16, 0.0])),
            "0.16 m over the head"
        );
        assert!(keep.contains(place([0.5, 1.0, -0.59])), "0.59 m in front");
        assert!(!keep.contains(place([0.5, 1.0, -0.61])), "0.61 m in front");
        assert!(keep.contains(place([0.5, 1.0, 0.59])), "0.59 m behind");
        assert!(!keep.contains(place([0.5, 1.0, 0.61])), "0.61 m behind");
    }
}
