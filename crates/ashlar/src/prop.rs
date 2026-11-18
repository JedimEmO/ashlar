//! A prop: a baked asset beside a building, made by a game's own generator.
//!
//! A tree, a rock or a crate is not a recipe of solids. A game grows or shapes
//! it with its own code and hands ashlar the result: triangle meshes per level
//! of detail, each wearing a material key from a [`MaterialLibrary`], simple
//! colliders, and a bounding box. [`Prop`] is that result, and
//! [`Prop::write`] and [`Prop::read`] are its file, the building file's
//! container with a manifest of its own (ADR 0007). Everything here is plain
//! data, so a server reads a prop's colliders with no Bevy and no kernel.
//!
//! Positions are metres in the prop's own frame, Y up, and narrow to `f32` on
//! disk exactly as a building's do. A mesh may carry vertex colours and named
//! attributes ([`TriangleMesh::colors`], [`TriangleMesh::attributes`]), which
//! is how a tree's wind pivots reach its shader.
//!
//! ```
//! use ashlar::prop::{Prop, PropCollider, PropLevel, PropPiece};
//! use ashlar::{FaceSource, TriangleMesh, glam::DVec3};
//!
//! let mut mesh = TriangleMesh::default();
//! let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
//! mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), FaceSource::BODY);
//! mesh.colors = Some(vec![[1.0, 0.5, 0.25, 1.0]; 3]);
//!
//! let prop = Prop::new(
//!     "example:marker",
//!     vec![PropLevel {
//!         pieces: vec![PropPiece { mesh, material: "example:paint".into() }],
//!         ..PropLevel::default()
//!     }],
//!     vec![PropCollider::Cylinder { base: DVec3::ZERO, height: 1.0, radius: 0.5 }],
//! );
//! let back = Prop::read(&prop.write()?)?;
//! assert_eq!(back, prop);
//! # Ok::<(), ashlar::prop::PropError>(())
//! ```
//!
//! [`MaterialLibrary`]: crate::MaterialLibrary
use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::container::{self, ContainerError, MeshTable};
use crate::impostor::ImpostorLayout;
use crate::{ConvexSolid, PlacedGltfMount, TriangleMesh, ValidationError, require};

/// The twelve bytes every prop file starts with, shaped as the building
/// file's are: a high byte, a readable name, and a line-ending trap.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'R', b'O', b'P', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The format version this crate writes and the only one it reads.
pub const VERSION: u32 = 1;

/// The fewest views along a side of an impostor grid, under the name the prop
/// file's validation was written with. It is [`crate::impostor::MIN_FRAMES`]
/// itself, the one constant the layout check, the baker and this share.
pub use crate::impostor::MIN_FRAMES as MIN_IMPOSTOR_FRAMES;

/// A prop at every level of detail, with its colliders.
#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    /// A namespaced id, as a building's is.
    pub id: String,
    /// Level zero first, then each coarser level. The last may be an impostor.
    pub levels: Vec<PropLevel>,
    /// Collision shapes in the prop's frame. They do not coarsen with
    /// distance, because physics runs at every distance.
    pub colliders: Vec<PropCollider>,
    /// The axis-aligned box around the prop, minimum then maximum, in its own
    /// frame: what a game culls, streams and places by without reading a mesh.
    pub bounds: [DVec3; 2],
    /// Named tables of numbers a game's shaders read beside the meshes, such
    /// as a tree's wind pivots: one table per prop rather than a copy on every
    /// vertex. ashlar stores and validates them and gives them no meaning.
    pub tables: BTreeMap<String, Vec<f32>>,
    /// External glTF scene or mesh mounts placed in the prop's frame (such as
    /// scattered terrain detail assets).
    pub mounts: Vec<PlacedGltfMount>,
}

/// One level of detail of a prop. The default draws nothing, to any
/// distance, and casts shadows.
#[derive(Clone, Debug, PartialEq)]
pub struct PropLevel {
    /// Distance in metres from the camera at which this level stops drawing
    /// and the next one starts, as a building level's does. `None` on the last
    /// level, which draws to any distance.
    pub until: Option<f32>,
    /// Whether this level casts shadows. A far level usually should not: its
    /// shadow is smaller than the shadow map's texels and costs a pass.
    pub cast_shadows: bool,
    /// What the level draws. Empty on an impostor level.
    pub pieces: Vec<PropPiece>,
    /// The impostor this level draws instead of pieces; only the last level
    /// may have one.
    pub impostor: Option<ImpostorRef>,
}

