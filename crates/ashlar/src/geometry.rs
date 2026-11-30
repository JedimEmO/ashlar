use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::deform::Deformer;
use crate::loft::{LoftStation, validate_loft};
use crate::profile::Profile2D;
use crate::spine::Spine3D;
use crate::{ValidationError, name, require};

/// The eight corners of an axis-aligned box, in no particular order.
pub(crate) fn corners([min, max]: [DVec3; 2]) -> [DVec3; 8] {
    [
        DVec3::new(min.x, min.y, min.z),
        DVec3::new(max.x, min.y, min.z),
        DVec3::new(min.x, max.y, min.z),
        DVec3::new(max.x, max.y, min.z),
        DVec3::new(min.x, min.y, max.z),
        DVec3::new(max.x, min.y, max.z),
        DVec3::new(min.x, max.y, max.z),
        DVec3::new(max.x, max.y, max.z),
    ]
}

/// A box around `points`, or `None` when there are none.
pub(crate) fn boxed(points: impl Iterator<Item = DVec3>) -> Option<[DVec3; 2]> {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    let mut seen = false;
    for point in points {
        seen = true;
        min = min.min(point);
        max = max.max(point);
    }
    seen.then_some([min, max])
}

/// Rigid local placement. Dimensions belong to geometry, not hidden scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct Pose {
    /// Translation in metres in the parent's coordinate system.
    pub translation: DVec3,
    /// Unit quaternion rotating local axes into the parent frame.
    pub rotation: DQuat,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
        }
    }
}

impl Pose {
    /// Place an object without rotating its axes.
    pub fn at(translation: [f64; 3]) -> Self {
        Self {
            translation: translation.into(),
            ..Self::default()
        }
    }

    /// Set an absolute local rotation. Validation rejects non-unit quaternions.
    pub fn rotated(mut self, rotation: DQuat) -> Self {
        self.rotation = rotation;
        self
    }

    /// Convert a point from this local frame to its parent's frame.
    pub fn transform_point(self, point: DVec3) -> DVec3 {
        self.translation + self.rotation * point
    }

    /// Express a pose given in this frame in this frame's parent instead.
    /// Composition is `self` then `local`, the same order as nesting geometry.
    pub fn compose(self, local: Self) -> Self {
        Self {
            translation: self.transform_point(local.translation),
            rotation: self.rotation * local.rotation,
        }
    }

    /// The placement that undoes this one. Poses are rigid, so this is exact
    /// apart from rounding.
    pub fn inverse(self) -> Self {
        let rotation = self.rotation.inverse();
        Self {
            translation: rotation * -self.translation,
            rotation,
        }
    }

    pub(crate) fn validate(self, path: &str) -> Result<(), ValidationError> {
        require(
            self.translation.is_finite(),
            path,
            "translation must be finite",
        )?;
        require(
            self.rotation.is_finite() && (self.rotation.length_squared() - 1.0).abs() < 1e-9,
            path,
            "rotation must be a finite unit quaternion",
        )
    }

    /// Deterministic 64-bit content hash for geometry caching and incremental
    /// editor invalidation.
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        fnv1a_serialize(self)
    }
}

fn fnv1a_serialize<T: Serialize>(value: &T) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    if let Ok(text) = ron::to_string(value) {
        for &b in text.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// One coordinate axis of a local frame. Right-handed and Y-up, as everywhere else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Axis {
    /// Local X.
    X,
    /// Local Y, the up axis.
    #[default]
    Y,
    /// Local Z.
    Z,
}

impl Axis {
    /// The unit vector along this axis.
    pub fn unit(self) -> DVec3 {
        match self {
            Self::X => DVec3::X,
            Self::Y => DVec3::Y,
            Self::Z => DVec3::Z,
        }
    }

    /// Index into an `[f64; 3]` or a `DVec3`.
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    /// The other two axes, in the order that keeps the frame right-handed:
    /// X gives (Y, Z), Y gives (Z, X) and Z gives (X, Y).
    pub fn tangents(self) -> (Self, Self) {
        match self {
            Self::X => (Self::Y, Self::Z),
            Self::Y => (Self::Z, Self::X),
            Self::Z => (Self::X, Self::Y),
        }
    }
}

/// A reflection plane perpendicular to one axis of the enclosing local frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorPlane {
    /// Axis the plane is perpendicular to.
    pub axis: Axis,
    /// Where the plane crosses that axis, in metres.
    pub offset: f64,
}

impl MirrorPlane {
    /// A plane perpendicular to `axis`, crossing it at `offset` metres.
    pub fn new(axis: Axis, offset: f64) -> Self {
        Self { axis, offset }
    }
}

/// A solid expression and its placement within the enclosing expression or part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct Geometry {
    /// Unevaluated shape. A backend must explicitly support each operation it uses.
    pub shape: Shape,
    /// Applied after evaluating the shape.
    pub pose: Pose,
    /// Material slot worn by the faces this geometry exposes when it is used as
    /// a cutter.
    ///
    /// It means something only on a *cutter root*, an entry of a
    /// [`Shape::Difference`] list that is not itself inside another cutter
    /// root, and validation refuses it anywhere else. `None` falls back to the
    /// enclosing element's `cut_material_slot`, then to its `material_slot`. It
    /// is skipped when empty, so a recipe written before the field existed
    /// reads and writes unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_slot: Option<String>,
    /// Id marking this cutter as a portal, an opening a game walks through.
    ///
    /// It means something only on a *cutter root*, exactly as `cut_slot` does,
    /// and validation refuses it anywhere else. A backend publishes one
    /// [`PortalShape`](crate::PortalShape) per marked cutter, and a portal may
    /// not sit under an [`Shape::Array`] or a [`Shape::Mirror`] because its
    /// frame would not then be one rigid pose. It is skipped when empty, so a
    /// recipe written before the field existed reads and writes unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portal: Option<String>,
}

/// Planar chamfer or quarter-ellipse fillet along the bottom (`Y = 0`) and/or
/// top (`Y = height` / `depth`) cap edges of a cylinder or extrusion.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct CapBevel {
    /// Radial / inward horizontal inset in metres (`> 0.0`).
    pub inset: f64,
    /// Vertical height along the extrusion/cylinder axis in metres (`> 0.0`).
    pub height: f64,
    /// Subdivision count (`1` = planar chamfer; `>= 2` = quarter-ellipse fillet).
    pub segments: u32,
    /// Bevel the bottom (`Y = 0`) cap edge.
    pub bottom: bool,
    /// Bevel the top (`Y = height` / `depth`) cap edge.
    pub top: bool,
}

impl CapBevel {
    /// Symmetric `45°` planar chamfer on both bottom and top caps.
    pub const fn chamfer(size: f64) -> Self {
        Self {
            inset: size,
            height: size,
            segments: 1,
            bottom: true,
            top: true,
        }
    }

    /// Symmetric circular fillet of `radius` with `segments` subdivisions on both caps.
    pub const fn fillet(radius: f64, segments: u32) -> Self {
        Self {
            inset: radius,
            height: radius,
            segments,
            bottom: true,
            top: true,
        }
    }

    /// Asymmetric bevel `(inset, height)` with `segments` steps on both caps.
    pub const fn custom(inset: f64, height: f64, segments: u32) -> Self {
        Self {
            inset,
            height,
            segments,
            bottom: true,
            top: true,
        }
    }

    /// Bevel only the top cap (`Y = height` / `depth`), leaving `Y = 0` flush.
    pub const fn top_only(mut self) -> Self {
        self.bottom = false;
        self.top = true;
        self
    }

    /// Bevel only the bottom cap (`Y = 0`), leaving the top cap flush.
    pub const fn bottom_only(mut self) -> Self {
        self.bottom = true;
        self.top = false;
        self
    }

    /// Scale fillet subdivisions for a coarser LOD while keeping chamfers at `1`.
    pub(crate) fn scaled_segments(mut self, segment_scale: f64) -> Self {
        if self.segments > 1 && segment_scale < 1.0 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "bounded positive segment count scaled by <= 1.0"
            )]
            let s = (f64::from(self.segments) * segment_scale.max(0.0)).round() as u32;
            self.segments = s.max(1).min(self.segments);
        }
        self
    }
}

/// How a [`Shape::Grid`] closes into a solid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum GridBack {
    /// The sheet thickened by this many metres behind its front, along the
    /// front's vertex normals, and closed by a rim round its border: a cloth,
    /// a page, a cover.
    Thickness(f64),
    /// A second grid of the same shape whose border points equal the front's
    /// border points; the two faces meet at that seam: a pillow, a mattress.
    /// Its cells face the other way, so its outward side is away from the
    /// front.
    Surface(Vec<[f64; 3]>),
}

