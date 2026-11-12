//! Grounded collision-aware first-person walk mode (`--walk` / `G` key) for
//! inspecting rooms, staircases, arch bridges, and terrain trails at eye level.

use std::collections::HashMap;

use ashlar::{Alpha, MaterialLibrary, MeshedBuilding};
use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*};

use crate::viewer::Center;

/// Human eye height above the soles of the feet, in metres.
pub(crate) const EYE_HEIGHT: f32 = 1.68;

/// Maximum vertical obstacle height stepped over automatically (stairs, thresholds, kerbs).
pub(crate) const MAX_STEP_UP: f32 = 0.46;

/// Downward ground-snap tolerance keeping feet planted while descending stairs and ramps.
const SNAP_DOWN: f32 = 0.44;

/// Horizontal body collision radius in metres for smooth wall-sliding.
pub(crate) const BODY_RADIUS: f32 = 0.30;

/// Gravitational acceleration in `m/s²`.
const GRAVITY: f32 = 18.0;

/// Normal walking speed in `m/s`.
const WALK_SPEED: f32 = 4.5;

/// Sprint speed (`Shift`) in `m/s`.
const SPRINT_SPEED: f32 = 8.4;

/// Upward jump impulse in `m/s`.
const JUMP_SPEED: f32 = 5.2;

/// Spatial hash cell width in metres.
const CELL_METRES: f32 = 2.0;

#[derive(Clone, Copy, Debug)]
struct WalkTri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    normal: Vec3,
    min: Vec3,
    max: Vec3,
}

/// Spatial grid of solid renderer-space triangles used for grounded stepping and wall-sliding.
#[derive(Resource, Clone, Debug)]
pub(crate) struct WalkWorld {
    tris: Vec<WalkTri>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// Fallback ground-plane elevation in renderer coordinates (`min_y - 0.02`).
    pub(crate) ground_y: f32,
    /// Minimum renderer-space model bounds.
    pub(crate) bounds_min: Vec3,
    /// Maximum renderer-space model bounds.
    pub(crate) bounds_max: Vec3,
}

/// Active state of the first-person walker.
#[derive(Resource, Clone, Debug)]
pub(crate) struct WalkState {
    /// Whether walk mode currently drives the [`Camera3d`].
    pub(crate) enabled: bool,
    /// Foot contact point in renderer space (`eye = foot + Vec3::Y * EYE_HEIGHT`).
    pub(crate) foot: Vec3,
    /// Vertical velocity in `m/s`.
    pub(crate) vel_y: f32,
    /// Whether the walker's feet are currently supported by a floor surface.
    pub(crate) grounded: bool,
    /// Camera Euler yaw (`EulerRot::YXZ`) in radians.
    pub(crate) yaw: f32,
    /// Camera Euler pitch (`EulerRot::YXZ`) in radians.
    pub(crate) pitch: f32,
}

