//! Solids described as signed distance fields: negative inside, positive
//! outside, in metres, in the geometry's own frame. Plain data, evaluated in
//! pure Rust; `ashlar-manifold` meshes the zero set with the kernel's level set.
//!
//! A field is a tree of primitives (spheres, ellipsoids, capsules, round cones
//! and rounded boxes) joined by smooth union, subtraction and intersection,
//! placed by a rigid pose, mirrored by a fold and roughened by value noise. It
//! is recipe data like any other [`Shape`](crate::Shape), so it validates by
//! path before a backend runs and the level-of-detail ladder coarsens it by
//! simplifying the tree.
//!
//! ```
//! use ashlar::{Axis, Geometry, Sdf};
//! // A horned head: a ball, and one horn folded across X into a pair.
//! let head = Sdf::smooth_union(
//!     [
//!         Sdf::sphere([0.0, 0.0, 0.0], 0.1),
//!         Sdf::round_cone([0.05, 0.07, 0.0], [0.1, 0.18, -0.04], 0.025, 0.012)
//!             .folded(Axis::X, 0.0),
//!     ],
//!     0.03,
//! );
//! assert!(head.eval([0.0, 0.0, 0.0].into()) < 0.0);
//! Geometry::sdf(head, 0.01).check()?;
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! Most fields here are not exact distances. An ellipsoid and a smooth blend
//! answer under the true distance, a thin ellipsoid well under it near its
//! rim, and a displacement moves the value by up to its amplitude either way.
//! The mesher only needs the zero set, so only the bounds and the mesher's
//! vertex tolerance lean on the number.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{Axis, Pose, ValidationError, require};

/// Finest triangle edge a field may ask the kernel for, in metres.
pub const MIN_SDF_EDGE: f64 = 0.004;
/// Coarsest, in metres. A coarsened level is clamped to it.
pub const MAX_SDF_EDGE: f64 = 0.5;
/// Most nodes one field may hold.
pub const MAX_SDF_NODES: usize = 256;
/// Deepest nesting one field may hold.
pub const MAX_SDF_DEPTH: usize = 32;
/// Most lattice points the kernel may sample for one field (two interleaved
/// cubic lattices over the field's mesh bounds at its edge).
pub const MAX_SDF_SAMPLES: f64 = 8.0e6;
/// Smallest radius, half extent or rounding a primitive may have, in metres.
pub const MIN_SDF_RADIUS: f64 = 0.002;

/// Largest radius, half extent or rounding a primitive may have, in metres.
const MAX_SDF_RADIUS: f64 = 100.0;
/// Widest blend a smooth operator may take, in metres.
const MAX_SDF_BLEND: f64 = 2.0;