/// Initial solid vocabulary; independent of building function and visual style.
///
/// Non-exhaustive: a backend matches on it and must reject the operations it
/// does not implement, so adding a node is not a breaking change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum Shape {
    /// Axis-aligned box from the origin to `size`, in X/Y/Z metres.
    Cuboid {
        /// Positive extent on each axis.
        size: [f64; 3],
    },
    /// Box with planar edge and corner chamfers, preserving its outer bounds.
    ChamferedCuboid {
        /// Positive X/Y/Z extent in metres.
        size: [f64; 3],
        /// Inset along each face, strictly less than half the smallest extent.
        bevel: f64,
    },
    /// Cylinder centred on the Y axis, from Y=0 to Y=height, with optional cap bevels.
    Cylinder {
        /// Positive radius in metres.
        radius: f64,
        /// Positive height in metres.
        height: f64,
        /// Circumference subdivision count, at least three.
        segments: u32,
        /// Optional planar chamfer or rounded fillet on the bottom/top caps.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bevel: Option<CapBevel>,
    },
    /// Simple polygon (or semantic [`Profile2D`]) in X/Z, extruded from Y=0 to
    /// Y=depth, with optional interior hole contours and cap bevels.
    Extrusion {
        /// Unclosed outer boundary in either winding; empty when `shape_2d` is used.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profile: Vec<[f64; 2]>,
        /// Optional unclosed interior hole contours in X/Z, strictly inside
        /// `profile` and disjoint from one another.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        holes: Vec<Vec<[f64; 2]>>,
        /// Optional semantic 2D profile AST (arcs, Béziers, fillets, offsets, shells).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape_2d: Option<Profile2D>,
        /// Positive extrusion distance in metres.
        depth: f64,
        /// Optional planar chamfer or rounded fillet around bottom/top edges.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bevel: Option<CapBevel>,
    },
    /// A 2D `[x, y]` cross-section swept along a 3D polyline or [`Spine3D`]
    /// with parallel-transported local frames, 3D mitered corners, optional
    /// end-to-end taper and twist, and watertight end caps (or a closed ring).
    Sweep {
        /// Unclosed simple polygon `[x, y]`; empty when `shape_2d` is used.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profile: Vec<[f64; 2]>,
        /// Optional semantic 2D cross-section AST.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape_2d: Option<Profile2D>,
        /// Polyline spine in local 3D space; empty when `spine_3d` is used.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        path: Vec<[f64; 3]>,
        /// Optional semantic 3D curve spine (catenary, Bézier, arc, helix).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spine_3d: Option<Spine3D>,
        /// Whether the spine closes back onto `path[0]` with a mitered joint.
        #[serde(default, skip_serializing_if = "is_false_flag")]
        closed: bool,
        /// Uniform cross-section scale at the end of an open path (`1.0` by default).
        #[serde(default = "unit_scale", skip_serializing_if = "is_unit_scale")]
        scale_end: f64,
        /// Total axial twist from start to end in degrees (`0.0` by default).
        #[serde(default, skip_serializing_if = "is_zero_angle")]
        twist_degrees: f64,
    },
    /// Multi-station loft transitioning smoothly across two or more posed 2D
    /// [`LoftStation`] cross-sections (for hulls, forged blades, horns, vessels,
    /// flared buttresses, and sculpted ribs).
    Loft {
        /// Ordered 3D cross-section stations (`>= 2`, or `>= 3` when `closed`).
        stations: Vec<LoftStation>,
        /// Whether the last station closes back onto `stations[0]`.
        #[serde(default, skip_serializing_if = "is_false_flag")]
        closed: bool,
    },
    /// A profile in the half-plane `x >= 0` of X/Y, turned a full circle about
    /// the Y axis: a dome, a silo, a flared plinth, a ring collar.
    Revolve {
        /// Unclosed simple polygon of `[radius, height]` pairs; empty when `shape_2d` is used.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profile: Vec<[f64; 2]>,
        /// Optional semantic 2D meridian profile in `x >= 0`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape_2d: Option<Profile2D>,
        /// Subdivision count of a full turn, at least three. A partial sweep
        /// uses its share of them.
        segments: u32,
        /// How far round the profile turns, in degrees, `0 < sweep <= 360`.
        /// A partial sweep starts on the +X axis and turns towards -Z, which
        /// is a positive rotation about Y; a wedge of a round wall is placed by
        /// rotating it about Y.
        #[serde(default = "full_turn", skip_serializing_if = "is_full_turn")]
        sweep: f64,
    },
    /// The convex hull of a set of points, in this expression's frame.
    Hull {
        /// At least four points that are not all in one plane.
        points: Vec<[f64; 3]>,
    },
    /// A solid sculpted as a signed distance field ([`crate::sdf::Sdf`]), meshed
    /// by the backend as the field's zero set with triangles about `edge`
    /// metres on a side. A closed solid: it can be cut, joined, merged, arrayed,
    /// mirrored and deformed like any primitive.
    Sdf {
        /// The field, in this expression's frame.
        field: crate::sdf::Sdf,
        /// Target triangle edge in metres, `MIN_SDF_EDGE..=MAX_SDF_EDGE`.
        edge: f64,
    },
    /// One-sided flat quads, drawn as they are: a surface, not a solid. See
    /// [`Geometry::facets`].
    Facets {
        /// Each quad's four corners, anticlockwise seen from its front.
        quads: Vec<[[f64; 3]; 4]>,
    },
    /// A closed solid made from a grid of points: a cloth, a page, a cover, a
    /// cushion. See [`crate::grid`].
    Grid {
        /// The front surface, row-major: `rows * columns` points in this
        /// expression's frame. The front faces along
        /// `(p[r+1][c] - p[r][c]) x (p[r][c+1] - p[r][c])`.
        points: Vec<[f64; 3]>,
        /// Points per row, at least 2.
        columns: u32,
        /// Rest-space UV of each point, metres, one a point; empty derives
        /// them from the polyline lengths of the first row and column.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        uvs: Vec<[f64; 2]>,
        /// How the grid closes.
        back: GridBack,
    },
    /// Subtract cutters in this expression's local frame. Cut faces use the
    /// enclosing element's cut slot when present, otherwise its main slot.
    Difference {
        /// Original solid, including its local placement.
        solid: Box<Geometry>,
        /// One or more independently positioned cutters.
        cutters: Vec<Geometry>,
    },
    /// Fuse solids in this expression's local frame into one. A union creates no
    /// cut faces of its own: every face keeps the provenance it had in the
    /// operand it came from, so a reveal inside one operand stays a reveal.
    Union {
        /// Two or more independently positioned solids.
        solids: Vec<Geometry>,
    },
    /// Boolean intersection (`A ∩ B`) retaining only volume shared by every
    /// operand in `solids` (for groin/rib vaults, pointed arches, faceted gems,
    /// mitered corners, and panel clipping). Every surviving face keeps the
    /// provenance of the operand that contributed it.
    Intersection {
        /// Two or more independently positioned solids.
        solids: Vec<Geometry>,
    },
    /// Spatial deformation (`Taper`, `Twist`, `Bend`, `SculptWobble`) applied to
    /// an evaluated solid, optionally refining edges longer than `max_edge`
    /// metres first so flat faces curve smoothly.
    Deform {
        /// Solid to deform, including its local placement.
        solid: Box<Geometry>,
        /// Orientation-preserving spatial warp.
        deformer: Deformer,
        /// Longest triangle edge in metres before warping, so flat faces can
        /// bend: `0.0` warps the solid's own vertices without refining, and
        /// any other value must be at least `0.005`. The mesher refuses a
        /// refinement that would plainly exceed its triangle budget before
        /// running it.
        #[serde(default, skip_serializing_if = "is_zero_angle")]
        max_edge: f64,
    },
    /// Repeat one solid `count` times, fused. Copy zero is the solid itself and
    /// copy `n` has `step` applied `n` times, so a translation gives a row and a
    /// rotation gives a ring around the local origin. Every copy carries the
    /// provenance of the source expression, so a cutter inside it marks cut
    /// faces on all of them.
    Array {
        /// Solid to repeat, including its local placement.
        solid: Box<Geometry>,
        /// Total number of copies, including the original.
        count: u32,
        /// Placement difference between one copy and the next.
        step: Pose,
    },
    /// Reflect one solid across an axis-aligned plane. The result is the
    /// reflection alone, not the pair: wrap both in a [`Shape::Union`] for a
    /// symmetric solid. Reflected faces keep the provenance of their originals,
    /// and the winding is corrected so normals still point outward.
    Mirror {
        /// Solid to reflect, including its local placement.
        solid: Box<Geometry>,
        /// Reflection plane in this expression's local frame.
        plane: MirrorPlane,
    },
    /// A generated prop piece with its own topology, UVs and vertex streams.
    /// It can only be drawn as a whole element.
    SurfaceMesh {
        /// Untransformed vertices in the element's frame.
        mesh: Box<crate::TriangleMesh>,
    },
}

/// Upper bound on one array node's copies. An array is a convenience over a
/// loop in the authoring language, not a way to ask a kernel for a city.
pub const MAX_ARRAY_COUNT: u32 = 1024;

/// Upper bound on one hull node's points. A hull is a convenience over a finite
/// point set, not a way to ask a kernel for an arbitrary-detail surface.
pub const MAX_HULL_POINTS: usize = 4096;

impl Geometry {
    /// Check an editable expression before passing it to a geometry backend.
    pub fn check(&self) -> Result<(), ValidationError> {
        let mut portals = BTreeSet::new();
        self.validate("geometry", &mut Scope::new(&mut portals))
    }

    fn new(shape: Shape) -> Self {
        Self {
            shape,
            pose: Pose::default(),
            cut_slot: None,
            portal: None,
        }
    }

    /// Draw a generated prop surface as a recipe element. Use intrinsic UVs
    /// to retain the generator's atlas coordinates.
    pub fn surface_mesh(mesh: crate::TriangleMesh) -> Self {
        Self::new(Shape::SurfaceMesh {
            mesh: Box::new(mesh),
        })
    }