impl Default for PropLevel {
    fn default() -> Self {
        Self {
            until: None,
            cast_shadows: true,
            pieces: Vec::new(),
            impostor: None,
        }
    }
}

/// One mesh of a level and the material it wears.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropPiece {
    /// Prop-local triangles, with one [`FaceSource`](crate::FaceSource) per
    /// triangle (`FaceSource::BODY` is what a generator's face is).
    pub mesh: TriangleMesh,
    /// A key into the material library the prop is drawn with. A key rather
    /// than a slot: a prop has no instances whose palettes could rebind it.
    pub material: String,
}

/// A collision shape in the prop's own frame, in metres.
///
/// Three shapes because they are what a physics engine has natively and what
/// a trunk, a post or a rock is made of; anything else is a hull.
///
/// Non-exhaustive: a new shape must not break a consumer that matches on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum PropCollider {
    /// An oriented 3D box with center, positive half-extents and rotation.
    Box {
        /// Centre of the box in prop space.
        center: DVec3,
        /// Positive half-extents along local X, Y and Z.
        half_extents: DVec3,
        /// Orientation in prop space.
        rotation: DQuat,
    },
    /// A sphere with center and positive radius.
    Sphere {
        /// Centre of the sphere in prop space.
        center: DVec3,
        /// Positive radius in metres.
        radius: f64,
    },
    /// A capsule between two points.
    Capsule {
        /// One end of the segment.
        a: DVec3,
        /// The other end.
        b: DVec3,
        /// Distance from the segment to the surface.
        radius: f64,
    },
    /// An upright cylinder: its bottom cap is centred on `base` and it rises
    /// `height` along +Y.
    Cylinder {
        /// Centre of the bottom cap.
        base: DVec3,
        /// Height along +Y.
        height: f64,
        /// Radius of both caps.
        radius: f64,
    },
    /// The convex hull of at least four points.
    ConvexHull(ConvexSolid),
    /// Static triangle mesh collider for complex cliffs or terrain skirts.
    TriMesh {
        /// Vertex positions in prop space.
        positions: Vec<DVec3>,
        /// Triangle corner indices into `positions`.
        indices: Vec<[u32; 3]>,
    },
    /// Regular grid heightfield collider (`cols * rows` height samples in
    /// metres relative to `origin.y`).
    ///
    /// Between its samples the field is two triangles a cell, split on a
    /// checkerboard: cell `(i, j)` with `i + j` even runs its diagonal from its
    /// `(i, j)` corner to its `(i + 1, j + 1)` corner, and an odd cell from
    /// `(i + 1, j)` to `(i, j + 1)`. That is how `ashlar-terrain` triangulates
    /// level zero, so [`height_at`](Self::height_at) answers the ground the
    /// chunk draws up close.
    HeightField {
        /// Minimum XZ corner and base Y elevation in prop space.
        origin: DVec3,
        /// Grid cell spacing `[dx, dz]` in metres.
        cell_size: [f64; 2],
        /// Number of sample columns along +X (`>= 2`).
        cols: u32,
        /// Number of sample rows along +Z (`>= 2`).
        rows: u32,
        /// Row-major (`z * cols + x`) height offsets in metres.
        heights: Vec<f32>,
    },
}

