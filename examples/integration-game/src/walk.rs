//! The walker: a kinematic capsule that walks on terrain, floors and stairs
//! and is stopped by walls, trunks and shut doors, with no physics engine.
//!
//! A game that has a physics engine builds its colliders from
//! `AshlarColliders` and `AshlarJointColliders` and needs none of this. A game
//! that does not still needs something to stand on, and the colliders the
//! plugin gives are enough for a capsule: building proxies are convex hulls,
//! props are boxes, cylinders, spheres, capsules and hulls, and terrain is a
//! height field. [`CollisionWorld`] holds them in the world frame, and
//! [`Walker::step`] moves a capsule through them.
//!
//! The rules are a few, and each is an approximation said plainly:
//!
//! - Ground is terrain under the capsule's centre, or a hull face whose
//!   normal is within [`WalkerSettings::max_slope`] of up. A steeper face is a
//!   wall. On a bank the downhill rim of the capsule dips into the slope.
//! - A wall stops the capsule by pushing it out straight across, so a walker
//!   slides along a wall it meets at an angle and never climbs one, however
//!   fast it runs at it.
//! - A riser up to [`WalkerSettings::step_height`] is stepped onto, and a
//!   walker that was on the ground follows it down by up to
//!   [`WalkerSettings::snap`].
//! - A cliff is the convex hull of its triangle mesh, so its overhangs are
//!   filled.
//! - A sphere smaller than [`WalkerSettings::soft_sphere`] (a shrub, a fern)
//!   does not block at all.
//! - Speed carries from one step to the next. On the ground it moves toward
//!   what the player asks for at [`WalkerSettings::ground_accel`] and slows at
//!   [`WalkerSettings::ground_friction`]; in the air it steers at
//!   [`WalkerSettings::air_accel`], which is too little to turn round. A
//!   surface takes only the speed that goes into it.
//! - A walker jumps [`WalkerSettings::jump_height`], and may step up one
//!   riser before it lands. A jump pressed a little after leaving an edge
//!   still leaves it, and one pressed a little before landing is kept for the
//!   landing.
//! - The feet stay inside the world's [`limits`](CollisionWorld::limits),
//!   when it has them.
//!
//! [`CollisionWorld::cast_ray`] answers what a ray meets first, for a game
//! that wants to know what the player looks at.
//!
//! There is no `App` in this module. It is plain arithmetic over `bevy::math`
//! and the `ashlar` data the cooked files hold, so a test or a server can step
//! a walker over cooked files without a renderer.
use std::{collections::HashMap, sync::Arc};

use ashlar_bevy::ashlar::{CookedBuilding, prop::PropCollider};
use bevy::math::{Affine3A, DVec3, Mat3, Quat, Vec2, Vec3};

/// The walker's body and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkerSettings {
    /// The capsule's radius, metres.
    pub radius: f32,
    /// Feet to crown, metres.
    pub height: f32,
    /// The eye, metres above the feet.
    pub eye: f32,
    /// Metres a second at a walk.
    pub walk_speed: f32,
    /// Metres a second at a run.
    pub run_speed: f32,
    /// The highest riser stepped onto, metres.
    pub step_height: f32,
    /// The steepest face that is still ground, radians. A steeper convex face
    /// is a wall.
    pub max_slope: f32,
    /// Metres a second squared.
    pub gravity: f32,
    /// How far down a walker that was on the ground follows the ground,
    /// metres: down a stair, off a kerb.
    pub snap: f32,
    /// The most a substep moves, metres. A step is cut into at most eight.
    pub max_substep: f32,
    /// A sphere collider smaller than this radius does not block, metres.
    pub soft_sphere: f32,
    /// Metres the feet rise at the top of a standing jump on flat ground.
    pub jump_height: f32,
    /// Seconds after leaving the ground that a jump still leaves it.
    pub coyote_time: f32,
    /// Seconds a jump pressed in the air is kept for the landing.
    pub jump_buffer: f32,
    /// Metres a second squared toward the wish on the ground.
    pub ground_accel: f32,
    /// Metres a second squared toward a slower wish on the ground.
    pub ground_friction: f32,
    /// Metres a second squared toward the wish in the air.
    pub air_accel: f32,
    /// Risers a walker may step up between leaving the ground and landing.
    pub air_steps: u8,
}

impl Default for WalkerSettings {
    fn default() -> Self {
        Self {
            radius: 0.30,
            height: 1.80,
            eye: 1.65,
            walk_speed: 2.0,
            run_speed: 5.0,
            step_height: 0.40,
            max_slope: 50f32.to_radians(),
            gravity: 13.0,
            snap: 0.25,
            max_substep: 0.10,
            soft_sphere: 0.75,
            jump_height: 0.95,
            coyote_time: 0.12,
            jump_buffer: 0.10,
            ground_accel: 30.0,
            ground_friction: 40.0,
            air_accel: 3.0,
            air_steps: 1,
        }
    }
}

impl WalkerSettings {
    /// √(2 · `gravity` · `jump_height`): the upward speed a jump leaves at.
    #[must_use]
    pub fn jump_speed(&self) -> f32 {
        (2.0 * self.gravity * self.jump_height).max(0.0).sqrt()
    }
}

/// A collider in the world frame.
#[derive(Clone, Debug)]
pub enum Shape {
    /// The convex hull of these points (a building proxy, a box's corners, a
    /// cylinder's two 16-gons, a convex hull, or a trimesh's vertices).
    Points(Arc<[Vec3]>),
    /// Every point within `radius` of the segment `a`–`b` (a sphere when
    /// `a == b`).
    Round {
        /// One end of the segment.
        a: Vec3,
        /// The other end.
        b: Vec3,
        /// Distance from the segment to the surface.
        radius: f32,
    },
}

/// An axis-aligned box, minimum then maximum.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    fn of_points(points: &[Vec3]) -> Option<Self> {
        let first = *points.first()?;
        let (min, max) = points
            .iter()
            .fold((first, first), |(min, max), &p| (min.min(p), max.max(p)));
        Some(Self { min, max })
    }

    fn grown(self, by: f32) -> Self {
        Self {
            min: self.min - Vec3::splat(by),
            max: self.max + Vec3::splat(by),
        }
    }

    fn meets(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && other.min.cmple(self.max).all()
    }

    /// Where the ray from `from` along `direction` enters the box, if it does
    /// within `0..=max`: the slab test.
    fn entry(self, from: Vec3, direction: Vec3, max: f32) -> Option<f32> {
        let (mut near, mut far) = (0.0f32, max);
        for axis in 0..3 {
            let (origin, along) = (from[axis], direction[axis]);
            let (low, high) = (self.min[axis], self.max[axis]);
            if along.abs() < 1e-9 {
                if origin < low || origin > high {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - origin) / along, (high - origin) / along);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far {
                return None;
            }
        }
        Some(near)
    }
}

impl Shape {
    fn bounds(&self) -> Option<Bounds> {
        match self {
            Self::Points(points) => Bounds::of_points(points),
            Self::Round { a, b, radius } => Some(Bounds {
                min: a.min(*b) - Vec3::splat(*radius),
                max: a.max(*b) + Vec3::splat(*radius),
            }),
        }
    }

    /// The farthest the shape reaches along `direction`.
    fn support(&self, direction: Vec3) -> f32 {
        match self {
            Self::Points(points) => points
                .iter()
                .map(|p| p.dot(direction))
                .fold(f32::NEG_INFINITY, f32::max),
            Self::Round { a, b, radius } => a.dot(direction).max(b.dot(direction)) + radius,
        }
    }

    /// The distance from segment `a`–`b` to the shape's surface, with the
    /// unit direction from the shape to the segment; `None` when the segment
    /// is inside or touches it.
    fn distance(&self, a: Vec3, b: Vec3) -> Option<(f32, Vec3)> {
        match self {
            Self::Points(points) => segment_hull_distance(a, b, points),
            Self::Round { a: c, b: d, radius } => {
                let (from, to) = closest_between_segments(*c, *d, a, b);
                let gap = to - from;
                let length = gap.length();
                (length > 1e-6).then(|| (length - radius, gap / length))
            }
        }
    }
}

/// Who put a collider in: the root entity's bits, or any number a caller
/// chooses.
pub type Owner = u64;

/// The side of a cell of the static grid, metres.
const CELL: f32 = 8.0;

/// A shape over more cells than this is kept in a list every query reads.
const MOST_CELLS: i64 = 64;

/// A static shape and where it came from.
#[derive(Debug)]
struct Placed {
    /// Who put it in.
    owner: Owner,
    /// `(instance, element)` of a building proxy.
    element: Option<(String, String)>,
    shape: Shape,
    bounds: Bounds,
    /// The grid cells it was filed under; empty for a large shape.
    cells: Vec<(i32, i32)>,
}

/// A height field placed in the world.
#[derive(Debug)]
struct Field {
    owner: Owner,
    collider: PropCollider,
    to_prop: Affine3A,
    to_world: Affine3A,
    normals: Mat3,
    /// World `[x, z]` minimum and maximum the field covers.
    min: [f32; 2],
    max: [f32; 2],
}

impl Field {
    /// The ground under world `(x, z)`, with its unit upward normal.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a field's heights are f32 samples; the f64 answer is rounded back to them"
    )]
    fn ground(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        if x < self.min[0] || z < self.min[1] || x > self.max[0] || z > self.max[1] {
            return None;
        }
        let local = self.to_prop.transform_point3(Vec3::new(x, 0.0, z));
        let (lx, lz) = (f64::from(local.x), f64::from(local.z));
        let height = self.collider.height_at(lx, lz)?;
        let normal = self.collider.normal_at(lx, lz)?;
        let world = self
            .to_world
            .transform_point3(Vec3::new(local.x, height as f32, local.z));
        let normal = (self.normals * normal.as_vec3()).normalize_or(Vec3::Y);
        Some((world.y, normal))
    }
}

/// Everything a walker collides with: static shapes in an 8 m grid, height
/// fields, and the moving shapes of joints, which the caller replaces every
/// frame.
#[derive(Debug, Default)]
pub struct CollisionWorld {
    shapes: Vec<Option<Placed>>,
    free: Vec<usize>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
    owners: HashMap<Owner, Vec<usize>>,
    fields: Vec<Field>,
    moving: Vec<(Shape, Bounds, Owner)>,
    limits: Option<[Vec2; 2]>,
    /// The height of the deck a place stands on when it has no ground: the station's.
    deck: Option<f32>,
    /// How far over the deck the place's floor may stand: a kerb.
    deck_rise: f32,
}

/// What a ray met first.
#[derive(Clone, Debug, PartialEq)]
pub struct RayHit {
    /// Metres from the ray's origin.
    pub distance: f32,
    /// Where, world metres.
    pub point: Vec3,
    /// The surface's outward direction there, from the shape toward the ray.
    pub normal: Vec3,
    /// Who put the shape in: a root's bits, a joint entity's bits for a moving
    /// shape set with `set_moving_owned`, or a field's owner for terrain.
    pub owner: Owner,
    /// `(instance, element)` of a building proxy; `None` otherwise.
    pub element: Option<(String, String)>,
    /// What kind of thing it met.
    pub kind: HitKind,
}

/// What kind of collider a ray met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitKind {
    /// A static shape: a building proxy or a prop collider.
    Static,
    /// A moving shape: a joint's proxy this frame.
    Moving,
    /// A height field.
    Terrain,
}

/// How close a ray's march must come to a shape to have met it, metres.
const RAY_TOUCH: f32 = 0.001;

/// The most advances a ray makes toward one shape before calling it a miss.
const RAY_ADVANCES: usize = 48;

/// How close a ray that has run out of advances must be to a shape to have
/// met it, metres: a face grazed that closely is met for anything a ray here
/// is for.
const RAY_GRAZE: f32 = 0.01;

/// The step a ray marches over terrain in before it bisects a crossing,
/// metres.
const RAY_TERRAIN_STEP: f32 = 0.05;

/// The ray from `from` along unit `direction` against `shape`, from `start`
/// to `max` metres along it: the distance and the outward normal where it
/// meets the shape. Conservative advancement: a point's distance to a convex
/// shape is the farthest the ray can go before meeting it, so it never steps
/// through one.
///
/// A ray that grazes a face closes on it slowly, by a factor of one less the
/// sine of its angle to the face each advance. When the advances run out that
/// close, within [`RAY_GRAZE`], the face is met there.
fn march(shape: &Shape, from: Vec3, direction: Vec3, start: f32, max: f32) -> Option<(f32, Vec3)> {
    let mut t = start;
    let mut last = None;
    for _ in 0..RAY_ADVANCES {
        let p = from + direction * t;
        match shape.distance(p, p) {
            None => return Some((t, -direction)),
            Some((gap, normal)) if gap < RAY_TOUCH => return Some((t, normal)),
            Some((gap, normal)) => {
                last = Some((t, gap, normal));
                t += gap;
            }
        }
        if t > max {
            return None;
        }
    }
    last.filter(|&(_, gap, _)| gap < RAY_GRAZE)
        .map(|(at, gap, normal)| (at + gap, normal))
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a grid cell of a world a few kilometres across fits an i32"
)]
fn cell_of(value: f32) -> i32 {
    (value / CELL).floor() as i32
}

impl CollisionWorld {
    /// An empty world.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A static shape. Shapes of `owner` stay until `remove(owner)`.
    pub fn add(&mut self, owner: Owner, shape: Shape) {
        self.add_element(owner, None, shape);
    }