/// A signed distance field. Non-exhaustive, as `Shape` is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum Sdf {
    /// `|p - centre| - radius`.
    Sphere {
        /// Centre in metres.
        centre: [f64; 3],
        /// Radius in metres.
        radius: f64,
    },
    /// An axis-aligned ellipsoid (rotate it with `Posed`). The usual
    /// `k0 (k0 - 1) / k1` bound, `k0 = |q / r|`, `k1 = |q / r²|`; at the
    /// centre (`k1 < 1e-12`) it answers `-min(radii)`. Outside, it answers
    /// at least `|q| - max(radii)`, the distance to the ellipsoid's bounding
    /// ball: far off a thin ellipsoid's plane the usual bound alone answers a
    /// tenth of the distance or less.
    Ellipsoid {
        /// Centre in metres.
        centre: [f64; 3],
        /// Semi-axis along X, Y and Z, in metres.
        radii: [f64; 3],
    },
    /// Distance to the segment `a`-`b` minus `radius`. `a == b` is a sphere.
    Capsule {
        /// One end of the segment.
        a: [f64; 3],
        /// The other end.
        b: [f64; 3],
        /// Radius round the segment, in metres.
        radius: f64,
    },
    /// A cone with spherical ends of `radius_a` at `a` and `radius_b` at `b`
    /// (Quílez's exact round cone). `|radius_a - radius_b|` must be less than
    /// `|b - a|`, or one end's sphere holds the other.
    RoundCone {
        /// Centre of the first end's sphere.
        a: [f64; 3],
        /// Centre of the second end's sphere.
        b: [f64; 3],
        /// Radius at `a`, in metres.
        radius_a: f64,
        /// Radius at `b`, in metres.
        radius_b: f64,
    },
    /// An axis-aligned box of `half_extents` about `centre` with every edge
    /// rounded by `rounding` (`rounding <= min(half_extents)`).
    RoundBox {
        /// Centre in metres.
        centre: [f64; 3],
        /// Half the box's size along X, Y and Z, rounding included.
        half_extents: [f64; 3],
        /// Radius of every edge and corner, in metres.
        rounding: f64,
    },
    /// Polynomial smooth minimum of two or more members over `blend` metres
    /// (`0` is the hard union). Never above the hard union.
    Union {
        /// The fields joined, folded left to right.
        members: Vec<Sdf>,
        /// Width of the fillet where two members meet, in metres.
        blend: f64,
    },
    /// `solid` with every cutter removed: smooth maximum of the solid and each
    /// negated cutter over `blend`. At least one cutter.
    Subtract {
        /// The field cut.
        solid: Box<Sdf>,
        /// The fields removed from it, in order.
        cutters: Vec<Sdf>,
        /// Width of the rounding along each cut's rim, in metres.
        blend: f64,
    },
    /// Smooth maximum of two or more members over `blend`.
    Intersect {
        /// The fields whose shared inside is kept, folded left to right.
        members: Vec<Sdf>,
        /// Width of the rounding where two members' surfaces cross, in metres.
        blend: f64,
    },
    /// `field` placed by a rigid pose: evaluated at `pose.inverse()` of the point.
    Posed {
        /// Where the field's own frame sits in this one.
        pose: Pose,
        /// The field placed.
        field: Box<Sdf>,
    },
    /// `field` mirrored across the plane `axis = offset`: evaluated at the point
    /// folded onto the positive side, so the result is the positive half of
    /// `field` and its reflection. Author the field on the positive side.
    Fold {
        /// The axis the mirror plane is normal to.
        axis: Axis,
        /// Where the plane crosses that axis, in metres.
        offset: f64,
        /// The field mirrored.
        field: Box<Sdf>,
    },
    /// `field` plus `amplitude` times a fractal value noise in `[-1, 1]` of
    /// `octaves` octaves at `wavelength` metres, from `seed`. Requires
    /// `amplitude <= 0.25 * wavelength`, which keeps the moved surface's
    /// bumps no steeper than the noise's cells allow. The rule bounds how far
    /// the surface moves, not the field's slope: with several octaves the
    /// displaced field is no longer a distance bound, and only `bounds`'
    /// growth by twice the amplitude holds the moved surface.
    Displace {
        /// The field roughened.
        field: Box<Sdf>,
        /// Largest move of the surface, in metres.
        amplitude: f64,
        /// Lattice spacing of the first octave, in metres.
        wavelength: f64,
        /// Octaves summed, each at twice the frequency and half the weight.
        octaves: u32,
        /// Seed of the noise lattice.
        seed: u32,
    },
}

impl Sdf {
    /// A ball of `radius` about `centre`.
    #[must_use]
    pub fn sphere(centre: [f64; 3], radius: f64) -> Self {
        Self::Sphere { centre, radius }
    }

    /// An axis-aligned ellipsoid with semi-axes `radii` about `centre`.
    #[must_use]
    pub fn ellipsoid(centre: [f64; 3], radii: [f64; 3]) -> Self {
        Self::Ellipsoid { centre, radii }
    }