    /// Describe a box with an origin at its minimum corner.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// // Four metres wide, three tall, a quarter deep, from the origin.
    /// Geometry::cuboid([4.0, 3.0, 0.25]).check()?;
    /// // A zero extent is not a degenerate solid, it is an authoring mistake.
    /// assert!(Geometry::cuboid([4.0, 0.0, 0.25]).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn cuboid(size: [f64; 3]) -> Self {
        Self::new(Shape::Cuboid { size })
    }

    /// Make physical planar bevels on a box before applying later solid cuts.
    /// This is not a general edge modifier on arbitrary boolean results.
    ///
    /// The bevel is an inset along every face, so it has to stay under half the
    /// smallest extent or opposite chamfers would meet.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// Geometry::chamfered_cuboid([4.0, 3.0, 0.25], 0.03).check()?;
    /// assert!(Geometry::chamfered_cuboid([4.0, 3.0, 0.25], 0.2).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn chamfered_cuboid(size: [f64; 3], bevel: f64) -> Self {
        Self::new(Shape::ChamferedCuboid { size, bevel })
    }

    /// Describe a cylinder with explicit tessellation intent.
    ///
    /// Subdivision is authored rather than derived from a tolerance, so the
    /// same recipe gives the same triangles on every machine.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// Geometry::cylinder(0.6, 4.0, 24).check()?;
    /// assert!(Geometry::cylinder(0.6, 4.0, 2).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn cylinder(radius: f64, height: f64, segments: u32) -> Self {
        Self::new(Shape::Cylinder {
            radius,
            height,
            segments,
            bevel: None,
        })
    }

    /// Describe a cylinder with chamfered or rounded cap bevels.
    pub fn beveled_cylinder(radius: f64, height: f64, segments: u32, bevel: CapBevel) -> Self {
        Self::new(Shape::Cylinder {
            radius,
            height,
            segments,
            bevel: Some(bevel),
        })
    }

    /// Attach or replace a [`CapBevel`] on a `Cylinder` or `Extrusion` solid.
    pub fn with_cap_bevel(mut self, bevel: CapBevel) -> Self {
        match &mut self.shape {
            Shape::Cylinder { bevel: slot, .. } | Shape::Extrusion { bevel: slot, .. } => {
                *slot = Some(bevel);
            }
            _ => {}
        }
        self
    }

    /// Describe an extrusion, preserving authored profile winding.
    ///
    /// The profile is an unclosed simple polygon in X/Z. Concave is fine;
    /// duplicate points, collinear neighbours and self-intersections are not.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// // A gabled section, extruded two metres along Y.
    /// let gable = [[0.0, 0.0], [3.0, 0.0], [1.5, 2.0]];
    /// Geometry::extrude(gable, 2.0).check()?;
    /// let bowtie = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
    /// assert!(Geometry::extrude(bowtie, 2.0).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn extrude(profile: impl IntoIterator<Item = [f64; 2]>, depth: f64) -> Self {
        Self::new(Shape::Extrusion {
            profile: profile.into_iter().collect(),
            holes: Vec::new(),
            shape_2d: None,
            depth,
            bevel: None,
        })
    }

    /// Describe an extrusion with one or more interior hole contours in X/Z.
    ///
    /// Every hole must be a valid simple polygon strictly inside `profile` and
    /// disjoint from every other hole.
    pub fn extrude_with_holes<P, H, HI>(profile: P, holes: H, depth: f64) -> Self
    where
        P: IntoIterator<Item = [f64; 2]>,
        H: IntoIterator<Item = HI>,
        HI: IntoIterator<Item = [f64; 2]>,
    {
        Self::new(Shape::Extrusion {
            profile: profile.into_iter().collect(),
            holes: holes
                .into_iter()
                .map(|ring| ring.into_iter().collect())
                .collect(),
            shape_2d: None,
            depth,
            bevel: None,
        })
    }

    /// Extrude a semantic [`Profile2D`] (arcs, Béziers, fillets, Gothic arches,
    /// hollow shells, holes) along `+Y` by `depth` metres while preserving the
    /// structured 2D AST for LOD scaling and editor inspection.
    pub fn extrude_profile(profile_2d: Profile2D, depth: f64) -> Self {
        Self::new(Shape::Extrusion {
            profile: Vec::new(),
            holes: Vec::new(),
            shape_2d: Some(profile_2d),
            depth,
            bevel: None,
        })
    }

    /// Describe an open sweep of a 2D `[x, y]` cross-section along a 3D
    /// polyline spine with mitered corners and watertight end caps.
    pub fn sweep(
        profile: impl IntoIterator<Item = [f64; 2]>,
        path: impl IntoIterator<Item = [f64; 3]>,
    ) -> Self {
        Self::new(Shape::Sweep {
            profile: profile.into_iter().collect(),
            shape_2d: None,
            path: path.into_iter().collect(),
            spine_3d: None,
            closed: false,
            scale_end: 1.0,
            twist_degrees: 0.0,
        })
    }

    /// Sweep `section`, a closed outline given in part space on a plane
    /// square to `run`, from where it lies along `run`.
    ///
    /// [`Geometry::sweep`] takes its profile in the sweep's own frame. This
    /// lays the outline into that frame first, so a member drawn as a section
    /// at its foot and a run to its head comes out where it was drawn, its
    /// arrises where the outline put them. The spine runs from the outline's
    /// centroid, so the intrinsic U of [`UvMode::Intrinsic`](crate::UvMode)
    /// is metres along `run` from the section's plane, and V starts at the
    /// outline's first point. An outline that does not lie square to `run`
    /// is projected onto the plane that does.
    ///
    /// ```
    /// use ashlar::Geometry;
    ///
    /// // A 0.2 x 0.1 m rail at the foot of a post, run 2 m along +X.
    /// let rail = Geometry::sweep_section(
    ///     [[0.0, 1.0, 0.0], [0.0, 1.0, 0.2], [0.0, 1.1, 0.2], [0.0, 1.1, 0.0]],
    ///     [2.0, 0.0, 0.0],
    /// );
    /// let [lo, hi] = rail.bounds().expect("a valid sweep");
    /// assert!(lo.abs_diff_eq([0.0, 1.0, 0.0].into(), 1e-9));
    /// assert!(hi.abs_diff_eq([2.0, 1.1, 0.2].into(), 1e-9));
    /// ```
    pub fn sweep_section(section: impl IntoIterator<Item = [f64; 3]>, run: [f64; 3]) -> Self {
        let section: Vec<DVec3> = section.into_iter().map(DVec3::from_array).collect();
        #[expect(clippy::cast_precision_loss, reason = "an outline's point count")]
        let centre = section.iter().copied().sum::<DVec3>() / section.len().max(1) as f64;
        let run = DVec3::from_array(run);
        // A zero run keeps a frame so the sweep's own validation refuses it.
        let axis = run.try_normalize().unwrap_or(DVec3::Y);
        let x = crate::sweep::initial_normal(axis);
        let y = x.cross(axis).normalize();
        let profile = section.iter().map(|p| {
            let d = *p - centre;
            [d.dot(x), d.dot(y)]
        });
        Self::sweep(
            profile.collect::<Vec<_>>(),
            [centre.to_array(), (centre + run).to_array()],
        )
    }

    /// Describe a closed-loop sweep of a 2D `[x, y]` cross-section around a
    /// closed 3D polyline ring (such as a window casing, cornice loop, or
    /// picture frame) with mitered corners all the way round.
    pub fn sweep_closed(
        profile: impl IntoIterator<Item = [f64; 2]>,
        path: impl IntoIterator<Item = [f64; 3]>,
    ) -> Self {
        Self::new(Shape::Sweep {
            profile: profile.into_iter().collect(),
            shape_2d: None,
            path: path.into_iter().collect(),
            spine_3d: None,
            closed: true,
            scale_end: 1.0,
            twist_degrees: 0.0,
        })
    }

    /// Describe an open sweep with uniform end-scale taper and total axial twist
    /// in degrees (for tapered columns, spires, cables, trunks and branches).
    pub fn sweep_tapered(
        profile: impl IntoIterator<Item = [f64; 2]>,
        path: impl IntoIterator<Item = [f64; 3]>,
        scale_end: f64,
        twist_degrees: f64,
    ) -> Self {
        Self::new(Shape::Sweep {
            profile: profile.into_iter().collect(),
            shape_2d: None,
            path: path.into_iter().collect(),
            spine_3d: None,
            closed: false,
            scale_end,
            twist_degrees,
        })
    }

    /// Sweep a semantic [`Profile2D`] along a semantic [`Spine3D`] (catenary,
    /// Bézier, 3-point arc, helix, or polyline), preserving both ASTs.
    pub fn sweep_curve(profile_2d: Profile2D, spine_3d: Spine3D) -> Self {
        Self::new(Shape::Sweep {
            profile: Vec::new(),
            shape_2d: Some(profile_2d),
            path: Vec::new(),
            spine_3d: Some(spine_3d),
            closed: false,
            scale_end: 1.0,
            twist_degrees: 0.0,
        })
    }

    /// Closed-ring sweep of a semantic [`Profile2D`] around `spine_3d`.
    pub fn sweep_curve_closed(profile_2d: Profile2D, spine_3d: Spine3D) -> Self {
        Self::new(Shape::Sweep {
            profile: Vec::new(),
            shape_2d: Some(profile_2d),
            path: Vec::new(),
            spine_3d: Some(spine_3d),
            closed: true,
            scale_end: 1.0,
            twist_degrees: 0.0,
        })
    }

    /// Multi-station open loft transitioning across `stations` (`>= 2`).
    pub fn loft(stations: impl IntoIterator<Item = LoftStation>) -> Self {
        Self::new(Shape::Loft {
            stations: stations.into_iter().collect(),
            closed: false,
        })
    }

    /// Multi-station closed-loop loft transitioning across `stations` (`>= 3`).
    pub fn loft_closed(stations: impl IntoIterator<Item = LoftStation>) -> Self {
        Self::new(Shape::Loft {
            stations: stations.into_iter().collect(),
            closed: true,
        })
    }

    /// Build interlocking stadium-torus chain links threaded along `spine`
    /// with alternating `90°` roll around the local curve tangent.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] if `spine` is invalid or link dimensions
    /// are degenerate: `link_width <= 4 * wire_radius` bends the wire round a
    /// centre line tighter than the wire itself, and `link_length` must be at
    /// least `link_width` and more than `3.5 * wire_radius`.
    pub fn chain_along(
        spine: &Spine3D,
        link_length: f64,
        link_width: f64,
        wire_radius: f64,
        wire_segments: u32,
    ) -> Result<Self, ValidationError> {
        let pts = spine.evaluate("chain.spine")?;
        require(
            wire_radius.is_finite()
                && wire_radius > 0.0
                && link_width.is_finite()
                && link_width > 4.0 * wire_radius
                && link_length.is_finite()
                && link_length >= link_width
                && link_length > 3.5 * wire_radius,
            "chain",
            "chain requires wire_radius > 0, link_width > 4 * wire_radius (the wire's bend radius must exceed the wire), and link_length >= max(link_width, 3.5 * wire_radius)",
        )?;
        require(
            (4..=64).contains(&wire_segments),
            "chain.wire_segments",
            "chain wire_segments must be between 4 and 64",
        )?;

        let mut cum = Vec::with_capacity(pts.len());
        cum.push(0.0_f64);
        let mut total = 0.0_f64;
        for pair in pts.windows(2) {
            total += DVec3::from_array(pair[0]).distance(DVec3::from_array(pair[1]));
            cum.push(total);
        }

        // Stadium centreline loop in local `(X, Y)` of one link:
        let half_straight = 0.5 * (link_length - link_width);
        let mid_r = 0.5 * link_width - wire_radius;
        let arc_steps = 6_u32;
        let mut ring_path = Vec::with_capacity(arc_steps as usize * 2 + 2);
        for s in 0..=arc_steps {
            let ang = -PI * 0.5 + PI * (f64::from(s) / f64::from(arc_steps));
            ring_path.push([half_straight + mid_r * ang.cos(), mid_r * ang.sin(), 0.0]);
        }
        for s in 0..=arc_steps {
            let ang = PI * 0.5 + PI * (f64::from(s) / f64::from(arc_steps));
            ring_path.push([-half_straight + mid_r * ang.cos(), mid_r * ang.sin(), 0.0]);
        }
        // Deduplicate if `half_straight == 0` (`link_length == link_width`, circular ring):
        let mut clean_ring: Vec<[f64; 3]> = Vec::with_capacity(ring_path.len());
        for p in ring_path {
            if clean_ring
                .last()
                .is_none_or(|prev| DVec3::from_array(*prev).distance(DVec3::from_array(p)) > 1e-6)
            {
                clean_ring.push(p);
            }
        }
        if clean_ring.len() > 2
            && DVec3::from_array(clean_ring[0])
                .distance(DVec3::from_array(*clean_ring.last().expect("non-empty")))
                <= 1e-6
        {
            clean_ring.pop();
        }
        let wire_profile = Profile2D::circle(wire_radius, wire_segments);
        let template_link = Self::sweep_curve_closed(wire_profile, Spine3D::polyline(clean_ring));
        // The link's ends are sampled coarsely, and a wire only a little
        // thinner than its bend can still fold there; refuse it here rather
        // than when the chain is meshed.
        template_link.check().map_err(|e| ValidationError {
            path: "chain".into(),
            reason: e.reason,
        })?;

        let pitch = (link_length - 2.6 * wire_radius).max(wire_radius * 1.5);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positive finite chain length / pitch"
        )]
        let count = ((total / pitch).floor() as usize).max(1);
        let mut links = Vec::with_capacity(count);
        let mut seg = 0_usize;

        for idx in 0..count {
            #[expect(clippy::cast_precision_loss, reason = "bounded chain link count")]
            let s_pos = if count == 1 {
                total * 0.5
            } else {
                (idx as f64 + 0.5) * (total / count as f64)
            };
            while seg + 2 < cum.len() && cum[seg + 1] < s_pos {
                seg += 1;
            }
            let a = DVec3::from_array(pts[seg]);
            let b = DVec3::from_array(pts[seg + 1]);
            let denom = (cum[seg + 1] - cum[seg]).max(1e-12);
            let frac = ((s_pos - cum[seg]) / denom).clamp(0.0, 1.0);
            let center = a.lerp(b, frac);
            let tangent = (b - a).try_normalize().unwrap_or(DVec3::Y);
            let base_rot = DQuat::from_rotation_arc(DVec3::X, tangent);
            let roll = if idx % 2 == 0 {
                DQuat::IDENTITY
            } else {
                DQuat::from_axis_angle(tangent, PI * 0.5)
            };
            links.push(
                template_link
                    .clone()
                    .placed(Pose::at(center.to_array()).rotated((roll * base_rot).normalize())),
            );
        }

        Ok(if links.len() == 1 {
            links.remove(0)
        } else {
            Self::union_all(links)
        })
    }

    /// Describe a thin rectangular surface panel or decal `[width, height]`
    /// standing `0.0015 m` (`1.5 mm`) proud of `Z = 0` along `+Z`, eliminating
    /// coplanar z-fighting against the host wall without requiring boolean cuts.
    pub fn panel(size: [f64; 2], thickness: f64) -> Self {
        Self::cuboid([size[0], size[1], thickness]).placed(Pose::at([0.0, 0.0, 0.0015]))
    }

    /// Describe a solid of revolution: a `[radius, height]` profile turned a
    /// full circle about the Y axis, `segments` steps round.
    ///
    /// The shape language of domes, pods, tanks and flared towers, which no
    /// extrusion reaches. Like a cylinder it stands on the local Y axis; unlike
    /// one, the profile may be concave, so a dome can carry a lip and a tower a
    /// waist. A profile vertex on the axis (radius zero) closes the solid there,
    /// as the crown of a dome does.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// // A dome on a drum: straight wall to 1 m, then a quarter circle.
    /// let mut profile = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0]];
    /// for step in 1..8 {
    ///     let angle = std::f64::consts::FRAC_PI_2 * f64::from(step) / 8.0;
    ///     profile.push([2.0 * angle.cos(), 1.0 + 2.0 * angle.sin()]);
    /// }
    /// profile.push([0.0, 3.0]);
    /// Geometry::revolve(profile, 24).check()?;
    /// assert!(Geometry::revolve([[-1.0, 0.0], [1.0, 0.0], [0.0, 1.0]], 24).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn revolve(profile: impl IntoIterator<Item = [f64; 2]>, segments: u32) -> Self {
        Self::revolve_arc(profile, segments, 360.0)
    }

    /// Revolve a semantic [`Profile2D`] (`x >= 0`) a full turn about the `+Y` axis.
    pub fn revolve_profile(profile_2d: Profile2D, segments: u32) -> Self {
        Self::new(Shape::Revolve {
            profile: Vec::new(),
            shape_2d: Some(profile_2d),
            segments,
            sweep: 360.0,
        })
    }

    /// Describe a part of a solid of revolution: the profile turned `sweep`
    /// degrees from the +X axis towards -Z.
    ///
    /// What a round wall is cut into when each run of it needs its own convex
    /// collision proxy: the hull of a whole drum would fill the room inside it,
    /// and the hull of a twelfth of one is a thin, tight slab. `segments` is
    /// still the count for a full turn, so wedges of one wall meet facet to
    /// facet.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// let wall = [[2.8, 0.0], [3.0, 0.0], [3.0, 2.5], [2.8, 2.5]];
    /// Geometry::revolve_arc(wall, 48, 30.0).check()?;
    /// assert!(Geometry::revolve_arc(wall, 48, 0.0).check().is_err());
    /// assert!(Geometry::revolve_arc(wall, 48, 400.0).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn revolve_arc(
        profile: impl IntoIterator<Item = [f64; 2]>,
        segments: u32,
        sweep: f64,
    ) -> Self {
        Self::new(Shape::Revolve {
            profile: profile.into_iter().collect(),
            shape_2d: None,
            segments,
            sweep,
        })
    }

    /// Describe the convex hull of a set of points, in this expression's frame.
    ///
    /// The points stay in the recipe, so the solid is the same on every machine
    /// and its evaluation needs none of the kernel's static tables.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// let tetra = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    /// Geometry::hull(tetra).check()?;
    /// let flat = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]];
    /// assert!(Geometry::hull(flat).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn hull(points: impl IntoIterator<Item = [f64; 3]>) -> Self {
        Self::new(Shape::Hull {
            points: points.into_iter().collect(),
        })
    }

    /// A solid sculpted as a signed distance field. See [`Shape::Sdf`].
    ///
    /// The field is negative inside and in this expression's frame. `edge` is
    /// the lattice spacing, which bounds the longest triangle edge; the mean
    /// edge is well under it, and a surface of area `A` comes out at about
    /// `5.3 * A / edge²` triangles. Validation refuses a field
    /// whose sampling lattice at that edge would pass
    /// [`MAX_SDF_SAMPLES`](crate::sdf::MAX_SDF_SAMPLES).
    ///
    /// ```
    /// use ashlar::{Geometry, Sdf};
    /// let boss = Sdf::round_box([0.0, 0.0, 0.0], [0.2, 0.1, 0.2], 0.03);
    /// Geometry::sdf(boss.clone(), 0.01).check()?;
    /// // A millimetre edge is finer than the mesher is asked for.
    /// assert!(Geometry::sdf(boss, 0.001).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn sdf(field: crate::sdf::Sdf, edge: f64) -> Self {
        Self::new(Shape::Sdf { field, edge })
    }

    /// Describe flat, one-sided quads that are drawn exactly as given: two
    /// triangles each, facing the side from which their corners run
    /// anticlockwise.
    ///
    /// Every other shape is a closed solid, and a solid's smallest piece is a
    /// box of twelve triangles. A far [stand-in](crate::StandIn) wants the
    /// opposite: a closed shell for the mass, and on its faces thousands of
    /// panes that are only ever seen from the front, two triangles each.
    /// Facets are those panes. They have no inside, so they are an element's
    /// whole geometry or nothing: never cut, joined, intersected, repeated,
    /// mirrored or deformed, never a cutter and never a collision proxy. In a
    /// [merged](crate::BuildingBuilder::merged) building their element is
    /// [standalone](crate::Element::standalone), since a group is a union.
    ///
    /// Each quad is planar and convex, with corners a real distance apart.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// // A pane one centimetre in front of a wall that faces -Z.
    /// let pane = [[1.0, 0.7, -0.01], [0.0, 0.7, -0.01], [0.0, 3.4, -0.01], [1.0, 3.4, -0.01]];
    /// Geometry::facets([pane]).check()?;
    /// let bent = [[1.0, 0.7, -0.01], [0.0, 0.7, -0.01], [0.0, 3.4, -0.5], [1.0, 3.4, -0.01]];
    /// assert!(Geometry::facets([bent]).check().is_err());
    /// assert!(Geometry::cuboid([1.0; 3]).subtract(Geometry::facets([pane])).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn facets(quads: impl IntoIterator<Item = [[f64; 3]; 4]>) -> Self {
        Self::new(Shape::Facets {
            quads: quads.into_iter().collect(),
        })
    }

    /// A grid solid. See [`Shape::Grid`] and [`crate::grid`].
    ///
    /// ```
    /// use ashlar::{Geometry, GridBack};
    /// // A 30 cm square of cloth, 2 mm thick, its front facing +Y.
    /// let points = (0..4)
    ///     .flat_map(|r| (0..4).map(move |c| [f64::from(c) * 0.1, 0.0, f64::from(r) * 0.1]))
    ///     .collect();
    /// Geometry::grid(points, 4, GridBack::Thickness(0.002)).check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn grid(points: Vec<[f64; 3]>, columns: u32, back: GridBack) -> Self {
        Self::new(Shape::Grid {
            points,
            columns,
            uvs: Vec::new(),
            back,
        })
    }

    /// The same grid with rest-space UVs, metres, one a point. On any other
    /// shape the result is refused by validation at `{path}.uvs`.
    pub fn with_grid_uvs(mut self, uvs: Vec<[f64; 2]>) -> Self {
        if let Shape::Grid { uvs: slot, .. } = &mut self.shape {
            *slot = uvs;
            return self;
        }
        Self {
            shape: Shape::Grid {
                points: Vec::new(),
                columns: 0,
                uvs,
                back: GridBack::Thickness(0.0),
            },
            ..self
        }
    }

    /// A box from the origin to `size` with every edge rounded by `radius` in
    /// `segments` steps: an extrusion of [`Profile2D::rounded_rect`] with
    /// [`CapBevel::fillet`]. A builder, not a shape, so a coarser level of
    /// detail rounds it in fewer steps as it does any extrusion.
    ///
    /// The fillet over the top and bottom edges is nine tenths of the plan's
    /// corner radius. At the full radius the fillet's inner outline pinches
    /// each plan corner to a point, and the kernel leaves an edge there that
    /// four triangles share.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// Geometry::rounded_box([0.96, 0.49, 0.54], 0.003, 2).check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn rounded_box(size: [f64; 3], radius: f64, segments: u32) -> Self {
        let [x, y, z] = size;
        Self::extrude_profile(
            Profile2D::rounded_rect([x, z], radius, segments).translated([x * 0.5, z * 0.5]),
            y,
        )
        .with_cap_bevel(CapBevel::fillet(radius * 0.9, segments))
    }

    /// Describe a ball centred on the origin, as the hull of a point set.
    ///
    /// Unlike [`cuboid`](Self::cuboid), whose origin is its minimum corner, the
    /// origin is the ball's centre, because a blast is placed by its centre.
    /// `rings` is the latitude count: the south pole, then `rings - 1` rings of
    /// `2 * rings` points, then the north pole, generated in that exact order so
    /// every client derives the same solid.
    ///
    /// This is not a kernel sphere. The point set is ours, so it is identical
    /// on every machine, and a hull reaches none of the kernel's smoothing
    /// calls, which crash on some toolchains.
    ///
    /// ```
    /// use ashlar::Geometry;
    /// Geometry::ball(1.5, 8).check()?;
    /// assert!(Geometry::ball(1.5, 1).check().is_err());
    /// assert!(Geometry::ball(0.0, 8).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn ball(radius: f64, rings: u32) -> Self {
        // Too many rings would exceed the hull point limit, so refuse here and
        // let `check` report it, rather than building a point set no hull takes.
        let count = u64::from(rings)
            .checked_sub(1)
            .and_then(|rings| rings.checked_mul(2)?.checked_mul(rings))
            .and_then(|rings| rings.checked_add(2));
        let Some(count) = count.filter(|count| *count <= MAX_HULL_POINTS as u64) else {
            return Self::hull(Vec::new());
        };
        if !radius.is_finite() || radius <= 0.0 || rings < 2 {
            return Self::hull(Vec::new());
        }
        let mut points = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        points.push([0.0, -radius, 0.0]);
        for ring in 1..rings {
            let latitude = -PI / 2.0 + PI * f64::from(ring) / f64::from(rings);
            for segment in 0..2 * rings {
                let longitude = TAU * f64::from(segment) / f64::from(2 * rings);
                points.push([
                    radius * latitude.cos() * longitude.cos(),
                    radius * latitude.sin(),
                    radius * latitude.cos() * longitude.sin(),
                ]);
            }
        }
        points.push([0.0, radius, 0.0]);
        Self::hull(points)
    }

    /// A conservative axis-aligned box around the solid, in the frame of this
    /// geometry's parent, without evaluating it. Tight for an unrotated
    /// primitive; never smaller than the solid. `None` for a geometry that
    /// fails [`check`](Self::check).
    pub fn bounds(&self) -> Option<[DVec3; 2]> {
        self.check().ok()?;
        let local = self.shape_bounds()?;
        boxed(
            corners(local)
                .into_iter()
                .map(|corner| self.pose.transform_point(corner)),
        )
    }

    /// [`bounds`](Self::bounds) without validating this node first: for a
    /// cutter root carrying a portal or a cut slot, which validate only in
    /// place and not as a bare expression. The caller holds a validated tree.
    pub(crate) fn placed_bounds(&self) -> Option<[DVec3; 2]> {
        let local = self.shape_bounds()?;
        boxed(
            corners(local)
                .into_iter()
                .map(|corner| self.pose.transform_point(corner)),
        )
    }

    /// The box around this expression in its own local frame: children already
    /// placed, this expression's own pose not yet applied.
    #[allow(
        clippy::too_many_lines,
        reason = "computes conservative bounds across every solid shape variant"
    )]
    fn shape_bounds(&self) -> Option<[DVec3; 2]> {
        match &self.shape {
            Shape::Cuboid { size } | Shape::ChamferedCuboid { size, .. } => {
                Some([DVec3::ZERO, DVec3::from_array(*size)])
            }
            Shape::Cylinder { radius, height, .. } => Some([
                DVec3::new(-radius, 0.0, -radius),
                DVec3::new(*radius, *height, *radius),
            ]),
            Shape::Extrusion {
                profile,
                shape_2d,
                depth,
                ..
            } => {
                let resolved_outer;
                let pts: &[[f64; 2]] = if let Some(s2d) = shape_2d {
                    resolved_outer = s2d.evaluate("extrusion").ok()?.outer;
                    &resolved_outer
                } else {
                    profile
                };
                boxed(
                    pts.iter()
                        .flat_map(|[x, z]| [DVec3::new(*x, 0.0, *z), DVec3::new(*x, *depth, *z)]),
                )
            }
            Shape::Sweep {
                profile,
                shape_2d,
                path,
                spine_3d,
                closed,
                scale_end,
                twist_degrees,
            } => {
                let resolved_prof;
                let prof: &[[f64; 2]] = if let Some(s2d) = shape_2d {
                    resolved_prof = s2d.evaluate("sweep").ok()?.outer;
                    &resolved_prof
                } else {
                    profile
                };
                let resolved_spine;
                let pts: &[[f64; 3]] = if let Some(sp) = spine_3d {
                    resolved_spine = sp.evaluate("sweep").ok()?;
                    &resolved_spine
                } else {
                    path
                };
                if let Ok(vertices) =
                    crate::sweep::sweep_vertices(prof, pts, *closed, *scale_end, *twist_degrees)
                {
                    return boxed(vertices.into_iter());
                }
                // A sweep that does not build is bounded as a sphere round each
                // path point: a mitre stretches the section at most 2.5 times
                // before the path is refused as too sharp to mitre.
                let max_scale = if *closed {
                    1.0
                } else {
                    1.0_f64.max(*scale_end)
                };
                let radial = prof
                    .iter()
                    .map(|[x, y]| x.hypot(*y))
                    .fold(0.0_f64, f64::max)
                    * max_scale
                    * 2.5;
                let [low, high] = boxed(pts.iter().copied().map(DVec3::from_array))?;
                Some([low - DVec3::splat(radial), high + DVec3::splat(radial)])
            }
            Shape::Loft { stations, .. } => {
                let mut pts_3d = Vec::new();
                for st in stations {
                    let ring = st.profile.evaluate("loft").ok()?.outer;
                    for [x, y] in ring {
                        pts_3d.push(st.pose.transform_point(DVec3::new(x, y, 0.0)));
                    }
                }
                boxed(pts_3d.into_iter())
            }
            Shape::Revolve {
                profile, shape_2d, ..
            } => {
                let resolved_prof;
                let pts: &[[f64; 2]] = if let Some(s2d) = shape_2d {
                    resolved_prof = s2d.evaluate("revolve").ok()?.outer;
                    &resolved_prof
                } else {
                    profile
                };
                let radius = pts.iter().map(|[r, _]| *r).fold(0.0, f64::max);
                let low = pts.iter().map(|[_, y]| *y).fold(f64::INFINITY, f64::min);
                let high = pts
                    .iter()
                    .map(|[_, y]| *y)
                    .fold(f64::NEG_INFINITY, f64::max);
                (low.is_finite() && high.is_finite()).then(|| {
                    [
                        DVec3::new(-radius, low, -radius),
                        DVec3::new(radius, high, radius),
                    ]
                })
            }
            Shape::Hull { points } => boxed(points.iter().map(|point| DVec3::from_array(*point))),
            // The mesh box, not the field's: an extracted vertex sits between a
            // lattice point inside and one outside, so it can stand up to an
            // edge past the field's own bounds.
            Shape::Sdf { field, edge } => crate::sdf::mesh_bounds(field, *edge),
            Shape::SurfaceMesh { mesh } => boxed(mesh.positions.iter().copied()),
            Shape::Facets { quads } => boxed(quads.iter().flatten().map(|c| DVec3::from_array(*c))),
            // A sheet's back stands at most its thickness from its front.
            Shape::Grid { points, back, .. } => match back {
                GridBack::Thickness(thickness) => {
                    let [lo, hi] = boxed(points.iter().map(|p| DVec3::from_array(*p)))?;
                    Some([lo - DVec3::splat(*thickness), hi + DVec3::splat(*thickness)])
                }
                GridBack::Surface(back) => {
                    boxed(points.iter().chain(back).map(|p| DVec3::from_array(*p)))
                }
            },
            Shape::Difference { solid, .. } => solid.bounds(),
            Shape::Union { solids } => {
                boxed(solids.iter().filter_map(Geometry::bounds).flat_map(corners))
            }
            Shape::Intersection { solids } => {
                let mut iter = solids.iter().map(Geometry::bounds);
                let [mut lo, mut hi] = iter.next()??;
                for item in iter {
                    let [other_lo, other_hi] = item?;
                    lo = lo.max(other_lo);
                    hi = hi.min(other_hi);
                }
                // Disjoint operand boxes produce an empty intersection solid; clamp
                // `hi >= lo` so `bounds()` still reports a valid empty box.
                Some([lo, hi.max(lo)])
            }
            Shape::Deform {
                solid, deformer, ..
            } => {
                let child = solid.bounds()?;
                Some(deformer.transform_bounds(child))
            }
            Shape::Array { solid, count, step } => {
                let child = solid.bounds()?;
                let mut placement = Pose::default();
                let mut points = Vec::with_capacity(*count as usize * 8);
                for _ in 0..*count {
                    points.extend(
                        corners(child)
                            .into_iter()
                            .map(|corner| placement.transform_point(corner)),
                    );
                    placement = placement.compose(*step);
                }
                boxed(points.into_iter())
            }
            Shape::Mirror { solid, plane } => {
                let child = solid.bounds()?;
                let normal = plane.axis.unit();
                boxed(
                    corners(child).into_iter().map(|corner| {
                        corner - normal * (2.0 * (corner.dot(normal) - plane.offset))
                    }),
                )
            }
        }
    }

    /// Set placement relative to this geometry's parent.
    pub fn placed(mut self, pose: Pose) -> Self {
        self.pose = pose;
        self
    }

    /// Name the material slot worn by the faces this geometry exposes when it is
    /// used as a cutter.
    ///
    /// The slot is meaningful only on a cutter root; validation refuses it
    /// anywhere else. Where it is absent, the enclosing element's cut slot then
    /// its main slot are used instead.
    ///
    /// ```
    /// use ashlar::{Geometry, Pose};
    /// // One wall, two openings, each cut face finished differently.
    /// let wall = Geometry::cuboid([4.0, 3.0, 0.3])
    ///     .subtract(
    ///         Geometry::cuboid([1.0, 1.0, 0.5])
    ///             .placed(Pose::at([1.0, 1.0, -0.1]))
    ///             .cut_material("reveal"),
    ///     )
    ///     .subtract(
    ///         Geometry::cuboid([0.8, 0.8, 0.5])
    ///             .placed(Pose::at([3.0, 1.0, -0.1]))
    ///             .cut_material("sill"),
    ///     );
    /// wall.check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn cut_material(mut self, slot: impl Into<String>) -> Self {
        self.cut_slot = Some(slot.into());
        self
    }

    /// Mark a cutter as a portal, the opening a game walks through.
    ///
    /// The mark is meaningful only on a cutter root; validation refuses it
    /// anywhere else and refuses a portal under an array or a mirror, whose
    /// frame is not one rigid pose. The backend publishes one rectangle per
    /// marked cutter, at the middle of the solid's thickness; an arched or
    /// round opening publishes its bounding rectangle in v1.
    ///
    /// ```
    /// use ashlar::{Geometry, Pose};
    /// // A doorway cutter runs past the wall on both sides, so it is an opening.
    /// let wall = Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
    ///     Geometry::cuboid([1.0, 2.2, 0.5])
    ///         .placed(Pose::at([1.5, -0.2, -0.1]))
    ///         .portal("front-door"),
    /// );
    /// wall.check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn portal(mut self, id: impl Into<String>) -> Self {
        self.portal = Some(id.into());
        self
    }

    /// Wrap this solid in a subtraction. Existing solid and cutter placements
    /// share the new expression's local frame; neither is silently reset.
    ///
    /// A cutter that runs past the solid on both sides is what makes an opening
    /// rather than a recess; the backend marks the faces it created.
    ///
    /// ```
    /// use ashlar::{Geometry, Pose};
    /// let wall = Geometry::cuboid([4.0, 3.0, 0.3])
    ///     .subtract(Geometry::cuboid([1.5, 2.2, 0.5]).placed(Pose::at([1.25, 0.0, -0.1])));
    /// wall.check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn subtract(self, cutter: Self) -> Self {
        Self::new(Shape::Difference {
            solid: Box::new(self),
            cutters: vec![cutter],
        })
    }

    /// Fuse this solid with another. Both keep their own placements, in the new
    /// expression's frame.
    pub fn union(self, other: Self) -> Self {
        Self::new(Shape::Union {
            solids: vec![self, other],
        })
    }

    /// Fuse a whole group at once, which is one kernel operation rather than a
    /// chain of them. Validation rejects fewer than two solids.
    ///
    /// ```
    /// use ashlar::{Geometry, Pose};
    /// let posts = (0..4).map(|i| {
    ///     Geometry::cuboid([0.2, 3.0, 0.2]).placed(Pose::at([f64::from(i) * 1.5, 0.0, 0.0]))
    /// });
    /// Geometry::union_all(posts).check()?;
    /// assert!(Geometry::union_all([Geometry::cuboid([1.0; 3])]).check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn union_all(solids: impl IntoIterator<Item = Self>) -> Self {
        Self::new(Shape::Union {
            solids: solids.into_iter().collect(),
        })
    }

    /// Repeat this solid `count` times, each copy one further `step` along.
    ///
    /// A translating step gives a row and a rotating one gives a ring, and the
    /// kernel fuses the copies rather than the recipe listing them.
    ///
    /// ```
    /// use ashlar::{Geometry, Pose, MAX_ARRAY_COUNT};
    /// let railing = Geometry::cuboid([0.05, 1.0, 0.05]).arrayed(20, Pose::at([0.25, 0.0, 0.0]));
    /// railing.check()?;
    /// let city = Geometry::cuboid([1.0; 3]).arrayed(MAX_ARRAY_COUNT + 1, Pose::at([2.0, 0.0, 0.0]));
    /// assert!(city.check().is_err());
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn arrayed(self, count: u32, step: Pose) -> Self {
        Self::new(Shape::Array {
            solid: Box::new(self),
            count,
            step,
        })
    }

    /// Reflect this solid across a plane in the new expression's frame.
    ///
    /// The result is the reflection alone, so a symmetric part unions a solid
    /// with its own mirror.
    ///
    /// ```
    /// use ashlar::{Axis, Geometry, MirrorPlane, Pose};
    /// let wing = Geometry::cuboid([2.0, 3.0, 0.3]).placed(Pose::at([0.5, 0.0, 0.0]));
    /// let symmetric = wing.clone().union(wing.mirrored(MirrorPlane::new(Axis::X, 0.0)));
    /// symmetric.check()?;
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn mirrored(self, plane: MirrorPlane) -> Self {
        Self::new(Shape::Mirror {
            solid: Box::new(self),
            plane,
        })
    }

    /// Intersect this solid with another (`A ∩ B`): essential for Gothic groin
    /// vaults, faceted gems, and cross-cut carving silhouettes.
    pub fn intersect(self, other: Self) -> Self {
        Self::new(Shape::Intersection {
            solids: vec![self, other],
        })
    }

    /// Intersect an entire group of solids (`A₁ ∩ A₂ ∩ ...`) in one kernel
    /// operation. Validation rejects fewer than two solids.
    pub fn intersect_all(solids: impl IntoIterator<Item = Self>) -> Self {
        Self::new(Shape::Intersection {
            solids: solids.into_iter().collect(),
        })
    }

    /// Apply a smooth spatial [`Deformer`] after refining long mesh edges to at
    /// most `max_edge` metres so curved silhouettes stay smooth and watertight.
    /// A `max_edge` of `0.0` warps the solid's own vertices without refining.
    pub fn deform(self, deformer: Deformer, max_edge: f64) -> Self {
        Self::new(Shape::Deform {
            solid: Box::new(self),
            deformer,
            max_edge,
        })
    }

    /// Linearly taper cross-sections along `axis` from `scale_start` to
    /// `scale_end` across `range = [min, max]`.
    pub fn tapered(
        self,
        axis: Axis,
        range: [f64; 2],
        scale_start: [f64; 2],
        scale_end: [f64; 2],
        max_edge: f64,
    ) -> Self {
        self.deform(
            Deformer::Taper {
                axis,
                range,
                scale_start,
                scale_end,
            },
            max_edge,
        )
    }

    /// Twist cross-sections around `axis` across `range = [min, max]` by
    /// `angle_degrees`.
    pub fn twisted(self, axis: Axis, range: [f64; 2], angle_degrees: f64, max_edge: f64) -> Self {
        self.deform(
            Deformer::Twist {
                axis,
                range,
                angle_degrees,
            },
            max_edge,
        )
    }

    /// Bend this solid along `axis` across `range = [min, max]` toward
    /// `bend_dir` by `angle_degrees`.
    pub fn bent(
        self,
        axis: Axis,
        bend_dir: Axis,
        range: [f64; 2],
        angle_degrees: f64,
        max_edge: f64,
    ) -> Self {
        self.deform(
            Deformer::Bend {
                axis,
                bend_dir,
                range,
                angle_degrees,
            },
            max_edge,
        )
    }

    /// Apply deterministic C2-smooth 3D value-noise displacement (`amplitude *
    /// frequency <= 0.22`) for hand-hewn timber, forged iron, and weathered
    /// stone silhouettes.
    pub fn sculpt_wobble(self, amplitude: f64, frequency: f64, seed: u32, max_edge: f64) -> Self {
        self.deform(
            Deformer::SculptWobble {
                amplitude,
                frequency,
                seed,
            },
            max_edge,
        )
    }

    /// Deterministic 64-bit content hash for geometry caching and incremental
    /// editor invalidation.
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        fnv1a_serialize(self)
    }

    /// Every cutter root of this geometry, in index order, so `cutters()[k]` is
    /// cutter `k`.
    ///
    /// A *cutter root* is an entry of a [`Shape::Difference`] list that is not
    /// itself inside another cutter root. Roots are numbered from zero in this
    /// depth-first order:
    ///
    /// - `Difference { solid, cutters }`: first everything inside `solid`, then
    ///   each entry of `cutters` in list order. Each entry is one root, and the
    ///   search does not descend into it, so a difference nested inside a
    ///   cutter belongs to that cutter rather than becoming a root of its own.
    /// - `Union { solids }` and `Intersection { solids }`: each solid in list
    ///   order.
    /// - `Array { solid, .. }`, `Mirror { solid, .. }` and `Deform { solid, .. }`:
    ///   inside `solid`. An array's copies all share the numbers of the one
    ///   authored solid.
    /// - The primitives (`Cuboid`, `ChamferedCuboid`, `Cylinder`, `Extrusion`,
    ///   `Sweep`, `Loft`, `Revolve`, `Hull`, `Sdf`, `Grid`) hold nothing. A signed
    ///   distance field's own subtractions are inside the field, not cutters.
    ///
    /// This function *is* the definition of that numbering, so a backend that
    /// meshes cutters and a resolver that looks one up by a
    /// [`FaceOrigin::Cutter`](crate::FaceOrigin::Cutter) index must both call
    /// it, and cannot disagree.
    pub fn cutters(&self) -> Vec<&Geometry> {
        let mut roots = Vec::new();
        self.collect_cutters(&mut roots);
        roots
    }

    fn collect_cutters<'a>(&'a self, roots: &mut Vec<&'a Geometry>) {
        match &self.shape {
            Shape::Difference { solid, cutters } => {
                solid.collect_cutters(roots);
                roots.extend(cutters.iter());
            }
            Shape::Union { solids } | Shape::Intersection { solids } => {
                for solid in solids {
                    solid.collect_cutters(roots);
                }
            }
            Shape::Array { solid, .. }
            | Shape::Mirror { solid, .. }
            | Shape::Deform { solid, .. } => {
                solid.collect_cutters(roots);
            }
            Shape::Cuboid { .. }
            | Shape::ChamferedCuboid { .. }
            | Shape::Cylinder { .. }
            | Shape::Extrusion { .. }
            | Shape::Sweep { .. }
            | Shape::Loft { .. }
            | Shape::Revolve { .. }
            | Shape::Hull { .. }
            | Shape::Sdf { .. }
            | Shape::SurfaceMesh { .. }
            | Shape::Facets { .. }
            | Shape::Grid { .. } => {}
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "validates every solid shape variant and its cutter context"
    )]
    pub(crate) fn validate(
        &self,
        path: &str,
        scope: &mut Scope<'_>,
    ) -> Result<(), ValidationError> {
        let (context, under_repeat) = (scope.context, scope.under_repeat);
        require(
            scope.depth <= 64,
            path,
            "geometry nesting exceeds 64 levels",
        )?;
        self.pose.validate(&format!("{path}.pose"))?;
        if let Some(slot) = &self.cut_slot {
            require(
                context == CutContext::CutterRoot,
                &format!("{path}.cut_slot"),
                "only a cutter names a cut slot",
            )?;
            name(slot, &format!("{path}.cut_slot"))?;
        }
        if let Some(portal) = &self.portal {
            validate_portal(portal, path, context, under_repeat, scope.portals)?;
        }
        match &self.shape {
            Shape::ChamferedCuboid { size, bevel } => require(
                size.iter().all(|n| n.is_finite() && *n > 0.0)
                    && bevel.is_finite()
                    && *bevel > 0.0
                    && size.iter().all(|n| *bevel < *n * 0.5),
                path,
                "chamfer must be finite, positive and smaller than half every box extent",
            ),
            Shape::Cuboid { size } => require(
                size.iter().all(|n| n.is_finite() && *n > 0.0),
                path,
                "box dimensions must be finite and positive",
            ),
            Shape::Cylinder {
                radius,
                height,
                segments,
                bevel,
            } => validate_cylinder(*radius, *height, *segments, bevel.as_ref(), path),
            Shape::Extrusion {
                profile,
                holes,
                shape_2d,
                depth,
                bevel,
            } => validate_extrusion_full(
                profile,
                holes,
                shape_2d.as_ref(),
                *depth,
                bevel.as_ref(),
                path,
            ),
            Shape::Sweep {
                profile,
                shape_2d,
                path: spine,
                spine_3d,
                closed,
                scale_end,
                twist_degrees,
            } => validate_sweep_full(
                profile,
                shape_2d.as_ref(),
                spine,
                spine_3d.as_ref(),
                *closed,
                *scale_end,
                *twist_degrees,
                path,
            ),
            Shape::Loft { stations, closed } => validate_loft(stations, *closed, path),
            Shape::Revolve {
                profile,
                shape_2d,
                segments,
                sweep,
            } => validate_revolve_full(profile, shape_2d.as_ref(), *segments, *sweep, path),
            Shape::Hull { points } => validate_hull_shape(points, path),
            Shape::Sdf { field, edge } => validate_sdf(field, *edge, path),
            Shape::SurfaceMesh { mesh } => {
                require(
                    scope.depth == 0 && context == CutContext::Solid,
                    path,
                    "a generated surface must be the whole element",
                )?;
                require(
                    !mesh.indices.is_empty(),
                    path,
                    "a generated surface needs triangles",
                )?;
                mesh.check(path)
            }
            Shape::Facets { quads } => {
                require(
                    scope.depth == 0 && context == CutContext::Solid,
                    path,
                    "facets are a surface with no inside: an element's whole geometry, never part of a boolean, a repeat or a deformation",
                )?;
                validate_facets(quads, path)
            }
            Shape::Grid {
                points,
                columns,
                uvs,
                back,
            } => crate::grid::validate(points, *columns, uvs, back, path),
            Shape::Difference { solid, cutters } => {
                require(!cutters.is_empty(), path, "difference requires a cutter")?;
                solid.validate(
                    &format!("{path}.solid"),
                    &mut scope.child(context.descend(), under_repeat),
                )?;
                validate_list(
                    cutters,
                    &format!("{path}.cutters"),
                    scope,
                    context.within_cutter(),
                )
            }
            Shape::Union { solids } => {
                require(solids.len() >= 2, path, "union requires two solids")?;
                validate_list(solids, &format!("{path}.solids"), scope, context.descend())
            }
            Shape::Intersection { solids } => {
                require(solids.len() >= 2, path, "intersection requires two solids")?;
                validate_list(solids, &format!("{path}.solids"), scope, context.descend())
            }
            Shape::Array { solid, count, step } => {
                require(*count >= 1, path, "array requires at least one copy")?;
                require(
                    *count <= MAX_ARRAY_COUNT,
                    path,
                    "array exceeds the copy limit",
                )?;
                step.validate(&format!("{path}.step"))?;
                solid.validate(
                    &format!("{path}.solid"),
                    &mut scope.child(context.descend(), true),
                )
            }
            Shape::Mirror { solid, plane } => {
                require(
                    plane.offset.is_finite(),
                    &format!("{path}.plane"),
                    "mirror plane offset must be finite",
                )?;
                solid.validate(
                    &format!("{path}.solid"),
                    &mut scope.child(context.descend(), true),
                )
            }
            Shape::Deform {
                solid,
                deformer,
                max_edge,
            } => {
                require(
                    max_edge.is_finite() && (*max_edge == 0.0 || *max_edge >= 0.005),
                    &format!("{path}.max_edge"),
                    "deform max_edge must be 0 (no refinement) or at least 0.005 m",
                )?;
                deformer.validate(&format!("{path}.deformer"))?;
                solid.validate(
                    &format!("{path}.solid"),
                    &mut scope.child(context.descend(), true),
                )
            }
        }
    }
}

