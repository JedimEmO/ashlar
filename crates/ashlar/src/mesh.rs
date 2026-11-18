use std::collections::BTreeMap;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{Axis, Geometry, Pose, ValidationError, require};

/// Default welding distance. Kernel output is exact to far better than a
/// micrometre, and no building detail is authored below it.
pub const WELD_TOLERANCE: f64 = 1e-6;

/// Which surface of an operand a face came from.
///
/// Non-exhaustive: a new kind of subtraction must not break a consumer that
/// matches on the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum FaceOrigin {
    /// The operand's own surface.
    #[default]
    Body,
    /// A cutter subtracted from the operand; the index is the cutter's position
    /// in the operand's geometry, depth first.
    Cutter(u32),
}

/// Where one triangle came from.
///
/// The operand is an index among the geometries handed to the mesher in one
/// call, not an instance: the mesher is given geometry and nothing else, and
/// the caller holds the table from operand to whatever placed it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceSource {
    /// Index of the geometry this face came from, among those handed to the
    /// mesher in one call. Always 0 out of [`GeometryMesher::mesh`].
    pub operand: u32,
    /// Which surface of that operand.
    pub origin: FaceOrigin,
}

impl FaceSource {
    /// The body of operand 0: what an uncut face of a lone geometry is.
    pub const BODY: Self = Self {
        operand: 0,
        origin: FaceOrigin::Body,
    };

    /// Cutter `index` of operand 0.
    pub const fn cutter(index: u32) -> Self {
        Self {
            operand: 0,
            origin: FaceOrigin::Cutter(index),
        }
    }

    /// Whether the face was exposed by a subtraction.
    pub const fn is_cut(self) -> bool {
        !matches!(self.origin, FaceOrigin::Body)
    }
}

/// One named stream of per-vertex values, one value per position.
///
/// `f32` rather than the `f64` the rest of a mesh is in, because this is data
/// a shader reads and nothing in the domain computes with: a wind pivot, an
/// ambient occlusion term, a branch level. It crosses to the GPU as it is.
///
/// Non-exhaustive: a new width must not break a consumer that matches on it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum VertexData {
    /// One float per vertex.
    F32(Vec<f32>),
    /// Two floats per vertex.
    F32x2(Vec<[f32; 2]>),
    /// Three floats per vertex.
    F32x3(Vec<[f32; 3]>),
    /// Four floats per vertex.
    F32x4(Vec<[f32; 4]>),
    /// One unsigned integer per vertex.
    U32(Vec<u32>),
}

impl VertexData {
    /// Number of values, which a consistent mesh keeps equal to its positions.
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F32x2(values) => values.len(),
            Self::F32x3(values) => values.len(),
            Self::F32x4(values) => values.len(),
            Self::U32(values) => values.len(),
        }
    }

    /// Whether there are no values.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `other` is the same variant, so the two can be appended.
    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Whether every float is a number. Integers always are.
    fn is_finite(&self) -> bool {
        match self {
            Self::F32(values) => values.iter().all(|v| v.is_finite()),
            Self::F32x2(values) => values.iter().flatten().all(|v| v.is_finite()),
            Self::F32x3(values) => values.iter().flatten().all(|v| v.is_finite()),
            Self::F32x4(values) => values.iter().flatten().all(|v| v.is_finite()),
            Self::U32(_) => true,
        }
    }

    /// The values at `order`, in that order: what welding, unwelding and
    /// mesh cooking make of a stream when they renumber the vertices.
    pub(crate) fn gather(&self, order: &[usize]) -> Self {
        fn pick<T: Copy>(values: &[T], order: &[usize]) -> Vec<T> {
            order.iter().map(|&i| values[i]).collect()
        }
        match self {
            Self::F32(values) => Self::F32(pick(values, order)),
            Self::F32x2(values) => Self::F32x2(pick(values, order)),
            Self::F32x3(values) => Self::F32x3(pick(values, order)),
            Self::F32x4(values) => Self::F32x4(pick(values, order)),
            Self::U32(values) => Self::U32(pick(values, order)),
        }
    }

    /// Append `other`'s values, which [`same_kind`](Self::same_kind) has
    /// already said are the same variant.
    fn extend(&mut self, other: &Self) {
        match (self, other) {
            (Self::F32(a), Self::F32(b)) => a.extend_from_slice(b),
            (Self::F32x2(a), Self::F32x2(b)) => a.extend_from_slice(b),
            (Self::F32x3(a), Self::F32x3(b)) => a.extend_from_slice(b),
            (Self::F32x4(a), Self::F32x4(b)) => a.extend_from_slice(b),
            (Self::U32(a), Self::U32(b)) => a.extend_from_slice(b),
            _ => {}
        }
    }

    /// The bits of value `index`, for a weld key: two vertices that differ
    /// here must not be merged, however close.
    fn bits(&self, index: usize, out: &mut Vec<u32>) {
        match self {
            Self::F32(values) => out.push(values[index].to_bits()),
            Self::F32x2(values) => out.extend(values[index].map(f32::to_bits)),
            Self::F32x3(values) => out.extend(values[index].map(f32::to_bits)),
            Self::F32x4(values) => out.extend(values[index].map(f32::to_bits)),
            Self::U32(values) => out.push(values[index]),
        }
    }
}