    /// A segment from `a` to `b` thickened by `radius`.
    #[must_use]
    pub fn capsule(a: [f64; 3], b: [f64; 3], radius: f64) -> Self {
        Self::Capsule { a, b, radius }
    }

    /// A cone from a ball of `radius_a` at `a` to a ball of `radius_b` at `b`.
    #[must_use]
    pub fn round_cone(a: [f64; 3], b: [f64; 3], radius_a: f64, radius_b: f64) -> Self {
        Self::RoundCone {
            a,
            b,
            radius_a,
            radius_b,
        }
    }

    /// A box of `half_extents` about `centre` with its edges rounded by `rounding`.
    #[must_use]
    pub fn round_box(centre: [f64; 3], half_extents: [f64; 3], rounding: f64) -> Self {
        Self::RoundBox {
            centre,
            half_extents,
            rounding,
        }
    }

    /// The smooth union of `members` over `blend` metres.
    #[must_use]
    pub fn smooth_union(members: impl IntoIterator<Item = Sdf>, blend: f64) -> Self {
        Self::Union {
            members: members.into_iter().collect(),
            blend,
        }
    }

    /// The smooth intersection of `members` over `blend` metres.
    #[must_use]
    pub fn smooth_intersect(members: impl IntoIterator<Item = Sdf>, blend: f64) -> Self {
        Self::Intersect {
            members: members.into_iter().collect(),
            blend,
        }
    }

    /// This field with `cutters` removed, the rims rounded over `blend` metres.
    #[must_use]
    pub fn minus(self, cutters: impl IntoIterator<Item = Sdf>, blend: f64) -> Self {
        Self::Subtract {
            solid: Box::new(self),
            cutters: cutters.into_iter().collect(),
            blend,
        }
    }

    /// This field placed by `pose`.
    #[must_use]
    pub fn posed(self, pose: Pose) -> Self {
        Self::Posed {
            pose,
            field: Box::new(self),
        }
    }

    /// This field's positive side of `axis = offset` and its reflection.
    #[must_use]
    pub fn folded(self, axis: Axis, offset: f64) -> Self {
        Self::Fold {
            axis,
            offset,
            field: Box::new(self),
        }
    }

    /// This field roughened by fractal value noise.
    #[must_use]
    pub fn displaced(self, amplitude: f64, wavelength: f64, octaves: u32, seed: u32) -> Self {
        Self::Displace {
            field: Box::new(self),
            amplitude,
            wavelength,
            octaves,
            seed,
        }
    }