    /// A static shape that came from element `element` of placement
    /// `instance`, so [`remove_element`](Self::remove_element) can take it
    /// out when the element breaks.
    pub fn add_element(&mut self, owner: Owner, element: Option<(String, String)>, shape: Shape) {
        let Some(bounds) = shape.bounds() else {
            return;
        };
        if !(bounds.min.is_finite() && bounds.max.is_finite()) {
            return;
        }
        let index = self.free.pop().unwrap_or_else(|| {
            self.shapes.push(None);
            self.shapes.len() - 1
        });
        let (x0, z0) = (cell_of(bounds.min.x), cell_of(bounds.min.z));
        let (x1, z1) = (cell_of(bounds.max.x), cell_of(bounds.max.z));
        let count = (i64::from(x1) - i64::from(x0) + 1) * (i64::from(z1) - i64::from(z0) + 1);
        let mut cells = Vec::new();
        if count > MOST_CELLS {
            self.large.push(index);
        } else {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    self.cells.entry((x, z)).or_default().push(index);
                    cells.push((x, z));
                }
            }
        }
        self.shapes[index] = Some(Placed {
            owner,
            element,
            shape,
            bounds,
            cells,
        });
        self.owners.entry(owner).or_default().push(index);
    }

    /// A prop collider placed by `transform` (prop space to world): a
    /// `HeightField` becomes ground; `Box`, `Cylinder`, `ConvexHull` and
    /// `TriMesh` become `Points`; `Sphere` and `Capsule` become `Round`; a
    /// `Sphere` smaller than `soft_sphere` is skipped.
    pub fn add_prop_collider(
        &mut self,
        owner: Owner,
        collider: &PropCollider,
        transform: Affine3A,
        soft_sphere: f32,
    ) {
        let place = |p: DVec3| transform.transform_point3(p.as_vec3());
        let scale = transform.matrix3.x_axis.length();
        let points = |points: Vec<Vec3>| Shape::Points(points.into());
        let shape = match collider {
            PropCollider::Box {
                center,
                half_extents,
                rotation,
            } => {
                let corners = (0..8)
                    .map(|corner| {
                        let sign = DVec3::new(
                            if corner & 1 == 0 { -1.0 } else { 1.0 },
                            if corner & 2 == 0 { -1.0 } else { 1.0 },
                            if corner & 4 == 0 { -1.0 } else { 1.0 },
                        );
                        place(*center + *rotation * (*half_extents * sign))
                    })
                    .collect();
                points(corners)
            }
            PropCollider::Cylinder {
                base,
                height,
                radius,
            } => {
                let mut rim = Vec::with_capacity(32);
                for step in 0..16 {
                    let angle = f64::from(step) * std::f64::consts::TAU / 16.0;
                    let offset = DVec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
                    rim.push(place(*base + offset));
                    rim.push(place(*base + offset + DVec3::Y * *height));
                }
                points(rim)
            }
            PropCollider::ConvexHull(solid) => {
                points(solid.vertices.iter().map(|&p| place(p)).collect())
            }
            PropCollider::TriMesh { positions, .. } => {
                points(positions.iter().map(|&p| place(p)).collect())
            }
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a prop's radius is metres a few decimals long"
            )]
            PropCollider::Sphere { center, radius } => {
                let radius = *radius as f32 * scale;
                if radius < soft_sphere {
                    return;
                }
                let at = place(*center);
                Shape::Round {
                    a: at,
                    b: at,
                    radius,
                }
            }
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a prop's radius is metres a few decimals long"
            )]
            PropCollider::Capsule { a, b, radius } => Shape::Round {
                a: place(*a),
                b: place(*b),
                radius: *radius as f32 * scale,
            },
            PropCollider::HeightField { .. } => {
                let [min, max] = collider.bounds();
                let corners = [
                    DVec3::new(min.x, 0.0, min.z),
                    DVec3::new(max.x, 0.0, min.z),
                    DVec3::new(min.x, 0.0, max.z),
                    DVec3::new(max.x, 0.0, max.z),
                ]
                .map(place);
                let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for corner in corners {
                    low = [low[0].min(corner.x), low[1].min(corner.z)];
                    high = [high[0].max(corner.x), high[1].max(corner.z)];
                }
                self.fields.push(Field {
                    owner,
                    collider: collider.clone(),
                    to_prop: transform.inverse(),
                    to_world: transform,
                    normals: Mat3::from(transform.matrix3).inverse().transpose(),
                    min: low,
                    max: high,
                });
                return;
            }
            _ => return,
        };
        self.add(owner, shape);
    }

    /// Every static proxy, root collider and terrain field of a cooked file
    /// placed by `transform`, and its joints' proxies at `position(joint
    /// index)` as static shapes (for a test or a server that does not move
    /// them).
    pub fn add_cooked(
        &mut self,
        owner: Owner,
        cooked: &CookedBuilding,
        transform: Affine3A,
        position: impl Fn(usize) -> f64,
        soft_sphere: f32,
    ) {
        for collider in cooked.colliders() {
            let points: Vec<Vec3> = collider
                .solid
                .vertices
                .iter()
                .map(|p| transform.transform_point3(p.as_vec3()))
                .collect();
            self.add_element(
                owner,
                Some((collider.instance, collider.element)),
                Shape::Points(points.into()),
            );
        }
        for collider in &cooked.root_colliders {
            self.add_prop_collider(owner, collider, transform, soft_sphere);
        }
        for joint in 0..cooked.joints.len() {
            let pose = cooked.joint_pose(joint, position(joint));
            let placed = transform
                * Affine3A::from_rotation_translation(
                    pose.rotation.as_quat(),
                    pose.translation.as_vec3(),
                );
            for collider in cooked.joint_colliders(joint) {
                let points: Vec<Vec3> = collider
                    .solid
                    .vertices
                    .iter()
                    .map(|p| placed.transform_point3(p.as_vec3()))
                    .collect();
                self.add(owner, Shape::Points(points.into()));
            }
        }
    }

    fn unfile(&mut self, index: usize) {
        let Some(placed) = self.shapes[index].take() else {
            return;
        };
        if placed.cells.is_empty() {
            self.large.retain(|&at| at != index);
        }
        for cell in placed.cells {
            if let Some(list) = self.cells.get_mut(&cell) {
                list.retain(|&at| at != index);
                if list.is_empty() {
                    self.cells.remove(&cell);
                }
            }
        }
        self.free.push(index);
    }

    /// Take out every shape and field `owner` put in.
    pub fn remove(&mut self, owner: Owner) {
        for index in self.owners.remove(&owner).unwrap_or_default() {
            self.unfile(index);
        }
        self.fields.retain(|field| field.owner != owner);
    }

    /// The static shape of `owner` that came from `(instance, element)`: a
    /// broken element's proxy.
    pub fn remove_element(&mut self, owner: Owner, instance: &str, element: &str) {
        let Some(indices) = self.owners.get(&owner).cloned() else {
            return;
        };
        let mut kept = Vec::with_capacity(indices.len());
        for index in indices {
            let matches = self.shapes[index].as_ref().is_some_and(|placed| {
                placed
                    .element
                    .as_ref()
                    .is_some_and(|(i, e)| i == instance && e == element)
            });
            if matches {
                self.unfile(index);
            } else {
                kept.push(index);
            }
        }
        self.owners.insert(owner, kept);
    }

    /// The moving shapes for this frame, replacing the last frame's.
    /// `set_moving(shapes)` is [`set_moving_owned`](Self::set_moving_owned)
    /// with owner 0.
    pub fn set_moving(&mut self, shapes: Vec<Shape>) {
        self.set_moving_owned(shapes.into_iter().map(|shape| (0, shape)).collect());
    }

    /// This frame's moving shapes, each with the owner a ray reports,
    /// replacing the last frame's.
    pub fn set_moving_owned(&mut self, shapes: Vec<(Owner, Shape)>) {
        self.moving = shapes
            .into_iter()
            .filter_map(|(owner, shape)| Some((shape.bounds()?, shape, owner)))
            .map(|(bounds, shape, owner)| (shape, bounds, owner))
            .collect();
    }

    /// The `[x, z]` box the walker's feet stay inside, less its radius.
    pub fn set_limits(&mut self, limits: Option<[Vec2; 2]>) {
        self.limits = limits;
    }

    /// See [`set_limits`](Self::set_limits).
    #[must_use]
    pub fn limits(&self) -> Option<[Vec2; 2]> {
        self.limits
    }

    /// The height of the deck of a place with no ground under it, or `None` where the
    /// ground is a height field.
    pub fn set_deck(&mut self, deck: Option<f32>) {
        self.deck = deck;
    }

    /// How far over its deck a place's floor may stand, metres: zero for a deck
    /// that is one level, a kerb's height for a city whose pavements stand over
    /// its carriageways.
    pub fn set_deck_rise(&mut self, rise: f32) {
        self.deck_rise = rise.max(0.0);
    }

    /// See [`set_deck_rise`](Self::set_deck_rise).
    #[must_use]
    pub fn deck_rise(&self) -> f32 {
        self.deck_rise
    }

    /// See [`set_deck`](Self::set_deck).
    #[must_use]
    pub fn deck(&self) -> Option<f32> {
        self.deck
    }

    /// Every static shape, in no particular order.
    pub fn statics(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.iter().flatten().map(|placed| &placed.shape)
    }

    /// This frame's moving shapes.
    pub fn moving(&self) -> impl Iterator<Item = &Shape> {
        self.moving.iter().map(|(shape, ..)| shape)
    }

    /// The first shape or terrain the ray from `from` along unit `direction`
    /// meets within `max` metres.
    ///
    /// Static and moving shapes are found by their boxes and met by
    /// conservative advancement, to within a millimetre short of the surface.
    /// Terrain is marched in 5 cm steps and the crossing bisected four times,
    /// to about 3 mm. A ray that starts inside a shape meets it at once.
    pub fn cast_ray(&self, from: Vec3, direction: Vec3, max: f32) -> Option<RayHit> {
        self.cast(from, direction, max, true)
    }

    /// The floor under `(x, z)` near the height `near`: the top of whatever stands still
    /// there, a slab or a step or the ground, found from 1.2 m above `near` down to
    /// 0.4 m below it. Moving shapes are passed through, so a person can ask for the
    /// floor under their own feet.
    pub fn floor_near(&self, x: f32, z: f32, near: f32) -> Option<f32> {
        let from = Vec3::new(x, near + 1.2, z);
        self.cast(from, Vec3::NEG_Y, 1.6, false)
            .map(|hit| hit.point.y)
    }

    /// The same, through every element `skip` names by its instance and its own name:
    /// a floor a person stands on, where a bench is one they do not step up onto.
    #[must_use]
    pub fn floor_near_but(
        &self,
        x: f32,
        z: f32,
        near: f32,
        skip: &dyn Fn(&(String, String)) -> bool,
    ) -> Option<f32> {
        let from = Vec3::new(x, near + 1.2, z);
        self.cast_through(from, Vec3::NEG_Y, 1.6, false, Some(skip))
            .map(|hit| hit.point.y)
    }

    fn cast(&self, from: Vec3, direction: Vec3, max: f32, moving: bool) -> Option<RayHit> {
        self.cast_through(from, direction, max, moving, None)
    }

    /// A ray, through every element `skip` names.
    fn cast_through(
        &self,
        from: Vec3,
        direction: Vec3,
        max: f32,
        moving: bool,
        skip: Option<&dyn Fn(&(String, String)) -> bool>,
    ) -> Option<RayHit> {
        let direction = direction.normalize_or_zero();
        if direction == Vec3::ZERO || max.is_nan() || max <= 0.0 || !from.is_finite() {
            return None;
        }
        let end = from + direction * max;
        let segment = Bounds {
            min: from.min(end),
            max: from.max(end),
        };
        let mut best: Option<RayHit> = None;
        let mut limit = max;
        let mut meet = |shape: &Shape,
                        bounds: Bounds,
                        owner: Owner,
                        element: Option<&(String, String)>,
                        kind: HitKind,
                        limit: &mut f32| {
            let Some(start) = bounds.entry(from, direction, *limit) else {
                return;
            };
            if let Some((distance, normal)) = march(shape, from, direction, start, *limit)
                && distance <= *limit
            {
                *limit = distance;
                best = Some(RayHit {
                    distance,
                    point: from + direction * distance,
                    normal,
                    owner,
                    element: element.cloned(),
                    kind,
                });
            }
        };
        for index in self.indices_near(segment) {
            if let Some(placed) = self.shapes[index].as_ref().filter(|placed| {
                skip.zip(placed.element.as_ref())
                    .is_none_or(|(skip, element)| !skip(element))
            }) {
                meet(
                    &placed.shape,
                    placed.bounds,
                    placed.owner,
                    placed.element.as_ref(),
                    HitKind::Static,
                    &mut limit,
                );
            }
        }
        if moving {
            for (shape, bounds, owner) in &self.moving {
                meet(shape, *bounds, *owner, None, HitKind::Moving, &mut limit);
            }
        }
        if let Some(terrain) = self.march_terrain(from, direction, limit) {
            best = Some(terrain);
        }
        best
    }

    /// The ray against the height fields up to `max` metres.
    fn march_terrain(&self, from: Vec3, direction: Vec3, max: f32) -> Option<RayHit> {
        if self.fields.is_empty() {
            return None;
        }
        let below = |t: f32| {
            let p = from + direction * t;
            self.ground_owned(p.x, p.z)
                .is_some_and(|(height, ..)| p.y < height)
        };
        if below(0.0) {
            return self.terrain_hit(from, direction, 0.0);
        }
        let mut t = 0.0;
        while t < max {
            let next = (t + RAY_TERRAIN_STEP).min(max);
            if below(next) {
                let (mut above, mut under) = (t, next);
                for _ in 0..4 {
                    let middle = f32::midpoint(above, under);
                    if below(middle) {
                        under = middle;
                    } else {
                        above = middle;
                    }
                }
                return self.terrain_hit(from, direction, under);
            }
            t = next;
        }
        None
    }

    /// A ray's hit on terrain at `t` along it.
    fn terrain_hit(&self, from: Vec3, direction: Vec3, t: f32) -> Option<RayHit> {
        let point = from + direction * t;
        let (_, normal, owner) = self.ground_owned(point.x, point.z)?;
        Some(RayHit {
            distance: t,
            point,
            normal,
            owner,
            element: None,
            kind: HitKind::Terrain,
        })
    }

    /// The highest terrain under `(x, z)`, or `None` where no field is loaded.
    pub fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        self.ground(x, z).map(|(height, _)| height)
    }

    /// The highest terrain under `(x, z)` with its normal.
    fn ground(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.ground_owned(x, z)
            .map(|(height, normal, _)| (height, normal))
    }

    /// The highest terrain under `(x, z)` with its normal and its owner.
    fn ground_owned(&self, x: f32, z: f32) -> Option<(f32, Vec3, Owner)> {
        self.fields
            .iter()
            .filter_map(|field| {
                field
                    .ground(x, z)
                    .map(|(height, normal)| (height, normal, field.owner))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether anything at all (a field, or a static shape's box) lies under
    /// `(x, z)` within `depth` below `y`.
    pub fn anything_below(&self, x: f32, y: f32, z: f32, depth: f32) -> bool {
        if self
            .ground_at(x, z)
            .is_some_and(|ground| ground >= y - depth)
        {
            return true;
        }
        let column = Bounds {
            min: Vec3::new(x, y - depth, z),
            max: Vec3::new(x, y, z),
        };
        self.cells
            .get(&(cell_of(x), cell_of(z)))
            .into_iter()
            .flatten()
            .chain(&self.large)
            .filter_map(|&index| self.shapes[index].as_ref())
            .any(|placed| placed.bounds.meets(column))
    }

    /// The static shapes filed under the cells `bounds` covers, and every
    /// large one, each once.
    fn indices_near(&self, bounds: Bounds) -> Vec<usize> {
        let (x0, z0) = (cell_of(bounds.min.x), cell_of(bounds.min.z));
        let (x1, z1) = (cell_of(bounds.max.x), cell_of(bounds.max.z));
        let mut indices: Vec<usize> = self.large.clone();
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(list) = self.cells.get(&(x, z)) {
                    indices.extend(list);
                }
            }
        }
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// Every shape whose box meets `bounds`, static then moving.
    fn near(&self, bounds: Bounds) -> Vec<&Shape> {
        self.indices_near(bounds)
            .into_iter()
            .filter_map(|index| self.shapes[index].as_ref())
            .filter(|placed| placed.bounds.meets(bounds))
            .map(|placed| &placed.shape)
            .chain(
                self.moving
                    .iter()
                    .filter(|(_, b, _)| b.meets(bounds))
                    .map(|(shape, ..)| shape),
            )
            .collect()
    }
}

/// What a player asks for this step: `forward` and `right` in -1..=1, in the
/// walker's yaw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkInput {
    /// Forward, negative back.
    pub forward: f32,
    /// Right, negative left.
    pub right: f32,
    /// At [`WalkerSettings::run_speed`] rather than the walk.
    pub run: bool,
}

/// The walker's state. `feet` is the bottom of the capsule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// The bottom of the capsule, world metres.
    pub feet: Vec3,
    /// Metres a second.
    pub velocity: Vec3,
    /// Radians about +Y; zero looks along −Z, as a Bevy camera does.
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    /// Whether the last step ended standing on something.
    pub grounded: bool,
    /// Seconds since the walker last stood on ground; zero while it stands,
    /// and infinite before it has stood at all.
    pub airborne: f32,
    /// Seconds left on a jump press not yet spent.
    pub jump_wanted: f32,
    /// Whether this time off the ground began with a jump.
    pub jumped: bool,
    /// Risers still allowed to be stepped up before landing.
    pub air_steps_left: u8,
    /// What the last step did.
    pub events: StepEvents,
}