impl PropCollider {
    /// The axis-aligned box around the shape, minimum then maximum.
    pub fn bounds(&self) -> [DVec3; 2] {
        match self {
            Self::Box {
                center,
                half_extents,
                rotation,
            } => {
                let mut min = DVec3::splat(f64::INFINITY);
                let mut max = DVec3::splat(f64::NEG_INFINITY);
                for sx in [-1.0, 1.0] {
                    for sy in [-1.0, 1.0] {
                        for sz in [-1.0, 1.0] {
                            let corner =
                                *center + *rotation * (*half_extents * DVec3::new(sx, sy, sz));
                            min = min.min(corner);
                            max = max.max(corner);
                        }
                    }
                }
                [min, max]
            }
            Self::Sphere { center, radius } => [
                *center - DVec3::splat(*radius),
                *center + DVec3::splat(*radius),
            ],
            Self::Capsule { a, b, radius } => [
                a.min(*b) - DVec3::splat(*radius),
                a.max(*b) + DVec3::splat(*radius),
            ],
            Self::Cylinder {
                base,
                height,
                radius,
            } => [
                *base - DVec3::new(*radius, 0.0, *radius),
                *base + DVec3::new(*radius, *height, *radius),
            ],
            Self::ConvexHull(solid) => solid.bounds().unwrap_or([DVec3::ZERO; 2]),
            Self::TriMesh { positions, .. } => {
                let mut min = DVec3::splat(f64::INFINITY);
                let mut max = DVec3::splat(f64::NEG_INFINITY);
                for &p in positions {
                    min = min.min(p);
                    max = max.max(p);
                }
                if min.cmple(max).all() {
                    [min, max]
                } else {
                    [DVec3::ZERO; 2]
                }
            }
            Self::HeightField {
                origin,
                cell_size,
                cols,
                rows,
                heights,
            } => {
                let mut min_h = 0.0_f64;
                let mut max_h = 0.0_f64;
                if let Some(&first) = heights.first() {
                    min_h = f64::from(first);
                    max_h = f64::from(first);
                    for &h in heights.iter().skip(1) {
                        min_h = min_h.min(f64::from(h));
                        max_h = max_h.max(f64::from(h));
                    }
                }
                let span_x = f64::from(cols.saturating_sub(1)) * cell_size[0];
                let span_z = f64::from(rows.saturating_sub(1)) * cell_size[1];
                [
                    DVec3::new(origin.x, origin.y + min_h, origin.z),
                    DVec3::new(origin.x + span_x, origin.y + max_h, origin.z + span_z),
                ]
            }
        }
    }