/// The state threaded down one geometry tree while it is validated: how deep
/// the node is, what consumes it, whether an array or a mirror encloses it, and
/// the portal ids seen so far.
pub(crate) struct Scope<'a> {
    depth: usize,
    context: CutContext,
    under_repeat: bool,
    portals: &'a mut BTreeSet<String>,
}

impl<'a> Scope<'a> {
    /// A scope for an element's root geometry.
    pub(crate) fn new(portals: &'a mut BTreeSet<String>) -> Self {
        Self {
            depth: 0,
            context: CutContext::Solid,
            under_repeat: false,
            portals,
        }
    }

    /// A scope one level down, with a different role or repeat state. The portal
    /// set is shared with the parent.
    fn child(&mut self, context: CutContext, under_repeat: bool) -> Scope<'_> {
        Scope {
            depth: self.depth + 1,
            context,
            under_repeat,
            portals: &mut *self.portals,
        }
    }
}

/// Validate each child of a difference's cutter list or a union's solid list,
/// at `context`, sharing the parent's repeat state and portal set.
fn validate_list(
    children: &[Geometry],
    prefix: &str,
    scope: &mut Scope<'_>,
    context: CutContext,
) -> Result<(), ValidationError> {
    let under_repeat = scope.under_repeat;
    for (i, child) in children.iter().enumerate() {
        child.validate(
            &format!("{prefix}[{i}]"),
            &mut scope.child(context, under_repeat),
        )?;
    }
    Ok(())
}