/// What one step did that a camera or a game wants to know.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepEvents {
    /// Metres a step up a riser lifted the feet, less what the snap dropped them.
    pub stepped: f32,
    /// The downward speed, m/s, the walker came onto the ground at; `None` if it did not land.
    pub landed: Option<f32>,
    /// Whether a jump left the ground.
    pub jumped: bool,
}

/// The fastest a walker falls, metres a second.
const TERMINAL: f32 = 30.0;

/// How much more than [`WalkerSettings::step_height`] a step up in the air
/// may lift the feet, metres: the clearance a push-out leaves, and a little.
/// On the ground the rounded foot also rides an edge a few centimetres over
/// the lifted feet; in the air that would put the reach above jump plus step.
const AIR_STEP_SLACK: f32 = 0.02;

/// The point `most` along the segment from `from` to `to`, and `to` when that
/// is nearer.
fn move_towards(from: Vec3, to: Vec3, most: f32) -> Vec3 {
    let gap = to - from;
    let length = gap.length();
    if length <= most || length < 1e-9 {
        to
    } else {
        from + gap * (most / length)
    }
}

/// How far within the radius a resting contact still counts, metres. A
/// push-out leaves the capsule 5 mm clear, so a walker standing on a floor
/// still touches it on the next step.
const SKIN: f32 = 0.01;

/// What a push-out leaves between the capsule and what it was pushed out of.
const CLEARANCE: f32 = 0.005;

/// The longest a step may be, seconds.
const LONGEST_STEP: f32 = 0.05;

/// How far below a walker with no ground under it something must be for it to
/// fall, metres.
const WAIT_DEPTH: f32 = 50.0;

impl Walker {
    /// A walker standing at `feet`, facing `yaw`, not yet on the ground.
    #[must_use]
    pub fn new(feet: Vec3, yaw: f32) -> Self {
        Self {
            feet,
            velocity: Vec3::ZERO,
            yaw,
            pitch: 0.0,
            grounded: false,
            // It has not stood yet, so it has no edge to jump from late.
            airborne: f32::INFINITY,
            jump_wanted: 0.0,
            jumped: false,
            air_steps_left: 0,
            events: StepEvents::default(),
        }
    }

    /// Ask for a jump; kept for [`WalkerSettings::jump_buffer`] seconds.
    pub fn press_jump(&mut self, settings: &WalkerSettings) {
        self.jump_wanted = settings.jump_buffer;
    }

    /// The eye, [`WalkerSettings::eye`] above the feet.
    #[must_use]
    pub fn eye(&self, settings: &WalkerSettings) -> Vec3 {
        self.feet + Vec3::Y * settings.eye
    }

    /// The horizontal velocity `input` asks for in the walker's yaw.
    fn wish(&self, input: WalkInput, settings: &WalkerSettings) -> Vec3 {
        let turn = Quat::from_rotation_y(self.yaw);
        let forward = turn * Vec3::NEG_Z;
        let right = turn * Vec3::X;
        let mut wish = forward * input.forward + right * input.right;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }
        let speed = if input.run {
            settings.run_speed
        } else {
            settings.walk_speed
        };
        wish * speed
    }

    /// Advance by `dt` seconds (clamped to 0.05).
    ///
    /// The step jumps if a press is waiting and the walker stands, or left
    /// the ground under [`WalkerSettings::coyote_time`] ago without jumping.
    /// It moves the horizontal speed toward the wish, on the ground at
    /// [`WalkerSettings::ground_accel`] or [`WalkerSettings::ground_friction`]
    /// and in the air at [`WalkerSettings::air_accel`], and falls under
    /// gravity while airborne. Both are integrated exactly for a constant
    /// acceleration, so a jump's arc is the same at any frame rate.
    ///
    /// It moves in substeps of at most [`WalkerSettings::max_substep`],
    /// horizontally then vertically. After each move the capsule is pushed
    /// out of what it went into, lifted onto terrain it sank under, and
    /// stepped up a riser that stopped it; in the air that step is allowed
    /// [`WalkerSettings::air_steps`] times before landing. A walker that left
    /// the ground this step without jumping is pulled down onto ground within
    /// [`WalkerSettings::snap`]. A walker with no terrain and nothing at all
    /// under it waits where it is: a chunk still streaming in never drops it
    /// through the world. [`Walker::events`] says what the step did.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        reason = "a substep count is between one and eight; the step reads best whole"
    )]
    pub fn step(
        &mut self,
        world: &CollisionWorld,
        input: WalkInput,
        dt: f32,
        settings: &WalkerSettings,
    ) {
        self.events = StepEvents::default();
        let dt = dt.clamp(0.0, LONGEST_STEP);
        if dt <= 0.0 {
            return;
        }
        let was_grounded = self.grounded;
        if was_grounded {
            self.airborne = 0.0;
            self.jumped = false;
            self.air_steps_left = settings.air_steps;
        }
        // `airborne` is the time off the ground when this step starts, so a
        // press is judged by when it was made, at any frame rate.
        let mut on_ground = was_grounded;
        if self.jump_wanted > 0.0
            && (on_ground || (self.airborne <= settings.coyote_time && !self.jumped))
        {
            self.velocity.y = settings.jump_speed();
            self.jumped = true;
            self.jump_wanted = 0.0;
            self.events.jumped = true;
            on_ground = false;
        }
        if !was_grounded {
            self.airborne += dt;
        }

        let wish = self.wish(input, settings);
        let before = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        let after = if on_ground {
            let rate = if wish.length_squared() < before.length_squared() {
                settings.ground_friction
            } else {
                settings.ground_accel
            };
            move_towards(before, wish, rate * dt)
        } else if wish != Vec3::ZERO {
            // A point on the segment is never faster than its faster end, so
            // the air steers and never builds speed.
            move_towards(before, wish, settings.air_accel * dt)
        } else {
            before
        };
        let vy0 = if on_ground { 0.0 } else { self.velocity.y };
        let (mut vy1, mut rise) = if on_ground {
            (0.0, 0.0)
        } else {
            let vy1 = (vy0 - settings.gravity * dt).max(-TERMINAL);
            (vy1, f32::midpoint(vy0, vy1) * dt)
        };
        if world.ground_at(self.feet.x, self.feet.z).is_none()
            && !world.anything_below(self.feet.x, self.feet.y, self.feet.z, WAIT_DEPTH)
        {
            vy1 = 0.0;
            rise = 0.0;
        }
        self.velocity = Vec3::new(after.x, vy1, after.z);
        // The mean of the speeds at either end: exact while the speed changes
        // at a constant rate, so a stop takes the same distance at any rate.
        let flat = (before + after) * (0.5 * dt);
        let travel = Vec3::new(flat.x, rise, flat.z);
        // The way a riser is stepped up: the way the player pushes, when that
        // is forward of the move, since a wall the walker slides along has
        // taken the push out of its speed.
        let heading = if wish.dot(flat) > 0.0 {
            wish.normalize_or_zero()
        } else {
            flat.normalize_or_zero()
        };

        let walkable = settings.max_slope.cos();
        let start = self.feet;
        let count = ((travel.length() / settings.max_substep).ceil() as usize).clamp(1, 8);
        let part = travel / count as f32;
        let mut grounded = false;
        for _ in 0..count {
            let mut contacts = Vec::new();
            self.move_horizontally(
                world,
                Vec3::new(part.x, 0.0, part.z),
                heading,
                // A walker that lands partway through a step is airborne
                // for the rest of it, so it cannot land and step up again in
                // one frame.
                !on_ground,
                settings,
                &mut contacts,
            );
            if part.y != 0.0 {
                self.feet.y += part.y;
                push_out(
                    world,
                    &mut self.feet,
                    &mut self.velocity,
                    settings,
                    Walls::Along,
                    &mut contacts,
                );
                lift_onto_terrain(
                    world,
                    &mut self.feet,
                    &mut self.velocity,
                    walkable,
                    &mut contacts,
                );
            }
            // A jump's first substep still touches the floor through the skin.
            grounded = contacts.iter().any(|normal| normal.y >= walkable) && self.velocity.y <= 0.0;
        }

        if on_ground && !grounded && self.velocity.y <= 0.0 {
            let mut probe = self.feet - Vec3::Y * settings.snap;
            let mut velocity = self.velocity;
            let mut contacts = Vec::new();
            push_out(
                world,
                &mut probe,
                &mut velocity,
                settings,
                Walls::Along,
                &mut contacts,
            );
            lift_onto_terrain(world, &mut probe, &mut velocity, walkable, &mut contacts);
            if contacts.iter().any(|normal| normal.y >= walkable) {
                self.events.stepped += probe.y - self.feet.y;
                // The snap takes the feet down and nothing else. Lowered, the
                // foot's round is under the top edge of the next slab down a
                // ramp, which then reads as a wall; taking the probe whole
                // pushed the walker back from it and took its speed, and it
                // stood still a step short of a lowered kerb.
                self.feet.y = probe.y;
                self.velocity.y = velocity.y;
                grounded = true;
            }
        }
        if grounded {
            self.velocity.y = 0.0;
        }
        if let Some([min, max]) = world.limits() {
            let low = min + Vec2::splat(settings.radius);
            let high = max - Vec2::splat(settings.radius);
            if self.feet.x < low.x {
                self.feet.x = low.x;
                self.velocity.x = self.velocity.x.max(0.0);
            } else if self.feet.x > high.x {
                self.feet.x = high.x;
                self.velocity.x = self.velocity.x.min(0.0);
            }
            if self.feet.z < low.y {
                self.feet.z = low.y;
                self.velocity.z = self.velocity.z.max(0.0);
            } else if self.feet.z > high.y {
                self.feet.z = high.y;
                self.velocity.z = self.velocity.z.min(0.0);
            }
        }
        if !was_grounded && grounded {
            // The speed at the moment of contact, from the height fallen this
            // step, rather than the speed at the step's end.
            let fallen = start.y - self.feet.y;
            let speed = (vy0 * vy0 + 2.0 * settings.gravity * fallen)
                .max(0.0)
                .sqrt()
                .min((-vy1).max(0.0));
            self.events.landed = Some(speed);
        }
        // A press still waiting when the walker lands is spent on the next
        // step, which starts on the ground; the landing step does not use up
        // its time.
        if !grounded {
            self.jump_wanted = (self.jump_wanted - dt).max(0.0);
        }
        self.grounded = grounded;
    }

    /// One substep's horizontal move, with the step up a riser along
    /// `heading` (a unit vector, or zero for along the move). `airborne`
    /// allows the step only while [`Walker::air_steps_left`] lasts, and uses
    /// one up.
    fn move_horizontally(
        &mut self,
        world: &CollisionWorld,
        offset: Vec3,
        heading: Vec3,
        airborne: bool,
        settings: &WalkerSettings,
        contacts: &mut Vec<Vec3>,
    ) {
        let start = self.feet;
        // A step up replaces the move the riser stopped, so it keeps the
        // speed the riser took: a walker runs up a flight of steps, or over a
        // ledge, without stumbling at each.
        let start_velocity = self.velocity;
        let walkable = settings.max_slope.cos();
        self.feet += offset;
        push_out(
            world,
            &mut self.feet,
            &mut self.velocity,
            settings,
            Walls::Across,
            contacts,
        );
        // On the ground, a push out of a hull lifts the feet up a ramp, or the
        // rounded foot over a nosing after a step; the eye smooths it as it
        // smooths the step. Terrain's lift is not counted: it is the ground
        // rolling, not a riser.
        let pushed = if airborne {
            0.0
        } else {
            (self.feet.y - start.y).max(0.0)
        };
        self.events.stepped += pushed;
        lift_onto_terrain(
            world,
            &mut self.feet,
            &mut self.velocity,
            walkable,
            contacts,
        );
        let length = offset.length();
        if length < 1e-6 || (airborne && self.air_steps_left == 0) {
            return;
        }
        let along = if heading == Vec3::ZERO {
            offset / length
        } else {
            heading
        };
        let progress = (self.feet - start).dot(along);
        let blocked = contacts.iter().any(|normal| normal.y < walkable);
        // Any move a wall took part of tries the step, not only one it all but
        // stopped. Sliding along a face keeps sin² of the angle from square,
        // half the move at 45° and three quarters at 60°, and a player meets
        // a step at whatever angle they walk.
        if progress >= 0.95 * length || !blocked {
            return;
        }
        let lifted = start + Vec3::Y * settings.step_height;
        if overlaps(world, lifted, settings) {
            return;
        }
        // Over the nosing by at least half the radius square to the riser, so
        // a walk's short substep still carries the foot onto the tread, then
        // down onto it a tenth of a metre at a time, stopping on the first
        // ground. Met at an angle, the carry along the walk is longer, up to
        // the radius. Half a radius along a walk at 60° from square is only a
        // quarter square to the riser, and leaves the foot on the nosing's
        // rounded edge, which is a wall.
        let square = contacts
            .iter()
            .filter(|normal| normal.y < walkable && normal.y > -0.5)
            .map(|normal| -along.dot(Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero()))
            .fold(0.0f32, f32::max);
        let over = if square > 0.0 {
            (settings.radius * 0.5 / square).min(settings.radius)
        } else {
            settings.radius * 0.5
        };
        let mut feet = lifted + along * length.max(over);
        let mut velocity = start_velocity;
        let mut ignored = Vec::new();
        push_out(
            world,
            &mut feet,
            &mut velocity,
            settings,
            Walls::Across,
            &mut ignored,
        );
        let mut landed = Vec::new();
        let mut descent = settings.step_height + 0.05;
        while descent > 0.0 {
            let drop = descent.min(0.1);
            descent -= drop;
            feet.y -= drop;
            landed.clear();
            push_out(
                world,
                &mut feet,
                &mut velocity,
                settings,
                Walls::Along,
                &mut landed,
            );
            lift_onto_terrain(world, &mut feet, &mut velocity, walkable, &mut landed);
            if landed.iter().any(|normal| normal.y >= walkable) {
                break;
            }
        }
        let stepped = (feet - start).dot(along);
        let on_ground = landed.iter().any(|normal| normal.y >= walkable);
        let within = !airborne || feet.y <= start.y + settings.step_height + AIR_STEP_SLACK;
        if on_ground && within && feet.y > start.y + 0.01 && stepped > progress + 1e-4 {
            self.events.stepped += feet.y - start.y - pushed;
            self.feet = feet;
            self.velocity = velocity;
            *contacts = landed;
            if airborne {
                self.air_steps_left = self.air_steps_left.saturating_sub(1);
            }
        }
    }
}

