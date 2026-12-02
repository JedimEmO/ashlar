//! Plants a game can touch: which scattered plants stand near a point, and
//! which one a ray or a walker meets first.
//!
//! A scattered plant has no entity, so a game cannot ask its physics about
//! one. A [`ScatterField`] answers instead. It is filled from the scatter
//! files a game has loaded and the collider of each species, holds only the
//! plants of species that have a collider, and files them in a grid of
//! squares so a question looks at the plants near it and at no others.
//!
//! ```
//! use std::collections::BTreeMap;
//! use ashlar::glam::DVec3;
//! use ashlar::scatter::{
//!     ScatterCollider, ScatterField, ScatterFile, ScatterFileLayer, ScatterFileStratum,
//!     ScatterInstance,
//! };
//!
//! let file = ScatterFile {
//!     coords: [0, 0],
//!     chunk_size: 64.0,
//!     strata: vec![ScatterFileStratum { id: "trees".into(), footprint: 0.5 }],
//!     layers: vec![ScatterFileLayer {
//!         stratum: 0,
//!         id: "oak".into(),
//!         species: "oak".into(),
//!         scale_range: [1.0, 1.0],
//!         points: vec![ScatterInstance {
//!             position: [4.2, 10.0, 0.3],
//!             scale: 1.0,
//!             ..ScatterInstance::default()
//!         }],
//!     }],
//! };
//! let trunk = ScatterCollider::Cylinder { base: DVec3::ZERO, radius: 0.3, height: 3.0 };
//! let colliders = BTreeMap::from([("oak".to_owned(), trunk)]);
//! let mut field = ScatterField::default();
//! field.insert(&file, &colliders);
//!
//! let eye = DVec3::new(0.0, 11.5, 0.3);
//! let hit = field.ray(eye, DVec3::X, 50.0, |_| false).expect("the oak is ahead");
//! assert!((hit.distance - 3.9).abs() < 1e-3);
//! // A felled tree is skipped by its id.
//! let felled = hit.plant.id;
//! assert!(field.ray(eye, DVec3::X, 50.0, |id| id == felled).is_none());
//! ```
//!
//! Every position is in the frame the files' chunks are laid out in: a
//! chunk's centre is its `coords` times its size. Every question takes a
//! `skip`, which says of an id whether the plant is gone; a game passes its
//! set of hidden ids.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

use super::{ScatterFile, ScatterId};
use crate::prop::PropCollider;

/// The solid of one plant of a species, in the plant's own frame: `Y` up, the
/// origin at the plant's foot, at scale 1. A plant's scale scales it and its
/// turn carries it round the foot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScatterCollider {
    /// An upright cylinder, a trunk: its bottom cap is centred on `base` and
    /// it rises `height` along `Y`.
    Cylinder {
        /// Centre of the bottom cap.
        base: DVec3,
        /// Radius in metres.
        radius: f64,
        /// Height in metres.
        height: f64,
    },
    /// A sphere, a bush or a boulder.
    Sphere {
        /// The centre.
        center: DVec3,
        /// Radius in metres.
        radius: f64,
    },
}

impl ScatterCollider {
    /// The solid a species is given by its prop's colliders: the first
    /// cylinder, upright capsule or sphere among them, or `None` when the
    /// prop has none of those. A capsule becomes the cylinder round it.
    #[must_use]
    pub fn of_prop(colliders: &[PropCollider]) -> Option<Self> {
        colliders.iter().find_map(|collider| match collider {
            PropCollider::Cylinder {
                base,
                height,
                radius,
            } => Some(Self::Cylinder {
                base: *base,
                radius: *radius,
                height: *height,
            }),
            PropCollider::Capsule { a, b, radius } => {
                let (low, high) = if a.y <= b.y { (*a, *b) } else { (*b, *a) };
                Some(Self::Cylinder {
                    base: low - DVec3::Y * *radius,
                    radius: *radius,
                    height: high.y - low.y + 2.0 * radius,
                })
            }
            PropCollider::Sphere { center, radius } => Some(Self::Sphere {
                center: *center,
                radius: *radius,
            }),
            _ => None,
        })
    }

    /// The solid of a plant of this species that stands at `position`, turned
    /// `yaw` about `Y` and scaled by `scale`.
    #[must_use]
    pub fn placed(&self, position: DVec3, yaw: f64, scale: f64) -> ScatterSolid {
        let (sin, cos) = yaw.sin_cos();
        // The turn about `Y` that glam's `from_rotation_y` makes.
        let turn = |p: DVec3| DVec3::new(cos * p.x + sin * p.z, p.y, cos * p.z - sin * p.x);
        match *self {
            Self::Cylinder {
                base,
                radius,
                height,
            } => ScatterSolid::Cylinder {
                base: position + turn(base) * scale,
                radius: radius * scale,
                height: height * scale,
            },
            Self::Sphere { center, radius } => ScatterSolid::Sphere {
                center: position + turn(center) * scale,
                radius: radius * scale,
            },
        }
    }
}