    /// The field at `p`. Pure, deterministic on one machine, `Sync` data.
    #[must_use]
    pub fn eval(&self, p: DVec3) -> f64 {
        match self {
            Self::Sphere { centre, radius } => (p - DVec3::from_array(*centre)).length() - radius,
            Self::Ellipsoid { centre, radii } => {
                let q = p - DVec3::from_array(*centre);
                let r = DVec3::from_array(*radii);
                let k1 = (q / (r * r)).length();
                if k1 < 1e-12 {
                    return -r.min_element();
                }
                let k0 = (q / r).length();
                let bound = k0 * (k0 - 1.0) / k1;
                if k0 <= 1.0 {
                    return bound;
                }
                // Off a thin ellipsoid's plane `k1` is huge and the bound
                // falls far under the distance; the ellipsoid's bounding
                // ball is never nearer than the ellipsoid, so its distance
                // holds the far field up.
                bound.max(q.length() - r.max_element())
            }
            Self::Capsule { a, b, radius } => {
                let a = DVec3::from_array(*a);
                let pa = p - a;
                let ba = DVec3::from_array(*b) - a;
                let len2 = ba.length_squared();
                let h = if len2 > 0.0 {
                    (pa.dot(ba) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (pa - ba * h).length() - radius
            }
            Self::RoundCone {
                a,
                b,
                radius_a,
                radius_b,
            } => round_cone(
                p,
                DVec3::from_array(*a),
                DVec3::from_array(*b),
                *radius_a,
                *radius_b,
            ),
            Self::RoundBox {
                centre,
                half_extents,
                rounding,
            } => {
                let q = (p - DVec3::from_array(*centre)).abs() - DVec3::from_array(*half_extents)
                    + DVec3::splat(*rounding);
                q.max(DVec3::ZERO).length() + q.max_element().min(0.0) - rounding
            }
            Self::Union { members, blend } => fold_members(members, p, |a, b| smin(a, b, *blend)),
            Self::Intersect { members, blend } => {
                fold_members(members, p, |a, b| smax(a, b, *blend))
            }
            Self::Subtract {
                solid,
                cutters,
                blend,
            } => cutters
                .iter()
                .fold(solid.eval(p), |d, cutter| smax(d, -cutter.eval(p), *blend)),
            Self::Posed { pose, field } => field.eval(pose.inverse().transform_point(p)),
            Self::Fold {
                axis,
                offset,
                field,
            } => {
                let mut folded = p.to_array();
                let i = axis.index();
                folded[i] = offset + (folded[i] - offset).abs();
                field.eval(DVec3::from_array(folded))
            }
            Self::Displace {
                field,
                amplitude,
                wavelength,
                octaves,
                seed,
            } => field.eval(p) + amplitude * fractal_noise(p, *wavelength, *octaves, *seed),
        }
    }

    /// A box holding every point where the field is negative, in this field's
    /// frame, or `None` when it provably holds none (an intersection of
    /// disjoint boxes, or a fold of a field wholly on the plane's negative
    /// side).
    ///
    /// Conservative: primitives exactly, `Posed` by its eight transformed
    /// corners, `Fold` by the box's positive half and its mirror, `Intersect`
    /// by the intersection of member boxes, `Subtract` by the solid's box. A
    /// smooth union can sink below its lowest member by up to `blend` once
    /// three or more members fold together, and a member may answer about half
    /// its true distance, so `Union` grows the union of member boxes by
    /// `min(0.5 (n - 1), 2) * blend` for `n` members, and `Displace` grows its
    /// field's box by `2 * amplitude`.
    #[must_use]
    pub fn bounds(&self) -> Option<[DVec3; 2]> {
        match self {
            Self::Sphere { centre, radius } => {
                let c = DVec3::from_array(*centre);
                Some([c - DVec3::splat(*radius), c + DVec3::splat(*radius)])
            }
            Self::Ellipsoid { centre, radii } => {
                let c = DVec3::from_array(*centre);
                let r = DVec3::from_array(*radii);
                Some([c - r, c + r])
            }
            Self::Capsule { a, b, radius } => {
                let (a, b) = (DVec3::from_array(*a), DVec3::from_array(*b));
                let r = DVec3::splat(*radius);
                Some([a.min(b) - r, a.max(b) + r])
            }
            Self::RoundCone {
                a,
                b,
                radius_a,
                radius_b,
            } => {
                let (a, b) = (DVec3::from_array(*a), DVec3::from_array(*b));
                let (ra, rb) = (DVec3::splat(*radius_a), DVec3::splat(*radius_b));
                Some([(a - ra).min(b - rb), (a + ra).max(b + rb)])
            }
            Self::RoundBox {
                centre,
                half_extents,
                ..
            } => {
                let c = DVec3::from_array(*centre);
                let h = DVec3::from_array(*half_extents);
                Some([c - h, c + h])
            }
            Self::Union { members, blend } => {
                let [lo, hi] = merge_boxes(members.iter().filter_map(Self::bounds))?;
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a member count under MAX_SDF_NODES"
                )]
                let pairs = members.len().saturating_sub(1) as f64;
                let grow = DVec3::splat((0.5 * pairs).min(2.0) * blend.max(0.0));
                Some([lo - grow, hi + grow])
            }
            Self::Intersect { members, .. } => {
                let mut boxes = members.iter().map(Self::bounds);
                let [mut lo, mut hi] = boxes.next()??;
                for member in boxes {
                    let [member_lo, member_hi] = member?;
                    lo = lo.max(member_lo);
                    hi = hi.min(member_hi);
                }
                (lo.cmple(hi).all()).then_some([lo, hi])
            }
            Self::Subtract { solid, .. } => solid.bounds(),
            Self::Posed { pose, field } => {
                let local = field.bounds()?;
                crate::geometry::boxed(
                    crate::geometry::corners(local)
                        .into_iter()
                        .map(|corner| pose.transform_point(corner)),
                )
            }
            Self::Fold {
                axis,
                offset,
                field,
            } => {
                let [mut lo, hi] = field.bounds()?;
                let i = axis.index();
                // Only the positive half is ever evaluated, so a box wholly
                // on the negative side holds nothing.
                lo[i] = lo[i].max(*offset);
                if lo[i] > hi[i] {
                    return None;
                }
                lo[i] = 2.0 * offset - hi[i];
                Some([lo, hi])
            }
            Self::Displace {
                field, amplitude, ..
            } => {
                let [lo, hi] = field.bounds()?;
                let grow = DVec3::splat(2.0 * amplitude.abs());
                Some([lo - grow, hi + grow])
            }
        }
    }