/// A portal id is a name, meaningful only on a cutter root, and unique within
/// its geometry tree. A cutter under an array or a mirror has no one rigid
/// frame, so it cannot publish a walkable rectangle.
fn validate_portal(
    portal: &str,
    path: &str,
    context: CutContext,
    under_repeat: bool,
    portals: &mut BTreeSet<String>,
) -> Result<(), ValidationError> {
    let portal_path = format!("{path}.portal");
    require(
        context == CutContext::CutterRoot,
        &portal_path,
        "only a cutter is a portal",
    )?;
    name(portal, &portal_path)?;
    require(
        !under_repeat,
        &portal_path,
        "a portal cannot sit under an array or a mirror",
    )?;
    require(
        portals.insert(portal.to_owned()),
        &portal_path,
        "duplicate portal",
    )
}

/// Where a node sits relative to the subtraction that will consume it, which is
/// what decides whether it may name its own cut slot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CutContext {
    /// An ordinary solid, outside every cutter.
    Solid,
    /// An entry of a [`Shape::Difference`] list met as an ordinary solid.
    CutterRoot,
    /// Anywhere beneath a cutter root.
    InsideCutter,
}

impl CutContext {
    /// The context of a node reached through `solid`, a union entry, an array
    /// entry or a mirror entry.
    fn descend(self) -> Self {
        match self {
            Self::Solid => Self::Solid,
            Self::CutterRoot | Self::InsideCutter => Self::InsideCutter,
        }
    }