    /// The ground of a [`HeightField`](Self::HeightField) at prop-space
    /// `(x, z)`, in prop-space metres (`origin.y` plus the field there).
    ///
    /// It is read off the triangle the field's grid draws at that point, split
    /// on the checkerboard the variant describes, so it is exact on the drawn
    /// level-zero surface and not a bilinear blend of the four corners. A point
    /// on a cell's edge belongs to the cell with the lower index, and the far
    /// edges of the grid still answer. `None` outside the grid, where a corner
    /// of the cell is not a finite sample, for a field whose sample count does
    /// not match its grid, and for every other variant.
    #[must_use]
    pub fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        let cell = self.height_cell(x, z)?;
        Some(cell.base + cell.height())
    }

    /// The unit upward normal of the triangle [`height_at`](Self::height_at)
    /// reads, `None` wherever it is.
    #[must_use]
    pub fn normal_at(&self, x: f64, z: f64) -> Option<DVec3> {
        let cell = self.height_cell(x, z)?;
        let [slope_x, slope_z] = cell.slope();
        Some(DVec3::new(-slope_x, 1.0, -slope_z).normalize())
    }

    /// The cell of a height field under `(x, z)`, with the point's place in it.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sample counts are u32, and the cell index is floored from a value already checked to lie in the grid"
    )]
    fn height_cell(&self, x: f64, z: f64) -> Option<HeightCell> {
        // A billionth of a cell of slack, so a far edge reached by arithmetic
        // that rounds a hair past it still answers.
        const SLACK: f64 = 1e-9;
        let Self::HeightField {
            origin,
            cell_size,
            cols,
            rows,
            heights,
        } = self
        else {
            return None;
        };
        let (cols, rows) = (*cols as usize, *rows as usize);
        if cols < 2 || rows < 2 || heights.len() != cols.saturating_mul(rows) {
            return None;
        }
        let locate = |at: f64, start: f64, size: f64, samples: usize| {
            let span = (samples - 1) as f64;
            let cells = (at - start) / size;
            if !(cells >= -SLACK && cells <= span + SLACK) {
                return None;
            }
            let index = (cells.floor().max(0.0) as usize).min(samples - 2);
            Some((index, (cells - index as f64).clamp(0.0, 1.0)))
        };
        let (column, across) = locate(x, origin.x, cell_size[0], cols)?;
        let (row, along) = locate(z, origin.z, cell_size[1], rows)?;
        let sample = |column: usize, row: usize| f64::from(heights[row * cols + column]);
        let corners = [
            sample(column, row),
            sample(column + 1, row),
            sample(column, row + 1),
            sample(column + 1, row + 1),
        ];
        if !corners.iter().all(|height| height.is_finite()) || !origin.y.is_finite() {
            return None;
        }
        Some(HeightCell {
            base: origin.y,
            size: *cell_size,
            corners,
            even: (column + row) % 2 == 0,
            u: across,
            v: along,
        })
    }

    pub(crate) fn check(&self, path: &str) -> Result<(), ValidationError> {
        let positive = |value: f64, field: &str| {
            require(
                value.is_finite() && value > 0.0,
                &format!("{path}.{field}"),
                "must be a positive number of metres",
            )
        };
        match self {
            Self::Box {
                center,
                half_extents,
                rotation,
            } => {
                require(center.is_finite(), path, "a non-finite box center")?;
                require(
                    rotation.is_finite() && rotation.is_normalized(),
                    path,
                    "box rotation must be finite and unit-length",
                )?;
                positive(half_extents.x, "half_extents.x")?;
                positive(half_extents.y, "half_extents.y")?;
                positive(half_extents.z, "half_extents.z")
            }
            Self::Sphere { center, radius } => {
                require(center.is_finite(), path, "a non-finite sphere center")?;
                positive(*radius, "radius")
            }
            Self::Capsule { a, b, radius } => {
                require(a.is_finite() && b.is_finite(), path, "a non-finite end")?;
                positive(*radius, "radius")
            }
            Self::Cylinder {
                base,
                height,
                radius,
            } => {
                require(base.is_finite(), path, "a non-finite base")?;
                positive(*height, "height")?;
                positive(*radius, "radius")
            }
            Self::ConvexHull(solid) => {
                require(
                    solid.vertices.len() >= 4,
                    path,
                    "a hull needs at least four points",
                )?;
                require(
                    solid.vertices.iter().all(|v| v.is_finite()),
                    path,
                    "a non-finite hull point",
                )
            }
            Self::TriMesh { positions, indices } => {
                require(
                    !indices.is_empty(),
                    path,
                    "a trimesh collider has no triangles",
                )?;
                require(
                    positions.iter().all(|v| v.is_finite()),
                    path,
                    "a non-finite trimesh vertex",
                )?;
                let len = positions.len();
                require(
                    indices
                        .iter()
                        .all(|tri| tri.iter().all(|&idx| (idx as usize) < len)),
                    path,
                    "trimesh index out of bounds",
                )
            }
            Self::HeightField {
                origin,
                cell_size,
                cols,
                rows,
                heights,
            } => {
                require(origin.is_finite(), path, "a non-finite heightfield origin")?;
                positive(cell_size[0], "cell_size[0]")?;
                positive(cell_size[1], "cell_size[1]")?;
                require(
                    *cols >= 2 && *rows >= 2,
                    path,
                    "heightfield requires >= 2x2 samples",
                )?;
                require(
                    heights.len() == (*cols as usize).saturating_mul(*rows as usize),
                    path,
                    "heightfield sample count does not match cols * rows",
                )?;
                require(
                    heights.iter().all(|h| h.is_finite()),
                    path,
                    "a non-finite heightfield sample",
                )
            }
        }
    }
}

/// One cell of a height field and a point in it: the cell's four samples
/// (`(i, j)`, `(i + 1, j)`, `(i, j + 1)`, `(i + 1, j + 1)`), which diagonal
/// it is split on, and the point's fraction `u` across and `v` along it.
struct HeightCell {
    base: f64,
    size: [f64; 2],
    corners: [f64; 4],
    even: bool,
    u: f64,
    v: f64,
}

impl HeightCell {
    /// The plane of the triangle under the point, as the height at the cell's
    /// `(i, j)` corner and the rise per cell across `u` and `v`.
    fn plane(&self) -> [f64; 3] {
        let [h00, h10, h01, h11] = self.corners;
        let (u, v) = (self.u, self.v);
        if self.even {
            // Diagonal from (i, j) to (i + 1, j + 1).
            if u >= v {
                [h00, h10 - h00, h11 - h10]
            } else {
                [h00, h11 - h01, h01 - h00]
            }
        } else if u + v <= 1.0 {
            // Diagonal from (i + 1, j) to (i, j + 1), the near triangle.
            [h00, h10 - h00, h01 - h00]
        } else {
            let (rise_u, rise_v) = (h11 - h01, h11 - h10);
            [h11 - rise_u - rise_v, rise_u, rise_v]
        }
    }

    fn height(&self) -> f64 {
        let [at, rise_u, rise_v] = self.plane();
        at + rise_u * self.u + rise_v * self.v
    }