/// Renderer-independent indexed triangles. Vertices are split at shading seams,
/// UV seams and the boundary of a cut, and shared everywhere else.
///
/// A mesh may also carry per-vertex [`colors`](Self::colors) and named
/// [`attributes`](Self::attributes): what a game's own generator hands over
/// with a prop, for a shader to read. A building never has them, because the
/// kernel has no rule for what a vertex a boolean makes would carry, so every
/// mesher output leaves both empty and a building file refuses them (ADR 0007).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriangleMesh {
    /// Part-local vertex positions in metres.
    pub positions: Vec<DVec3>,
    /// Unit shading normals, one per position.
    pub normals: Vec<DVec3>,
    /// Texture coordinates in metres, one per position.
    pub uvs: Vec<[f64; 2]>,
    /// Three vertex indices per outward-wound triangle.
    pub indices: Vec<u32>,
    /// Where each triangle came from, one per triangle.
    ///
    /// Per triangle rather than per vertex, because that is what it is a fact
    /// about. A renderer that wants the cut flag per vertex — `ashlar-bevy`
    /// uploads it as a vertex attribute so a material can darken its own cut
    /// faces — gets one unambiguous flag per vertex out of
    /// [`weld`](Self::weld), which treats the edge of a cut as a seam.
    pub sources: Vec<FaceSource>,
    /// Linear RGBA, one per position, or `None` for a mesh without colours.
    /// `ashlar-bevy` uploads them as the vertex colour, which Bevy's standard
    /// material multiplies into its base colour.
    pub colors: Option<Vec<[f32; 4]>>,
    /// Named per-vertex streams, one value per position each. The name is what
    /// a renderer keys the attribute by, so a game's shader and its generator
    /// agree on a word rather than on a number.
    pub attributes: BTreeMap<String, VertexData>,
}

// Quantization is a bucket index, and the tolerance keeps the value in range.
#[allow(clippy::cast_possible_truncation)]
fn quantize(value: f64, tolerance: f64) -> i64 {
    (value / tolerance).round() as i64
}

/// Vertices are equal only when position, normal, UV and cut provenance all
/// agree, so a crease, a UV seam or the edge of a cut still splits them.
///
/// The cut flag is in the key because it is per *triangle* and every renderer
/// that reads it reads it per vertex: `ashlar-bevy` uploads it as a vertex
/// attribute, and a vertex shared between a cut face and an uncut one would
/// have to be both. Splitting is the rule rather than taking the maximum,
/// because an interpolated maximum is a gradient across the uncut face — a
/// material asking "am I on a cut face" would get "a third of one" halfway
/// along a triangle — where a split gives every fragment of a face the flag
/// its own face has. It costs the vertices along the boundary of a cut and
/// nothing anywhere else.
///
/// The key holds the flag and not the whole source: a renderer reads the flag
/// per vertex, and nothing reads an operand per vertex, so splitting on the
/// operand would cost vertices and buy nothing.
///
/// The last entry is the vertex's colour and attributes as exact bits, empty
/// for a mesh without them: a pivot or a colour is not a length to round, and
/// two vertices whose data differs at all are two vertices.
type WeldKey = ([i64; 3], [i64; 3], [i64; 2], bool, Vec<u32>);

impl TriangleMesh {
    /// Number of triangles, which is also the length of `sources`.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Whether the triangle at `face` was exposed by a subtraction. False when
    /// `face` is out of range.
    pub fn is_cut(&self, face: usize) -> bool {
        self.sources.get(face).is_some_and(|source| source.is_cut())
    }