impl Default for WalkState {
    fn default() -> Self {
        Self {
            enabled: false,
            foot: Vec3::ZERO,
            vel_y: 0.0,
            grounded: true,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

impl WalkWorld {
    /// Construct a [`WalkWorld`] from raw renderer-space triangle triples `[a, b, c]`
    /// and a fallback ground elevation.
    pub(crate) fn from_triangles(
        raw_tris: impl IntoIterator<Item = [Vec3; 3]>,
        ground_y: f32,
    ) -> Self {
        let mut tris = Vec::new();
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let mut bounds_min = Vec3::splat(f32::INFINITY);
        let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);

        for [a, b, c] in raw_tris {
            let cross = (b - a).cross(c - a);
            let area2 = cross.length();
            if area2 < 1e-6 || !area2.is_finite() {
                continue;
            }
            let normal = cross / area2;
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            bounds_min = bounds_min.min(min);
            bounds_max = bounds_max.max(max);

            let Ok(idx) = u32::try_from(tris.len()) else {
                break;
            };
            tris.push(WalkTri {
                a,
                b,
                c,
                normal,
                min,
                max,
            });

            let cx0 = cell_coord(min.x - BODY_RADIUS);
            let cx1 = cell_coord(max.x + BODY_RADIUS);
            let cz0 = cell_coord(min.z - BODY_RADIUS);
            let cz1 = cell_coord(max.z + BODY_RADIUS);
            for cz in cz0..=cz1 {
                for cx in cx0..=cx1 {
                    cells.entry((cx, cz)).or_default().push(idx);
                }
            }
        }

        if !bounds_min.is_finite() {
            bounds_min = Vec3::new(-5.0, ground_y, -5.0);
            bounds_max = Vec3::new(5.0, ground_y + 2.0, 5.0);
        }

        Self {
            tris,
            cells,
            ground_y,
            bounds_min,
            bounds_max,
        }
    }

    /// Build a [`WalkWorld`] from a [`MeshedBuilding`], skipping non-solid water
    /// ribbons, alpha-cutout foliage cards, and translucent glazing panes.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "renderer boundary narrows recentered f64 vertices to f32"
    )]
    pub(crate) fn from_meshed(
        meshed: &MeshedBuilding,
        center: &Center,
        library: Option<&MaterialLibrary>,
        ground_y: f32,
    ) -> Self {
        let mut raw = Vec::new();
        for piece in meshed.pieces() {
            if let Some(lib) = library
                && let Some(def) = lib.materials.get(&piece.binding.material)
                && (def.water.is_some() || def.alpha != Alpha::Opaque)
            {
                continue;
            }
            let mesh = piece.mesh;
            for tri in mesh.indices.as_chunks::<3>().0 {
                let Some(&pa) = mesh.positions.get(tri[0] as usize) else {
                    continue;
                };
                let Some(&pb) = mesh.positions.get(tri[1] as usize) else {
                    continue;
                };
                let Some(&pc) = mesh.positions.get(tri[2] as usize) else {
                    continue;
                };
                let wa = (piece.pose.transform_point(pa) - center.origin).as_vec3();
                let wb = (piece.pose.transform_point(pb) - center.origin).as_vec3();
                let wc = (piece.pose.transform_point(pc) - center.origin).as_vec3();
                raw.push([wa, wb, wc]);
            }
        }
        Self::from_triangles(raw, ground_y)
    }

    /// Find the highest walkable floor elevation `<= max_y` directly beneath `xz`,
    /// falling back to [`Self::ground_y`] when `max_y >= ground_y`.
    pub(crate) fn floor_below(&self, xz: Vec2, max_y: f32) -> Option<f32> {
        let mut best: Option<f32> = (max_y >= self.ground_y - 0.02).then_some(self.ground_y);
        let key = (cell_coord(xz.x), cell_coord(xz.y));
        if let Some(indices) = self.cells.get(&key) {
            for &idx in indices {
                let tri = &self.tris[idx as usize];
                if tri.normal.y < 0.45
                    || xz.x < tri.min.x - 1e-4
                    || xz.x > tri.max.x + 1e-4
                    || xz.y < tri.min.z - 1e-4
                    || xz.y > tri.max.z + 1e-4
                    || tri.min.y > max_y + 1e-3
                {
                    continue;
                }
                if let Some(y) = vertical_tri_height(tri, xz)
                    && y <= max_y + 1e-3
                {
                    best = Some(best.map_or(y, |cur| cur.max(y)));
                }
            }
        }
        best
    }

    /// Lowest solid ceiling `>= min_y` directly above `xz`, if any.
    fn ceiling_above(&self, xz: Vec2, min_y: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let key = (cell_coord(xz.x), cell_coord(xz.y));
        if let Some(indices) = self.cells.get(&key) {
            for &idx in indices {
                let tri = &self.tris[idx as usize];
                if tri.normal.y > -0.35
                    || xz.x < tri.min.x - 1e-4
                    || xz.x > tri.max.x + 1e-4
                    || xz.y < tri.min.z - 1e-4
                    || xz.y > tri.max.z + 1e-4
                    || tri.max.y < min_y
                {
                    continue;
                }
                if let Some(y) = vertical_tri_height(tri, xz)
                    && y >= min_y
                {
                    best = Some(best.map_or(y, |cur| cur.min(y)));
                }
            }
        }
        best
    }