    /// The triangle's rise per metre along X and along Z.
    fn slope(&self) -> [f64; 2] {
        let [_, rise_u, rise_v] = self.plane();
        [rise_u / self.size[0], rise_v / self.size[1]]
    }
}

/// The impostor atlas a level draws instead of pieces: a square grid of views
/// of the prop baked by `ashlar-impostor`, drawn as one camera-facing quad by
/// `ashlar-bevy`'s `ImpostorMaterial`.
///
/// The two keys name KTX2 files under the asset root, as a material library's
/// maps do; `ashlar_content::Content::write_impostor` writes both and answers
/// one of these. The layout is the one the atlas was baked with, carried whole
/// rather than copied field by field, so the file and the renderer cannot
/// disagree about a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImpostorRef {
    /// The albedo atlas: sRGB colour, coverage in alpha.
    pub albedo: String,
    /// The normal and depth atlas, laid out as the albedo is: the prop-frame
    /// normal in `RGB`, depth along each frame's direction in `A`.
    pub normal_depth: String,
    /// Where the frames are and what they cover.
    pub layout: ImpostorLayout,
}

impl ImpostorRef {
    pub(crate) fn check(&self, path: &str) -> Result<(), ValidationError> {
        crate::name(&self.albedo, &format!("{path}.albedo"))?;
        crate::name(&self.normal_depth, &format!("{path}.normal_depth"))?;
        self.layout.check(&format!("{path}.layout"))
    }
}