    /// The context of an entry of a difference's `cutters` list.
    fn within_cutter(self) -> Self {
        match self {
            Self::Solid => Self::CutterRoot,
            Self::CutterRoot | Self::InsideCutter => Self::InsideCutter,
        }
    }
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    (0..2).all(|axis| p[axis] >= a[axis].min(b[axis]) && p[axis] <= a[axis].max(b[axis]))
}

fn intersects(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let [ac, ad, ca, cb] = [
        cross(a, b, c),
        cross(a, b, d),
        cross(c, d, a),
        cross(c, d, b),
    ];
    let opposite = |x: f64, y: f64| (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0);
    (opposite(ac, ad) && opposite(ca, cb))
        || (ac == 0.0 && on_segment(a, b, c))
        || (ad == 0.0 && on_segment(a, b, d))
        || (ca == 0.0 && on_segment(c, d, a))
        || (cb == 0.0 && on_segment(c, d, b))
}

// Authored duplicate coordinates are exact; near-coincident points are left to the mesher.
#[allow(clippy::float_cmp)]
fn validate_profile(points: &[[f64; 2]], path: &str) -> Result<(), ValidationError> {
    require(
        points.len() >= 3,
        path,
        "profile requires at least three vertices",
    )?;
    require(
        points.iter().flatten().all(|n| n.is_finite()),
        path,
        "profile coordinates must be finite",
    )?;
    let n = points.len();
    let mut area = 0.0;
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        require(a != b, path, "profile contains a zero-length edge")?;
        let turn = cross(a, b, points[(i + 2) % n]);
        require(
            turn.is_finite() && turn != 0.0,
            path,
            "profile has collinear neighbours or overflowing coordinates",
        )?;
        area += cross(points[0], a, b);
        for j in (i + 1)..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            require(
                !intersects(a, b, points[j], points[(j + 1) % n]),
                path,
                "profile self-intersects",
            )?;
        }
    }
    require(
        area.is_finite() && area.abs() > 0.0,
        path,
        "profile must enclose finite nonzero area",
    )
}