    /// One flag per triangle, in order: whether the triangle was exposed by a
    /// subtraction.
    pub fn cut_faces(&self) -> impl Iterator<Item = bool> + '_ {
        self.sources.iter().map(|source| source.is_cut())
    }

    /// The three positions of each triangle, in winding order.
    pub fn triangles(&self) -> impl Iterator<Item = [DVec3; 3]> + '_ {
        self.corners().map(|c| c.map(|i| self.positions[i]))
    }

    /// The three vertex indices of each triangle, for reading normals or UVs
    /// alongside positions.
    pub fn corners(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| i as usize))
    }

    /// Whether the buffers agree with each other: three indices per triangle,
    /// one source per triangle, one normal, UV, colour (if any) and value of
    /// each attribute per position, and no index past the end.
    pub fn is_consistent(&self) -> bool {
        let vertices = self.positions.len();
        self.indices.len().is_multiple_of(3)
            && self.sources.len() == self.triangle_count()
            && self.normals.len() == vertices
            && self.uvs.len() == vertices
            && self
                .colors
                .as_ref()
                .is_none_or(|colors| colors.len() == vertices)
            && self.attributes.values().all(|data| data.len() == vertices)
            && self.indices.iter().all(|i| (*i as usize) < vertices)
    }

    /// Whether the mesh carries colours or any named attribute.
    pub fn has_vertex_data(&self) -> bool {
        self.colors.is_some() || !self.attributes.is_empty()
    }

    /// Check everything [`is_consistent`](Self::is_consistent) does, plus that
    /// every number is finite and every attribute is named, reporting the
    /// first failure at `path` the way a recipe reports its own.
    ///
    /// # Errors
    ///
    /// The first stream whose length disagrees with the positions, the first
    /// non-finite value, a blank attribute name, or an index past the end.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        let vertices = self.positions.len();
        let same = |len: usize, field: &str| {
            require(
                len == vertices,
                &format!("{path}.{field}"),
                &format!("{len} values for {vertices} positions"),
            )
        };
        same(self.normals.len(), "normals")?;
        same(self.uvs.len(), "uvs")?;
        require(
            self.indices.len().is_multiple_of(3),
            &format!("{path}.indices"),
            "indices are not whole triangles",
        )?;
        require(
            self.indices.iter().all(|i| (*i as usize) < vertices),
            &format!("{path}.indices"),
            "an index past the last position",
        )?;
        require(
            self.sources.len() == self.triangle_count(),
            &format!("{path}.sources"),
            "one face source per triangle",
        )?;
        require(
            self.positions
                .iter()
                .chain(&self.normals)
                .all(|v| v.is_finite())
                && self.uvs.iter().flatten().all(|v| v.is_finite()),
            path,
            "a non-finite position, normal or UV",
        )?;
        if let Some(colors) = &self.colors {
            same(colors.len(), "colors")?;
            require(
                colors.iter().flatten().all(|v| v.is_finite()),
                &format!("{path}.colors"),
                "a non-finite colour",
            )?;
        }
        for (name, data) in &self.attributes {
            let at = format!("{path}.attributes[{name}]");
            crate::name(name, &at)?;
            require(
                data.len() == vertices,
                &at,
                &format!("{} values for {vertices} positions", data.len()),
            )?;
            require(data.is_finite(), &at, "a non-finite value")?;
        }
        Ok(())
    }

    /// Append `other`'s triangles, renumbered past this mesh's vertices.
    ///
    /// Vertex data must line up: both meshes have colours or neither does, and
    /// both carry the same attribute names at the same widths. An empty mesh
    /// takes `other`'s layout, so a mesh is built up from nothing by appending
    /// pieces to [`TriangleMesh::default`]. A mismatch is refused rather than
    /// padded, because no value is neutral for every attribute a shader reads.
    ///
    /// # Errors
    ///
    /// The colours or the first attribute that do not line up, naming it;
    /// nothing is appended.
    pub fn append(&mut self, other: &Self) -> Result<(), ValidationError> {
        if self.positions.is_empty() && self.indices.is_empty() {
            let base = Self {
                colors: other.colors.as_ref().map(|_| Vec::new()),
                attributes: other
                    .attributes
                    .iter()
                    .map(|(name, data)| (name.clone(), data.gather(&[])))
                    .collect(),
                ..Self::default()
            };
            *self = base;
        }
        require(
            self.colors.is_some() == other.colors.is_some(),
            "colors",
            "one mesh has vertex colours and the other does not",
        )?;
        for (name, data) in &self.attributes {
            require(
                other
                    .attributes
                    .get(name)
                    .is_some_and(|theirs| theirs.same_kind(data)),
                &format!("attributes[{name}]"),
                "the other mesh has no attribute of this name and width",
            )?;
        }
        if let Some(name) = other
            .attributes
            .keys()
            .find(|name| !self.attributes.contains_key(*name))
        {
            return Err(ValidationError {
                path: format!("attributes[{name}]"),
                reason: "this mesh has no attribute of this name".into(),
            });
        }
        let base = u32::try_from(self.positions.len()).expect("vertex count within a 32-bit index");
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.indices.extend(other.indices.iter().map(|i| {
            i.checked_add(base)
                .expect("vertex count within a 32-bit index")
        }));
        self.sources.extend_from_slice(&other.sources);
        if let (Some(ours), Some(theirs)) = (&mut self.colors, &other.colors) {
            ours.extend_from_slice(theirs);
        }
        for (name, data) in &mut self.attributes {
            if let Some(theirs) = other.attributes.get(name) {
                data.extend(theirs);
            }
        }
        Ok(())
    }

    /// Renumber every vertex stream to `order`: the new vertex `i` is the old
    /// vertex `order[i]`. Positions, normals, UVs, colours and attributes move
    /// together, which is what keeps vertex data consistent through welding.
    fn gather_vertices(&mut self, order: &[usize]) {
        self.positions = order.iter().map(|&i| self.positions[i]).collect();
        self.normals = order.iter().map(|&i| self.normals[i]).collect();
        self.uvs = order.iter().map(|&i| self.uvs[i]).collect();
        if let Some(colors) = &mut self.colors {
            *colors = order.iter().map(|&i| colors[i]).collect();
        }
        for data in self.attributes.values_mut() {
            *data = data.gather(order);
        }
    }

    /// Append one triangle's own three vertices, sharing nothing. Call
    /// [`weld`](Self::weld) afterwards to share what is identical.
    ///
    /// Vertex data is not extended: a mesh with colours or attributes pushes
    /// its three values onto each itself, or [`is_consistent`](Self::is_consistent)
    /// says it did not. [`append`](Self::append) is the call that carries them.
    pub fn push_triangle(
        &mut self,
        positions: [DVec3; 3],
        normals: [DVec3; 3],
        uvs: [[f64; 2]; 3],
        source: FaceSource,
    ) {
        for corner in 0..3 {
            // A fresh vertex per corner, so the index always fits if the mesh does.
            self.indices.push(
                u32::try_from(self.positions.len()).expect("vertex count within a 32-bit index"),
            );
            self.positions.push(positions[corner]);
            self.normals.push(normals[corner]);
            self.uvs.push(uvs[corner]);
        }
        self.sources.push(source);
    }

    /// Give every triangle its own three vertices again. Projections and other
    /// per-face work need a vertex that belongs to one triangle only. Colours
    /// and attributes are copied to every corner that shared them.
    pub fn unweld(&mut self) {
        let order: Vec<usize> = self.indices.iter().map(|&i| i as usize).collect();
        self.gather_vertices(&order);
        self.indices = (0..order.len())
            .map(|i| u32::try_from(i).expect("vertex count within a 32-bit index"))
            .collect();
    }

    /// Share vertices that agree on position, normal, UV and cut provenance
    /// within `tolerance` metres. Welding is an optimization, not a repair: two
    /// vertices that fall either side of a bucket edge stay separate, which
    /// costs a vertex and nothing else. A non-positive tolerance leaves the mesh
    /// alone.
    ///
    /// A triangle whose corners all land in one bucket, or two of them in one
    /// and the third in another, collapses to a line and is dropped, along with
    /// its `sources` entry. Such a triangle has no area, so the surface is
    /// unchanged, which is the promise welding always made. Kernel output after
    /// a boolean near a coincident plane is exactly these slivers: edges below
    /// the tolerance are common where a cut runs almost along a face, and a
    /// triangle left with two equal indices has no frame for a later
    /// projection. A vertex the dropped triangle alone referenced stays in the
    /// buffers; it is harmless, and compacting it would cost more than it saves.
    ///
    /// Cut provenance is part of the key, so the boundary between a cut face
    /// and the face it was cut into is a seam, exactly as a crease is. That is
    /// what lets a renderer carry the per-triangle flag as per-vertex data
    /// without having to decide what a vertex on both sides of it means.
    ///
    /// Colours and attributes are part of it too, compared exactly: two
    /// corners with different wind pivots stay two vertices however close
    /// they stand, and one vertex keeps the data it had.
    ///
    /// ```
    /// use ashlar::{FaceSource, TriangleMesh, WELD_TOLERANCE, glam::DVec3};
    ///
    /// // Two triangles of one quad, pushed as unshared corners.
    /// let corners = [
    ///     DVec3::new(0.0, 0.0, 0.0),
    ///     DVec3::new(2.0, 0.0, 0.0),
    ///     DVec3::new(2.0, 3.0, 0.0),
    ///     DVec3::new(0.0, 3.0, 0.0),
    /// ];
    /// let mut mesh = TriangleMesh::default();
    /// for face in [[0, 1, 2], [0, 2, 3]] {
    ///     let points = face.map(|i| corners[i]);
    ///     mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), FaceSource::BODY);
    /// }
    /// assert_eq!(mesh.positions.len(), 6);
    ///
    /// mesh.weld(WELD_TOLERANCE);
    /// assert_eq!(mesh.positions.len(), 4, "the shared diagonal is one pair now");
    /// assert_eq!(mesh.triangle_count(), 2, "welding never changes the surface");
    /// assert!(mesh.is_consistent());
    /// ```
    pub fn weld(&mut self, tolerance: f64) {
        if tolerance <= 0.0 || !tolerance.is_finite() {
            return;
        }
        // Normals are unit vectors, so their bucket is an angle, not a length.
        let angular = 1e-4;
        let mut seen: std::collections::HashMap<WeldKey, u32> = std::collections::HashMap::new();
        // The old vertex each new one was first seen as; every stream is
        // gathered through it at the end.
        let mut order: Vec<usize> = Vec::new();
        let mut indices = Vec::with_capacity(self.indices.len());
        let mut sources = Vec::with_capacity(self.sources.len());
        for (face, triangle) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            // One flag to a triangle. A mesh whose flags are short of its faces
            // is inconsistent already, and reading `false` there welds it the
            // way this function always did rather than turning a caller's bug
            // into a panic.
            let cut = self.is_cut(face);
            let mut welded = [0u32; 3];
            for (corner, &old) in triangle.iter().enumerate() {
                let old = old as usize;
                let mut data = Vec::new();
                if let Some(colors) = &self.colors {
                    data.extend(colors[old].map(f32::to_bits));
                }
                for values in self.attributes.values() {
                    values.bits(old, &mut data);
                }
                let key = (
                    self.positions[old]
                        .to_array()
                        .map(|v| quantize(v, tolerance)),
                    self.normals[old].to_array().map(|v| quantize(v, angular)),
                    self.uvs[old].map(|v| quantize(v, tolerance)),
                    cut,
                    data,
                );
                welded[corner] = *seen.entry(key).or_insert_with(|| {
                    order.push(old);
                    u32::try_from(order.len() - 1).expect("vertex count within a 32-bit index")
                });
            }
            if welded[0] == welded[1] || welded[1] == welded[2] || welded[0] == welded[2] {
                continue;
            }
            indices.extend_from_slice(&welded);
            if let Some(source) = self.sources.get(face) {
                sources.push(*source);
            }
        }
        self.indices = indices;
        self.sources = sources;
        self.gather_vertices(&order);
    }
}