/// The capsule's core segment, bottom then top.
fn core(feet: Vec3, settings: &WalkerSettings) -> (Vec3, Vec3) {
    (
        feet + Vec3::Y * settings.radius,
        feet + Vec3::Y * (settings.height - settings.radius),
    )
}

/// The box around the capsule at `feet`.
fn capsule_bounds(feet: Vec3, settings: &WalkerSettings) -> Bounds {
    Bounds {
        min: feet - Vec3::new(settings.radius, 0.0, settings.radius),
        max: feet + Vec3::new(settings.radius, settings.height, settings.radius),
    }
}

/// Whether the capsule at `feet` overlaps any shape.
fn overlaps(world: &CollisionWorld, feet: Vec3, settings: &WalkerSettings) -> bool {
    let (a, b) = core(feet, settings);
    world
        .near(capsule_bounds(feet, settings))
        .into_iter()
        .any(|shape| {
            shape
                .distance(a, b)
                .is_none_or(|(distance, _)| distance < settings.radius)
        })
}

/// Take out of `velocity` what goes into a surface with `normal`.
fn slide(velocity: &mut Vec3, normal: Vec3) {
    let into = velocity.dot(normal);
    if into < 0.0 {
        *velocity -= normal * into;
    }
}

/// How [`push_out`] resolves a wall, a face steeper than
/// [`WalkerSettings::max_slope`]. Neither gives the velocity lift it did not
/// have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walls {
    /// Straight across, by what clears a plane with the wall's normal: a
    /// horizontal move, which a wall stops. The normal of a 55° face points
    /// up as well as out, so a push along it would turn a run's speed into
    /// the face into speed up it, and the walker would run up hulls that are
    /// walls. A face turned down, a ceiling or an overhang, still pushes
    /// along its normal, which takes lift away.
    Across,
    /// Along the wall's normal: a move down, which a wall turns aside. The
    /// probe that follows a stair down meets the nosing it leaves almost
    /// side on, and a push across would throw it forward off every step.
    Along,
}

/// Up to four passes: push the capsule out of every shape it went into, and
/// note each surface it touches.
fn push_out(
    world: &CollisionWorld,
    feet: &mut Vec3,
    velocity: &mut Vec3,
    settings: &WalkerSettings,
    walls: Walls,
    contacts: &mut Vec<Vec3>,
) {
    let radius = settings.radius;
    let walkable = settings.max_slope.cos();
    for _ in 0..4 {
        let shapes = world.near(capsule_bounds(*feet, settings).grown(0.1));
        let mut moved = false;
        for shape in shapes {
            let (a, b) = core(*feet, settings);
            if let Some((distance, normal)) = shape.distance(a, b) {
                if distance < radius + SKIN {
                    contacts.push(normal);
                }
                if distance < radius && normal.y >= walkable {
                    // Ground is resolved straight up, by what clears a plane
                    // with this normal, so a walker neither slides down a ramp
                    // it stands on nor rolls forward off the nosing of a stair.
                    *feet += Vec3::Y * ((radius - distance + CLEARANCE) / normal.y);
                    slide(velocity, Vec3::Y);
                    moved = true;
                } else if distance < radius {
                    let across = Vec3::new(normal.x, 0.0, normal.z);
                    let across_length = across.length();
                    if walls == Walls::Across && normal.y > 0.0 && across_length > 0.1 {
                        let across = across / across_length;
                        *feet += across * ((radius - distance + CLEARANCE) / across_length);
                        slide(velocity, across);
                    } else {
                        let rise = velocity.y;
                        *feet += normal * (radius - distance + CLEARANCE);
                        slide(velocity, normal);
                        velocity.y = velocity.y.min(rise.max(0.0));
                    }
                    moved = true;
                }
            } else {
                let (normal, travel) = least_way_out(shape, a, b, radius);
                *feet += normal * travel;
                contacts.push(normal);
                slide(velocity, normal);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// For a core inside a shape: whichever of ±X, ±Z and +Y needs the least
/// travel to clear the shape plus the radius, and that travel.
fn least_way_out(shape: &Shape, a: Vec3, b: Vec3, radius: f32) -> (Vec3, f32) {
    [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::Y]
        .into_iter()
        .map(|direction| {
            let nearest = a.dot(direction).min(b.dot(direction));
            (
                direction,
                shape.support(direction) - nearest + radius + CLEARANCE,
            )
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .unwrap_or((Vec3::Y, 0.0))
}

/// Lift feet that sank under the terrain onto it, and note the terrain as a
/// contact when they stand on it.
///
/// The lift takes only the speed the terrain stops. Walkable terrain stops a
/// fall and nothing else, so a walker keeps its speed up a bank; sliding
/// along the slope's normal would take a quarter of a run's speed up a 30°
/// bank every step. Steeper terrain stops speed into it like a wall, and
/// turns a fall into a slide down it, with no lift the walker did not have.
fn lift_onto_terrain(
    world: &CollisionWorld,
    feet: &mut Vec3,
    velocity: &mut Vec3,
    walkable: f32,
    contacts: &mut Vec<Vec3>,
) {
    let Some((ground, normal)) = world.ground(feet.x, feet.z) else {
        return;
    };
    if feet.y < ground {
        feet.y = ground;
        if normal.y >= walkable {
            slide(velocity, Vec3::Y);
        } else {
            let rise = velocity.y;
            slide(
                velocity,
                Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero(),
            );
            slide(velocity, normal);
            velocity.y = velocity.y.min(rise.max(0.0));
        }
        contacts.push(normal);
    } else if feet.y < ground + SKIN {
        contacts.push(normal);
    }
}

/// The closest points of segments `a`–`b` and `c`–`d`, on the first then
/// the second.
#[allow(
    clippy::many_single_char_names,
    reason = "the textbook's names for two segments and their parameters"
)]
fn closest_between_segments(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> (Vec3, Vec3) {
    let (a, b, c, d) = (a.as_dvec3(), b.as_dvec3(), c.as_dvec3(), d.as_dvec3());
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, vv, uv, uw, vw) = (u.dot(u), v.dot(v), u.dot(v), u.dot(w), v.dot(w));
    let eps = 1e-12;
    let (s, t) = if uu <= eps && vv <= eps {
        (0.0, 0.0)
    } else if uu <= eps {
        (0.0, (vw / vv).clamp(0.0, 1.0))
    } else if vv <= eps {
        ((-uw / uu).clamp(0.0, 1.0), 0.0)
    } else {
        let denominator = uu * vv - uv * uv;
        let mut s = if denominator > eps {
            ((uv * vw - vv * uw) / denominator).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut t = (uv * s + vw) / vv;
        if t < 0.0 {
            t = 0.0;
            s = (-uw / uu).clamp(0.0, 1.0);
        } else if t > 1.0 {
            t = 1.0;
            s = ((uv - uw) / uu).clamp(0.0, 1.0);
        }
        (s, t)
    };
    ((a + u * s).as_vec3(), (c + v * t).as_vec3())
}

/// The GJK loop's tolerance, metres.
const TOLERANCE: f64 = 1e-5;

/// Closest distance between segment `a`–`b` and the hull of `points`, with
/// the unit direction from the hull to the segment; `None` when they overlap.
/// GJK, 32 iterations, tolerance 1e-5 m.
///
/// The work is done in `f64` about the segment's midpoint, so a hull a few
/// hundred metres from the world origin is measured as finely as one at it.
/// A flat hull, a hull of one point and a hull with repeated points are
/// measured as the shapes they are. An empty hull is infinitely far.
pub fn segment_hull_distance(a: Vec3, b: Vec3, points: &[Vec3]) -> Option<(f32, Vec3)> {
    let Some(&first) = points.first() else {
        return Some((f32::INFINITY, Vec3::Y));
    };
    let origin = (a + b) * 0.5;
    let (sa, sb) = ((a - origin).as_dvec3(), (b - origin).as_dvec3());
    let local = |p: Vec3| (p - origin).as_dvec3();
    // A point of the segment less a point of the hull, farthest along `d`.
    let support = |d: DVec3| {
        let on_segment = if sa.dot(d) >= sb.dot(d) { sa } else { sb };
        let mut best = local(first);
        let mut best_dot = -best.dot(d);
        for &p in &points[1..] {
            let q = local(p);
            let along = -q.dot(d);
            if along > best_dot {
                best_dot = along;
                best = q;
            }
        }
        on_segment - best
    };

    let mut simplex: Vec<DVec3> = vec![sa - local(first)];
    let mut v = simplex[0];
    for _ in 0..32 {
        let vv = v.length_squared();
        if vv < 1e-14 {
            return None;
        }
        let w = support(-v);
        if vv - v.dot(w) <= TOLERANCE * vv.sqrt() {
            break;
        }
        simplex.push(w);
        let (closest, kept) = closest_on_simplex(&simplex)?;
        if closest.length_squared() >= vv {
            break;
        }
        simplex = kept;
        v = closest;
    }
    let distance = v.length();
    if distance < 1e-7 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a distance between colliders a walker meets is a few metres"
    )]
    Some((distance as f32, (v / distance).as_vec3()))
}

/// The point of the simplex nearest the origin and the smallest face of it
/// that point lies on; `None` when the origin is inside a tetrahedron.
fn closest_on_simplex(simplex: &[DVec3]) -> Option<(DVec3, Vec<DVec3>)> {
    match *simplex {
        [p] => Some((p, vec![p])),
        [p, q] => Some(closest_on_segment(p, q)),
        [p, q, r] => Some(closest_on_triangle(p, q, r)),
        [p, q, r, s] => closest_on_tetrahedron(p, q, r, s),
        _ => None,
    }
}

fn closest_on_segment(p: DVec3, q: DVec3) -> (DVec3, Vec<DVec3>) {
    let edge = q - p;
    let length = edge.length_squared();
    if length < 1e-18 {
        return (p, vec![p]);
    }
    let t = -p.dot(edge) / length;
    if t <= 0.0 {
        (p, vec![p])
    } else if t >= 1.0 {
        (q, vec![q])
    } else {
        (p + edge * t, vec![p, q])
    }
}

/// The nearest of several candidates.
fn nearest(candidates: impl IntoIterator<Item = (DVec3, Vec<DVec3>)>) -> (DVec3, Vec<DVec3>) {
    candidates
        .into_iter()
        .min_by(|x, y| x.0.length_squared().total_cmp(&y.0.length_squared()))
        .unwrap_or((DVec3::ZERO, Vec::new()))
}

/// Ericson's closest point on a triangle to the origin, by Voronoi region.
/// A triangle with no area is measured as its three edges.
#[allow(
    clippy::many_single_char_names,
    reason = "Ericson's names for the corners and barycentrics"
)]
fn closest_on_triangle(a: DVec3, b: DVec3, c: DVec3) -> (DVec3, Vec<DVec3>) {
    let (ab, ac) = (b - a, c - a);
    let scale = ab.length_squared().max(ac.length_squared());
    if ab.cross(ac).length_squared() <= 1e-12 * scale * scale {
        return nearest([
            closest_on_segment(a, b),
            closest_on_segment(b, c),
            closest_on_segment(a, c),
        ]);
    }
    let (d1, d2) = (ab.dot(-a), ac.dot(-a));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, vec![a]);
    }
    let (d3, d4) = (ab.dot(-b), ac.dot(-b));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, vec![b]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, vec![a, b]);
    }
    let (d5, d6) = (ab.dot(-c), ac.dot(-c));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, vec![c]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, vec![a, c]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, vec![b, c]);
    }
    let denominator = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denominator, vc * denominator);
    (a + ab * v + ac * w, vec![a, b, c])
}