/// The solid of one plant where it stands, in the field's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScatterSolid {
    /// An upright cylinder from `base` up `height`.
    Cylinder {
        /// Centre of the bottom cap.
        base: DVec3,
        /// Radius in metres.
        radius: f64,
        /// Height in metres.
        height: f64,
    },
    /// A sphere.
    Sphere {
        /// The centre.
        center: DVec3,
        /// Radius in metres.
        radius: f64,
    },
}

impl ScatterSolid {
    /// The upright cylinder a question is asked of: a sphere is the cylinder
    /// round it. Its axis in `XZ`, its radius, and its lowest and highest `Y`.
    fn upright(&self) -> (DVec2, f64, f64, f64) {
        match *self {
            Self::Cylinder {
                base,
                radius,
                height,
            } => (DVec2::new(base.x, base.z), radius, base.y, base.y + height),
            Self::Sphere { center, radius } => (
                DVec2::new(center.x, center.z),
                radius,
                center.y - radius,
                center.y + radius,
            ),
        }
    }

    /// Where the ray from `origin` along the unit `direction` enters the
    /// solid, as a distance and the outward normal there. `None` for a miss
    /// and for a ray that starts inside.
    fn ray(&self, origin: DVec3, direction: DVec3) -> Option<(f64, DVec3)> {
        match *self {
            Self::Sphere { center, radius } => {
                let to = origin - center;
                let b = to.dot(direction);
                let c = to.length_squared() - radius * radius;
                let disc = b * b - c;
                if c <= 0.0 || disc < 0.0 {
                    return None;
                }
                let t = -b - disc.sqrt();
                (t >= 0.0).then(|| (t, (to + direction * t) / radius))
            }
            Self::Cylinder {
                base,
                radius,
                height,
            } => {
                let (low, high) = (base.y, base.y + height);
                let flat = DVec2::new(origin.x - base.x, origin.z - base.z);
                let along = DVec2::new(direction.x, direction.z);
                let inside_round = flat.length_squared() <= radius * radius;
                if inside_round && origin.y >= low && origin.y <= high {
                    return None;
                }
                // The side.
                let a = along.length_squared();
                if a > 1e-18 && !inside_round {
                    let b = flat.dot(along);
                    let disc = b * b - a * (flat.length_squared() - radius * radius);
                    if disc >= 0.0 {
                        let t = (-b - disc.sqrt()) / a;
                        let y = origin.y + direction.y * t;
                        if t >= 0.0 && y >= low && y <= high {
                            let out = (flat + along * t) / radius;
                            return Some((t, DVec3::new(out.x, 0.0, out.y)));
                        }
                    }
                }
                // A cap, from outside it.
                let (cap, normal) = if origin.y > high && direction.y < 0.0 {
                    (high, DVec3::Y)
                } else if origin.y < low && direction.y > 0.0 {
                    (low, DVec3::NEG_Y)
                } else {
                    return None;
                };
                let t = (cap - origin.y) / direction.y;
                ((flat + along * t).length_squared() <= radius * radius).then_some((t, normal))
            }
        }
    }
}

/// One plant of a [`ScatterField`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterPlant {
    /// The plant's stable name.
    pub id: ScatterId,
    /// The species key, which names the plant's prop.
    pub species: Arc<str>,
    /// The id of the plant's stratum, which [`ScatterId::stratum`] hashes.
    pub stratum: Arc<str>,
    /// Where the plant's foot stands, in the field's frame.
    pub position: DVec3,
    /// Turn about `Y` in radians.
    pub yaw: f64,
    /// Uniform scale.
    pub scale: f64,
    /// The unit normal the plant was placed with: the ground's, or its prop's
    /// own up. A renderer leans the plant toward it; the solid stays upright.
    pub up: DVec3,
    /// The species' solid in the plant's own frame.
    pub collider: ScatterCollider,
}

impl ScatterPlant {
    /// The plant's solid where it stands.
    #[must_use]
    pub fn solid(&self) -> ScatterSolid {
        self.collider.placed(self.position, self.yaw, self.scale)
    }
}

/// What a ray or a sweep met.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterHit<'a> {
    /// The plant.
    pub plant: &'a ScatterPlant,
    /// Metres along the ray or the sweep to the contact.
    pub distance: f64,
    /// Where the ray entered the solid, or where the swept capsule's axis
    /// stood at contact.
    pub point: DVec3,
    /// The solid's outward unit normal at the contact.
    pub normal: DVec3,
}

/// The default side of a square of the grid, metres.
pub const FIELD_SQUARE: f64 = 8.0;