/// How an element's surface is mapped into texture space. One UV unit is one
/// metre in every mode; the material's own tile size turns metres into repeats.
///
/// Non-exhaustive: a projection is a rendering detail, and a new one must not
/// break a consumer that matches on the mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum UvMode {
    /// Per-face frame from the face's own normal, with the face's own origin.
    /// Lengths are preserved on any slope, and every face starts at zero, so
    /// two coplanar faces of different elements do not share a repeat phase.
    #[default]
    Planar,
    /// World-axis mapping: the two axes the face is least perpendicular to,
    /// read straight off the part frame. Coplanar faces of separate elements
    /// therefore share one grid and their repeats line up. Faces at an angle to
    /// their dominant axis are foreshortened, as in any triplanar mapping, and
    /// a face read from the far side is mirrored.
    Box,
    /// Angle times radius along U and height along V, around one axis of the
    /// part frame. A cylinder gets metre-true repeats and exactly one seam,
    /// where the angle wraps. Faces perpendicular to the axis, such as caps,
    /// fall back to the box mapping of the plane they lie in.
    Cylindrical {
        /// Axis of revolution in part space.
        axis: Axis,
    },
    /// Right-handed world-axis mapping without back-face horizontal mirroring:
    /// `+Z -> (+X, +Y)`, `-Z -> (-X, +Y)`, `+X -> (-Z, +Y)`, `-X -> (+Z, +Y)`,
    /// `+Y -> (+X, -Z)`, `-Y -> (+X, +Z)`. Directional brick courses, wood
    /// grain, and signage stay right-handed on every face.
    Triplanar,
    /// Preserve generator-authored intrinsic UVs (such as `[arc_length,
    /// profile_perimeter]` on [`Shape::Sweep`](crate::Shape::Sweep) or organic
    /// generators) instead of overwriting them with a world projection. The
    /// exception to one unit per metre: a sweep's or loft's V is its profile
    /// perimeter normalised to `[0, 1]`, so a trim band can take it.
    Intrinsic,
    /// Map intrinsic `[s, t]` (or planar fallback) coordinates into a
    /// horizontal trim-sheet band `[s * u_scale, v_min + t * (v_max - v_min)]`.
    TrimBand {
        /// Lower V boundary of the trim band in `[0, 1]`.
        v_min: f64,
        /// Upper V boundary of the trim band in `[0, 1]` (`v_max > v_min`).
        v_max: f64,
        /// Horizontal scale factor multiplying arc length `s` into U repeats.
        u_scale: f64,
    },
    /// Courses laid level on any slope: U along the face's level line, to the right as the face
    /// is seen from outside, and V up its fall line, both in metres. V is height over the sine of
    /// the pitch, so two faces of one pitch put one course at one height and their courses meet
    /// at a hip. Right-handed on every face, like `Triplanar`, which it matches on vertical
    /// faces. A face within 2 degrees of horizontal falls back to `Triplanar`.
    ///
    /// Its U runs the other way from a slope mapped `Planar` with no rotation, which mirrors a
    /// pantile's roll; both handednesses exist on real roofs, and right-handed is the rule
    /// everywhere else here. In a merged group it is read in the building frame, so V is height
    /// above the building's origin there and above the part's origin standalone.
    Slope,
}