/// The closest point of a tetrahedron to the origin, `None` when the origin
/// is inside it. A tetrahedron with no volume is measured as its faces.
fn closest_on_tetrahedron(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> Option<(DVec3, Vec<DVec3>)> {
    let faces = [(a, b, c, d), (a, c, d, b), (a, d, b, c), (b, d, c, a)];
    let scale = [b - a, c - a, d - a]
        .iter()
        .map(|edge| edge.length())
        .fold(0.0, f64::max);
    let volume = (b - a).cross(c - a).dot(d - a);
    if volume.abs() <= 1e-9 * scale * scale * scale {
        return Some(nearest(
            faces.map(|(p, q, r, _)| closest_on_triangle(p, q, r)),
        ));
    }
    let mut outside = Vec::new();
    for (p, q, r, opposite) in faces {
        let normal = (q - p).cross(r - p);
        let origin_side = (-p).dot(normal);
        let opposite_side = (opposite - p).dot(normal);
        if origin_side * opposite_side < 0.0 {
            outside.push(closest_on_triangle(p, q, r));
        }
    }
    if outside.is_empty() {
        return None;
    }
    Some(nearest(outside))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small seeded generator, so the cases are the same on every run.
    struct Seeded(u64);

    impl Seeded {
        #[allow(
            clippy::cast_precision_loss,
            reason = "24 random bits fit an f32 exactly"
        )]
        fn unit(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn within(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.unit()
        }

        fn point(&mut self, half: f32) -> Vec3 {
            Vec3::new(
                self.within(-half, half),
                self.within(-half, half),
                self.within(-half, half),
            )
        }
    }

    fn corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
        (0..8)
            .map(|corner| {
                Vec3::new(
                    if corner & 1 == 0 { min.x } else { max.x },
                    if corner & 2 == 0 { min.y } else { max.y },
                    if corner & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect()
    }

    fn cuboid(min: Vec3, max: Vec3) -> Shape {
        Shape::Points(corners(min, max).into())
    }

    /// The distance from segment `a`–`b` to the box `min`–`max`, exactly: the
    /// squared distance is a quadratic in the segment's parameter between
    /// the points where the segment crosses a face plane, so each piece is
    /// minimised in closed form.
    fn segment_box_distance(a: Vec3, b: Vec3, min: Vec3, max: Vec3) -> f64 {
        let (a, b, min, max) = (a.as_dvec3(), b.as_dvec3(), min.as_dvec3(), max.as_dvec3());
        let direction = b - a;
        let mut breaks = vec![0.0, 1.0];
        for axis in 0..3 {
            if direction[axis].abs() > 1e-15 {
                for plane in [min[axis], max[axis]] {
                    let t = (plane - a[axis]) / direction[axis];
                    if t > 0.0 && t < 1.0 {
                        breaks.push(t);
                    }
                }
            }
        }
        breaks.sort_by(f64::total_cmp);
        let squared = |t: f64| {
            let p = a + direction * t;
            (0..3)
                .map(|axis| {
                    let gap = (min[axis] - p[axis]).max(p[axis] - max[axis]).max(0.0);
                    gap * gap
                })
                .sum::<f64>()
        };
        let mut best = f64::INFINITY;
        for pair in breaks.windows(2) {
            let (t0, t1) = (pair[0], pair[1]);
            let middle = a + direction * f64::midpoint(t0, t1);
            // On this piece each axis is below, inside or above the box.
            let (mut quadratic, mut linear) = (0.0, 0.0);
            for axis in 0..3 {
                let plane = if middle[axis] < min[axis] {
                    Some(min[axis])
                } else if middle[axis] > max[axis] {
                    Some(max[axis])
                } else {
                    None
                };
                if let Some(plane) = plane {
                    let offset = a[axis] - plane;
                    quadratic += direction[axis] * direction[axis];
                    linear += 2.0 * direction[axis] * offset;
                }
            }
            let mut candidates = vec![t0, t1];
            if quadratic > 1e-15 {
                candidates.push((-linear / (2.0 * quadratic)).clamp(t0, t1));
            }
            for t in candidates {
                best = best.min(squared(t));
            }
        }
        best.sqrt()
    }

    #[test]
    fn segment_hull_distance_is_the_box_distance() {
        let mut random = Seeded(0x5eed_0005);
        let boxes = [
            (Vec3::new(-0.7, -0.4, -1.1), Vec3::new(0.7, 0.4, 1.1)),
            // A slab with no thickness, and a single point (eight times over).
            (Vec3::new(-1.0, 0.2, -0.5), Vec3::new(1.0, 0.2, 0.5)),
            (Vec3::new(0.3, -0.2, 0.1), Vec3::new(0.3, -0.2, 0.1)),
        ];
        let (mut met, mut apart) = (0, 0);
        for (min, max) in boxes {
            // Far from the world's origin, where f32 is coarse.
            let offset = Vec3::new(250.0, 12.0, 140.0);
            let points = corners(min + offset, max + offset);
            for _ in 0..200 {
                let (a, b) = (random.point(2.5), random.point(2.5));
                let exact = segment_box_distance(a, b, min, max);
                let measured = segment_hull_distance(a + offset, b + offset, &points);
                if exact < 1e-4 {
                    if exact < 1e-9 {
                        assert!(measured.is_none(), "{a} {b}: they meet, got {measured:?}");
                        met += 1;
                    }
                    continue;
                }
                let (distance, direction) = measured
                    .unwrap_or_else(|| panic!("{a} {b}: {exact} apart, reported overlapping"));
                assert!(
                    (f64::from(distance) - exact).abs() < 1e-4,
                    "{a} {b}: {distance} against {exact}"
                );
                assert!((direction.length() - 1.0).abs() < 1e-4);
                apart += 1;
            }
        }
        assert!(met > 20 && apart > 300, "{met} met, {apart} apart");
    }

    /// A walker over `world`, stepped `seconds` at 60 Hz with `input`, with
    /// `each` told every step.
    fn run(
        walker: &mut Walker,
        world: &CollisionWorld,
        input: WalkInput,
        seconds: f32,
        dt: f32,
        mut each: impl FnMut(&Walker),
    ) {
        let settings = WalkerSettings::default();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a test runs a few hundred steps"
        )]
        let steps = (seconds / dt).round() as usize;
        for _ in 0..steps {
            walker.step(world, input, dt, &settings);
            each(walker);
        }
    }

    const HZ: f32 = 1.0 / 60.0;

    /// A `cols` × `rows` field of 1 m cells from `origin`, heights by
    /// `(column, row)`.
    fn field(
        origin: DVec3,
        cols: u32,
        rows: u32,
        height: impl Fn(u32, u32) -> f32,
    ) -> PropCollider {
        PropCollider::HeightField {
            origin,
            cell_size: [1.0, 1.0],
            cols,
            rows,
            heights: (0..rows)
                .flat_map(|row| (0..cols).map(move |col| (col, row)))
                .map(|(col, row)| height(col, row))
                .collect(),
        }
    }

    fn flat_world(y: f64) -> CollisionWorld {
        let mut world = CollisionWorld::new();
        world.add_prop_collider(
            1,
            &field(DVec3::new(-32.0, y, -32.0), 65, 65, |_, _| 0.0),
            Affine3A::IDENTITY,
            0.75,
        );
        world
    }

    /// Facing +X, along which every test but the doors walks.
    const EAST: f32 = -std::f32::consts::FRAC_PI_2;

    const AHEAD: WalkInput = WalkInput {
        forward: 1.0,
        right: 0.0,
        run: false,
    };

    const RUN: WalkInput = WalkInput {
        forward: 1.0,
        right: 0.0,
        run: true,
    };

    #[test]
    fn a_walker_lands_on_a_height_field_and_stays() {
        let world = flat_world(2.0);
        let mut walker = Walker::new(Vec3::new(0.0, 5.0, 0.0), 0.0);
        run(&mut walker, &world, WalkInput::default(), 2.0, HZ, |_| {});
        assert!((walker.feet.y - 2.0).abs() < 0.01, "{}", walker.feet);
        assert!(walker.grounded);
        let landed = walker.feet;
        run(&mut walker, &world, WalkInput::default(), 2.0, HZ, |w| {
            assert!(w.grounded);
        });
        assert!(
            walker.feet.distance(landed) < 1e-4,
            "{} then {}",
            landed,
            walker.feet
        );
    }

    #[test]
    fn a_walker_climbs_a_slope_it_may_and_not_a_wall() {
        let settings = WalkerSettings::default();
        let rise = 30f32.to_radians().tan();
        let mut world = CollisionWorld::new();
        #[allow(clippy::cast_precision_loss, reason = "a column index under 64")]
        let ramp = field(DVec3::new(0.0, 0.0, -10.0), 41, 21, |col, _| {
            col as f32 * rise
        });
        world.add_prop_collider(1, &ramp, Affine3A::IDENTITY, 0.75);
        let mut walker = Walker::new(Vec3::new(2.0, 2.0 * rise, 0.0), EAST);
        run(&mut walker, &world, RUN, 3.0, HZ, |_| {});
        let climbed = walker.feet.x - 2.0;
        assert!(
            climbed > 0.8 * settings.run_speed * 3.0,
            "{climbed} m in 3 s up the slope"
        );
        assert!((walker.feet.y - walker.feet.x * rise).abs() < 0.05);

        // A wall along Z with its face at x = 4.85, walked into at 45°.
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(4.85, 0.0, -30.0), Vec3::new(5.15, 3.0, 30.0)),
        );
        let mut walker = Walker::new(Vec3::new(3.0, 0.0, 0.0), -3.0 * std::f32::consts::FRAC_PI_4);
        let mut nearest = f32::INFINITY;
        let mut track = Vec::new();
        run(&mut walker, &world, AHEAD, 6.0, HZ, |w| {
            nearest = nearest.min(4.85 - w.feet.x);
            track.push(w.feet);
        });
        assert!(nearest >= 0.29, "came {nearest} m from the face");
        // The last three seconds, all of them against the wall.
        let (from, to) = (track[track.len() - 180], track[track.len() - 1]);
        let slide = (to.z - from.z) / 3.0;
        let expected = 0.6 * settings.walk_speed * std::f32::consts::FRAC_1_SQRT_2;
        assert!(slide > expected, "slid {slide} m/s, wanted over {expected}");
        assert!(4.85 - to.x < 0.32, "{to} is not against the wall");

        // A convex wedge 3 m high, its face just steeper than `max_slope`
        // and steeper again, run at square from 1 m out for 10 s at three
        // frame rates. A push out along such a face's normal would run the
        // walker to the top of each.
        for degrees in [52.0f32, 55.0, 60.0, 65.0] {
            let run_in = 3.0 / degrees.to_radians().tan();
            let wedge = [-10.0, 10.0].into_iter().flat_map(|z| {
                [
                    Vec3::new(0.0, 0.0, z),
                    Vec3::new(run_in, 0.0, z),
                    Vec3::new(run_in, 3.0, z),
                ]
            });
            let mut world = flat_world(0.0);
            world.add(2, Shape::Points(wedge.collect()));
            for dt in [0.05, HZ, 1.0 / 144.0] {
                let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), EAST);
                let mut highest = 0.0f32;
                run(&mut walker, &world, RUN, 10.0, dt, |w| {
                    highest = highest.max(w.feet.y);
                });
                assert!(
                    highest < settings.step_height,
                    "ran {highest} m up a {degrees}° face at {dt} s a step"
                );
                assert!(
                    walker.feet.x > -0.4,
                    "never reached the {degrees}° face: {}",
                    walker.feet
                );
            }
        }
    }

    #[test]
    fn a_walker_never_passes_a_thin_wall_at_a_run() {
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(4.925, 0.0, -5.0), Vec3::new(5.075, 3.0, 5.0)),
        );
        let mut walker = Walker::new(Vec3::new(3.0, 0.0, 0.0), EAST);
        let mut farthest = f32::NEG_INFINITY;
        run(&mut walker, &world, RUN, 2.0, 0.05, |w| {
            farthest = farthest.max(w.feet.x);
        });
        assert!(farthest < 5.0, "the capsule's axis reached x = {farthest}");
        assert!(farthest > 4.5, "it never reached the wall: {farthest}");
    }

    #[test]
    fn a_walker_falling_at_terminal_speed_lands_on_a_thin_slab() {
        // 30 m/s at 20 Hz is 1.5 m a frame, cut into eight substeps of
        // 0.19 m: less than the radius, so no substep carries the core past
        // a slab 5 cm thick.
        let mut world = CollisionWorld::new();
        world.add(
            2,
            cuboid(Vec3::new(-5.0, 9.95, -5.0), Vec3::new(5.0, 10.0, 5.0)),
        );
        world.add(
            3,
            cuboid(Vec3::new(-50.0, -1.0, -50.0), Vec3::new(50.0, 0.0, 50.0)),
        );
        for dt in [0.05, HZ] {
            let mut walker = Walker::new(Vec3::new(0.0, 40.0, 0.0), 0.0);
            walker.velocity.y = -30.0;
            run(&mut walker, &world, WalkInput::default(), 3.0, dt, |_| {});
            assert!(
                walker.grounded && (walker.feet.y - 10.0).abs() < 0.01,
                "fell through to {} at {dt} s a step",
                walker.feet
            );
        }

        // The tall capsule's 1.2 m core would catch the slab even in one
        // move of 1.5 m. A ball 0.6 m across holds the substeps: it spans
        // 0.65 m with the slab, so one move a frame passes it from most
        // heights.
        let ball = WalkerSettings {
            height: 0.6,
            eye: 0.5,
            ..WalkerSettings::default()
        };
        for phase in 0..5u8 {
            let mut walker = Walker::new(Vec3::new(0.0, 40.0 + 0.3 * f32::from(phase), 0.0), 0.0);
            walker.velocity.y = -30.0;
            for _ in 0..60 {
                walker.step(&world, WalkInput::default(), 0.05, &ball);
            }
            assert!(
                walker.grounded && (walker.feet.y - 10.0).abs() < 0.01,
                "a ball fell through to {}",
                walker.feet
            );
        }
    }

    /// Ten 0.18 m risers on 0.28 m treads from x = 0, as solid blocks, and a
    /// 2 m landing at the top.
    fn stair() -> CollisionWorld {
        let mut world = flat_world(0.0);
        let end = 10.0 * 0.28 + 2.0;
        for step in 1..=10u8 {
            let front = f32::from(step - 1) * 0.28;
            world.add(
                2,
                cuboid(
                    Vec3::new(front, -0.5, -1.0),
                    Vec3::new(end, f32::from(step) * 0.18, 1.0),
                ),
            );
        }
        world
    }

    #[test]
    fn a_walker_steps_up_a_stair_and_not_a_ledge() {
        let world = stair();
        let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), EAST);
        let mut reached = None;
        let mut time = 0.0;
        run(&mut walker, &world, AHEAD, 5.0, HZ, |w| {
            time += HZ;
            if reached.is_none() && w.feet.x > 9.0 * 0.28 && (w.feet.y - 1.8).abs() < 0.02 {
                reached = Some(time);
            }
        });
        assert!(reached.is_some(), "ended at {}", walker.feet);

        // A kerb above the capsule's rounded foot, which only the step up
        // climbs: the foot rides over a riser lower than its radius.
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(0.0, 0.0, -1.0), Vec3::new(6.0, 0.35, 1.0)),
        );
        let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), EAST);
        run(&mut walker, &world, AHEAD, 2.0, HZ, |_| {});
        assert!(
            walker.feet.x > 0.5 && (walker.feet.y - 0.35).abs() < 0.02,
            "stopped at {} below a 0.35 m kerb",
            walker.feet
        );

        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(0.0, 0.0, -1.0), Vec3::new(2.0, 0.6, 1.0)),
        );
        let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), EAST);
        run(&mut walker, &world, AHEAD, 5.0, HZ, |w| {
            assert!(w.feet.x < -0.29 && w.feet.y < 0.05, "{}", w.feet);
        });

        // Kerbs 30 m deep and 120 m long met at an angle from square: the
        // stair's riser, the cottage porch step, the keep's postern step and
        // the tall kerb above. A step tried only when a move kept under half
        // its length would slide along every one of them at 45° and more.
        for rise in [0.18, 0.22, 0.26, 0.35] {
            let mut world = flat_world(0.0);
            world.add(
                2,
                cuboid(Vec3::new(0.0, 0.0, -60.0), Vec3::new(30.0, rise, 60.0)),
            );
            for degrees in [0.0f32, 30.0, 45.0, 60.0] {
                for input in [AHEAD, RUN] {
                    let yaw = EAST + degrees.to_radians();
                    let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), yaw);
                    run(&mut walker, &world, input, 4.0, HZ, |_| {});
                    assert!(
                        walker.feet.x > 0.0 && (walker.feet.y - rise).abs() < 0.02,
                        "stopped at {} below a {rise} m kerb met at {degrees}°, run {}",
                        walker.feet,
                        input.run
                    );
                }
            }
        }
    }

    #[test]
    fn a_walker_follows_a_stair_down() {
        let world = stair();
        let mut walker = Walker::new(Vec3::new(4.0, 1.8, 0.0), -EAST);
        let settings = WalkerSettings::default();
        // Settle on the landing first.
        run(&mut walker, &world, WalkInput::default(), 0.5, HZ, |_| {});
        assert!(walker.grounded && (walker.feet.y - 1.8).abs() < 0.01);
        let (mut on_stair, mut grounded) = (0, 0);
        run(&mut walker, &world, AHEAD, 3.0, HZ, |w| {
            if (0.0..2.8).contains(&w.feet.x) {
                on_stair += 1;
                grounded += usize::from(w.grounded);
            }
        });
        assert!(
            walker.feet.x < -0.5 && walker.feet.y.abs() < 0.01,
            "{}",
            walker.feet
        );
        assert!(on_stair > 60, "{on_stair} steps on the stair");
        assert!(
            grounded * 10 >= on_stair * 9,
            "grounded on {grounded} of {on_stair} steps down a {} m stair",
            settings.step_height
        );
    }

    /// A wall across Z at z = 5 with a 1 m doorway between x = ±0.5.
    fn doorway() -> CollisionWorld {
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(-10.0, 0.0, 4.9), Vec3::new(-0.5, 3.0, 5.1)),
        );
        world.add(
            2,
            cuboid(Vec3::new(0.5, 0.0, 4.9), Vec3::new(10.0, 3.0, 5.1)),
        );
        world
    }

    /// A 1.0 × 2.1 × 0.05 m leaf hung on the doorway's x = −0.5 jamb, turned
    /// `angle` about it.
    fn leaf(angle: f32) -> Shape {
        let hinge = Vec3::new(-0.5, 0.0, 5.0);
        let turn = Quat::from_rotation_y(angle);
        let points: Vec<Vec3> = corners(Vec3::new(0.0, 0.0, -0.025), Vec3::new(1.0, 2.1, 0.025))
            .into_iter()
            .map(|p| hinge + turn * p)
            .collect();
        Shape::Points(points.into())
    }

    /// Facing +Z.
    const SOUTH: f32 = std::f32::consts::PI;

    #[test]
    fn a_shut_door_blocks_and_an_open_one_does_not() {
        let mut world = doorway();
        world.set_moving(vec![leaf(0.0)]);
        let mut walker = Walker::new(Vec3::new(0.0, 0.0, 0.0), SOUTH);
        run(&mut walker, &world, AHEAD, 5.0, HZ, |_| {});
        let gap = 4.975 - walker.feet.z;
        assert!((gap - 0.3).abs() < 0.01, "stopped {gap} m from the leaf");

        world.set_moving(vec![leaf(1.6)]);
        let mut walker = Walker::new(Vec3::new(0.0, 0.0, 0.0), SOUTH);
        run(&mut walker, &world, AHEAD, 5.0, HZ, |_| {});
        assert!(walker.feet.z > 6.0, "stopped at {}", walker.feet);
    }

    #[test]
    fn a_person_in_the_way_stops_the_walker_at_arms_length() {
        // The capsule the people module stands for a person: shins to shoulders.
        let girth = 0.26;
        let person = |z: f32| Shape::Round {
            a: Vec3::new(0.0, girth + 0.1, z),
            b: Vec3::new(0.0, 1.45, z),
            radius: girth,
        };
        let mut world = flat_world(0.0);
        world.set_moving_owned(vec![(7, person(3.0))]);
        let mut walker = Walker::new(Vec3::new(0.0, 0.0, 0.0), SOUTH);
        run(&mut walker, &world, AHEAD, 5.0, HZ, |_| {});
        let gap = 3.0 - walker.feet.z;
        assert!(
            (gap - (girth + 0.3)).abs() < 0.02,
            "stopped {gap} m from the middle of them"
        );
        // And with nobody there, walks on.
        world.set_moving_owned(Vec::new());
        run(&mut walker, &world, AHEAD, 2.0, HZ, |_| {});
        assert!(walker.feet.z > 4.0, "stopped at {}", walker.feet);
    }

    #[test]
    fn small_round_props_do_not_block_and_trunks_do() {
        let settings = WalkerSettings::default();
        let mut world = flat_world(0.0);
        world.add_prop_collider(
            3,
            &PropCollider::Sphere {
                center: DVec3::new(0.0, 0.5, 5.0),
                radius: 0.5,
            },
            Affine3A::IDENTITY,
            settings.soft_sphere,
        );
        assert_eq!(world.statics().count(), 0);
        let mut walker = Walker::new(Vec3::ZERO, SOUTH);
        run(&mut walker, &world, AHEAD, 4.0, HZ, |_| {});
        assert!(
            walker.feet.z > 6.0,
            "a shrub stopped the walker at {}",
            walker.feet
        );

        let mut world = flat_world(0.0);
        world.add_prop_collider(
            3,
            &PropCollider::Cylinder {
                base: DVec3::new(0.0, 0.0, 5.0),
                height: 8.0,
                radius: 0.3,
            },
            Affine3A::IDENTITY,
            settings.soft_sphere,
        );
        let mut walker = Walker::new(Vec3::ZERO, SOUTH);
        run(&mut walker, &world, AHEAD, 4.0, HZ, |_| {});
        assert!(
            walker.feet.z < 4.41,
            "a trunk let the walker to {}",
            walker.feet
        );
    }

    #[test]
    fn a_walker_with_nothing_below_does_not_fall() {
        let mut world = CollisionWorld::new();
        let start = Vec3::new(0.0, 1.0, 0.0);
        let mut walker = Walker::new(start, 0.0);
        run(&mut walker, &world, WalkInput::default(), 2.0, HZ, |_| {});
        assert_eq!(walker.feet, start);
        assert!(!walker.grounded);

        world.add_prop_collider(
            1,
            &field(DVec3::new(-32.0, 0.0, -32.0), 65, 65, |_, _| 0.0),
            Affine3A::IDENTITY,
            0.75,
        );
        let mut landed = None;
        let mut time = 0.0;
        run(&mut walker, &world, WalkInput::default(), 1.0, HZ, |w| {
            time += HZ;
            if landed.is_none() && w.grounded {
                landed = Some(time);
            }
        });
        assert!(
            landed.is_some() && walker.feet.y.abs() < 0.01,
            "{}",
            walker.feet
        );
    }

    #[test]
    fn a_removed_owner_takes_its_shapes_and_ground_with_it() {
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(1.0, 0.0, 1.0), Vec3::new(2.0, 1.0, 2.0)),
        );
        world.add(
            2,
            cuboid(Vec3::new(-40.0, 0.0, -40.0), Vec3::new(40.0, 1.0, 40.0)),
        );
        assert_eq!(world.statics().count(), 2);
        assert!(world.anything_below(1.5, 3.0, 1.5, 2.5));
        world.remove(2);
        assert_eq!(world.statics().count(), 0);
        assert!(!world.anything_below(1.5, 30.0, 1.5, 2.5));
        assert_eq!(world.ground_at(0.0, 0.0), Some(0.0));
        world.remove(1);
        assert_eq!(world.ground_at(0.0, 0.0), None);
    }

    /// The frame rates every rate test runs at: 20, 60 and 144 Hz.
    const RATES: [f32; 3] = [0.05, HZ, 1.0 / 144.0];

    /// Steps in `seconds` at `dt`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a test runs a few hundred steps"
    )]
    fn steps(seconds: f32, dt: f32) -> usize {
        (seconds / dt).round() as usize
    }

    /// A walker that has settled on the ground at `feet`, facing `yaw`.
    fn standing(world: &CollisionWorld, feet: Vec3, yaw: f32) -> Walker {
        let mut walker = Walker::new(feet, yaw);
        run(&mut walker, world, WalkInput::default(), 0.5, HZ, |_| {});
        assert!(walker.grounded, "never stood at {}", walker.feet);
        walker
    }

    const STILL: WalkInput = WalkInput {
        forward: 0.0,
        right: 0.0,
        run: true,
    };

    const BACK: WalkInput = WalkInput {
        forward: -1.0,
        right: 0.0,
        run: true,
    };

    #[test]
    fn a_jump_rises_its_height_and_lands_on_time_at_any_rate() {
        let settings = WalkerSettings::default();
        let world = flat_world(0.0);
        let (v0, g) = (settings.jump_speed(), settings.gravity);
        let air = 2.0 * v0 / g;
        assert!((air - 0.765).abs() < 0.001, "{air} s in the air");
        for dt in RATES {
            let mut walker = standing(&world, Vec3::new(0.0, 0.5, 0.0), 0.0);
            let floor = walker.feet.y;
            walker.press_jump(&settings);
            let (mut highest, mut landed) = (0.0f32, None);
            for step in 1..=steps(2.0, dt) {
                walker.step(&world, WalkInput::default(), dt, &settings);
                #[allow(clippy::cast_precision_loss, reason = "a step count under 300")]
                let t = step as f32 * dt;
                let rise = walker.feet.y - floor;
                highest = highest.max(rise);
                if walker.grounded {
                    landed = Some(t);
                    break;
                }
                let expected = v0 * t - 0.5 * g * t * t;
                assert!(
                    (rise - expected).abs() < 0.005,
                    "at {dt} s a step, {t} s in: {rise} m against {expected} m"
                );
            }
            assert!(
                (highest - settings.jump_height).abs() < 0.01,
                "rose {highest} m at {dt} s a step"
            );
            let landed = landed.unwrap_or_else(|| panic!("never landed at {dt} s a step"));
            assert!(
                (landed - air).abs() <= dt + 1e-4,
                "landed at {landed} s, not {air} s, at {dt} s a step"
            );
        }
    }

    /// A 1 m box from x = −10 to 0 on a flat field.
    fn table() -> CollisionWorld {
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(-10.0, 0.0, -5.0), Vec3::new(0.0, 1.0, 5.0)),
        );
        world
    }

    /// A walker run off the east edge of [`table`], pressing jump `after`
    /// seconds off the edge. Answers its vertical speed after each step of
    /// the fall, from the step after the press.
    fn run_off(dt: f32, after: f32) -> Vec<f32> {
        let settings = WalkerSettings::default();
        let world = table();
        let mut walker = standing(&world, Vec3::new(-3.0, 1.2, 0.0), EAST);
        for _ in 0..steps(2.0, dt) {
            walker.step(&world, RUN, dt, &settings);
            if !walker.grounded {
                break;
            }
        }
        assert!(walker.feet.y > 0.9, "fell early at {}", walker.feet);
        for _ in 0..steps(after, dt) {
            walker.step(&world, RUN, dt, &settings);
        }
        walker.press_jump(&settings);
        let mut speeds = Vec::new();
        for _ in 0..steps(2.0, dt) {
            walker.step(&world, RUN, dt, &settings);
            if walker.grounded {
                break;
            }
            speeds.push(walker.velocity.y);
        }
        speeds
    }

    #[test]
    fn no_jump_once_coyote_time_has_passed() {
        let settings = WalkerSettings::default();
        for dt in RATES {
            let late = run_off(dt, 0.08);
            assert!(
                late.first().is_some_and(|&vy| vy > 4.0),
                "a press 0.08 s off the edge did not jump at {dt} s a step: {late:?}"
            );
            let too_late = run_off(dt, 0.20);
            assert!(
                too_late.iter().all(|&vy| vy <= 0.0),
                "a press 0.2 s off the edge jumped at {dt} s a step: {too_late:?}"
            );

            // A second press at the top of a jump does nothing, then or on
            // landing.
            let world = flat_world(0.0);
            let mut walker = standing(&world, Vec3::new(0.0, 0.5, 0.0), 0.0);
            walker.press_jump(&settings);
            walker.step(&world, WalkInput::default(), dt, &settings);
            assert!(walker.events.jumped);
            let mut pressed = false;
            let mut rose_again = false;
            for _ in 0..steps(1.5, dt) {
                let rising = walker.velocity.y > 0.0;
                walker.step(&world, WalkInput::default(), dt, &settings);
                if !pressed && rising && walker.velocity.y <= 0.0 {
                    walker.press_jump(&settings);
                    pressed = true;
                } else if pressed && walker.velocity.y > 0.0 {
                    rose_again = true;
                }
            }
            assert!(pressed && !rose_again, "jumped twice at {dt} s a step");
            assert!(walker.grounded);

            // Nor does one pressed just after the jump left, inside the time
            // a walk off an edge may still jump in.
            let mut walker = standing(&world, Vec3::new(0.0, 0.5, 0.0), 0.0);
            walker.press_jump(&settings);
            walker.step(&world, WalkInput::default(), dt, &settings);
            walker.press_jump(&settings);
            let mut last = walker.velocity.y;
            for _ in 0..steps(1.5, dt) {
                walker.step(&world, WalkInput::default(), dt, &settings);
                if walker.grounded {
                    break;
                }
                assert!(
                    walker.velocity.y < last,
                    "a second press {dt} s after the jump jumped again"
                );
                last = walker.velocity.y;
            }
        }
    }

    #[test]
    fn a_jump_pressed_just_before_landing_is_kept() {
        let settings = WalkerSettings::default();
        let world = flat_world(0.0);
        let contact = (2.0 * 0.6 / settings.gravity).sqrt();
        for dt in RATES {
            for (lead, kept) in [(0.06, true), (0.2, false)] {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss,
                    reason = "a step count under 300"
                )]
                let (press, ahead) = {
                    let press = ((contact - lead) / dt).round() as usize;
                    (press, contact - press as f32 * dt)
                };
                assert!((ahead - lead).abs() <= dt / 2.0 + 1e-4);
                let mut walker = Walker::new(Vec3::new(0.0, 0.6, 0.0), 0.0);
                let mut jumped = false;
                let mut since_landing = None;
                for step in 0..steps(1.0, dt) {
                    if step == press {
                        walker.press_jump(&settings);
                    }
                    walker.step(&world, WalkInput::default(), dt, &settings);
                    jumped |= walker.events.jumped;
                    if walker.events.landed.is_some() && since_landing.is_none() {
                        since_landing = Some(0);
                    } else if let Some(count) = since_landing.as_mut() {
                        *count += 1;
                    }
                    if since_landing.is_some_and(|count| count >= 2) {
                        break;
                    }
                }
                assert!(since_landing.is_some(), "never landed at {dt} s a step");
                assert_eq!(
                    jumped, kept,
                    "a press {ahead} s before landing at {dt} s a step"
                );
            }
        }
    }

    #[test]
    fn a_jump_into_a_wall_or_a_ceiling_does_not_pass_it() {
        let settings = WalkerSettings::default();
        let mut wall = flat_world(0.0);
        wall.add(
            2,
            cuboid(Vec3::new(4.925, 0.0, -5.0), Vec3::new(5.075, 3.0, 5.0)),
        );
        let mut ceiling = flat_world(0.0);
        ceiling.add(
            2,
            cuboid(Vec3::new(-5.0, 2.2, -5.0), Vec3::new(5.0, 2.25, 5.0)),
        );
        for dt in RATES {
            let mut walker = standing(&wall, Vec3::new(2.0, 0.5, 0.0), EAST);
            let (mut farthest, mut time) = (f32::NEG_INFINITY, 0.0);
            for _ in 0..steps(6.0, dt) {
                if time % 0.8 < dt {
                    walker.press_jump(&settings);
                }
                walker.step(&wall, RUN, dt, &settings);
                time += dt;
                farthest = farthest.max(walker.feet.x);
            }
            assert!(
                farthest < 4.925,
                "the axis reached x = {farthest} at {dt} s a step"
            );
            assert!(farthest > 4.5, "it never reached the wall: {farthest}");

            let mut walker = standing(&ceiling, Vec3::new(0.0, 0.5, 0.0), EAST);
            let (mut crown, mut time, mut jumps) = (f32::NEG_INFINITY, 0.0, 0);
            for _ in 0..steps(3.0, dt) {
                if time % 0.8 < dt {
                    walker.press_jump(&settings);
                }
                walker.step(&ceiling, STILL, dt, &settings);
                jumps += usize::from(walker.events.jumped);
                time += dt;
                crown = crown.max(walker.feet.y + settings.height);
            }
            assert!(jumps >= 3, "{jumps} jumps");
            assert!(crown <= 2.21, "the crown reached {crown} at {dt} s a step");
            assert!(
                walker.grounded && walker.feet.y.abs() < 0.01,
                "ended at {} at {dt} s a step",
                walker.feet
            );
        }
    }

    /// A walker run east from x = −6 at a box from x = 0, jumping when its
    /// feet pass `−at` (or at every step with `None`) for `seconds`. Answers
    /// each step's feet and whether it stood.
    fn jump_at(
        world: &CollisionWorld,
        at: Option<f32>,
        dt: f32,
        seconds: f32,
        settings: &WalkerSettings,
    ) -> Vec<(Vec3, bool)> {
        let mut walker = standing(world, Vec3::new(-6.0, 0.5, 0.0), EAST);
        let mut pressed = false;
        let mut track = Vec::new();
        for _ in 0..steps(seconds, dt) {
            match at {
                Some(at) if !pressed && walker.feet.x >= -at => {
                    walker.press_jump(settings);
                    pressed = true;
                }
                None => walker.press_jump(settings),
                _ => {}
            }
            walker.step(world, RUN, dt, settings);
            track.push((walker.feet, walker.grounded));
        }
        track
    }

    /// A box 3 m deep from x = 0, `top` high, on a flat field.
    fn block(top: f32) -> CollisionWorld {
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(0.0, 0.0, -5.0), Vec3::new(3.0, top, 5.0)),
        );
        world
    }

    #[test]
    fn a_jump_reaches_one_step_above_its_height_and_no_more() {
        let settings = WalkerSettings::default();
        let reach = settings.jump_height + settings.step_height;
        assert!((reach - 1.35).abs() < 1e-6);
        let stood_on = |track: &[(Vec3, bool)], top: f32| {
            track
                .iter()
                .any(|&(feet, grounded)| grounded && feet.x > 0.0 && (feet.y - top).abs() < 0.05)
        };
        let (low, high, wall) = (block(1.30), block(1.40), block(2.0));
        for dt in RATES {
            let track = jump_at(&low, Some(2.2), dt, 3.0, &settings);
            assert!(
                stood_on(&track, 1.30),
                "never stood on 1.30 m at {dt} s a step; ended at {:?}",
                track.last()
            );
            for tenths in 5..=35u8 {
                let at = f32::from(tenths) / 10.0;
                let track = jump_at(&high, Some(at), dt, 3.0, &settings);
                assert!(
                    !stood_on(&track, 1.40),
                    "stood on 1.40 m jumping {at} m out at {dt} s a step"
                );
            }
            let track = jump_at(&wall, None, dt, 10.0, &settings);
            assert!(
                track.iter().all(|&(feet, _)| feet.y < 1.6),
                "climbed the 2 m box at {dt} s a step"
            );
        }

        // A 0.9 m wall with two 0.4 m ledges stacked behind it, each set back
        // 0.3 m: a jump that stepped up twice would land on the top one.
        let mut stack = flat_world(0.0);
        for (from, top) in [(0.0, 0.9), (0.3, 1.3), (0.6, 1.7)] {
            stack.add(
                2,
                cuboid(Vec3::new(from, 0.0, -5.0), Vec3::new(6.0, top, 5.0)),
            );
        }
        for dt in RATES {
            for tenths in 3..=30u8 {
                let at = f32::from(tenths) / 10.0;
                let track = jump_at(&stack, Some(at), dt, 3.0, &settings);
                let left = track
                    .iter()
                    .position(|&(feet, grounded)| !grounded && feet.y > 0.05);
                let Some(left) = left else {
                    continue;
                };
                let landed = track[left..].iter().find(|&&(_, grounded)| grounded);
                if let Some(&(feet, _)) = landed {
                    assert!(
                        feet.y <= reach + 0.02,
                        "one jump from {at} m out landed at {feet} at {dt} s a step"
                    );
                }
            }
        }
    }

    #[test]
    fn the_ground_takes_time_to_start_and_stop() {
        let settings = WalkerSettings::default();
        let world = flat_world(0.0);
        let speed = |walker: &Walker| Vec3::new(walker.velocity.x, 0.0, walker.velocity.z).length();
        for dt in RATES {
            let mut walker = standing(&world, Vec3::new(-20.0, 0.5, 0.0), EAST);
            for _ in 0..steps(0.1, dt) {
                walker.step(&world, RUN, dt, &settings);
            }
            assert!(
                (2.8..=3.2).contains(&speed(&walker)),
                "{} m/s after 0.1 s at {dt} s a step",
                speed(&walker)
            );
            for _ in 0..steps(0.1, dt) {
                walker.step(&world, RUN, dt, &settings);
            }
            assert!(
                (speed(&walker) - settings.run_speed).abs() < 1e-3,
                "{} m/s after 0.2 s at {dt} s a step",
                speed(&walker)
            );
            let from = walker.feet;
            for _ in 0..steps(1.0, dt) {
                walker.step(&world, WalkInput::default(), dt, &settings);
            }
            let stop = walker.feet.distance(from);
            assert!(speed(&walker) < 1e-6);
            assert!(
                (0.26..=0.36).contains(&stop),
                "stopped in {stop} m at {dt} s a step"
            );
        }
    }

    #[test]
    fn the_air_steers_but_does_not_turn_round() {
        let settings = WalkerSettings::default();
        let world = flat_world(0.0);
        for dt in RATES {
            for input in [BACK, STILL] {
                let mut walker = standing(&world, Vec3::new(-20.0, 0.5, 0.0), EAST);
                run(&mut walker, &world, RUN, 0.5, dt, |_| {});
                assert!((walker.velocity.x - settings.run_speed).abs() < 1e-3);
                walker.press_jump(&settings);
                let mut landing = None;
                for _ in 0..steps(1.5, dt) {
                    walker.step(&world, input, dt, &settings);
                    if input == STILL && !walker.grounded {
                        assert!(
                            (walker.velocity.x - settings.run_speed).abs() < 1e-4
                                && walker.velocity.z.abs() < 1e-4,
                            "the air took speed with no input: {}",
                            walker.velocity
                        );
                    }
                    if walker.events.landed.is_some() {
                        landing = Some(walker.velocity.x);
                        break;
                    }
                }
                let landing = landing.unwrap_or_else(|| panic!("never landed at {dt} s a step"));
                assert!(
                    landing >= 2.5,
                    "landed at {landing} m/s east holding {input:?} at {dt} s a step"
                );
            }
        }
    }

    #[test]
    fn a_walker_keeps_its_speed_up_a_bank() {
        let rise = 30f32.to_radians().tan();
        let mut world = CollisionWorld::new();
        #[allow(clippy::cast_precision_loss, reason = "a column index under 64")]
        let ramp = field(DVec3::new(0.0, 0.0, -10.0), 41, 21, |col, _| {
            col as f32 * rise
        });
        world.add_prop_collider(1, &ramp, Affine3A::IDENTITY, 0.75);
        for dt in RATES {
            let mut walker = Walker::new(Vec3::new(2.0, 2.0 * rise, 0.0), EAST);
            let mut time = 0.0;
            let mut last = walker.feet;
            run(&mut walker, &world, RUN, 3.0, dt, |w| {
                time += dt;
                let speed = Vec3::new(w.feet.x - last.x, 0.0, w.feet.z - last.z).length() / dt;
                last = w.feet;
                if time > 1.0 {
                    assert!(
                        speed >= 4.5,
                        "{speed} m/s up the bank at {time} s, {dt} s a step"
                    );
                }
            });
        }
    }

    #[test]
    fn a_step_reports_its_lift_and_a_landing_its_speed() {
        let settings = WalkerSettings::default();
        let mut world = flat_world(0.0);
        world.add(
            2,
            cuboid(Vec3::new(0.0, 0.0, -5.0), Vec3::new(6.0, 0.18, 5.0)),
        );
        // The step up comes down on the first ground, which for a kerb met
        // square is the rounded foot on the nosing a few centimetres short of
        // the tread; the foot rides the rest over the next frames, as it
        // rides a low edge. The events report the step and the ride, which
        // come to the kerb.
        for dt in RATES {
            let mut walker = standing(&world, Vec3::new(-2.0, 0.5, 0.0), EAST);
            let mut lifts = Vec::new();
            run(&mut walker, &world, AHEAD, 2.0, dt, |w| {
                lifts.push(w.events.stepped);
            });
            assert!((walker.feet.y - 0.18).abs() < 0.02, "{}", walker.feet);
            let up: Vec<(usize, f32)> = lifts
                .iter()
                .copied()
                .enumerate()
                .filter(|(_, l)| l.abs() > 1e-4)
                .collect();
            let total: f32 = up.iter().map(|(_, l)| l).sum();
            let step = up.iter().map(|&(_, l)| l).fold(0.0, f32::max);
            let span = up.last().map_or(0, |l| l.0) - up.first().map_or(0, |l| l.0);
            #[allow(clippy::cast_precision_loss, reason = "a step count under 300")]
            let span = span as f32 * dt;
            assert!(
                (total - 0.18).abs() < 0.02
                    && step >= 0.12
                    && up.iter().all(|&(_, l)| l > 0.0)
                    && span <= 0.15,
                "lifts {up:?} at {dt} s a step"
            );
        }

        let world = flat_world(0.0);
        let expected = (2.0 * settings.gravity).sqrt();
        for dt in RATES {
            let mut walker = Walker::new(Vec3::new(0.0, 1.0, 0.0), 0.0);
            let mut landings = Vec::new();
            run(&mut walker, &world, WalkInput::default(), 1.0, dt, |w| {
                landings.extend(w.events.landed);
            });
            assert!(
                landings.len() == 1 && (landings[0] - expected).abs() < 0.1,
                "landings {landings:?}, wanted {expected} m/s, at {dt} s a step"
            );
        }
    }

    #[test]
    fn the_walker_stays_inside_its_limits() {
        let settings = WalkerSettings::default();
        let mut world = flat_world(0.0);
        world.set_limits(Some([Vec2::splat(-10.0), Vec2::splat(10.0)]));
        for dt in RATES {
            let mut walker = standing(&world, Vec3::new(8.0, 0.5, 0.0), EAST);
            let mut farthest = f32::NEG_INFINITY;
            for _ in 0..steps(3.0, dt) {
                walker.press_jump(&settings);
                walker.step(&world, RUN, dt, &settings);
                farthest = farthest.max(walker.feet.x);
            }
            assert!(
                farthest <= 9.7 + 1e-4,
                "the feet reached x = {farthest} at {dt} s a step"
            );
            run(&mut walker, &world, WalkInput::default(), 1.0, dt, |_| {});
            assert!(walker.grounded && walker.feet.y.abs() < 0.01);
        }
    }

    /// A box with its centre at `centre` and half extents `half`.
    fn box_at(centre: Vec3, half: Vec3) -> Shape {
        cuboid(centre - half, centre + half)
    }

    #[test]
    fn a_ray_meets_what_is_on_its_axis_before_a_nearer_thing_beside_it() {
        let mut world = flat_world(0.0);
        world.add_element(
            5,
            Some(("crate-1".into(), "body".into())),
            box_at(Vec3::new(0.0, 1.5, -2.0), Vec3::new(0.4, 0.4, 0.25)),
        );
        world.add_element(
            6,
            Some(("crate-2".into(), "body".into())),
            box_at(Vec3::new(0.5, 1.5, -1.0), Vec3::new(0.2, 0.4, 0.25)),
        );
        let hit = world
            .cast_ray(Vec3::new(0.0, 1.5, 0.0), Vec3::NEG_Z, 2.6)
            .expect("the ray meets the crate on its axis");
        assert!((hit.distance - 1.75).abs() <= 0.001, "{hit:?}");
        assert!(hit.point.distance(Vec3::new(0.0, 1.5, -hit.distance)) < 1e-4);
        assert!(hit.normal.distance(Vec3::Z) < 1e-3, "{hit:?}");
        assert_eq!(hit.owner, 5);
        assert_eq!(hit.element, Some(("crate-1".into(), "body".into())));
        assert_eq!(hit.kind, HitKind::Static);
        assert_eq!(
            world.cast_ray(Vec3::new(0.0, 1.5, 0.0), Vec3::NEG_Z, 1.7),
            None,
            "the crate is past the ray's end"
        );

        // A box turned 30° about Y, met 3° off its face: the box's slab entry
        // is off the face, and each advance closes only 5% of the gap. A
        // crate on the ray behind the face must not be what it reports.
        let turn = Quat::from_rotation_y(30f32.to_radians());
        let centre = Vec3::new(10.0, 1.5, 10.0);
        let half = Vec3::new(1.5, 0.5, 0.1);
        let turned: Vec<Vec3> = corners(-half, half)
            .into_iter()
            .map(|corner| centre + turn * corner)
            .collect();
        let mut world = flat_world(0.0);
        world.add_element(
            8,
            Some(("wall".into(), "leaf".into())),
            Shape::Points(turned.into()),
        );
        let (along, out) = (turn * Vec3::X, turn * Vec3::Z);
        let face = centre + out * half.z;
        let graze = 3f32.to_radians();
        let direction = -(along * graze.cos() + out * graze.sin());
        let from = face - direction * 2.0;
        let beyond = face + direction * 0.4;
        world.add_element(
            9,
            Some(("crate-3".into(), "body".into())),
            box_at(beyond, Vec3::splat(0.1)),
        );
        let hit = world
            .cast_ray(from, direction, 2.6)
            .expect("the ray meets the grazed face");
        assert_eq!(hit.owner, 8, "{hit:?}");
        // Short of the face by at most the graze's 1 cm over the angle's sine.
        assert!(
            hit.distance <= 2.0 + 1e-3 && hit.distance >= 2.0 - 0.01 / graze.sin(),
            "{hit:?}"
        );
        assert!(hit.normal.distance(out) < 1e-2, "{hit:?}");
    }

    #[test]
    fn a_ray_stops_at_a_moving_shape_and_at_terrain() {
        let mut world = flat_world(0.0);
        world.add(5, box_at(Vec3::new(0.0, 1.5, -2.0), Vec3::splat(0.4)));
        world.set_moving_owned(vec![(
            7,
            box_at(Vec3::new(0.0, 1.0, -1.0), Vec3::new(0.5, 1.05, 0.025)),
        )]);
        let hit = world
            .cast_ray(Vec3::new(0.0, 1.5, 0.0), Vec3::NEG_Z, 2.6)
            .expect("the ray meets the leaf");
        assert_eq!((hit.kind, hit.owner), (HitKind::Moving, 7), "{hit:?}");
        assert!((hit.distance - 0.975).abs() <= 0.001, "{hit:?}");

        let mut world = CollisionWorld::new();
        #[allow(clippy::cast_precision_loss, reason = "a column index under 64")]
        let rising = field(DVec3::new(-10.0, 0.0, -10.0), 21, 21, |col, row| {
            0.3 * col as f32 + 0.1 * row as f32
        });
        world.add_prop_collider(9, &rising, Affine3A::IDENTITY, 0.75);
        for (from, direction) in [
            (Vec3::new(0.0, 6.0, 0.0), Vec3::NEG_Y),
            (Vec3::new(-2.0, 5.0, 1.0), Vec3::new(1.0, -1.0, 0.3)),
            (Vec3::new(3.0, 5.0, -2.0), Vec3::new(-0.2, -1.0, -0.5)),
        ] {
            let hit = world
                .cast_ray(from, direction, 10.0)
                .unwrap_or_else(|| panic!("the ray from {from} missed the field"));
            assert_eq!((hit.kind, hit.owner), (HitKind::Terrain, 9));
            let ground = world.ground_at(hit.point.x, hit.point.z).expect("a field");
            assert!(
                (hit.point.y - ground).abs() < 0.01,
                "{hit:?} against ground at {ground}"
            );
            assert!(hit.normal.y > 0.9);
        }
    }

    #[test]
    fn a_walker_steps_up_a_kerb_met_at_an_angle_at_any_rate() {
        // Speed now outlives a step, so a riser met at an angle takes the push
        // into it out of the speed, and the move that follows runs almost
        // along it. The step up still has to happen, at any frame rate, as
        // `a_walker_steps_up_a_stair_and_not_a_ledge` has it happen at 60 Hz.
        for rise in [0.18, 0.26, 0.35] {
            let mut world = flat_world(0.0);
            world.add(
                2,
                cuboid(Vec3::new(0.0, 0.0, -60.0), Vec3::new(30.0, rise, 60.0)),
            );
            for dt in RATES {
                for degrees in [30.0f32, 45.0, 60.0] {
                    for input in [AHEAD, RUN] {
                        let yaw = EAST + degrees.to_radians();
                        let mut walker = Walker::new(Vec3::new(-1.0, 0.0, 0.0), yaw);
                        run(&mut walker, &world, input, 4.0, dt, |_| {});
                        assert!(
                            walker.feet.x > 0.0 && (walker.feet.y - rise).abs() < 0.02,
                            "stopped at {} below a {rise} m kerb met at {degrees}°, run {}, {dt} s \
                             a step",
                            walker.feet,
                            input.run
                        );
                    }
                }
            }
        }
    }
}