impl CapBevel {
    /// Build the `[r, y]` meridian contour for a beveled cylinder of `radius`
    /// and `height`.
    #[must_use]
    pub fn cylinder_meridian(&self, radius: f64, height: f64) -> Vec<[f64; 2]> {
        let mut pts = Vec::with_capacity(6 + (self.segments as usize) * 2);
        pts.push([0.0, 0.0]);
        if self.bottom {
            pts.push([radius - self.inset, 0.0]);
            for step in 1..self.segments {
                let frac = f64::from(step) / f64::from(self.segments);
                let theta = -std::f64::consts::FRAC_PI_2 * (1.0 - frac);
                pts.push([
                    (radius - self.inset) + self.inset * theta.cos(),
                    self.height + self.height * theta.sin(),
                ]);
            }
            pts.push([radius, self.height]);
        } else {
            pts.push([radius, 0.0]);
        }
        if self.top {
            pts.push([radius, height - self.height]);
            for step in 1..self.segments {
                let frac = f64::from(step) / f64::from(self.segments);
                let theta = std::f64::consts::FRAC_PI_2 * frac;
                pts.push([
                    (radius - self.inset) + self.inset * theta.cos(),
                    (height - self.height) + self.height * theta.sin(),
                ]);
            }
            pts.push([radius - self.inset, height]);
        } else {
            pts.push([radius, height]);
        }
        pts.push([0.0, height]);
        pts
    }

    /// Build the 2D sweep cutter cross-section `(px, py)` for subtracting a top
    /// (`is_top = true`, spine at `Y = depth`) or bottom (`is_top = false`,
    /// spine at `Y = 0`) cap bevel along a horizontal `[x, z]` contour whose
    /// `+px` points inward into the solid.
    #[must_use]
    pub fn extrusion_cutter_profile(&self, is_top: bool) -> Vec<[f64; 2]> {
        let eps = (self.inset.min(self.height) * 0.25).clamp(1e-4, 0.02);
        let mut pts = Vec::with_capacity(6 + self.segments as usize);
        if is_top {
            pts.push([-eps, eps]);
            pts.push([-eps, -self.height]);
            pts.push([0.0, -self.height]);
            for step in 1..self.segments {
                let ang =
                    std::f64::consts::FRAC_PI_2 * (f64::from(step) / f64::from(self.segments));
                pts.push([
                    self.inset * (1.0 - ang.cos()),
                    -self.height * (1.0 - ang.sin()),
                ]);
            }
            pts.push([self.inset, 0.0]);
            pts.push([self.inset, eps]);
        } else {
            pts.push([-eps, -eps]);
            pts.push([self.inset, -eps]);
            pts.push([self.inset, 0.0]);
            for step in (1..self.segments).rev() {
                let ang =
                    std::f64::consts::FRAC_PI_2 * (f64::from(step) / f64::from(self.segments));
                pts.push([
                    self.inset * (1.0 - ang.cos()),
                    self.height * (1.0 - ang.sin()),
                ]);
            }
            pts.push([0.0, self.height]);
            pts.push([-eps, self.height]);
        }
        pts
    }
}

/// Evaluate an extrusion's outer contour and hole rings whether authored as raw
/// coordinate slices or via a semantic [`Profile2D`].
///
/// # Errors
///
/// Returns a [`ValidationError`] if the profile, holes, depth, or optional cap
/// bevel fail validation.
pub fn resolve_extrusion(
    profile: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    shape_2d: Option<&Profile2D>,
    depth: f64,
    bevel: Option<&CapBevel>,
    path: &str,
) -> Result<(Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>), ValidationError> {
    require(
        depth.is_finite() && depth > 0.0,
        path,
        "extrusion depth must be finite and positive",
    )?;
    let (outer, resolved_holes) = if let Some(spec) = shape_2d {
        require(
            profile.is_empty() && holes.is_empty(),
            path,
            "extrusion specifies shape_2d alongside raw profile/holes; use one or the other",
        )?;
        let eval = spec.evaluate(&format!("{path}.shape_2d"))?;
        (eval.outer, eval.holes)
    } else {
        validate_extrusion(profile, holes, depth, path)?;
        (profile.to_vec(), holes.to_vec())
    };
    if let Some(b) = bevel {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_z = f64::INFINITY;
        let mut max_z = f64::NEG_INFINITY;
        for &[x, z] in &outer {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
        let max_inset = ((max_x - min_x).min(max_z - min_z)) * 0.5;
        validate_cap_bevel(b, max_inset, depth, &format!("{path}.bevel"))?;
        // The bevel is cut by a cutter mitred round every ring of the outline,
        // and a corner too sharp to mitre would leave it under-cut there.
        let rings = std::iter::once(("outline", &outer))
            .chain(resolved_holes.iter().map(|hole| ("hole", hole)));
        for (index, (which, ring)) in rings.enumerate() {
            let points: Vec<DVec3> = ring.iter().map(|&[x, z]| DVec3::new(x, 0.0, z)).collect();
            if let Some(corner) = crate::sweep::corner_past_mitre_limit(&points, true) {
                let ring_name = if index == 0 {
                    which.to_string()
                } else {
                    format!("{which} {}", index - 1)
                };
                return Err(ValidationError {
                    path: format!("{path}.bevel"),
                    reason: format!(
                        "{ring_name} corner {corner} is sharper than a cap bevel can follow: \
                         its cutter turns more than about {} degrees there",
                        crate::sweep::MAX_TURN_DEGREES
                    ),
                });
            }
        }
    }
    Ok((outer, resolved_holes))
}

/// Evaluate a sweep's 2D profile and 3D spine whether authored as raw slices or
/// via semantic [`Profile2D`] / [`Spine3D`].
///
/// # Errors
///
/// Returns a [`ValidationError`] if the profile, spine, taper, or twist fail
/// validation.
#[allow(
    clippy::too_many_arguments,
    reason = "resolves full Shape::Sweep parameter set"
)]
pub fn resolve_sweep(
    profile: &[[f64; 2]],
    shape_2d: Option<&Profile2D>,
    spine: &[[f64; 3]],
    spine_3d: Option<&Spine3D>,
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
    path: &str,
) -> Result<(Vec<[f64; 2]>, Vec<[f64; 3]>), ValidationError> {
    let resolved_profile = if let Some(spec) = shape_2d {
        require(
            profile.is_empty(),
            &format!("{path}.profile"),
            "sweep specifies both profile and shape_2d; use one or the other",
        )?;
        let eval = spec.evaluate(&format!("{path}.shape_2d"))?;
        require(
            eval.holes.is_empty(),
            &format!("{path}.shape_2d"),
            "sweep profile must be a single outer contour without holes",
        )?;
        eval.outer
    } else {
        profile.to_vec()
    };
    let resolved_spine = if let Some(spec) = spine_3d {
        require(
            spine.is_empty(),
            &format!("{path}.path"),
            "sweep specifies both path and spine_3d; use one or the other",
        )?;
        spec.evaluate(&format!("{path}.spine_3d"))?
    } else {
        spine.to_vec()
    };
    validate_sweep(
        &resolved_profile,
        &resolved_spine,
        closed,
        scale_end,
        twist_degrees,
        path,
    )?;
    Ok((resolved_profile, resolved_spine))
}

/// Evaluate a revolve's `[r, y]` meridian profile whether authored as a raw
/// slice or via a semantic [`Profile2D`].
///
/// # Errors
///
/// Returns a [`ValidationError`] if `r < 0`, segments/sweep are out of range,
/// or the profile contains holes/self-intersections.
pub fn resolve_revolve(
    profile: &[[f64; 2]],
    shape_2d: Option<&Profile2D>,
    segments: u32,
    sweep: f64,
    path: &str,
) -> Result<Vec<[f64; 2]>, ValidationError> {
    let resolved = if let Some(spec) = shape_2d {
        require(
            profile.is_empty(),
            path,
            "revolve specifies both profile and shape_2d; use one or the other",
        )?;
        let eval = spec.evaluate(&format!("{path}.shape_2d"))?;
        require(
            eval.holes.is_empty(),
            &format!("{path}.shape_2d"),
            "revolve profile must be a single meridian contour without holes",
        )?;
        eval.outer
    } else {
        profile.to_vec()
    };
    validate_revolve(&resolved, segments, sweep, path)?;
    Ok(resolved)
}

fn validate_cap_bevel(
    bevel: &CapBevel,
    max_inset: f64,
    total_height: f64,
    path: &str,
) -> Result<(), ValidationError> {
    require(
        bevel.top || bevel.bottom,
        path,
        "cap bevel must enable at least top or bottom",
    )?;
    require(
        bevel.inset.is_finite() && bevel.inset > 0.0 && bevel.inset < max_inset,
        &format!("{path}.inset"),
        "cap bevel inset must be finite, positive and strictly smaller than half the profile width",
    )?;
    let max_h = if bevel.top && bevel.bottom {
        total_height * 0.5
    } else {
        total_height
    };
    require(
        bevel.height.is_finite() && bevel.height > 0.0 && bevel.height < max_h,
        &format!("{path}.height"),
        "cap bevel height must be finite, positive and leave positive wall height",
    )?;
    require(
        (1..=64).contains(&bevel.segments),
        &format!("{path}.segments"),
        "cap bevel segments must be in 1..=64",
    )
}

fn validate_cylinder(
    radius: f64,
    height: f64,
    segments: u32,
    bevel: Option<&CapBevel>,
    path: &str,
) -> Result<(), ValidationError> {
    require(
        radius.is_finite() && radius > 0.0 && height.is_finite() && height > 0.0,
        path,
        "cylinder dimensions must be finite and positive",
    )?;
    require(
        segments >= 3,
        path,
        "cylinder requires at least three segments",
    )?;
    if let Some(b) = bevel {
        validate_cap_bevel(b, radius, height, &format!("{path}.bevel"))?;
    }
    Ok(())
}

fn validate_extrusion_full(
    profile: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    shape_2d: Option<&Profile2D>,
    depth: f64,
    bevel: Option<&CapBevel>,
    path: &str,
) -> Result<(), ValidationError> {
    resolve_extrusion(profile, holes, shape_2d, depth, bevel, path).map(|_| ())
}