    /// Nodes in the tree, this one included.
    #[must_use]
    pub fn node_count(&self) -> usize {
        1 + self.children().map(Self::node_count).sum::<usize>()
    }

    /// Levels in the tree, this one included: a primitive is one deep.
    fn depth(&self) -> usize {
        1 + self.children().map(Self::depth).max().unwrap_or(0)
    }

    /// The direct children of this node, in order.
    fn children(&self) -> Box<dyn Iterator<Item = &Sdf> + '_> {
        match self {
            Self::Sphere { .. }
            | Self::Ellipsoid { .. }
            | Self::Capsule { .. }
            | Self::RoundCone { .. }
            | Self::RoundBox { .. } => Box::new(std::iter::empty()),
            Self::Union { members, .. } | Self::Intersect { members, .. } => {
                Box::new(members.iter())
            }
            Self::Subtract { solid, cutters, .. } => {
                Box::new(std::iter::once(&**solid).chain(cutters.iter()))
            }
            Self::Posed { field, .. } | Self::Fold { field, .. } | Self::Displace { field, .. } => {
                Box::new(std::iter::once(&**field))
            }
        }
    }

    /// Every rule above, reported at `{path}` and below it, e.g.
    /// `geometry.field.members[1].radius`. Checks: finite numbers; radii, half
    /// extents and rounding at least `MIN_SDF_RADIUS` and at most 100 m;
    /// `rounding <= min(half_extents)`; round-cone ends as documented; `blend`
    /// in `0.0..=2.0`; union and intersect at least two members, subtract at
    /// least one cutter; `pose` valid; displacement `amplitude` in `(0, 0.5]`,
    /// `wavelength >= 0.01`, `amplitude <= 0.25 * wavelength`, `octaves` in
    /// `1..=6`; at most `MAX_SDF_NODES` nodes and `MAX_SDF_DEPTH` deep; and
    /// every node's [`bounds`](Self::bounds) is `Some`, since a node with no
    /// inside is an authoring mistake wherever it sits.
    ///
    /// # Errors
    /// The first rule broken, by path.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        let nodes = self.node_count();
        require(
            nodes <= MAX_SDF_NODES,
            path,
            &format!("sdf field has {nodes} nodes, over the {MAX_SDF_NODES} one field may hold"),
        )?;
        require(
            self.depth() <= MAX_SDF_DEPTH,
            path,
            &format!("sdf field nests deeper than {MAX_SDF_DEPTH} levels"),
        )?;
        self.check_node(path)
    }

    #[allow(clippy::too_many_lines, reason = "one rule set per node kind")]
    fn check_node(&self, path: &str) -> Result<(), ValidationError> {
        match self {
            Self::Sphere { centre, radius } => {
                point(centre, &format!("{path}.centre"))?;
                radius_in_range(*radius, &format!("{path}.radius"))?;
            }
            Self::Ellipsoid { centre, radii } => {
                point(centre, &format!("{path}.centre"))?;
                for radius in radii {
                    radius_in_range(*radius, &format!("{path}.radii"))?;
                }
            }
            Self::Capsule { a, b, radius } => {
                point(a, &format!("{path}.a"))?;
                point(b, &format!("{path}.b"))?;
                radius_in_range(*radius, &format!("{path}.radius"))?;
            }
            Self::RoundCone {
                a,
                b,
                radius_a,
                radius_b,
            } => {
                point(a, &format!("{path}.a"))?;
                point(b, &format!("{path}.b"))?;
                radius_in_range(*radius_a, &format!("{path}.radius_a"))?;
                radius_in_range(*radius_b, &format!("{path}.radius_b"))?;
                let length = (DVec3::from_array(*b) - DVec3::from_array(*a)).length();
                require(
                    (radius_a - radius_b).abs() < length,
                    path,
                    "round cone ends must differ in radius by less than their distance apart, or one end's sphere holds the other",
                )?;
            }
            Self::RoundBox {
                centre,
                half_extents,
                rounding,
            } => {
                point(centre, &format!("{path}.centre"))?;
                for half in half_extents {
                    radius_in_range(*half, &format!("{path}.half_extents"))?;
                }
                radius_in_range(*rounding, &format!("{path}.rounding"))?;
                require(
                    half_extents.iter().all(|half| rounding <= half),
                    &format!("{path}.rounding"),
                    "rounding must be at most the smallest half extent",
                )?;
            }
            Self::Union { members, blend } => {
                blend_in_range(*blend, path)?;
                require(
                    members.len() >= 2,
                    &format!("{path}.members"),
                    "sdf union requires two members",
                )?;
                check_list(members, &format!("{path}.members"))?;
            }
            Self::Intersect { members, blend } => {
                blend_in_range(*blend, path)?;
                require(
                    members.len() >= 2,
                    &format!("{path}.members"),
                    "sdf intersection requires two members",
                )?;
                check_list(members, &format!("{path}.members"))?;
            }
            Self::Subtract {
                solid,
                cutters,
                blend,
            } => {
                blend_in_range(*blend, path)?;
                require(
                    !cutters.is_empty(),
                    &format!("{path}.cutters"),
                    "sdf subtraction requires a cutter",
                )?;
                solid.check_node(&format!("{path}.solid"))?;
                check_list(cutters, &format!("{path}.cutters"))?;
            }
            Self::Posed { pose, field } => {
                pose.validate(&format!("{path}.pose"))?;
                field.check_node(&format!("{path}.field"))?;
            }
            Self::Fold { offset, field, .. } => {
                require(
                    offset.is_finite(),
                    &format!("{path}.offset"),
                    "fold offset must be finite",
                )?;
                field.check_node(&format!("{path}.field"))?;
            }
            Self::Displace {
                field,
                amplitude,
                wavelength,
                octaves,
                ..
            } => {
                require(
                    wavelength.is_finite() && *wavelength >= 0.01,
                    &format!("{path}.wavelength"),
                    "displacement wavelength must be finite and at least 0.01 m",
                )?;
                require(
                    amplitude.is_finite() && *amplitude > 0.0 && *amplitude <= 0.5,
                    &format!("{path}.amplitude"),
                    "displacement amplitude must be finite, positive and at most 0.5 m",
                )?;
                require(
                    *amplitude <= 0.25 * wavelength,
                    &format!("{path}.amplitude"),
                    "displacement amplitude must be at most a quarter of its wavelength, or its bumps grow steeper than the lattice can follow",
                )?;
                require(
                    (1..=6).contains(octaves),
                    &format!("{path}.octaves"),
                    "displacement octaves must be 1 to 6",
                )?;
                field.check_node(&format!("{path}.field"))?;
            }
        }
        require(
            self.bounds().is_some(),
            path,
            "sdf field has no inside: its bounds hold no point where it is negative",
        )
    }

    /// The field for a level whose feature size is `min_feature` metres:
    /// `Displace` nodes with `4 * amplitude < min_feature` are replaced by their
    /// field; `Union` members and `Subtract` cutters whose bounds' middle extent
    /// is under `min_feature` are dropped (the thin rule `Shape::Union` follows);
    /// a union left with one member is that member; a subtract left with no
    /// cutter is its solid; an intersect loses nothing and is `None` if any member
    /// is. `None` when nothing survives. `min_feature <= 0` returns a clone.
    #[must_use]
    pub fn simplified(&self, min_feature: f64) -> Option<Self> {
        if min_feature.is_nan() || min_feature <= 0.0 {
            return Some(self.clone());
        }
        let thin = |field: &Sdf| {
            field.bounds().is_none_or(|[lo, hi]| {
                let mut extents = (hi - lo).to_array();
                extents.sort_by(f64::total_cmp);
                extents[1] < min_feature
            })
        };
        Some(match self {
            Self::Sphere { .. }
            | Self::Ellipsoid { .. }
            | Self::Capsule { .. }
            | Self::RoundCone { .. }
            | Self::RoundBox { .. } => self.clone(),
            Self::Union { members, blend } => {
                let mut kept: Vec<Self> = members
                    .iter()
                    .filter(|member| !thin(member))
                    .filter_map(|member| member.simplified(min_feature))
                    .collect();
                match kept.len() {
                    0 => return None,
                    1 => return kept.pop(),
                    _ => Self::Union {
                        members: kept,
                        blend: *blend,
                    },
                }
            }
            Self::Subtract {
                solid,
                cutters,
                blend,
            } => {
                let solid = solid.simplified(min_feature)?;
                let cutters: Vec<Self> = cutters
                    .iter()
                    .filter(|cutter| !thin(cutter))
                    .filter_map(|cutter| cutter.simplified(min_feature))
                    .collect();
                if cutters.is_empty() {
                    return Some(solid);
                }
                Self::Subtract {
                    solid: Box::new(solid),
                    cutters,
                    blend: *blend,
                }
            }
            Self::Intersect { members, blend } => Self::Intersect {
                members: members
                    .iter()
                    .map(|member| member.simplified(min_feature))
                    .collect::<Option<_>>()?,
                blend: *blend,
            },
            Self::Posed { pose, field } => Self::Posed {
                pose: *pose,
                field: Box::new(field.simplified(min_feature)?),
            },
            Self::Fold {
                axis,
                offset,
                field,
            } => Self::Fold {
                axis: *axis,
                offset: *offset,
                field: Box::new(field.simplified(min_feature)?),
            },
            Self::Displace {
                field,
                amplitude,
                wavelength,
                octaves,
                seed,
            } => {
                let field = field.simplified(min_feature)?;
                if 4.0 * amplitude < min_feature {
                    return Some(field);
                }
                Self::Displace {
                    field: Box::new(field),
                    amplitude: *amplitude,
                    wavelength: *wavelength,
                    octaves: *octaves,
                    seed: *seed,
                }
            }
        })
    }
}