    /// Push `xz` horizontally clear of any steep wall triangles spanning `[y_lo, y_hi]`.
    fn resolve_walls(&self, mut xz: Vec2, y_lo: f32, y_hi: f32) -> Vec2 {
        for _pass in 0..3 {
            let key = (cell_coord(xz.x), cell_coord(xz.y));
            let Some(indices) = self.cells.get(&key) else {
                break;
            };
            let mut moved = false;
            for &idx in indices {
                let tri = &self.tris[idx as usize];
                // Only collide horizontally against walls & steep risers above step height.
                if tri.normal.y.abs() >= 0.55 || tri.max.y <= y_lo || tri.min.y >= y_hi {
                    continue;
                }
                if xz.x < tri.min.x - BODY_RADIUS
                    || xz.x > tri.max.x + BODY_RADIUS
                    || xz.y < tri.min.z - BODY_RADIUS
                    || xz.y > tri.max.z + BODY_RADIUS
                {
                    continue;
                }
                // Check capsule sample heights across `[y_lo, y_hi]` against the 3D triangle.
                for frac in [0.15_f32, 0.50, 0.85] {
                    let py = y_lo + (y_hi - y_lo) * frac;
                    if py < tri.min.y - 0.05 || py > tri.max.y + 0.05 {
                        continue;
                    }
                    let probe = Vec3::new(xz.x, py, xz.y);
                    let closest = closest_point_on_tri(probe, tri.a, tri.b, tri.c);
                    let diff_xz = Vec2::new(probe.x - closest.x, probe.z - closest.z);
                    let dy = (probe.y - closest.y).abs();
                    if dy > 0.14 {
                        continue;
                    }
                    let dist = diff_xz.length();
                    if dist < BODY_RADIUS {
                        let push_dir = if dist > 1e-5 {
                            diff_xz / dist
                        } else {
                            Vec2::new(tri.normal.x, tri.normal.z).normalize_or_zero()
                        };
                        if push_dir.length_squared() > 0.25 {
                            xz += push_dir * (BODY_RADIUS - dist + 1e-4);
                            moved = true;
                        }
                    }
                }
            }
            if !moved {
                break;
            }
        }
        xz
    }

    /// Advance `state` by `dt` seconds with desired horizontal velocity `wish_xz`.
    pub(crate) fn step(&self, state: &mut WalkState, wish_xz: Vec2, jump: bool, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        if dt <= 0.0 {
            return;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped positive integer sub-step count 1..=6"
        )]
        let substeps = ((wish_xz.length() * dt) / 0.10).ceil().clamp(1.0, 6.0) as u32;
        #[allow(clippy::cast_precision_loss, reason = "small sub-step count 1..=6")]
        let sub_dt = dt / (substeps as f32);

        let mut want_jump = jump;
        for _ in 0..substeps {
            let mut xz = Vec2::new(state.foot.x, state.foot.z) + wish_xz * sub_dt;
            xz = self.resolve_walls(
                xz,
                state.foot.y + MAX_STEP_UP + 0.06,
                state.foot.y + EYE_HEIGHT,
            );
            state.foot.x = xz.x;
            state.foot.z = xz.y;

            if state.grounded {
                if want_jump {
                    state.vel_y = JUMP_SPEED;
                    state.grounded = false;
                    want_jump = false;
                } else if let Some(fy) = self.floor_below(xz, state.foot.y + MAX_STEP_UP)
                    && fy >= state.foot.y - SNAP_DOWN
                {
                    state.foot.y = fy;
                    state.vel_y = 0.0;
                } else {
                    state.grounded = false;
                }
            }

            if !state.grounded {
                state.vel_y -= GRAVITY * sub_dt;
                state.foot.y += state.vel_y * sub_dt;
                if state.vel_y > 0.0
                    && let Some(cy) = self.ceiling_above(xz, state.foot.y + EYE_HEIGHT - 0.15)
                    && state.foot.y + EYE_HEIGHT + 0.08 >= cy
                {
                    state.foot.y = (cy - EYE_HEIGHT - 0.08).min(state.foot.y);
                    state.vel_y = 0.0;
                }
                if state.vel_y <= 0.0
                    && let Some(fy) = self.floor_below(xz, state.foot.y + 0.22)
                    && state.foot.y <= fy + 0.02
                {
                    state.foot.y = fy;
                    state.vel_y = 0.0;
                    state.grounded = true;
                }
            }
        }
    }

    /// Place a newly activated walker cleanly onto a solid floor near `preferred_eye`.
    pub(crate) fn spawn_at(&self, preferred_eye: Vec3, yaw: f32, pitch: f32) -> WalkState {
        let clamped_x = preferred_eye
            .x
            .clamp(self.bounds_min.x - 4.0, self.bounds_max.x + 4.0);
        let clamped_z = preferred_eye
            .z
            .clamp(self.bounds_min.z - 4.0, self.bounds_max.z + 4.0);
        let xz = Vec2::new(clamped_x, clamped_z);
        let probe_top = preferred_eye.y.max(self.bounds_max.y + 1.0);
        let foot_y = self
            .floor_below(xz, preferred_eye.y + 0.4)
            .or_else(|| self.floor_below(xz, probe_top))
            .unwrap_or(self.ground_y);
        WalkState {
            enabled: true,
            foot: Vec3::new(xz.x, foot_y, xz.y),
            vel_y: 0.0,
            grounded: true,
            yaw,
            pitch: pitch.clamp(-1.42, 1.42),
        }
    }
}