fn default_uv_scale() -> [f64; 2] {
    [1.0, 1.0]
}

fn is_unit_uv_scale(scale: &[f64; 2]) -> bool {
    (scale[0] - 1.0).abs() < f64::EPSILON && (scale[1] - 1.0).abs() < f64::EPSILON
}

fn is_zero_uv_offset(offset: &[f64; 2]) -> bool {
    offset[0].abs() < f64::EPSILON && offset[1].abs() < f64::EPSILON
}

#[cfg_attr(
    target_pointer_width = "64",
    expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip predicate")
)]
fn is_zero_uv_rot(rot: &f64) -> bool {
    rot.abs() < f64::EPSILON
}

/// Per-element 2D texture transform (`scale`, `rotation_degrees`, `offset`)
/// applied after [`UvMode`] projection so wood grain, masonry courses, brushed
/// metal streaks, and banner motifs can be oriented and phased per element
/// without duplicating material definitions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvTransform {
    /// Non-zero `[u_scale, v_scale]` multiplier (`[1.0, 1.0]` by default).
    #[serde(default = "default_uv_scale", skip_serializing_if = "is_unit_uv_scale")]
    pub scale: [f64; 2],
    /// `[u_offset, v_offset]` translation applied after scale & rotation.
    #[serde(default, skip_serializing_if = "is_zero_uv_offset")]
    pub offset: [f64; 2],
    /// Counter-clockwise UV rotation in degrees (`0.0` by default).
    #[serde(default, skip_serializing_if = "is_zero_uv_rot")]
    pub rotation_degrees: f64,
}

impl Default for UvTransform {
    fn default() -> Self {
        Self {
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            rotation_degrees: 0.0,
        }
    }
}

impl UvTransform {
    /// Identity UV transform.
    pub const IDENTITY: Self = Self {
        scale: [1.0, 1.0],
        offset: [0.0, 0.0],
        rotation_degrees: 0.0,
    };

    /// Whether this transform leaves every UV unchanged.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        is_unit_uv_scale(&self.scale)
            && is_zero_uv_offset(&self.offset)
            && is_zero_uv_rot(&self.rotation_degrees)
    }

    /// Set `[u_scale, v_scale]`.
    #[must_use]
    pub fn scaled(mut self, scale: [f64; 2]) -> Self {
        self.scale = scale;
        self
    }

    /// Set `[u_offset, v_offset]`.
    #[must_use]
    pub fn shifted(mut self, offset: [f64; 2]) -> Self {
        self.offset = offset;
        self
    }

    /// Set counter-clockwise UV rotation in degrees.
    #[must_use]
    pub fn rotated(mut self, rotation_degrees: f64) -> Self {
        self.rotation_degrees = rotation_degrees;
        self
    }

    /// Apply scale -> rotation -> offset to `[u, v]`.
    #[must_use]
    pub fn apply(&self, [u, v]: [f64; 2]) -> [f64; 2] {
        let su = u * self.scale[0];
        let sv = v * self.scale[1];
        let (ru, rv) = if self.rotation_degrees.abs() > 1e-12 {
            let (s, c) = self.rotation_degrees.to_radians().sin_cos();
            (su * c - sv * s, su * s + sv * c)
        } else {
            (su, sv)
        };
        [ru + self.offset[0], rv + self.offset[1]]
    }

    /// Validate that scale is finite and non-zero, and offset/rotation are finite.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] naming `path` if any component is non-finite
    /// or `scale` has a zero axis.
    pub fn validate(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.scale.iter().all(|v| v.is_finite() && v.abs() > 1e-9),
            &format!("{path}.scale"),
            "uv_transform scale must be finite and non-zero",
        )?;
        require(
            self.offset.iter().all(|v| v.is_finite()),
            &format!("{path}.offset"),
            "uv_transform offset must be finite",
        )?;
        require(
            self.rotation_degrees.is_finite(),
            &format!("{path}.rotation_degrees"),
            "uv_transform rotation_degrees must be finite",
        )
    }
}

