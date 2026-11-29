//! ORCA, optimal reciprocal collision avoidance, in the plane: the velocity nearest the
//! one a walker wants that keeps them clear of the people near them and of the walls.
//!
//! A port of RVO2's solver. Two walkers share the avoiding between them; somebody who will
//! not move, the player or somebody standing, leaves all of it to the walker. A wall is
//! met as the point of it nearest the walker, which does not move, over a shorter time
//! than a person, so a walker slides along a wall and does not stand off from it.

use glam::Vec2;

/// One moving or stationary person in the local avoidance plane (`[x, z]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrowdAgent {
    /// Planar position, metres.
    pub position: Vec2,
    /// Current planar velocity, metres per second (`Vec2::ZERO` for a stander).
    pub velocity: Vec2,
    /// Personal collision radius, metres (typically `0.35`–`0.45`).
    pub radius: f32,
    /// When `true`, the other agent will not yield (e.g. player or static stander), so this
    /// agent takes 100% of the avoidance responsibility instead of 50%.
    pub stationary: bool,
}

impl CrowdAgent {
    /// A walking person who shares avoidance responsibility reciprocally.
    #[must_use]
    pub const fn walker(position: Vec2, velocity: Vec2, radius: f32) -> Self {
        Self {
            position,
            velocity,
            radius,
            stationary: false,
        }
    }

    /// A stationary person or obstacle (player, standing guard) that will not move aside.
    #[must_use]
    pub const fn stander(position: Vec2, radius: f32) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            radius,
            stationary: true,
        }
    }
}

/// Parameters controlling ORCA local steering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvoidanceConfig {
    /// Look-ahead horizon for collision prevention, seconds.
    pub time_horizon: f32,
    /// Maximum distance at which neighbors are considered, metres.
    pub neighbor_dist: f32,
    /// Maximum output speed, metres per second.
    pub max_speed: f32,
    /// Simulation step fallback used to resolve already-overlapping pairs, seconds.
    pub time_step: f32,
    /// Look-ahead horizon for walls, seconds.
    pub wall_horizon: f32,
}

impl Default for AvoidanceConfig {
    fn default() -> Self {
        Self {
            time_horizon: 2.5,
            neighbor_dist: 4.5,
            max_speed: 2.2,
            time_step: 1.0 / 30.0,
            wall_horizon: 0.8,
        }
    }
}

/// A 2D half-plane constraint: feasible velocities satisfy `(v - point).perp_dot(direction) <= 0`
/// (i.e. to the left of `direction`, matching standard RVO2 convention `det(dir, point - v) >= 0`).
#[derive(Clone, Copy, Debug)]
struct OrcaLine {
    point: Vec2,
    direction: Vec2,
}