/// Drive first-person mouse-look and `WASD` / arrow movement when [`WalkState::enabled`] is true.
#[expect(
    clippy::too_many_arguments,
    reason = "reads keyboard, mouse, frame delta, WalkWorld, WalkState, and Camera3d together"
)]
pub(crate) fn update_walk(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    time: Option<Res<Time>>,
    world: Option<Res<WalkWorld>>,
    mut walk: ResMut<WalkState>,
    mut camera: Query<&mut Transform, With<Camera3d>>,
    interactive: bool,
) {
    if !walk.enabled {
        return;
    }
    if interactive && (buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Right)) {
        walk.yaw -= motion.delta.x * 0.005;
        walk.pitch = (walk.pitch - motion.delta.y * 0.005).clamp(-1.42, 1.42);
    }

    let mut move_input = Vec2::ZERO;
    if interactive {
        if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
            move_input.y += 1.0;
        }
        if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
            move_input.y -= 1.0;
        }
        if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
            move_input.x += 1.0;
        }
        if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
            move_input.x -= 1.0;
        }
    }

    let speed = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        SPRINT_SPEED
    } else {
        WALK_SPEED
    };
    let (sin_y, cos_y) = walk.yaw.sin_cos();
    // Bevy Camera3d forward is local `-Z`: rotated by `yaw` around `+Y`, `-Z` maps to `(-sin_y, 0, -cos_y)`,
    // and right `+X` maps to `(cos_y, 0, -sin_y)`.
    let forward_xz = Vec2::new(-sin_y, -cos_y);
    let right_xz = Vec2::new(cos_y, -sin_y);
    let wish_dir = (forward_xz * move_input.y + right_xz * move_input.x).normalize_or_zero();
    let wish_xz = wish_dir * speed;
    let jump = interactive && keys.just_pressed(KeyCode::Space);
    let dt = time.map_or(1.0 / 60.0, |t| t.delta_secs());

    if let Some(world) = world.as_deref() {
        world.step(&mut walk, wish_xz, jump, dt);
    } else {
        walk.foot.x += wish_xz.x * dt;
        walk.foot.z += wish_xz.y * dt;
    }

    let eye = walk.foot + Vec3::Y * EYE_HEIGHT;
    let rot = Quat::from_euler(EulerRot::YXZ, walk.yaw, walk.pitch, 0.0);
    for mut transform in &mut camera {
        *transform = Transform {
            translation: eye,
            rotation: rot,
            scale: Vec3::ONE,
        };
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "world coordinates in preview scenes stay well within i32 range"
)]
fn cell_coord(v: f32) -> i32 {
    (v / CELL_METRES).floor() as i32
}

/// Evaluate `Y` on `tri` at `(xz.x, xz.y)` if the vertical line intersects `tri`.
fn vertical_tri_height(tri: &WalkTri, xz: Vec2) -> Option<f32> {
    let pa = Vec2::new(tri.a.x, tri.a.z);
    let pb = Vec2::new(tri.b.x, tri.b.z);
    let pc = Vec2::new(tri.c.x, tri.c.z);
    let edge0 = pb - pa;
    let edge1 = pc - pa;
    let rel = xz - pa;
    let denom = edge0.x * edge1.y - edge1.x * edge0.y;
    if denom.abs() < 1e-7 {
        return None;
    }
    let inv = 1.0 / denom;
    let bary_u = (rel.x * edge1.y - edge1.x * rel.y) * inv;
    let bary_v = (edge0.x * rel.y - edge0.y * rel.x) * inv;
    let bary_w = 1.0 - bary_u - bary_v;
    let eps = -1e-4;
    if bary_u >= eps && bary_v >= eps && bary_w >= eps {
        Some(bary_w * tri.a.y + bary_u * tri.b.y + bary_v * tri.c.y)
    } else {
        None
    }
}