/// The box the kernel meshes `field` in: its bounds grown by `2 * edge` on
/// every side. Validation and the kernel both use this, so they agree.
#[must_use]
pub fn mesh_bounds(field: &Sdf, edge: f64) -> Option<[DVec3; 2]> {
    let [lo, hi] = field.bounds()?;
    let grow = DVec3::splat(2.0 * edge);
    Some([lo - grow, hi + grow])
}

/// How many lattice points the kernel samples over `bounds` at `edge`:
/// `2 * Π (ceil(extent_i / edge) + 1)`.
#[must_use]
pub fn sample_count(bounds: [DVec3; 2], edge: f64) -> f64 {
    let [lo, hi] = bounds;
    let cells = ((hi - lo) / edge).ceil() + DVec3::ONE;
    2.0 * cells.x * cells.y * cells.z
}

/// Fold `members` left to right with `join`; `+inf` (outside everywhere) for
/// an empty list, which validation refuses.
fn fold_members(members: &[Sdf], p: DVec3, join: impl Fn(f64, f64) -> f64) -> f64 {
    let mut iter = members.iter();
    let Some(first) = iter.next() else {
        return f64::INFINITY;
    };
    iter.fold(first.eval(p), |d, member| join(d, member.eval(p)))
}

/// The box round every box in `boxes`, or `None` when there are none.
fn merge_boxes(boxes: impl Iterator<Item = [DVec3; 2]>) -> Option<[DVec3; 2]> {
    crate::geometry::boxed(boxes.flatten())
}