/// The velocity nearest `preferred`, and no faster than `config.max_speed`, that keeps
/// `agent` from meeting `neighbors` over `config.time_horizon` and from walking into
/// `walls`, segments in the plane, over `config.wall_horizon`.
///
/// An agent whose position, velocity or radius is not a number is given its preferred
/// velocity, or rest if that is not a number either; a neighbour or a wall that is not a
/// number is passed over.
#[must_use]
pub fn avoid_velocity(
    agent: CrowdAgent,
    preferred: Vec2,
    neighbors: &[CrowdAgent],
    walls: &[(Vec2, Vec2)],
    config: &AvoidanceConfig,
) -> Vec2 {
    let max_speed = config.max_speed.max(1e-3);
    if !preferred.is_finite() {
        return Vec2::ZERO;
    }
    let pref = if preferred.length_squared() > max_speed * max_speed {
        preferred.normalize() * max_speed
    } else {
        preferred
    };
    let sound =
        |a: &CrowdAgent| a.position.is_finite() && a.velocity.is_finite() && a.radius.is_finite();
    if !sound(&agent) || (neighbors.is_empty() && walls.is_empty()) {
        return pref;
    }

    let inv_step = 1.0 / config.time_step.max(1e-3);
    let max_dist_sq = config.neighbor_dist * config.neighbor_dist;
    let mut lines: Vec<OrcaLine> =
        Vec::with_capacity(neighbors.len().min(16) + walls.len().min(16));

    // Walls first: they are never given up when the walker cannot keep clear of everybody.
    let wall_horizon = 1.0 / config.wall_horizon.max(0.05);
    for &(a, b) in walls {
        if !(a.is_finite() && b.is_finite()) {
            continue;
        }
        let ab = b - a;
        let share = if ab.length_squared() > 1e-12 {
            ((agent.position - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let nearest = a + ab * share;
        if nearest.distance_squared(agent.position) > max_dist_sq {
            continue;
        }
        let wall = CrowdAgent::stander(nearest, 0.0);
        lines.push(orca_line(agent, wall, wall_horizon, inv_step));
    }
    let fixed = lines.len();

    let inv_horizon = 1.0 / config.time_horizon.max(0.05);
    for &other in neighbors {
        if !sound(&other) || (other.position - agent.position).length_squared() > max_dist_sq {
            continue;
        }
        lines.push(orca_line(agent, other, inv_horizon, inv_step));
    }

    if lines.is_empty() {
        return pref;
    }

    let mut result = pref;
    let fail = linear_program_2(&lines, max_speed, pref, false, &mut result);
    if fail < lines.len() {
        linear_program_3(&lines, fixed, fail, max_speed, &mut result);
    }
    if result.is_finite() {
        result
    } else {
        Vec2::ZERO
    }
}

/// The half-plane of velocities that keep `agent` from meeting `other` within the horizon
/// whose inverse is `inv_horizon`, taking its share of the avoiding.
fn orca_line(agent: CrowdAgent, other: CrowdAgent, inv_horizon: f32, inv_step: f32) -> OrcaLine {
    let rel_pos = other.position - agent.position;
    let dist_sq = rel_pos.length_squared();
    let combined_r = (agent.radius + other.radius).max(0.05);
    let combined_r_sq = combined_r * combined_r;
    let rel_vel = agent.velocity - other.velocity;
    let share = if other.stationary { 1.0 } else { 0.5 };

    let (u, direction) = if dist_sq > combined_r_sq {
        // Not currently colliding: construct velocity obstacle cone with cutoff circle.
        let w = rel_vel - rel_pos * inv_horizon;
        let w_len_sq = w.length_squared();
        let dot = w.dot(rel_pos);
        if dot < 0.0 && dot * dot > combined_r_sq * w_len_sq {
            // Project onto cutoff circle.
            let w_len = w_len_sq.sqrt().max(1e-6);
            let unit_w = w / w_len;
            let dir = Vec2::new(unit_w.y, -unit_w.x);
            let u = unit_w * (combined_r * inv_horizon - w_len);
            (u, dir)
        } else {
            // Project onto left or right leg of the cone.
            let leg = (dist_sq - combined_r_sq).max(0.0).sqrt();
            let dir = if rel_pos.perp_dot(w) > 0.0 {
                // Left leg (passing on the right in Y-up XZ coordinates).
                Vec2::new(
                    rel_pos.x * leg - rel_pos.y * combined_r,
                    rel_pos.x * combined_r + rel_pos.y * leg,
                ) / dist_sq
            } else {
                // Right leg.
                -Vec2::new(
                    rel_pos.x * leg + rel_pos.y * combined_r,
                    -rel_pos.x * combined_r + rel_pos.y * leg,
                ) / dist_sq
            };
            let proj = rel_vel.dot(dir);
            let u = dir * proj - rel_vel;
            (u, dir)
        }
    } else {
        // Already overlapping: resolve separation smoothly within one time step.
        let w = rel_vel - rel_pos * inv_step;
        let w_len = w.length();
        let unit_w = if w_len > 1e-6 {
            w / w_len
        } else {
            // Break exact zero-distance symmetry deterministically.
            (-rel_pos).normalize_or(Vec2::X)
        };
        let dir = Vec2::new(unit_w.y, -unit_w.x);
        let u = unit_w * (combined_r * inv_step - w_len);
        (u, dir)
    };
    OrcaLine {
        point: agent.velocity + u * share,
        direction,
    }
}

/// 1D linear program along constraint line `line_no`.
fn linear_program_1(
    lines: &[OrcaLine],
    line_no: usize,
    radius: f32,
    opt_vel: Vec2,
    direction_opt: bool,
    result: &mut Vec2,
) -> bool {
    let line = lines[line_no];
    let dot = line.point.dot(line.direction);
    let discriminant = dot * dot + radius * radius - line.point.length_squared();
    if discriminant < 0.0 {
        return false;
    }
    let sqrt_disc = discriminant.sqrt();
    let mut t_left = -dot - sqrt_disc;
    let mut t_right = -dot + sqrt_disc;

    for other in &lines[..line_no] {
        let denom = line.direction.perp_dot(other.direction);
        let numer = other.direction.perp_dot(line.point - other.point);
        if denom.abs() <= 1e-6 {
            if numer < 0.0 {
                return false;
            }
            continue;
        }
        let t = numer / denom;
        if denom >= 0.0 {
            t_right = t_right.min(t);
        } else {
            t_left = t_left.max(t);
        }
        if t_left > t_right {
            return false;
        }
    }

    let t = if direction_opt {
        if opt_vel.dot(line.direction) > 0.0 {
            t_right
        } else {
            t_left
        }
    } else {
        // `max` then `min` rather than `clamp`, which panics on bounds that are not numbers.
        line.direction
            .dot(opt_vel - line.point)
            .max(t_left)
            .min(t_right)
    };
    *result = line.point + line.direction * t;
    true
}

/// 2D linear program over `lines`, returning the index of the first infeasible line (or
/// `lines.len()` if all constraints are satisfied).
fn linear_program_2(
    lines: &[OrcaLine],
    radius: f32,
    opt_vel: Vec2,
    direction_opt: bool,
    result: &mut Vec2,
) -> usize {
    *result = if direction_opt {
        opt_vel * radius
    } else if opt_vel.length_squared() > radius * radius {
        opt_vel.normalize() * radius
    } else {
        opt_vel
    };

    for (i, line) in lines.iter().enumerate() {
        if line.direction.perp_dot(line.point - *result) > 0.0 {
            let prev = *result;
            if !linear_program_1(lines, i, radius, opt_vel, direction_opt, result) {
                *result = prev;
                return i;
            }
        }
    }
    lines.len()
}

/// Fallback 3D relaxation minimizing the maximum constraint violation when the 2D feasible
/// region is empty (dense crowd bottleneck). The first `fixed` lines, the walls', are kept
/// as they are.
fn linear_program_3(
    lines: &[OrcaLine],
    fixed: usize,
    begin_line: usize,
    radius: f32,
    result: &mut Vec2,
) {
    let mut distance = 0.0_f32;
    let mut proj_lines: Vec<OrcaLine> = Vec::with_capacity(lines.len());
    for i in begin_line.max(fixed)..lines.len() {
        let li = lines[i];
        if li.direction.perp_dot(li.point - *result) > distance {
            proj_lines.clear();
            proj_lines.extend_from_slice(&lines[..fixed]);
            for lj in &lines[fixed..i] {
                let det = li.direction.perp_dot(lj.direction);
                let point = if det.abs() <= 1e-6 {
                    if li.direction.dot(lj.direction) > 0.0 {
                        continue;
                    }
                    0.5 * (li.point + lj.point)
                } else {
                    li.point + li.direction * (lj.direction.perp_dot(li.point - lj.point) / det)
                };
                let dir = (lj.direction - li.direction).normalize_or(Vec2::X);
                proj_lines.push(OrcaLine {
                    point,
                    direction: dir,
                });
            }
            let prev = *result;
            let opt_dir = Vec2::new(-li.direction.y, li.direction.x);
            if linear_program_2(&proj_lines, radius, opt_dir, true, result) < proj_lines.len() {
                *result = prev;
            }
            distance = li.direction.perp_dot(li.point - *result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_on_walkers_pass_each_other_without_overlapping() {
        let mut a = CrowdAgent::walker(Vec2::new(-3.0, 0.0), Vec2::new(1.2, 0.0), 0.4);
        let mut b = CrowdAgent::walker(Vec2::new(3.0, 0.02), Vec2::new(-1.2, 0.0), 0.4);
        let cfg = AvoidanceConfig::default();
        let dt = 0.05;
        let mut min_sep = f32::INFINITY;
        for _ in 0..160 {
            let pref_a = (Vec2::new(4.0, 0.0) - a.position).normalize_or_zero() * 1.2;
            let pref_b = (Vec2::new(-4.0, 0.0) - b.position).normalize_or_zero() * 1.2;
            let va = avoid_velocity(a, pref_a, &[b], &[], &cfg);
            let vb = avoid_velocity(b, pref_b, &[a], &[], &cfg);
            a.velocity = va;
            b.velocity = vb;
            a.position += va * dt;
            b.position += vb * dt;
            min_sep = min_sep.min(a.position.distance(b.position));
        }
        assert!(
            min_sep >= 0.72,
            "agents overlapped during head-on pass: min_sep = {min_sep}"
        );
        assert!(
            a.position.x > 2.5,
            "agent A did not reach goal: {:?}",
            a.position
        );
        assert!(
            b.position.x < -2.5,
            "agent B did not reach goal: {:?}",
            b.position
        );
    }

    #[test]
    fn walker_steers_cleanly_around_stationary_player() {
        let mut walker = CrowdAgent::walker(Vec2::new(-3.0, 0.05), Vec2::new(1.3, 0.0), 0.38);
        let player = CrowdAgent::stander(Vec2::ZERO, 0.42);
        let cfg = AvoidanceConfig::default();
        let dt = 0.05;
        let mut min_sep = f32::INFINITY;
        for _ in 0..140 {
            let pref = (Vec2::new(3.5, 0.0) - walker.position).normalize_or_zero() * 1.3;
            let v = avoid_velocity(walker, pref, &[player], &[], &cfg);
            walker.velocity = v;
            walker.position += v * dt;
            min_sep = min_sep.min(walker.position.distance(player.position));
        }
        assert!(
            min_sep >= 0.75,
            "walker clipped stationary player: min_sep = {min_sep}"
        );
        assert!(
            walker.position.x > 2.5,
            "walker got stuck: {:?}",
            walker.position
        );
    }

    #[test]
    fn a_walker_that_is_not_a_number_does_not_panic() {
        let cfg = AvoidanceConfig::default();
        let lost = CrowdAgent::walker(Vec2::NAN, Vec2::new(1.0, 0.0), 0.4);
        let near = CrowdAgent::walker(Vec2::new(0.5, 0.0), Vec2::ZERO, 0.4);
        let wall = [(Vec2::new(-1.0, 0.6), Vec2::new(1.0, 0.6))];
        assert_eq!(
            avoid_velocity(lost, Vec2::new(1.0, 0.0), &[near], &wall, &cfg),
            Vec2::new(1.0, 0.0)
        );
        let me = CrowdAgent::walker(Vec2::ZERO, Vec2::new(1.0, 0.0), 0.4);
        let stray = CrowdAgent::walker(Vec2::new(0.3, f32::NAN), Vec2::NAN, f32::NAN);
        let v = avoid_velocity(
            me,
            Vec2::new(1.0, 0.0),
            &[stray, near],
            &[(Vec2::NAN, Vec2::ZERO)],
            &cfg,
        );
        assert!(v.is_finite(), "{v}");
        assert_eq!(
            avoid_velocity(me, Vec2::NAN, &[near], &wall, &cfg),
            Vec2::ZERO
        );
    }

    #[test]
    fn two_walkers_pass_in_a_corridor_without_leaving_it() {
        // A corridor 2.25 m across, its walls at z = -1.125 and 1.125, and two walkers
        // coming head on down its middle, a hand's breadth off each other's line.
        let walls = [
            (Vec2::new(-10.0, -1.125), Vec2::new(10.0, -1.125)),
            (Vec2::new(-10.0, 1.125), Vec2::new(10.0, 1.125)),
        ];
        let cfg = AvoidanceConfig::default();
        let mut a = CrowdAgent::walker(Vec2::new(-4.0, 0.05), Vec2::new(1.3, 0.0), 0.36);
        let mut b = CrowdAgent::walker(Vec2::new(4.0, -0.05), Vec2::new(-1.3, 0.0), 0.36);
        let dt = 0.05;
        let (mut apart, mut nearest_wall) = (f32::INFINITY, f32::INFINITY);
        for _ in 0..200 {
            let va = avoid_velocity(a, Vec2::new(1.3, 0.0), &[b], &walls, &cfg);
            let vb = avoid_velocity(b, Vec2::new(-1.3, 0.0), &[a], &walls, &cfg);
            a.velocity = va;
            b.velocity = vb;
            a.position += va * dt;
            b.position += vb * dt;
            apart = apart.min(a.position.distance(b.position));
            for p in [a.position, b.position] {
                nearest_wall = nearest_wall.min(1.125 - p.y.abs());
            }
        }
        assert!(apart >= 0.7, "they meet: {apart}");
        assert!(nearest_wall >= 0.3, "into the wall: {nearest_wall}");
        assert!(a.position.x > 3.0 && b.position.x < -3.0, "{a:?} {b:?}");
    }

    #[test]
    fn a_walker_pushed_at_a_wall_slides_along_it() {
        let walls = [(Vec2::new(-10.0, 0.5), Vec2::new(10.0, 0.5))];
        let cfg = AvoidanceConfig::default();
        let mut me = CrowdAgent::walker(Vec2::ZERO, Vec2::ZERO, 0.36);
        // Wanting to go half into the wall and half along it.
        for _ in 0..60 {
            let v = avoid_velocity(me, Vec2::new(1.0, 1.0), &[], &walls, &cfg);
            me.velocity = v;
            me.position += v * 0.05;
        }
        assert!(me.position.y <= 0.5 - 0.36 + 0.02, "{me:?}");
        assert!(me.position.x > 1.5, "it slid along: {me:?}");
    }
}