/// Why a prop could not be written or read.
#[derive(Debug, thiserror::Error)]
pub enum PropError {
    /// The bytes do not start with [`IDENTIFIER`].
    #[error("not an ashlar prop")]
    Identifier,
    /// A version this crate does not read.
    #[error("prop version {0}; this crate reads version {VERSION}")]
    Version(u32),
    /// A length or offset points past the end of the file.
    #[error("prop is truncated at {0}")]
    Truncated(&'static str),
    /// The manifest is not valid RON for this version.
    #[error("prop manifest: {0}")]
    Manifest(String),
    /// A mesh index in the manifest names no mesh in the table, or a mesh's
    /// arrays disagree with one another.
    #[error("prop mesh table: {0}")]
    Mesh(String),
    /// The prop does not validate.
    #[error("prop: {0}")]
    Invalid(#[from] ValidationError),
}

impl From<ContainerError> for PropError {
    fn from(error: ContainerError) -> Self {
        match error {
            ContainerError::Identifier => Self::Identifier,
            ContainerError::Version(version) => Self::Version(version),
            ContainerError::Truncated(what) => Self::Truncated(what),
            ContainerError::Manifest(message) => Self::Manifest(message),
            ContainerError::Mesh(message) => Self::Mesh(message),
        }
    }
}

impl Prop {
    /// A prop whose bounds are fitted around every level's pieces and every
    /// collider. A prop with nothing in it is bounded by the origin.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        levels: Vec<PropLevel>,
        colliders: Vec<PropCollider>,
    ) -> Self {
        let mut prop = Self {
            id: id.into(),
            levels,
            colliders,
            bounds: [DVec3::ZERO; 2],
            tables: BTreeMap::new(),
            mounts: Vec::new(),
        };
        prop.bounds = prop.fitted_bounds();
        prop
    }

    /// Attach external glTF mounts placed in the prop's frame.
    #[must_use]
    pub fn with_mounts(mut self, mounts: Vec<PlacedGltfMount>) -> Self {
        self.mounts = mounts;
        self
    }

    /// The index of the level that draws meshes at `distance` metres from the
    /// camera: the first whose `until` is past it. A last level without an
    /// `until` draws to any distance.
    ///
    /// An impostor level draws no pieces, so at its distances this answers the
    /// nearest finer level that has some: a caller that composes meshes has
    /// nothing else to draw there. `None` where the prop draws nothing: past
    /// its last level's `until`, at an empty level that is not an impostor,
    /// or for a prop with no levels.
    #[must_use]
    pub fn level_at(&self, distance: f32) -> Option<usize> {
        let drawn = self
            .levels
            .iter()
            .position(|level| level.until.is_none_or(|until| distance < until))?;
        if self.levels[drawn].impostor.is_none() {
            return (!self.levels[drawn].pieces.is_empty()).then_some(drawn);
        }
        (0..drawn)
            .rev()
            .find(|&index| !self.levels[index].pieces.is_empty())
    }

    /// The box around every level's positions and every collider.
    #[must_use]
    pub fn fitted_bounds(&self) -> [DVec3; 2] {
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        let points = self
            .levels
            .iter()
            .flat_map(|level| &level.pieces)
            .flat_map(|piece| piece.mesh.positions.iter().copied())
            .chain(self.colliders.iter().flat_map(PropCollider::bounds));
        for point in points {
            min = min.min(point);
            max = max.max(point);
        }
        if min.cmple(max).all() {
            [min, max]
        } else {
            [DVec3::ZERO; 2]
        }
    }

    /// Triangles per level, every piece counted. An impostor level counts
    /// none: it draws a quad, not the prop.
    #[must_use]
    pub fn triangles(&self) -> Vec<usize> {
        self.levels
            .iter()
            .map(|level| {
                level
                    .pieces
                    .iter()
                    .map(|piece| piece.mesh.triangle_count())
                    .sum()
            })
            .collect()
    }

    /// Everything [`write`](Self::write) and [`read`](Self::read) hold a prop
    /// to, reported by path: a named id; at least one level; distances that
    /// are positive, increase, and end only on the last level; pieces or an
    /// impostor on every level, never both, and an impostor on the last level
    /// only; consistent, finite meshes wearing a named material; colliders of
    /// positive size with hulls of at least four points; finite bounds whose
    /// minimum is not past their maximum.
    ///
    /// # Errors
    ///
    /// The first thing that does not hold.
    pub fn check(&self) -> Result<(), ValidationError> {
        crate::name(&self.id, "id")?;
        for (name, values) in &self.tables {
            crate::name(name, "tables")?;
            require(
                values.iter().all(|value| value.is_finite()),
                &format!("tables[{name}]"),
                "table values must be finite",
            )?;
        }
        require(!self.levels.is_empty(), "levels", "a prop has no levels")?;
        let last = self.levels.len() - 1;
        for (index, level) in self.levels.iter().enumerate() {
            let path = format!("levels[{index}]");
            if let Some(until) = level.until {
                require(
                    until.is_finite() && until > 0.0,
                    &format!("{path}.until"),
                    "must be a positive number of metres",
                )?;
            } else {
                require(
                    index == last,
                    &format!("{path}.until"),
                    "draws to any distance but is not the last level",
                )?;
            }
            if index > 0 && level.until.is_some() {
                require(
                    self.levels[index - 1].until < level.until,
                    &format!("{path}.until"),
                    "does not reach further than the level before",
                )?;
            }
            match &level.impostor {
                Some(impostor) => {
                    require(
                        level.pieces.is_empty(),
                        &format!("{path}.pieces"),
                        "an impostor level draws the impostor instead of pieces",
                    )?;
                    require(
                        index == last,
                        &format!("{path}.impostor"),
                        "only the last level may be an impostor",
                    )?;
                    impostor.check(&format!("{path}.impostor"))?;
                }
                None => require(
                    !level.pieces.is_empty(),
                    &format!("{path}.pieces"),
                    "a level draws pieces or an impostor",
                )?,
            }
            for (at, piece) in level.pieces.iter().enumerate() {
                let piece_path = format!("{path}.pieces[{at}]");
                crate::name(&piece.material, &format!("{piece_path}.material"))?;
                piece.mesh.check(&format!("{piece_path}.mesh"))?;
            }
        }
        for (index, collider) in self.colliders.iter().enumerate() {
            collider.check(&format!("colliders[{index}]"))?;
        }
        let [min, max] = self.bounds;
        require(
            min.is_finite() && max.is_finite() && min.cmple(max).all(),
            "bounds",
            "must be finite, with the minimum not past the maximum",
        )
    }

    /// The file: identifier, version, a RON manifest and a binary mesh table,
    /// the container a building is written in.
    ///
    /// # Errors
    ///
    /// [`PropError::Invalid`] for a prop that does not [`check`](Self::check),
    /// [`PropError::Mesh`] for face provenance the table cannot hold, and
    /// [`PropError::Manifest`] if the manifest will not serialize.
    pub fn write(&self) -> Result<Vec<u8>, PropError> {
        self.check()?;
        let mut table = MeshTable::default();
        let mut levels = Vec::with_capacity(self.levels.len());
        for level in &self.levels {
            let mut pieces = Vec::with_capacity(level.pieces.len());
            for piece in &level.pieces {
                if container::origin_overflows(&piece.mesh) {
                    return Err(PropError::Mesh("a face origin index past 2^30".into()));
                }
                pieces.push(ManifestPiece {
                    material: piece.material.clone(),
                    mesh: table.push_prop(&piece.mesh),
                });
            }
            levels.push(ManifestLevel {
                until: level.until,
                cast_shadows: level.cast_shadows,
                pieces,
                impostor: level.impostor.clone(),
            });
        }
        let manifest = Manifest {
            id: self.id.clone(),
            bounds: self.bounds.map(|corner| corner.to_array()),
            colliders: self.colliders.clone(),
            levels,
            tables: self.tables.clone(),
            mounts: self.mounts.clone(),
        };
        let manifest = container::manifest_text(&manifest)?;
        Ok(container::write(&IDENTIFIER, VERSION, &manifest, &table))
    }

    /// Read a file [`write`](Self::write) produced, and check it.
    ///
    /// # Errors
    ///
    /// Whatever the bytes cannot account for, by kind: the identifier, the
    /// version, a length past the end, a manifest that does not parse, a mesh
    /// index or array that does not fit, a prop that does not check.
    pub fn read(bytes: &[u8]) -> Result<Self, PropError> {
        let sections = container::open(bytes, &IDENTIFIER, VERSION)?;
        let manifest: Manifest = ron::from_str(sections.manifest)
            .map_err(|error| PropError::Manifest(error.to_string()))?;
        let meshes = container::read_table(sections.table, sections.count)?;
        let mut levels = Vec::with_capacity(manifest.levels.len());
        for level in manifest.levels {
            let mut pieces = Vec::with_capacity(level.pieces.len());
            for piece in level.pieces {
                let mesh = meshes
                    .get(piece.mesh as usize)
                    .cloned()
                    .ok_or_else(|| PropError::Mesh(format!("no mesh {}", piece.mesh)))?;
                pieces.push(PropPiece {
                    mesh: container::drawable(mesh)?,
                    material: piece.material,
                });
            }
            levels.push(PropLevel {
                until: level.until,
                cast_shadows: level.cast_shadows,
                pieces,
                impostor: level.impostor,
            });
        }
        let prop = Self {
            id: manifest.id,
            levels,
            colliders: manifest.colliders,
            bounds: manifest.bounds.map(DVec3::from_array),
            tables: manifest.tables,
            mounts: manifest.mounts,
        };
        prop.check()?;
        Ok(prop)
    }
}

// ------------------------------------------------------------------ manifest

#[derive(Serialize, Deserialize)]
struct Manifest {
    id: String,
    bounds: [[f64; 3]; 2],
    colliders: Vec<PropCollider>,
    levels: Vec<ManifestLevel>,
    // Skipped when empty, so a prop without tables writes the manifest it
    // always did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tables: BTreeMap<String, Vec<f32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mounts: Vec<PlacedGltfMount>,
}

#[derive(Serialize, Deserialize)]
struct ManifestLevel {
    until: Option<f32>,
    cast_shadows: bool,
    pieces: Vec<ManifestPiece>,
    impostor: Option<ImpostorRef>,
}

#[derive(Serialize, Deserialize)]
struct ManifestPiece {
    material: String,
    mesh: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(origin: DVec3, cell_size: [f64; 2], cols: u32, heights: Vec<f32>) -> PropCollider {
        let rows = u32::try_from(heights.len()).expect("a small field") / cols;
        PropCollider::HeightField {
            origin,
            cell_size,
            cols,
            rows,
            heights,
        }
    }