/// Quílez's exact round cone: balls of `r1` at `a` and `r2` at `b` and the
/// cone tangent to both. The names are his.
#[allow(
    clippy::many_single_char_names,
    reason = "the published formula's names"
)]
fn round_cone(p: DVec3, a: DVec3, b: DVec3, r1: f64, r2: f64) -> f64 {
    let ba = b - a;
    let l2 = ba.length_squared();
    if l2 <= 0.0 {
        return (p - a).length() - r1.max(r2);
    }
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let x2 = (pa * l2 - ba * y).length_squared();
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

/// Polynomial smooth maximum: `max(a, b)` with the crease rounded over `k`.
/// Never below `max(a, b)`, and equal to it where `|a - b| >= k`.
fn smax(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}

/// Polynomial smooth minimum. Never above `min(a, b)`.
fn smin(a: f64, b: f64, k: f64) -> f64 {
    -smax(-a, -b, k)
}

/// Fractal value noise in `[-1, 1]`: octave `o` at `p / wavelength * 2^o`
/// shifted by `(13.7, 7.3, 19.1) * o`, seeded `seed ^ (o * 0x9E37_79B9)`,
/// weighted `0.5^o` and normalised by the weights' sum.
fn fractal_noise(p: DVec3, wavelength: f64, octaves: u32, seed: u32) -> f64 {
    let base = p / wavelength;
    let (mut sum, mut total, mut weight, mut frequency) = (0.0, 0.0, 1.0, 1.0);
    for octave in 0..octaves {
        let shift = DVec3::new(13.7, 7.3, 19.1) * f64::from(octave);
        let octave_seed = seed ^ octave.wrapping_mul(0x9E37_79B9);
        sum += weight * crate::deform::smooth_value_noise_3d(base * frequency + shift, octave_seed);
        total += weight;
        weight *= 0.5;
        frequency *= 2.0;
    }
    if total > 0.0 { sum / total } else { 0.0 }
}

fn point(value: &[f64; 3], path: &str) -> Result<(), ValidationError> {
    require(
        value.iter().all(|n| n.is_finite()),
        path,
        "sdf point must be finite",
    )
}

fn radius_in_range(value: f64, path: &str) -> Result<(), ValidationError> {
    require(
        value.is_finite() && (MIN_SDF_RADIUS..=MAX_SDF_RADIUS).contains(&value),
        path,
        "sdf radius, half extent or rounding must be finite, at least 0.002 m and at most 100 m",
    )
}

fn blend_in_range(blend: f64, path: &str) -> Result<(), ValidationError> {
    require(
        blend.is_finite() && (0.0..=MAX_SDF_BLEND).contains(&blend),
        &format!("{path}.blend"),
        "sdf blend must be finite and in 0 to 2 m",
    )
}

fn check_list(fields: &[Sdf], prefix: &str) -> Result<(), ValidationError> {
    for (i, field) in fields.iter().enumerate() {
        field.check_node(&format!("{prefix}[{i}]"))?;
    }
    Ok(())
}