#[allow(clippy::too_many_arguments)]
fn validate_sweep_full(
    profile: &[[f64; 2]],
    shape_2d: Option<&Profile2D>,
    spine: &[[f64; 3]],
    spine_3d: Option<&Spine3D>,
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
    path: &str,
) -> Result<(), ValidationError> {
    resolve_sweep(
        profile,
        shape_2d,
        spine,
        spine_3d,
        closed,
        scale_end,
        twist_degrees,
        path,
    )
    .map(|_| ())
}

fn validate_revolve_full(
    profile: &[[f64; 2]],
    shape_2d: Option<&Profile2D>,
    segments: u32,
    sweep: f64,
    path: &str,
) -> Result<(), ValidationError> {
    resolve_revolve(profile, shape_2d, segments, sweep, path).map(|_| ())
}

fn full_turn() -> f64 {
    360.0
}

fn unit_scale() -> f64 {
    1.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde dictates the signature"
)]
fn is_false_flag(flag: &bool) -> bool {
    !*flag
}

#[cfg_attr(
    target_pointer_width = "64",
    expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip predicate")
)]
fn is_unit_scale(scale: &f64) -> bool {
    (*scale - 1.0).abs() < f64::EPSILON
}

#[cfg_attr(
    target_pointer_width = "64",
    expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip predicate")
)]
fn is_zero_angle(angle: &f64) -> bool {
    angle.abs() < f64::EPSILON
}

// A `&f64` is only "trivially copyable" by clippy's measure on a 64-bit target.
#[cfg_attr(
    target_pointer_width = "64",
    expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip predicate")
)]
fn is_full_turn(sweep: &f64) -> bool {
    (*sweep - 360.0).abs() < f64::EPSILON
}

fn rings_intersect(ring_a: &[[f64; 2]], ring_b: &[[f64; 2]]) -> bool {
    for i in 0..ring_a.len() {
        let a0 = ring_a[i];
        let a1 = ring_a[(i + 1) % ring_a.len()];
        for j in 0..ring_b.len() {
            let b0 = ring_b[j];
            let b1 = ring_b[(j + 1) % ring_b.len()];
            if intersects(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    false
}

fn point_inside_ring(point: [f64; 2], ring: &[[f64; 2]]) -> bool {
    let pts: Vec<glam::DVec2> = ring.iter().copied().map(glam::DVec2::from_array).collect();
    crate::retriangulate::point_in_polygon_2d(glam::DVec2::from_array(point), &pts)
}

fn validate_extrusion(
    profile: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    depth: f64,
    path: &str,
) -> Result<(), ValidationError> {
    require(
        depth.is_finite() && depth > 0.0,
        path,
        "extrusion depth must be finite and positive",
    )?;
    validate_profile(profile, path)?;
    for (h_idx, hole) in holes.iter().enumerate() {
        let hole_path = format!("{path}.holes[{h_idx}]");
        validate_profile(hole, &hole_path)?;
        require(
            !rings_intersect(profile, hole),
            &hole_path,
            "extrusion hole intersects outer boundary",
        )?;
        require(
            point_inside_ring(hole[0], profile),
            &hole_path,
            "extrusion hole must lie strictly inside the outer profile",
        )?;
        for (other_idx, other) in holes.iter().enumerate().take(h_idx) {
            require(
                !rings_intersect(other, hole)
                    && !point_inside_ring(hole[0], other)
                    && !point_inside_ring(other[0], hole),
                &hole_path,
                &format!("extrusion hole overlaps or nests with holes[{other_idx}]"),
            )?;
        }
    }
    Ok(())
}

fn validate_sweep(
    profile: &[[f64; 2]],
    spine: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
    path: &str,
) -> Result<(), ValidationError> {
    validate_profile(profile, &format!("{path}.profile"))?;
    let min_pts = if closed { 3 } else { 2 };
    require(
        spine.len() >= min_pts && spine.len() <= MAX_HULL_POINTS,
        &format!("{path}.path"),
        "sweep path requires between 2 (3 if closed) and MAX_HULL_POINTS vertices",
    )?;
    require(
        spine.iter().flatten().all(|v| v.is_finite()),
        &format!("{path}.path"),
        "sweep path coordinates must be finite",
    )?;
    require(
        scale_end.is_finite() && scale_end > 0.0,
        &format!("{path}.scale_end"),
        "sweep scale_end must be finite and positive",
    )?;
    require(
        twist_degrees.is_finite(),
        &format!("{path}.twist_degrees"),
        "sweep twist_degrees must be finite",
    )?;
    let seg_count = if closed { spine.len() } else { spine.len() - 1 };
    let mut prev_dir: Option<DVec3> = None;
    for i in 0..seg_count {
        let a = DVec3::from_array(spine[i]);
        let b = DVec3::from_array(spine[(i + 1) % spine.len()]);
        let delta = b - a;
        let len = delta.length();
        require(
            len > 1e-9,
            &format!("{path}.path"),
            "sweep path contains a zero-length segment",
        )?;
        let dir = delta / len;
        if let Some(prev) = prev_dir {
            require(
                prev.dot(dir) > -0.999_999,
                &format!("{path}.path"),
                "sweep path reverses 180 degrees at a vertex",
            )?;
        }
        prev_dir = Some(dir);
    }
    if closed && let Some(last) = prev_dir {
        let first = (DVec3::from_array(spine[1]) - DVec3::from_array(spine[0])).normalize();
        require(
            last.dot(first) > -0.999_999,
            &format!("{path}.path"),
            "closed sweep path reverses 180 degrees at closure",
        )?;
    }
    // A closed sweep's last ring is its first, so it can neither taper nor
    // twist by anything but whole turns; anything else would unwind across
    // the final segment.
    require(
        !closed || (scale_end - 1.0).abs() <= 1e-12,
        &format!("{path}.scale_end"),
        "a closed sweep cannot taper: scale_end must be 1",
    )?;
    require(
        !closed || crate::sweep::is_whole_turns(twist_degrees),
        &format!("{path}.twist_degrees"),
        "a closed sweep can only twist by whole turns",
    )?;
    // The faults that matter (a turn too sharp to mitre, a bend tighter than
    // the profile, a twist that tangles) only show once the rings stand in
    // 3D, so the surface is built here, as the mesher will build it.
    crate::sweep::sweep_surface(profile, spine, closed, scale_end, twist_degrees).map_err(
        |reason| ValidationError {
            path: format!("{path}.path"),
            reason,
        },
    )?;
    Ok(())
}

/// A revolve's profile is an extrusion's, confined to the half-plane it turns.
fn validate_revolve(
    profile: &[[f64; 2]],
    segments: u32,
    sweep: f64,
    path: &str,
) -> Result<(), ValidationError> {
    require(
        segments >= 3,
        path,
        "revolve requires at least three segments",
    )?;
    require(
        sweep.is_finite() && sweep > 0.0 && sweep <= 360.0,
        path,
        "revolve sweep must be more than zero and at most 360 degrees",
    )?;
    require(
        profile.iter().all(|[r, _]| *r >= 0.0),
        path,
        "revolve profile radius must not be negative",
    )?;
    validate_profile(profile, path)
}

/// The most quads one facets solid holds.
const MAX_FACETS: usize = 1 << 20;

/// Every quad of a facets solid planar, convex and of real extent.
fn validate_facets(quads: &[[[f64; 3]; 4]], path: &str) -> Result<(), ValidationError> {
    require(
        (1..=MAX_FACETS).contains(&quads.len()),
        path,
        "facets hold between one quad and the facet limit",
    )?;
    for (index, quad) in quads.iter().enumerate() {
        let at = format!("{path}.quads[{index}]");
        require(
            quad.iter().flatten().all(|n| n.is_finite()),
            &at,
            "facet corners must be finite",
        )?;
        let corners = quad.map(DVec3::from_array);
        let normal = (corners[2] - corners[0]).cross(corners[3] - corners[1]);
        let span = (0..4)
            .map(|i| corners[i].distance(corners[(i + 1) % 4]))
            .fold(f64::INFINITY, f64::min);
        require(
            span > 1e-6 && normal.length() > 1e-12,
            &at,
            "a facet's corners are a real distance apart",
        )?;
        let normal = normal.normalize();
        let size = corners[0]
            .distance(corners[2])
            .max(corners[1].distance(corners[3]));
        require(
            corners
                .iter()
                .all(|c| (*c - corners[0]).dot(normal).abs() <= 1e-6 * size.max(1.0)),
            &at,
            "a facet is flat: its four corners lie in one plane",
        )?;
        require(
            (0..4).all(|i| {
                let edge = corners[(i + 1) % 4] - corners[i];
                let next = corners[(i + 2) % 4] - corners[(i + 1) % 4];
                edge.cross(next).dot(normal) > 0.0
            }),
            &at,
            "a facet is convex, its corners in order round it",
        )?;
    }
    Ok(())
}

fn validate_hull_shape(points: &[[f64; 3]], path: &str) -> Result<(), ValidationError> {
    require(
        (4..=MAX_HULL_POINTS).contains(&points.len()),
        path,
        "hull requires between four and the point limit",
    )?;
    require(
        points.iter().flatten().all(|n| n.is_finite()),
        path,
        "hull points must be finite",
    )?;
    validate_hull(points, path)
}

/// The field by its own rules, then an edge in range, then a lattice the
/// mesher can sample: the same box and count the kernel uses.
fn validate_sdf(field: &crate::sdf::Sdf, edge: f64, path: &str) -> Result<(), ValidationError> {
    use crate::sdf::{MAX_SDF_EDGE, MAX_SDF_SAMPLES, MIN_SDF_EDGE, mesh_bounds, sample_count};
    field.check(&format!("{path}.field"))?;
    let at = format!("{path}.edge");
    require(
        edge.is_finite() && (MIN_SDF_EDGE..=MAX_SDF_EDGE).contains(&edge),
        &at,
        "sdf edge must be finite and in 0.004 to 0.5 m",
    )?;
    let Some(bounds) = mesh_bounds(field, edge) else {
        return require(false, &format!("{path}.field"), "sdf field has no inside");
    };
    let samples = sample_count(bounds, edge);
    require(
        samples <= MAX_SDF_SAMPLES,
        &at,
        &format!(
            "sdf lattice of {samples} points at {edge} m is over the 8000000 the mesher samples; raise the edge or shrink the field"
        ),
    )
}

/// A hull spans space only when its first point, the point farthest from it,
/// and the point farthest from that line are each a real distance apart, and
/// some point lies off the plane those three span.
fn validate_hull(points: &[[f64; 3]], path: &str) -> Result<(), ValidationError> {
    let a = DVec3::from_array(points[0]);
    let mut b = a;
    let mut ab_length = 0.0;
    for point in points {
        let point = DVec3::from_array(*point);
        let length = point.distance(a);
        if length > ab_length {
            ab_length = length;
            b = point;
        }
    }
    require(ab_length > 1e-9, path, "hull points must not all coincide")?;
    let axis = (b - a) / ab_length;
    let off_line = |point: DVec3| (point - a) - axis * (point - a).dot(axis);
    let mut c = a;
    let mut off_length = 0.0;
    for point in points {
        let length = off_line(DVec3::from_array(*point)).length();
        if length > off_length {
            off_length = length;
            c = DVec3::from_array(*point);
        }
    }
    require(
        off_length > 1e-9,
        path,
        "hull points must not all be collinear",
    )?;
    let normal = (b - a).cross(c - a).normalize();
    let mut plane_distance = 0.0;
    for point in points {
        let distance = (DVec3::from_array(*point) - a).dot(normal).abs();
        if distance > plane_distance {
            plane_distance = distance;
        }
    }
    require(
        plane_distance > 1e-9,
        path,
        "hull points must not all be coplanar",
    )
}