    #[test]
    fn a_height_field_answers_its_samples_at_its_samples() {
        let heights: Vec<f32> = (0..9u8).map(f32::from).collect();
        let collider = field(DVec3::new(-1.0, 0.5, -1.0), [1.0, 1.0], 3, heights);
        for j in 0..3u8 {
            for i in 0..3u8 {
                let (x, z) = (f64::from(i) - 1.0, f64::from(j) - 1.0);
                let height = collider
                    .height_at(x, z)
                    .expect("a sample point is in the grid");
                let want = 0.5 + f64::from(j * 3 + i);
                assert!(
                    (height - want).abs() < 1e-12,
                    "sample ({i}, {j}) at ({x}, {z}): {height}, want {want}"
                );
            }
        }
    }

    #[test]
    fn a_height_field_cell_splits_on_the_checkerboard_diagonal() {
        // Three columns, two rows; only column 1 of row 1 is raised.
        let collider = field(
            DVec3::ZERO,
            [1.0, 1.0],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        );
        let height = |x: f64, z: f64| collider.height_at(x, z).expect("inside the grid");
        // Both cells' centres lie on their own diagonal, which reaches the peak.
        assert!((height(0.5, 0.5) - 0.5).abs() < 1e-12);
        assert!((height(1.5, 0.5) - 0.5).abs() < 1e-12);
        // Off the centres the two diagonals disagree. Cell (0, 0) is even, split
        // from (0, 0) to (1, 1); the other split would put (0.75, 0.25) at 0.
        assert!((height(0.75, 0.25) - 0.25).abs() < 1e-12);
        // Cell (1, 0) is odd, split from (2, 0) to (1, 1); the other split would
        // put (1.75, 0.25) at 0 and (1.25, 0.75) at 0.5.
        assert!((height(1.75, 0.25) - 0.25).abs() < 1e-12);
        assert!((height(1.25, 0.75) - 0.75).abs() < 1e-12);
    }