/// The plants of the loaded chunks that have a collider, filed by place.
///
/// A plant is filed in every square its solid's box touches, so a question
/// looks only in the squares its own shape touches. With trees 6 to 10 m
/// apart a square holds one or two, and a question about a walker reads a
/// handful of plants whatever the size of the world.
#[derive(Clone, Debug)]
pub struct ScatterField {
    square: f64,
    /// The plants of each chunk, by the chunk's coordinates.
    chunks: BTreeMap<[i32; 2], Vec<ScatterPlant>>,
    /// The plants that touch each square: a chunk and a place in its list.
    squares: HashMap<[i32; 2], Vec<([i32; 2], u32)>>,
    /// Where each plant is held.
    ids: HashMap<ScatterId, ([i32; 2], u32)>,
    /// The lowest and highest square that has ever held a plant, which no
    /// question looks past: a ray of any length reads the squares of the
    /// field and no others. `None` while the field is empty.
    reach: Option<([i32; 2], [i32; 2])>,
}

impl Default for ScatterField {
    fn default() -> Self {
        Self::new(FIELD_SQUARE)
    }
}

impl ScatterField {
    /// An empty field with squares `square` metres a side. A square about as
    /// wide as the plants stand apart keeps a question short; anything from
    /// half to four times that does.
    #[must_use]
    pub fn new(square: f64) -> Self {
        Self {
            square: if square.is_finite() && square > 0.0 {
                square
            } else {
                FIELD_SQUARE
            },
            chunks: BTreeMap::new(),
            squares: HashMap::new(),
            ids: HashMap::new(),
            reach: None,
        }
    }

    /// How many plants the field holds, hidden ones included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether the field holds no plant.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Every plant of the field, in no order.
    pub fn plants(&self) -> impl Iterator<Item = &ScatterPlant> {
        self.chunks.values().flatten()
    }