/// A backend failure associated with a geometry expression or part element.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{path}: {reason}")]
pub struct MeshError {
    /// Authored location responsible for the failure.
    pub path: String,
    /// Backend diagnostic, including unsupported input and resource limits.
    pub reason: String,
}

/// One opening, as the rectangle a cutter makes through the solid it cuts, in
/// the frame of the geometry that was handed in.
///
/// An arched or round opening publishes its bounding rectangle in v1. The
/// rectangle lies at the middle of the solid's thickness, so it is the surface
/// a camera crosses when it walks through.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalShape {
    /// The id the cutter was marked with.
    pub id: String,
    /// The rectangle's corners, in order around it. It lies at the middle of
    /// the solid's thickness, so it is the surface a camera crosses.
    pub corners: [DVec3; 4],
    /// Unit normal of the rectangle: the axis the cutter pierces along. Its
    /// sign carries no meaning; a portal has two sides and no front.
    pub normal: DVec3,
}

/// One geometry and where it stands in the frame the group is meshed in.
#[derive(Clone, Copy, Debug)]
pub struct PlacedGeometry<'a> {
    /// The solid, in its own frame.
    pub geometry: &'a Geometry,
    /// Applied after the geometry's own pose.
    pub pose: Pose,
}

/// What a backend answers for a group. Non-exhaustive so that what a group
/// publishes beside its surface can grow without breaking a backend.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct GroupMesh {
    /// The union's surface, in the group's frame.
    pub mesh: TriangleMesh,
}

impl GroupMesh {
    /// Build a group answer from its surface. Needed because the struct is
    /// non-exhaustive, so a backend cannot build one with a literal.
    pub fn new(mesh: TriangleMesh) -> Self {
        Self { mesh }
    }
}

/// Solid evaluation boundary. Implementations validate editable geometry before use.
///
/// What a mesher answers carries no vertex colours or attributes: a boolean
/// makes vertices no input had, and there is no rule for what data they would
/// carry. Buildings never have them for that reason; a prop's meshes come from
/// a game's own generator, not from here.
pub trait GeometryMesher: Send + Sync {
    /// Evaluate an expression in its parent's frame. Empty solids return empty meshes.
    fn mesh(&self, geometry: &Geometry) -> Result<TriangleMesh, MeshError>;

