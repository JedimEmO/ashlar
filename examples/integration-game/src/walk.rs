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
//!
//! There is no `App` in this module. It is plain arithmetic over `bevy::math`
//! and the `ashlar` data the cooked files hold, so a test or a server can step
//! a walker over cooked files without a renderer.
use std::{collections::HashMap, sync::Arc};

use ashlar_bevy::ashlar::{CookedBuilding, prop::PropCollider};
use bevy::math::{Affine3A, DVec3, Mat3, Quat, Vec3};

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
            gravity: 9.81,
            snap: 0.25,
            max_substep: 0.10,
            soft_sphere: 0.75,
        }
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
    moving: Vec<(Shape, Bounds)>,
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
    pub fn set_moving(&mut self, shapes: Vec<Shape>) {
        self.moving = shapes
            .into_iter()
            .filter_map(|shape| Some((shape.bounds()?, shape)))
            .map(|(bounds, shape)| (shape, bounds))
            .collect();
    }

    /// Every static shape, in no particular order.
    pub fn statics(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.iter().flatten().map(|placed| &placed.shape)
    }

    /// This frame's moving shapes.
    pub fn moving(&self) -> impl Iterator<Item = &Shape> {
        self.moving.iter().map(|(shape, _)| shape)
    }

    /// The highest terrain under `(x, z)`, or `None` where no field is loaded.
    pub fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        self.ground(x, z).map(|(height, _)| height)
    }

    /// The highest terrain under `(x, z)` with its normal.
    fn ground(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.fields
            .iter()
            .filter_map(|field| field.ground(x, z))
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

    /// Every shape whose box meets `bounds`, static then moving.
    fn near(&self, bounds: Bounds) -> Vec<&Shape> {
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
            .into_iter()
            .filter_map(|index| self.shapes[index].as_ref())
            .filter(|placed| placed.bounds.meets(bounds))
            .map(|placed| &placed.shape)
            .chain(
                self.moving
                    .iter()
                    .filter(|(_, b)| b.meets(bounds))
                    .map(|(shape, _)| shape),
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
        }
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
    /// The step takes the wish velocity, falls under gravity while airborne,
    /// and moves in substeps of at most [`WalkerSettings::max_substep`],
    /// horizontally then vertically. After each move the capsule is pushed
    /// out of what it went into, lifted onto terrain it sank under, and
    /// stepped up a riser that stopped it. A walker that left the ground this
    /// step without moving up is pulled down onto ground within
    /// [`WalkerSettings::snap`]. A walker with no terrain and nothing at all
    /// under it waits where it is: a chunk still streaming in never drops it
    /// through the world.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a substep count is between one and eight"
    )]
    pub fn step(
        &mut self,
        world: &CollisionWorld,
        input: WalkInput,
        dt: f32,
        settings: &WalkerSettings,
    ) {
        let dt = dt.clamp(0.0, LONGEST_STEP);
        if dt <= 0.0 {
            return;
        }
        let was_grounded = self.grounded;
        let wish = self.wish(input, settings);
        if self.grounded {
            self.velocity = wish;
        } else {
            let blend = (4.0 * dt).min(1.0);
            let horizontal = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
            let next = horizontal + (wish - horizontal) * blend;
            self.velocity = Vec3::new(
                next.x,
                (self.velocity.y - settings.gravity * dt).max(-30.0),
                next.z,
            );
        }
        if world.ground_at(self.feet.x, self.feet.z).is_none()
            && !world.anything_below(self.feet.x, self.feet.y, self.feet.z, WAIT_DEPTH)
        {
            self.velocity.y = 0.0;
        }

        let walkable = settings.max_slope.cos();
        let travel = self.velocity * dt;
        let count = ((travel.length() / settings.max_substep).ceil() as usize).clamp(1, 8);
        let part = travel / count as f32;
        let mut grounded = false;
        for _ in 0..count {
            let mut contacts = Vec::new();
            self.move_horizontally(
                world,
                Vec3::new(part.x, 0.0, part.z),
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
                lift_onto_terrain(world, &mut self.feet, &mut self.velocity, &mut contacts);
            }
            grounded = contacts.iter().any(|normal| normal.y >= walkable);
        }

        if was_grounded && !grounded && self.velocity.y <= 0.0 {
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
            lift_onto_terrain(world, &mut probe, &mut velocity, &mut contacts);
            if contacts.iter().any(|normal| normal.y >= walkable) {
                self.feet = probe;
                self.velocity = velocity;
                grounded = true;
            }
        }
        if grounded {
            self.velocity.y = 0.0;
        }
        self.grounded = grounded;
    }

    /// One substep's horizontal move, with the step up a riser.
    fn move_horizontally(
        &mut self,
        world: &CollisionWorld,
        offset: Vec3,
        settings: &WalkerSettings,
        contacts: &mut Vec<Vec3>,
    ) {
        let start = self.feet;
        self.feet += offset;
        push_out(
            world,
            &mut self.feet,
            &mut self.velocity,
            settings,
            Walls::Across,
            contacts,
        );
        lift_onto_terrain(world, &mut self.feet, &mut self.velocity, contacts);
        let length = offset.length();
        if length < 1e-6 {
            return;
        }
        let along = offset / length;
        let progress = (self.feet - start).dot(along);
        let walkable = settings.max_slope.cos();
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
        let mut velocity = self.velocity;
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
            lift_onto_terrain(world, &mut feet, &mut velocity, &mut landed);
            if landed.iter().any(|normal| normal.y >= walkable) {
                break;
            }
        }
        let stepped = (feet - start).dot(along);
        let on_ground = landed.iter().any(|normal| normal.y >= walkable);
        if on_ground && feet.y > start.y + 0.01 && stepped > progress + 1e-4 {
            self.feet = feet;
            self.velocity = velocity;
            *contacts = landed;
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
fn lift_onto_terrain(
    world: &CollisionWorld,
    feet: &mut Vec3,
    velocity: &mut Vec3,
    contacts: &mut Vec<Vec3>,
) {
    let Some((ground, normal)) = world.ground(feet.x, feet.z) else {
        return;
    };
    if feet.y < ground {
        feet.y = ground;
        slide(velocity, normal);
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
}