    /// The plant `id` names, while its chunk is in the field.
    #[must_use]
    pub fn plant(&self, id: ScatterId) -> Option<&ScatterPlant> {
        let (chunk, at) = self.ids.get(&id)?;
        self.chunks.get(chunk)?.get(*at as usize)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a square of a world a few kilometres wide"
    )]
    fn square_of(&self, v: f64) -> i32 {
        (v / self.square).floor() as i32
    }

    /// The squares the box from `low` to `high` in `XZ` touches.
    fn squares_of(&self, low: DVec2, high: DVec2) -> impl Iterator<Item = [i32; 2]> + use<> {
        let (x0, x1) = (self.square_of(low.x), self.square_of(high.x));
        let (z0, z1) = (self.square_of(low.y), self.square_of(high.y));
        (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
    }

    /// The squares of the field that the box from `low` to `high` touches:
    /// none for an empty field or a box that is not a number, and for a box
    /// of any size no more than the field has.
    fn held_squares(&self, low: DVec2, high: DVec2) -> impl Iterator<Item = [i32; 2]> + use<> {
        let held = self
            .reach
            .filter(|_| !(low.is_nan() || high.is_nan()))
            .map(|(first, last)| {
                let x0 = self.square_of(low.x).max(first[0]);
                let x1 = self.square_of(high.x).min(last[0]);
                let z0 = self.square_of(low.y).max(first[1]);
                let z1 = self.square_of(high.y).min(last[1]);
                (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
            });
        held.into_iter().flatten()
    }

    /// The share of the way from `from` along `travel`, within `0.0..=most`,
    /// that lies over the field's squares widened by `margin`: `None` when
    /// none of it does, or when the line is not a number.
    fn over_the_field(
        &self,
        from: DVec2,
        travel: DVec2,
        most: f64,
        margin: f64,
    ) -> Option<(f64, f64)> {
        let (first, last) = self.reach?;
        if !(from.is_finite() && travel.is_finite()) || most.is_nan() {
            return None;
        }
        let low = DVec2::new(f64::from(first[0]), f64::from(first[1])) * self.square - margin;
        let high =
            (DVec2::new(f64::from(last[0]), f64::from(last[1])) + 1.0) * self.square + margin;
        let (mut enter, mut leave) = (0.0_f64, most);
        for axis in 0..2 {
            let (at, by) = (from[axis], travel[axis]);
            if by == 0.0 {
                if at < low[axis] || at > high[axis] {
                    return None;
                }
            } else {
                let (a, b) = ((low[axis] - at) / by, (high[axis] - at) / by);
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
        }
        (enter <= leave).then_some((enter, leave))
    }

    /// File the plants of `file` whose species has an entry in `colliders`,
    /// in place of whatever the field held for the file's chunk. Answers how
    /// many plants that is.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a chunk holds far fewer than four thousand million plants"
    )]
    pub fn insert(
        &mut self,
        file: &ScatterFile,
        colliders: &BTreeMap<String, ScatterCollider>,
    ) -> usize {
        self.remove(file.coords);
        let origin = DVec3::new(
            f64::from(file.coords[0]) * file.chunk_size,
            0.0,
            f64::from(file.coords[1]) * file.chunk_size,
        );
        let mut plants = Vec::new();
        for (layer_index, layer) in file.layers.iter().enumerate() {
            let Some(&collider) = colliders.get(&layer.species) else {
                continue;
            };
            let species: Arc<str> = layer.species.as_str().into();
            let stratum: Arc<str> = file
                .strata
                .get(layer.stratum as usize)
                .map_or("", |stratum| stratum.id.as_str())
                .into();
            for (point, instance) in layer.points.iter().enumerate() {
                let Some(id) = file.id(layer_index, point) else {
                    continue;
                };
                plants.push(ScatterPlant {
                    id,
                    species: species.clone(),
                    stratum: stratum.clone(),
                    up: DVec3::from(instance.normal.map(f64::from)),
                    position: origin + DVec3::from(instance.position.map(f64::from)),
                    yaw: f64::from(instance.yaw),
                    scale: f64::from(instance.scale),
                    collider,
                });
            }
        }
        for (at, plant) in plants.iter().enumerate() {
            let (axis, radius, _, _) = plant.solid().upright();
            let place = (file.coords, at as u32);
            for square in self.squares_of(axis - radius, axis + radius) {
                self.squares.entry(square).or_default().push(place);
                let (first, last) = self.reach.get_or_insert((square, square));
                *first = [first[0].min(square[0]), first[1].min(square[1])];
                *last = [last[0].max(square[0]), last[1].max(square[1])];
            }
            self.ids.insert(plant.id, place);
        }
        let count = plants.len();
        if count > 0 {
            self.chunks.insert(file.coords, plants);
        }
        count
    }

    /// Take the plants of chunk `coords` out, as when the chunk unloads.
    pub fn remove(&mut self, coords: [i32; 2]) {
        let Some(plants) = self.chunks.remove(&coords) else {
            return;
        };
        for plant in &plants {
            self.ids.remove(&plant.id);
            let (axis, radius, _, _) = plant.solid().upright();
            for square in self.squares_of(axis - radius, axis + radius) {
                if let Some(held) = self.squares.get_mut(&square) {
                    held.retain(|(chunk, _)| *chunk != coords);
                    if held.is_empty() {
                        self.squares.remove(&square);
                    }
                }
            }
        }
        if self.squares.is_empty() {
            self.reach = None;
        }
    }

    /// The plants filed in the squares the box from `low` to `high` touches,
    /// each once, less the ones `skip` names.
    fn touching(
        &self,
        low: DVec2,
        high: DVec2,
        skip: &impl Fn(ScatterId) -> bool,
    ) -> Vec<&ScatterPlant> {
        let mut seen: BTreeSet<([i32; 2], u32)> = BTreeSet::new();
        let mut found = Vec::new();
        for square in self.held_squares(low, high) {
            for place in self.squares.get(&square).into_iter().flatten() {
                if !seen.insert(*place) {
                    continue;
                }
                if let Some(plant) = self
                    .chunks
                    .get(&place.0)
                    .and_then(|plants| plants.get(place.1 as usize))
                    && !skip(plant.id)
                {
                    found.push(plant);
                }
            }
        }
        found
    }

    /// The plants whose solid comes within `radius` metres of `point`,
    /// measured level: the distance from the point to the solid's axis, less
    /// the solid's own radius. Height is not asked about, so a plant up a
    /// bank counts. Nearest first. A radius of any size, an infinite one
    /// included, reads no more squares than the field has.
    pub fn near(
        &self,
        point: DVec3,
        radius: f64,
        skip: impl Fn(ScatterId) -> bool,
    ) -> Vec<&ScatterPlant> {
        let at = DVec2::new(point.x, point.z);
        let reach = radius.max(0.0);
        let mut found: Vec<(f64, &ScatterPlant)> = self
            .touching(at - reach, at + reach, &skip)
            .into_iter()
            .filter_map(|plant| {
                let (axis, own, _, _) = plant.solid().upright();
                let gap = axis.distance(at) - own;
                (gap <= reach).then_some((gap, plant))
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, plant)| plant).collect()
    }

    /// The first plant the ray from `origin` along `direction` enters within
    /// `reach` metres. A ray that starts inside a solid does not meet it.
    ///
    /// `reach` may be infinite: the ray is followed as far as the field has
    /// plants and no further. A ray that is not a number, a negative reach
    /// or a direction of no length meets nothing.
    pub fn ray(
        &self,
        origin: DVec3,
        direction: DVec3,
        reach: f64,
        skip: impl Fn(ScatterId) -> bool,
    ) -> Option<ScatterHit<'_>> {
        let direction = direction.try_normalize()?;
        if reach.is_nan() || reach < 0.0 {
            return None;
        }
        let mut best: Option<ScatterHit<'_>> = None;
        for plant in self.along(origin, direction, reach, 0.0, &skip) {
            if let Some((distance, normal)) = plant.solid().ray(origin, direction)
                && distance <= reach
                && best.as_ref().is_none_or(|hit| distance < hit.distance)
            {
                best = Some(ScatterHit {
                    plant,
                    distance,
                    point: origin + direction * distance,
                    normal,
                });
            }
        }
        best
    }

    /// The first plant an upright capsule meets as its foot moves from `from`
    /// to `to`: a walker `radius` wide and `height` tall.
    ///
    /// A solid is taken as the upright cylinder round it and the capsule as
    /// the cylinder round it, so the answer is the first moment the two
    /// overlap, a little early past the round of a cap. A plant the capsule
    /// already overlaps at `from` is met at distance 0, with the normal
    /// pointing from the plant's axis to the capsule's.
    pub fn sweep(
        &self,
        from: DVec3,
        to: DVec3,
        radius: f64,
        height: f64,
        skip: impl Fn(ScatterId) -> bool,
    ) -> Option<ScatterHit<'_>> {
        let travel = to - from;
        let length = travel.length();
        let start = DVec2::new(from.x, from.z);
        let step = DVec2::new(travel.x, travel.z);
        let mut best: Option<ScatterHit<'_>> = None;
        for plant in self.along(from, travel, 1.0, radius.max(0.0), &skip) {
            let (axis, own, low, high) = plant.solid().upright();
            let reach = own + radius.max(0.0);
            let rel = start - axis;
            let a = step.length_squared();
            let c = rel.length_squared() - reach * reach;
            // The share of the way at which the rounds first touch.
            let t = if c <= 0.0 {
                0.0
            } else if a <= 1e-18 {
                continue;
            } else {
                let b = rel.dot(step);
                let disc = b * b - a * c;
                if disc < 0.0 {
                    continue;
                }
                (-b - disc.sqrt()) / a
            };
            if !(0.0..=1.0).contains(&t) {
                continue;
            }
            let foot = from + travel * t;
            if foot.y > high || foot.y + height < low {
                continue;
            }
            let distance = length * t;
            if best.as_ref().is_none_or(|hit| distance < hit.distance) {
                let out = (DVec2::new(foot.x, foot.z) - axis).normalize_or_zero();
                best = Some(ScatterHit {
                    plant,
                    distance,
                    point: foot,
                    normal: DVec3::new(out.x, 0.0, out.y),
                });
            }
        }
        best
    }

    /// The plants filed in the squares the line from `from` to
    /// `from + travel * most`, widened by `margin`, passes through. The line
    /// is cut to the part of it over the field and walked a square at a time,
    /// so a long ray reads the squares under it and not the box round it, and
    /// an endless one reads no more than the field has.
    fn along(
        &self,
        from: DVec3,
        travel: DVec3,
        most: f64,
        margin: f64,
        skip: &impl Fn(ScatterId) -> bool,
    ) -> Vec<&ScatterPlant> {
        let (start, step) = (DVec2::new(from.x, from.z), DVec2::new(travel.x, travel.z));
        let Some((enter, leave)) = self.over_the_field(start, step, most, margin) else {
            return Vec::new();
        };
        // A line straight up or down stands over one point however long it is.
        let (a, b) = if step == DVec2::ZERO {
            (start, start)
        } else {
            (start + step * enter, start + step * leave)
        };
        let length = a.distance(b);
        // Steps of half a square, each a box widened by the margin.
        let steps = (length / (self.square * 0.5)).ceil().max(1.0);
        let mut found: Vec<&ScatterPlant> = Vec::new();
        let mut previous = a;
        let mut step = 1.0;
        while step <= steps {
            let next = a.lerp(b, step / steps);
            let low = previous.min(next) - margin;
            let high = previous.max(next) + margin;
            for plant in self.touching(low, high, skip) {
                if !found.iter().any(|held| held.id == plant.id) {
                    found.push(plant);
                }
            }
            previous = next;
            step += 1.0;
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scatter::{ScatterFileLayer, ScatterFileStratum, ScatterInstance};

    const TRUNK: ScatterCollider = ScatterCollider::Cylinder {
        base: DVec3::ZERO,
        radius: 0.3,
        height: 4.0,
    };

    /// A chunk at `coords` with an oak at each chunk-local `[x, z]`, feet at
    /// `Y = 0`, on a 0.5 m lattice.
    fn chunk(coords: [i32; 2], oaks: &[[f32; 2]]) -> ScatterFile {
        ScatterFile {
            coords,
            chunk_size: 64.0,
            strata: vec![ScatterFileStratum {
                id: "trees".into(),
                footprint: 0.5,
            }],
            layers: vec![
                ScatterFileLayer {
                    stratum: 0,
                    id: "oak".into(),
                    species: "oak".into(),
                    scale_range: [0.5, 2.0],
                    points: oaks
                        .iter()
                        .enumerate()
                        .map(|(at, &[x, z])| ScatterInstance {
                            position: [x, 0.0, z],
                            scale: 1.0,
                            rank: f32::from(u8::try_from(at).expect("a few oaks")) / 256.0,
                            ..ScatterInstance::default()
                        })
                        .collect(),
                },
                ScatterFileLayer {
                    stratum: 0,
                    id: "fern".into(),
                    species: "fern".into(),
                    scale_range: [1.0, 1.0],
                    points: vec![ScatterInstance {
                        position: [1.25, 0.0, 1.25],
                        scale: 1.0,
                        ..ScatterInstance::default()
                    }],
                },
            ],
        }
    }

    fn field(files: &[ScatterFile]) -> ScatterField {
        let colliders = BTreeMap::from([("oak".to_owned(), TRUNK)]);
        let mut field = ScatterField::default();
        for file in files {
            field.insert(file, &colliders);
        }
        field
    }

    #[test]
    fn a_field_holds_the_plants_with_a_collider_and_gives_one_back_by_its_id() {
        let file = chunk([0, 0], &[[4.25, 0.25], [-20.25, 9.75]]);
        let field = field(std::slice::from_ref(&file));
        // The fern has no collider and is not held.
        assert_eq!(field.len(), 2);
        let id = file.id(0, 1).expect("the second oak");
        let plant = field.plant(id).expect("held");
        assert_eq!(&*plant.species, "oak");
        assert!((plant.position - DVec3::new(-20.25, 0.0, 9.75)).length() < 1e-3);
        assert_eq!(field.plant(file.id(1, 0).expect("the fern")), None);
    }

    /// A question's reach is the caller's, and "no limit" is a fair one: an
    /// endless ray, a radius or a sweep of any size reads the field's own
    /// squares and answers, and one that is not a number meets nothing.
    #[test]
    fn a_question_of_any_reach_reads_no_more_than_the_field() {
        let file = chunk([0, 0], &[[4.25, 0.25], [30.25, 0.25]]);
        let field = field(std::slice::from_ref(&file));
        let eye = DVec3::new(-1.0e6, 1.5, 0.25);

        let hit = field
            .ray(eye, DVec3::X, f64::INFINITY, |_| false)
            .expect("the first oak is ahead, a thousand kilometres off");
        assert!((hit.distance - (1.0e6 + 4.25 - 0.3)).abs() < 1e-2);
        assert!(
            field
                .ray(eye, DVec3::NEG_X, f64::INFINITY, |_| false)
                .is_none()
        );
        // Straight down onto the top of a trunk, from any height.
        let above = DVec3::new(4.25, 1.0e9, 0.25);
        let top = field
            .ray(above, DVec3::NEG_Y, f64::INFINITY, |_| false)
            .expect("the trunk's top");
        assert!((top.point.y - 4.0).abs() < 1e-3);

        assert_eq!(field.near(DVec3::ZERO, f64::INFINITY, |_| false).len(), 2);
        assert_eq!(field.near(DVec3::ZERO, 1.0e12, |_| false).len(), 2);
        let far = DVec3::new(1.0e7, 0.0, 0.25);
        let met = field
            .sweep(eye, far, 0.4, 1.8, |_| false)
            .expect("the walker meets the first oak");
        assert!((met.point.x - (4.25 - 0.7)).abs() < 1e-2);

        for bad in [f64::NAN, -1.0] {
            assert!(field.ray(eye, DVec3::X, bad, |_| false).is_none());
        }
        let nowhere = DVec3::new(f64::NAN, 0.0, 0.0);
        assert!(field.ray(nowhere, DVec3::X, 10.0, |_| false).is_none());
        assert_eq!(field.near(nowhere, 5.0, |_| false).len(), 0);
        assert!(
            field
                .sweep(eye, DVec3::splat(f64::INFINITY), 0.4, 1.8, |_| false)
                .is_none()
        );
        // An empty field answers at once.
        let empty = ScatterField::default();
        assert!(empty.ray(eye, DVec3::X, f64::INFINITY, |_| false).is_none());
        assert_eq!(empty.near(DVec3::ZERO, f64::INFINITY, |_| false).len(), 0);
    }

    #[test]
    fn near_measures_to_the_trunks_surface_and_skips_what_is_hidden() {
        let file = chunk([0, 0], &[[4.25, 0.25], [9.75, 0.25], [30.25, 0.25]]);
        let field = field(std::slice::from_ref(&file));
        let here = DVec3::new(0.25, 50.0, 0.25);
        // 4 m to the first axis, less its 0.3 m; 9.5 m to the second.
        let found = field.near(here, 3.7, |_| false);
        assert_eq!(found.len(), 1);
        assert_eq!(field.near(here, 3.69, |_| false).len(), 0);
        let both = field.near(here, 9.3, |_| false);
        assert_eq!(both.len(), 2);
        assert!(both[0].position.x < both[1].position.x, "nearest first");
        let first = both[0].id;
        let rest = field.near(here, 9.3, |id| id == first);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, both[1].id);
    }

    #[test]
    fn a_ray_meets_the_first_trunk_its_side_or_its_top_and_no_hidden_one() {
        let file = chunk([0, 0], &[[4.25, 0.25], [9.75, 0.25]]);
        let field = field(std::slice::from_ref(&file));
        let eye = DVec3::new(0.25, 1.5, 0.25);
        let hit = field.ray(eye, DVec3::X, 100.0, |_| false).expect("ahead");
        assert!((hit.distance - 3.7).abs() < 1e-6, "{}", hit.distance);
        assert!((hit.normal - DVec3::NEG_X).length() < 1e-6);
        assert!((hit.point - DVec3::new(3.95, 1.5, 0.25)).length() < 1e-6);
        // Out of reach, over the top, and past a hidden one to the next.
        assert!(field.ray(eye, DVec3::X, 3.6, |_| false).is_none());
        let over = DVec3::new(0.25, 4.5, 0.25);
        assert!(field.ray(over, DVec3::X, 100.0, |_| false).is_none());
        let first = hit.plant.id;
        let next = field
            .ray(eye, DVec3::X, 100.0, |id| id == first)
            .expect("the second");
        assert!((next.distance - 9.2).abs() < 1e-6);
        // Straight down onto the top cap.
        let above = DVec3::new(4.25, 10.0, 0.25);
        let top = field
            .ray(above, DVec3::NEG_Y, 100.0, |_| false)
            .expect("the cap");
        assert!((top.distance - 6.0).abs() < 1e-6);
        assert!((top.normal - DVec3::Y).length() < 1e-6);
        // From inside the trunk nothing is met.
        let inside = DVec3::new(4.25, 1.0, 0.25);
        assert!(field.ray(inside, DVec3::Z, 0.2, |_| false).is_none());
    }

    #[test]
    fn a_long_ray_across_chunks_meets_what_a_scan_of_every_plant_meets() {
        let oaks = |shift: f32| -> Vec<[f32; 2]> {
            (0..40_u8)
                .map(|k| {
                    let k = f32::from(k);
                    [
                        (k * 7.3 + shift).rem_euclid(60.0) - 29.75,
                        (k * 11.9).rem_euclid(60.0) - 29.75,
                    ]
                })
                .collect()
        };
        let files = [chunk([0, 0], &oaks(0.0)), chunk([1, 0], &oaks(3.0))];
        let field = field(&files);
        for k in 0..60_u8 {
            let turn = f64::from(k) * 0.1047;
            let origin = DVec3::new(-31.0, 1.0, -31.0 + f64::from(k));
            let direction = DVec3::new(turn.cos(), 0.0, turn.sin() * 0.5).normalize();
            let scan = field
                .plants()
                .filter_map(|plant| Some((plant.solid().ray(origin, direction)?.0, plant.id)))
                .filter(|(distance, _)| *distance <= 120.0)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let asked = field
                .ray(origin, direction, 120.0, |_| false)
                .map(|hit| (hit.distance, hit.plant.id));
            assert_eq!(asked.map(|hit| hit.1), scan.map(|hit| hit.1), "ray {k}");
            if let (Some(asked), Some(scan)) = (asked, scan) {
                assert!((asked.0 - scan.0).abs() < 1e-9, "ray {k}");
            }
        }
    }

    #[test]
    fn a_walker_is_stopped_at_the_trunk_and_passes_beside_it_or_over_it() {
        let file = chunk([0, 0], &[[4.25, 0.25]]);
        let field = field(std::slice::from_ref(&file));
        let (radius, height) = (0.35, 1.8);
        let from = DVec3::new(0.25, 0.0, 0.25);
        let to = DVec3::new(8.25, 0.0, 0.25);
        let hit = field
            .sweep(from, to, radius, height, |_| false)
            .expect("stopped");
        // The rounds touch 0.65 m short of the axis.
        assert!((hit.distance - 3.35).abs() < 1e-6, "{}", hit.distance);
        assert!((hit.normal - DVec3::NEG_X).length() < 1e-6);
        // A metre to the side there is room.
        let aside = DVec3::Z * 1.0;
        assert!(
            field
                .sweep(from + aside, to + aside, radius, height, |_| false)
                .is_none()
        );
        // Above the trunk's top there is nothing to meet, and a felled tree stops nobody.
        let up = DVec3::Y * 4.5;
        assert!(
            field
                .sweep(from + up, to + up, radius, height, |_| false)
                .is_none()
        );
        assert!(
            field
                .sweep(from, to, radius, height, |id| id == hit.plant.id)
                .is_none()
        );
        // Standing in the trunk already is contact at once.
        let stuck = DVec3::new(4.0, 0.0, 0.25);
        let at_once = field
            .sweep(stuck, to, radius, height, |_| false)
            .expect("overlap");
        assert!(at_once.distance.abs() < 1e-12);
    }

    #[test]
    fn a_chunk_leaves_with_its_plants_and_a_turned_scaled_collider_follows_its_plant() {
        let files = [
            chunk([0, 0], &[[31.75, 0.25]]),
            chunk([1, 0], &[[-31.75, 0.25]]),
        ];
        let mut field = field(&files);
        assert_eq!(field.len(), 2);
        // The two stand 0.5 m apart across the chunks' border.
        assert_eq!(
            field
                .near(DVec3::new(32.0, 0.0, 0.25), 0.1, |_| false)
                .len(),
            2
        );
        field.remove([0, 0]);
        assert_eq!(field.len(), 1);
        assert_eq!(
            field
                .near(DVec3::new(32.0, 0.0, 0.25), 0.1, |_| false)
                .len(),
            1
        );
        field.remove([1, 0]);
        assert!(field.is_empty() && field.squares.is_empty());

        // A trunk off its plant's origin, turned a quarter and doubled.
        let off = ScatterCollider::Cylinder {
            base: DVec3::new(1.0, 0.0, 0.0),
            radius: 0.2,
            height: 3.0,
        };
        let placed = off.placed(
            DVec3::new(10.0, 5.0, 10.0),
            std::f64::consts::FRAC_PI_2,
            2.0,
        );
        let turned = glam::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2) * DVec3::X;
        let ScatterSolid::Cylinder {
            base,
            radius,
            height,
        } = placed
        else {
            panic!("a cylinder stays one");
        };
        assert!((base - (DVec3::new(10.0, 5.0, 10.0) + turned * 2.0)).length() < 1e-9);
        assert!((radius - 0.4).abs() < 1e-12 && (height - 6.0).abs() < 1e-12);
    }

    #[test]
    fn a_props_cylinder_capsule_or_sphere_is_its_species_collider() {
        let capsule = PropCollider::Capsule {
            a: DVec3::new(0.0, 2.0, 0.0),
            b: DVec3::new(0.0, 0.5, 0.0),
            radius: 0.5,
        };
        assert_eq!(
            ScatterCollider::of_prop(&[capsule]),
            Some(ScatterCollider::Cylinder {
                base: DVec3::ZERO,
                radius: 0.5,
                height: 2.5
            })
        );
        let sphere = PropCollider::Sphere {
            center: DVec3::Y,
            radius: 0.6,
        };
        assert!(matches!(
            ScatterCollider::of_prop(&[sphere]),
            Some(ScatterCollider::Sphere { .. })
        ));
        assert_eq!(ScatterCollider::of_prop(&[]), None);
    }

    /// What a question costs, printed: run in release with `--ignored
    /// --nocapture`. Trees 8 m apart on average, in a village's worth and in
    /// a forest's.
    #[test]
    #[ignore = "a timing, not a check; run in release"]
    fn what_a_question_costs() {
        for side in [2_i32, 13] {
            let mut field = ScatterField::default();
            let colliders = BTreeMap::from([("oak".to_owned(), TRUNK)]);
            for cx in 0..side {
                for cz in 0..side {
                    let oaks: Vec<[f32; 2]> = (0..64_u8)
                        .map(|k| {
                            let (x, z) = (f32::from(k % 8), f32::from(k / 8));
                            let jitter = f32::from(k.wrapping_mul(37) % 11) * 0.5;
                            [x * 8.0 - 29.75 + jitter, z * 8.0 - 29.75 + jitter * 0.5]
                        })
                        .collect();
                    field.insert(&chunk([cx, cz], &oaks), &colliders);
                }
            }
            let span = f64::from(side) * 64.0 - 64.0;
            let at = |k: u32| {
                let k = f64::from(k);
                DVec3::new(
                    (k * 37.7).rem_euclid(span) - 20.0,
                    1.0,
                    (k * 91.3).rem_euclid(span) - 20.0,
                )
            };
            let rounds = 20_000_u32;
            let time = |ask: &dyn Fn(u32) -> usize| {
                let start = std::time::Instant::now();
                let mut found = 0;
                for k in 0..rounds {
                    found += ask(k);
                }
                (
                    start.elapsed().as_secs_f64() * 1e9 / f64::from(rounds),
                    found,
                )
            };
            let near = time(&|k| field.near(at(k), 2.0, |_| false).len());
            let wide = time(&|k| field.near(at(k), 96.0, |_| false).len());
            let step = DVec3::new(0.08, 0.0, 0.03);
            let sweep = time(&|k| {
                usize::from(
                    field
                        .sweep(at(k), at(k) + step, 0.35, 1.8, |_| false)
                        .is_some(),
                )
            });
            let ray = time(&|k| {
                let direction = DVec3::new(f64::from(k).cos(), -0.05, f64::from(k).sin());
                usize::from(field.ray(at(k), direction, 40.0, |_| false).is_some())
            });
            println!(
                "{} plants: near 2 m {:.0} ns, near 96 m {:.0} ns ({} found a call), a step's sweep {:.0} ns, a 40 m ray {:.0} ns ({} of {} hit)",
                field.len(),
                near.0,
                wide.0,
                wide.1 / rounds as usize,
                sweep.0,
                ray.0,
                ray.1,
                rounds
            );
        }
    }
}