    /// Union placed solids into one surface.
    ///
    /// Every face names its source: `operand` is the index into `solids`, and
    /// `origin` is that operand's body or cutter exactly as [`mesh`](Self::mesh)
    /// would report it.
    ///
    /// Solids that touch face-to-face union with no internal wall; solids that
    /// miss by any distance stay separate components and that is not an error.
    ///
    /// The default refuses, so a backend that cannot union placed geometry
    /// keeps it and says so.
    fn mesh_group(&self, _solids: &[PlacedGeometry<'_>]) -> Result<GroupMesh, MeshError> {
        Err(MeshError {
            path: "group".into(),
            reason: "this backend cannot union placed geometry".into(),
        })
    }

    /// The portals of one geometry: one per cutter marked
    /// [`Geometry::portal`], in cutter order.
    ///
    /// The default is empty for geometry that marks no portal, and refuses
    /// marked geometry because a backend that cannot derive a rectangle must
    /// not answer an empty list that reads as "this geometry has no openings".
    fn portals(&self, geometry: &Geometry) -> Result<Vec<PortalShape>, MeshError> {
        if geometry
            .cutters()
            .iter()
            .any(|cutter| cutter.portal.is_some())
        {
            Err(MeshError {
                path: "geometry".into(),
                reason: "this backend cannot derive portals".into(),
            })
        } else {
            Ok(Vec::new())
        }
    }
}

/// Project a face onto an orthonormal surface frame: one UV unit is one metre.
/// Coplanar triangles share the same frame and origin. Seams remain where the
/// dominant axis changes; this is planar mapping, not a curved-surface unwrap.
/// Returns `None` for non-finite or degenerate triangles.
pub fn planar_uvs(points: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
    if points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .try_normalize()?;
    let (axis_u, axis_v) = match normal.abs().max_position() {
        0 => (DVec3::Z, DVec3::Y),
        1 => (DVec3::X, DVec3::Z),
        _ => (DVec3::X, DVec3::Y),
    };
    let u = (axis_u - normal * axis_u.dot(normal)).try_normalize()?;
    let v = (axis_v - normal * axis_v.dot(normal) - u * axis_v.dot(u)).try_normalize()?;
    Some(points.map(|p| [p.dot(u), p.dot(v)]))
}

/// Read one triangle in the two axes perpendicular to `axis`, in part space.
/// The shared origin is what makes coplanar faces of separate elements tile
/// together.
fn axis_plane_uvs(points: [DVec3; 3], axis: Axis) -> [[f64; 2]; 3] {
    // The same axis pair [`planar_uvs`] picks, so switching an element to box
    // mapping moves the origin without also turning the texture.
    let (u, v) = match axis {
        Axis::X => (Axis::Z, Axis::Y),
        Axis::Y => (Axis::X, Axis::Z),
        Axis::Z => (Axis::X, Axis::Y),
    };
    points.map(|p| [p[u.index()], p[v.index()]])
}

/// Project a face onto world axes rather than its own frame; see [`UvMode::Box`].
/// Returns `None` for non-finite or degenerate triangles.
pub fn box_uvs(points: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
    Some(axis_plane_uvs(points, dominant_axis(points)?))
}

/// Right-handed world-axis projection without back-face mirroring; see
/// [`UvMode::Triplanar`].
pub fn triplanar_uvs(points: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
    let normal = face_normal(points)?;
    let axis = normal.abs().max_position();
    Some(match axis {
        0 if normal.x >= 0.0 => points.map(|p| [-p.z, p.y]),
        0 => points.map(|p| [p.z, p.y]),
        1 if normal.y >= 0.0 => points.map(|p| [p.x, -p.z]),
        1 => points.map(|p| [p.x, p.z]),
        _ if normal.z >= 0.0 => points.map(|p| [p.x, p.y]),
        _ => points.map(|p| [-p.x, p.y]),
    })
}

/// Lay courses level on a sloped face; see [`UvMode::Slope`]. Returns `None` for
/// non-finite or degenerate triangles.
pub fn slope_uvs(points: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
    /// `cos(2°)`: a face whose normal is closer to vertical than this is a flat.
    const FLAT: f64 = 0.999_390_827_019_095_7;
    let normal = face_normal(points)?;
    if normal.y.abs() > FLAT {
        return triplanar_uvs(points);
    }
    // `Y × n`: level, and to the right of the fall line seen from outside.
    let across = DVec3::new(normal.z, 0.0, -normal.x).try_normalize()?;
    let up = (DVec3::Y - normal * normal.y).try_normalize()?;
    Some(points.map(|p| [p.dot(across), p.y / up.y]))
}

/// Wrap a face around an axis; see [`UvMode::Cylindrical`]. Returns `None` for
/// non-finite or degenerate triangles.
pub fn cylindrical_uvs(points: [DVec3; 3], axis: Axis) -> Option<[[f64; 2]; 3]> {
    let normal = face_normal(points)?;
    if normal.dot(axis.unit()).abs() > 0.7 {
        return Some(axis_plane_uvs(points, axis));
    }
    let (u, v) = axis.tangents();
    let angle = |p: DVec3| p[v.index()].atan2(p[u.index()]);
    let radius = |p: DVec3| DVec3::new(p[u.index()], p[v.index()], 0.0).length();
    let radii = points.map(radius);
    let max_idx = if radii[1] > radii[0] && radii[1] >= radii[2] {
        1
    } else if radii[2] > radii[0] && radii[2] > radii[1] {
        2
    } else {
        0
    };
    // Reference angle comes from the corner farthest off the axis so an apex
    // vertex at `radius == 0` (whose `atan2(0, 0)` is zero regardless of which
    // side of the cone it sits on) never tears a seam across the triangle.
    let first = angle(points[max_idx]);
    let mean = radii.iter().sum::<f64>() / 3.0;
    let mut unwrapped = [0.0_f64; 3];
    let mut off_axis_sum = 0.0_f64;
    let mut off_axis_count = 0_u32;
    for i in 0..3 {
        if radii[i] > 1e-9 {
            let mut turn = angle(points[i]) - first;
            turn -= std::f64::consts::TAU * (turn / std::f64::consts::TAU).round();
            unwrapped[i] = first + turn;
            off_axis_sum += unwrapped[i];
            off_axis_count += 1;
        }
    }
    let apex_angle = if off_axis_count > 0 {
        off_axis_sum / f64::from(off_axis_count)
    } else {
        first
    };
    let uvs = std::array::from_fn(|i| {
        let ang = if radii[i] > 1e-9 {
            unwrapped[i]
        } else {
            apex_angle
        };
        [ang * mean, points[i][axis.index()]]
    });
    uvs.iter()
        .flatten()
        .all(|value| value.is_finite())
        .then_some(uvs)
}

fn face_normal(points: [DVec3; 3]) -> Option<DVec3> {
    if points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    (points[1] - points[0])
        .cross(points[2] - points[0])
        .try_normalize()
}

fn dominant_axis(points: [DVec3; 3]) -> Option<Axis> {
    Some(match face_normal(points)?.abs().max_position() {
        0 => Axis::X,
        1 => Axis::Y,
        _ => Axis::Z,
    })
}

/// Project one triangle under the given mode.
pub fn project_uvs(points: [DVec3; 3], mode: UvMode) -> Option<[[f64; 2]; 3]> {
    match mode {
        UvMode::Planar | UvMode::Intrinsic => planar_uvs(points),
        UvMode::Box => box_uvs(points),
        UvMode::Triplanar => triplanar_uvs(points),
        UvMode::Slope => slope_uvs(points),
        UvMode::Cylindrical { axis } => cylindrical_uvs(points, axis),
        UvMode::TrimBand {
            v_min,
            v_max,
            u_scale,
        } => crate::loft::map_trim_band(planar_uvs(points)?, v_min, v_max, u_scale),
    }
}

impl TriangleMesh {
    /// Replace every UV using `mode`, after the solid has been evaluated. A
    /// projection is per face, so the mesh is unwelded first and is left that
    /// way: weld it again once the UVs are final.
    /// Returns false, leaving the mesh in an unspecified but consistent state,
    /// if a triangle is degenerate.
    pub fn project_uvs(&mut self, mode: UvMode) -> bool {
        match mode {
            UvMode::Intrinsic => {
                self.uvs.len() == self.positions.len()
                    && self.uvs.iter().flatten().all(|v| v.is_finite())
            }
            UvMode::TrimBand {
                v_min,
                v_max,
                u_scale,
            } => {
                if self.uvs.len() != self.positions.len() {
                    return false;
                }
                // The band is fitted per triangle, so a vertex shared by two
                // triangles may map differently in each.
                self.unweld();
                let mut mapped = Vec::with_capacity(self.uvs.len());
                for uvs in self.uvs.as_chunks::<3>().0 {
                    let Some(next) = crate::loft::map_trim_band(*uvs, v_min, v_max, u_scale) else {
                        return false;
                    };
                    mapped.extend_from_slice(&next);
                }
                self.uvs = mapped;
                true
            }
            _ => {
                self.unweld();
                let mut uvs = Vec::with_capacity(self.positions.len());
                for triangle in self.positions.as_chunks::<3>().0 {
                    let Some(projected) = project_uvs(*triangle, mode) else {
                        return false;
                    };
                    uvs.extend_from_slice(&projected);
                }
                self.uvs = uvs;
                true
            }
        }
    }