    #[test]
    fn outside_its_grid_a_height_field_has_no_height() {
        let collider = field(DVec3::new(-1.0, 0.5, -1.0), [1.0, 1.0], 3, vec![0.0; 9]);
        let mm = 1e-3;
        assert_eq!(collider.height_at(-1.0 - mm, 0.0), None);
        assert_eq!(collider.height_at(1.0 + mm, 0.0), None);
        assert_eq!(collider.height_at(0.0, -1.0 - mm), None);
        assert_eq!(collider.height_at(0.0, 1.0 + mm), None);
        assert_eq!(collider.height_at(f64::NAN, 0.0), None);
        assert_eq!(collider.height_at(1.0, 1.0), Some(0.5));
        assert_eq!(collider.height_at(1.0, -1.0), Some(0.5));
        assert_eq!(collider.height_at(-1.0, 1.0), Some(0.5));
        assert!(collider.normal_at(1.0 + mm, 0.0).is_none());

        let mut broken = vec![0.0; 9];
        broken[8] = f32::NAN;
        let broken = field(DVec3::ZERO, [1.0, 1.0], 3, broken);
        assert_eq!(
            broken.height_at(1.5, 1.5),
            None,
            "the cell with the NaN corner"
        );
        assert_eq!(broken.height_at(0.5, 0.5), Some(0.0), "a cell without it");

        let solid = PropCollider::Box {
            center: DVec3::ZERO,
            half_extents: DVec3::ONE,
            rotation: DQuat::IDENTITY,
        };
        assert_eq!(solid.height_at(0.0, 0.0), None);
        let mesh = PropCollider::TriMesh {
            positions: vec![DVec3::ZERO, DVec3::X, DVec3::Z],
            indices: vec![[0, 2, 1]],
        };
        assert_eq!(mesh.height_at(0.1, 0.1), None);
        assert!(mesh.normal_at(0.1, 0.1).is_none());
    }

    #[test]
    fn the_normal_of_a_height_field_triangle_points_up() {
        // A ramp rising 30 degrees along +X, on cells of 2 m by 0.5 m so a slope
        // that forgets the cell size is caught.
        let rise = 30f64.to_radians().tan();
        let (cols, rows) = (5u32, 4u32);
        #[expect(clippy::cast_possible_truncation, reason = "a small test ramp")]
        let heights = (0..rows)
            .flat_map(|_| (0..cols).map(move |i| (f64::from(i) * 2.0 * rise) as f32))
            .collect();
        let collider = field(DVec3::new(3.0, -2.0, 1.0), [2.0, 0.5], cols, heights);
        for &(x, z) in &[(3.3, 1.1), (4.9, 1.45), (6.2, 1.7), (9.9, 2.4), (10.5, 2.0)] {
            let normal = collider.normal_at(x, z).expect("on the ramp");
            assert!((normal.length() - 1.0).abs() < 1e-12, "unit at ({x}, {z})");
            assert!(
                (normal.y - 30f64.to_radians().cos()).abs() < 1e-6,
                "y = cos 30 at ({x}, {z}): {normal}"
            );
            assert!(
                normal.x < 0.0,
                "down the slope, toward -X, at ({x}, {z}): {normal}"
            );
            assert!(
                normal.z.abs() < 1e-6,
                "no tilt across the ramp at ({x}, {z}): {normal}"
            );
        }
    }
}