/// Exact closest point on triangle `(pa, pb, pc)` to 3D point `pt`.
fn closest_point_on_tri(pt: Vec3, pa: Vec3, pb: Vec3, pc: Vec3) -> Vec3 {
    let ab = pb - pa;
    let ac = pc - pa;
    let ap = pt - pa;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return pa;
    }
    let bp = pt - pb;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return pb;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let frac_v = d1 / (d1 - d3);
        return pa + ab * frac_v;
    }
    let cp = pt - pc;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return pc;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let frac_w = d2 / (d2 - d6);
        return pa + ac * frac_w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let frac_w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return pb + (pc - pb) * frac_w;
    }
    let denom = 1.0 / (va + vb + vc);
    let frac_v = vb * denom;
    let frac_w = vc * denom;
    pa + ab * frac_v + ac * frac_w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_up(x0: f32, x1: f32, z0: f32, z1: f32, y: f32) -> [[Vec3; 3]; 2] {
        let p00 = Vec3::new(x0, y, z0);
        let p10 = Vec3::new(x1, y, z0);
        let p01 = Vec3::new(x0, y, z1);
        let p11 = Vec3::new(x1, y, z1);
        [[p00, p01, p11], [p00, p11, p10]]
    }

    #[test]
    fn climbs_stair_flight_and_snaps_down_on_descent() {
        let mut tris = Vec::new();
        tris.extend(quad_up(-2.0, 2.0, -2.0, 0.0, 0.0));
        for s in 0..5_u32 {
            #[allow(clippy::cast_precision_loss)]
            let z0 = (s as f32) * 0.30;
            let z1 = z0 + 0.30;
            #[allow(clippy::cast_precision_loss)]
            let y = ((s + 1) as f32) * 0.18;
            tris.extend(quad_up(-1.0, 1.0, z0, z1, y));
        }
        tris.extend(quad_up(-2.0, 2.0, 1.5, 4.0, 0.90));

        let world = WalkWorld::from_triangles(tris, -1.0);
        let mut state = world.spawn_at(Vec3::new(0.0, 1.7, -0.5), 0.0, 0.0);
        assert!((state.foot.y - 0.0).abs() < 1e-4);

        // Walk forward (+Z) up all 5 steps onto the 0.90 m landing.
        for _ in 0..60 {
            world.step(&mut state, Vec2::new(0.0, 3.0), false, 1.0 / 60.0);
        }
        assert!(
            (state.foot.y - 0.90).abs() < 1e-3,
            "expected top landing y=0.90, got {}",
            state.foot.y
        );
        assert!(state.grounded);

        // Walk back (-Z) down the stair flight cleanly back to y = 0.0.
        for _ in 0..60 {
            world.step(&mut state, Vec2::new(0.0, -3.0), false, 1.0 / 60.0);
        }
        assert!(
            (state.foot.y - 0.0).abs() < 1e-3,
            "expected ground floor y=0.0, got {}",
            state.foot.y
        );
        assert!(state.grounded);
    }

    #[test]
    fn slides_along_wall_without_penetrating() {
        let mut tris = Vec::new();
        tris.extend(quad_up(-5.0, 5.0, -5.0, 5.0, 0.0));
        // Vertical wall along Z = 0 facing +Z (`[-4, 0, 0] -> [4, 3, 0]`).
        let w00 = Vec3::new(-4.0, 0.0, 0.0);
        let w10 = Vec3::new(4.0, 0.0, 0.0);
        let w01 = Vec3::new(-4.0, 3.0, 0.0);
        let w11 = Vec3::new(4.0, 3.0, 0.0);
        tris.push([w00, w10, w11]);
        tris.push([w00, w11, w01]);

        let world = WalkWorld::from_triangles(tris, 0.0);
        let mut state = world.spawn_at(Vec3::new(-1.0, 1.7, 1.0), 0.0, 0.0);

        // Walk diagonally into the wall (`+X` and `-Z`): X advances while Z stops at `BODY_RADIUS`.
        for _ in 0..45 {
            world.step(&mut state, Vec2::new(3.0, -3.0), false, 1.0 / 60.0);
        }
        assert!(
            state.foot.x > 0.8,
            "walker should slide freely along +X, got x={}",
            state.foot.x
        );
        assert!(
            state.foot.z >= BODY_RADIUS - 2e-3,
            "walker must not penetrate wall z=0, got z={}",
            state.foot.z
        );
    }
}