    /// Apply a [`UvTransform`] in-place to every vertex UV when non-identity.
    pub fn transform_uvs(&mut self, transform: UvTransform) {
        if transform.is_identity() {
            return;
        }
        for uv in &mut self.uvs {
            *uv = transform.apply(*uv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planar_uvs_share_coordinates_across_a_sloped_quad_diagonal() {
        let a = DVec3::new(1.0, 2.0, 3.0);
        let b = a + DVec3::new(4.0, 1.0, 0.0);
        let c = a + DVec3::new(0.0, 2.0, 5.0);
        let d = b + c - a;
        let first = planar_uvs([a, b, c]).expect("first valid triangle");
        let second = planar_uvs([b, d, c]).expect("second valid triangle");
        for (left, right) in [(first[1], second[0]), (first[2], second[2])] {
            assert!(glam::DVec2::from_array(left).distance(glam::DVec2::from_array(right)) < 1e-12);
        }
        assert!(planar_uvs([a; 3]).is_none());
        assert!(planar_uvs([DVec3::NAN, b, c]).is_none());
    }

    /// Two triangles of one quad, the second of them cut. They share the
    /// diagonal geometrically and must not share a vertex, because the flag a
    /// renderer reads off that vertex would have to be both values at once.
    #[test]
    fn welding_keeps_a_cut_face_off_the_vertices_of_the_face_beside_it() {
        let corners = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 3.0, 0.0),
            DVec3::new(0.0, 3.0, 0.0),
        ];
        let build = |second_is_cut: bool| {
            let mut mesh = TriangleMesh::default();
            for (face, cut) in [([0, 1, 2], false), ([0, 2, 3], second_is_cut)] {
                let points = face.map(|i| corners[i]);
                let source = if cut {
                    FaceSource::cutter(0)
                } else {
                    FaceSource::BODY
                };
                mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), source);
            }
            mesh.weld(WELD_TOLERANCE);
            mesh
        };

        let uncut = build(false);
        assert_eq!(uncut.positions.len(), 4, "the shared diagonal is one pair");

        let mixed = build(true);
        assert_eq!(
            mixed.positions.len(),
            6,
            "the diagonal is a seam once the faces either side of it differ"
        );
        assert_eq!(
            mixed.triangle_count(),
            2,
            "welding never changes the surface"
        );
        assert!(mixed.is_consistent());
        // Every vertex belongs to faces of one kind, which is the property the
        // vertex attribute rests on.
        for (face, corners) in mixed.corners().enumerate() {
            for corner in corners {
                let kinds: Vec<bool> = mixed
                    .corners()
                    .enumerate()
                    .filter(|(_, other)| other.contains(&corner))
                    .map(|(other, _)| mixed.is_cut(other))
                    .collect();
                assert!(
                    kinds.iter().all(|kind| *kind == mixed.is_cut(face)),
                    "vertex {corner} is shared between a cut face and an uncut one"
                );
            }
        }
    }

    #[test]
    fn a_source_is_cut_unless_it_is_the_body() {
        assert!(!FaceSource::BODY.is_cut());
        let cutter = FaceSource::cutter(3);
        assert!(cutter.is_cut());
        assert_eq!(cutter.operand, 0);
        assert_eq!(cutter.origin, FaceOrigin::Cutter(3));
        // Out of range: nothing was pushed, so nothing was cut.
        assert!(!TriangleMesh::default().is_cut(0));
    }

    /// A sliver with a 1e-8 edge lands in one bucket at [`WELD_TOLERANCE`] and
    /// collapses; dropping it must take its source with it and leave the two
    /// sound neighbours, in order.
    #[test]
    fn welding_drops_a_triangle_it_collapsed_and_keeps_sources_in_step() {
        let push = |mesh: &mut TriangleMesh, points: [DVec3; 3], source: FaceSource| {
            mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), source);
        };
        let mut mesh = TriangleMesh::default();
        push(
            &mut mesh,
            [
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(1.0, 0.0, 0.0),
                DVec3::new(1.0, 1.0, 0.0),
            ],
            FaceSource::BODY,
        );
        push(
            &mut mesh,
            [
                DVec3::new(1.0, 0.0, 0.0),
                DVec3::new(1.0 + 1e-8, 0.0, 0.0),
                DVec3::new(1.0, 1.0, 0.0),
            ],
            FaceSource::cutter(0),
        );
        push(
            &mut mesh,
            [
                DVec3::new(1.0, 1.0, 0.0),
                DVec3::new(1.0 + 1e-8, 0.0, 0.0),
                DVec3::new(2.0, 1.0, 0.0),
            ],
            FaceSource::cutter(1),
        );

        mesh.weld(WELD_TOLERANCE);

        assert_eq!(
            mesh.triangle_count(),
            2,
            "the sliver has no area and is gone"
        );
        assert!(mesh.is_consistent());
        assert_eq!(
            mesh.sources,
            vec![FaceSource::BODY, FaceSource::cutter(1)],
            "the surviving sources stay in order"
        );
    }
}
