//! One mesh as a game draws it: quantised, tangents baked, entropy-coded.
//!
//! A building's meshes are the bulk of its file and of the work a game does
//! the first time it shows one. In the full file every vertex is three `f32`
//! positions, three normals and two UVs, and the renderer narrows, copies and
//! runs a tangent generator over each mesh on the thread that spawns the
//! building. A cooked mesh does that once, in the content step.
//!
//! # The record
//!
//! Little-endian. A header of the vertex count, the index count and a flags
//! word, then the box the positions are quantised in (minimum and extent per
//! axis) and the box the UVs are, then the length of the vertex stream, the
//! vertex stream and the index stream. Both streams are coded with
//! `meshopt`'s codecs after the mesh has been reordered for the vertex cache
//! and the fetch, which is also what makes them compress.
//!
//! A vertex is twenty bytes: three `u16` positions across the mesh's own
//! bounds, a flags byte (bit 0 the cut flag, bit 1 a tangent that points
//! the other way round the bitangent) and a spare byte, two `u16` UVs across
//! the mesh's UV bounds, and the normal and the tangent as octahedral
//! `i16` pairs. A mesh with fewer than 65 536 vertices has `u16` indices.
//!
//! Positions and UVs are quantised against the mesh's own bounds rather than
//! stored as half floats: a wall's UVs are metres and run to hundreds, where a
//! half float's step is centimetres and a texture would swim across the face.
//! A `u16` across the mesh's range is a step of its extent over 65 535 for the
//! positions and the UVs alike.
use crate::TriangleMesh;

/// Why a mesh could not be cooked or read back.
#[derive(Debug, thiserror::Error)]
pub enum CookedMeshError {
    /// The source mesh cannot be cooked: arrays that disagree, nothing to
    /// draw, or vertex data that only a prop holds.
    #[error("cannot cook the mesh: {0}")]
    Source(String),
    /// The tangent generator refused the mesh.
    #[error("tangents: {0}")]
    Tangents(String),
    /// The entropy coder failed.
    #[error("meshopt: {0}")]
    Codec(String),
    /// A record that does not decode.
    #[error("cooked mesh: {0}")]
    Record(String),
}

/// Indices at the width the vertex count allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CookedIndices {
    /// Fewer than 65 536 vertices.
    U16(Vec<u16>),
    /// Any other mesh.
    U32(Vec<u32>),
}

impl CookedIndices {
    /// The number of indices.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::U16(indices) => indices.len(),
            Self::U32(indices) => indices.len(),
        }
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every index widened, for a reader that does not care about the width.
    #[must_use]
    pub fn to_u32(&self) -> Vec<u32> {
        match self {
            Self::U16(indices) => indices.iter().map(|i| u32::from(*i)).collect(),
            Self::U32(indices) => indices.clone(),
        }
    }
}

/// A cooked mesh, decoded: the arrays a renderer uploads as they are.
#[derive(Clone, Debug, PartialEq)]
pub struct CookedMesh {
    /// Positions in metres, in the frame the cook put them in.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals.
    pub normals: Vec<[f32; 3]>,
    /// Unit tangents with the handedness in `w`, as Bevy's `ATTRIBUTE_TANGENT`
    /// holds them.
    pub tangents: Vec<[f32; 4]>,
    /// Texture coordinates in metres.
    pub uvs: Vec<[f32; 2]>,
    /// The cut flag as `[flag, 0]` per vertex, or `None` for a mesh with no
    /// cut face at all, which costs a renderer no vertex bytes.
    pub cut: Option<Vec<[f32; 2]>>,
    /// Triangle list indices.
    pub indices: CookedIndices,
}

impl CookedMesh {
    /// The box around the positions, minimum then maximum.
    #[must_use]
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        [min, max]
    }
}

const VERTEX_BYTES: usize = 20;
const HEADER_BYTES: usize = 12 + 24 + 16 + 4;
const FLAG_CUT: u8 = 1;
const FLAG_TANGENT_FLIPPED: u8 = 2;
const RECORD_WIDE_INDICES: u32 = 1;
const RECORD_HAS_CUT: u32 = 2;

type Packed = [u8; VERTEX_BYTES];

/// What a tangent generator reads: an indexed triangle mesh as the renderer
/// would upload it, narrowed to `f32` and about its pivot.
#[derive(Clone, Copy, Debug)]
pub struct TangentInput<'a> {
    /// Three indices per triangle.
    pub indices: &'a [u32],
    /// One position per vertex.
    pub positions: &'a [[f32; 3]],
    /// One unit normal per vertex.
    pub normals: &'a [[f32; 3]],
    /// One texture coordinate per vertex.
    pub uvs: &'a [[f32; 2]],
}

/// A tangent generator: one tangent per vertex of the input, with the
/// handedness in `w`, in the convention of Bevy's `Mesh::ATTRIBUTE_TANGENT`.
///
/// The cook takes it from its caller because the algorithm in use is
/// mikktspace, whose Rust implementation lives in a crate named for Bevy, and
/// this crate links no Bevy and is read by servers. `ashlar-content` passes
/// the one Bevy's own `Mesh::generate_tangents` uses, so a baked tangent is
/// the tangent the renderer used to compute at spawn.
pub type TangentFn<'a> = &'a dyn Fn(&TangentInput<'_>) -> Result<Vec<[f32; 4]>, String>;

/// The source arrays of one vertex, narrowed the way the renderer narrows.
struct Narrowed {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
}

/// Octahedral encoding of a unit vector in two signed 16-bit components. The
/// axes encode exactly, so a flat wall's normal is the same four bytes on
/// every vertex.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the clamp keeps the rounded value inside i16"
)]
fn oct_encode(v: [f32; 3]) -> [i16; 2] {
    let l1 = v[0].abs() + v[1].abs() + v[2].abs();
    let (mut x, mut y) = if l1 > 0.0 {
        (v[0] / l1, v[1] / l1)
    } else {
        (0.0, 0.0)
    };
    if v[2] < 0.0 {
        let sx = if x >= 0.0 { 1.0 } else { -1.0 };
        let sy = if y >= 0.0 { 1.0 } else { -1.0 };
        (x, y) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    let q = |c: f32| (c.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    [q(x), q(y)]
}

/// The unit vector an octahedral pair stands for, as the cook encoded it.
#[must_use]
pub fn oct_decode(q: [i16; 2]) -> [f32; 3] {
    let mut x = f32::from(q[0]) / 32767.0;
    let mut y = f32::from(q[1]) / 32767.0;
    let z = 1.0 - x.abs() - y.abs();
    if z < 0.0 {
        let sx = if x >= 0.0 { 1.0 } else { -1.0 };
        let sy = if y >= 0.0 { 1.0 } else { -1.0 };
        (x, y) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    let length = (x * x + y * y + z * z).sqrt();
    if length > 0.0 {
        [x / length, y / length, z / length]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the clamp keeps the rounded value inside u16"
)]
fn quantise(value: f32, min: f32, extent: f32) -> u16 {
    if extent > 0.0 {
        (((value - min) / extent) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as u16
    } else {
        0
    }
}

fn dequantise(q: u16, min: f32, extent: f32) -> f32 {
    min + extent * (f32::from(q) / 65535.0)
}

fn bounds_of<const N: usize>(values: impl Iterator<Item = [f32; N]>) -> ([f32; N], [f32; N]) {
    let mut min = [f32::INFINITY; N];
    let mut max = [f32::NEG_INFINITY; N];
    for value in values {
        for axis in 0..N {
            min[axis] = min[axis].min(value[axis]);
            max[axis] = max[axis].max(value[axis]);
        }
    }
    if min.iter().zip(&max).any(|(low, high)| low > high) {
        return ([0.0; N], [0.0; N]);
    }
    (min, max)
}

/// One flag per vertex: the maximum over the triangles at it, as the renderer
/// has always taken it, so a vertex a cut face and an uncut one share reads as
/// cut and never the reverse.
fn cut_flags(mesh: &TriangleMesh) -> Option<Vec<bool>> {
    if !mesh.cut_faces().any(|cut| cut) {
        return None;
    }
    let mut flags = vec![false; mesh.positions.len()];
    for (face, corners) in mesh.corners().enumerate() {
        if mesh.is_cut(face) {
            for corner in corners {
                flags[corner] = true;
            }
        }
    }
    Some(flags)
}

fn codec(error: &impl std::fmt::Display) -> CookedMeshError {
    CookedMeshError::Codec(error.to_string())
}

/// Cook `mesh`, drawn about `pivot`: every position is moved by `-pivot` in
/// `f32`, exactly as the renderer moves a group's batch about its centre, so
/// the record holds what the renderer would have uploaded.
///
/// # Errors
///
/// A mesh whose arrays disagree, one with vertex colours or attributes (only a
/// prop holds those), one with nothing to draw, or one the tangent generator
/// or the coder refuses.
///
/// `tangents` is [`TangentFn`]: the cook does not choose the algorithm.
#[expect(
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "the renderer is the f64 to f32 boundary, counts are checked against u32, and the cook is one pipeline"
)]
pub fn encode_mesh(
    mesh: &TriangleMesh,
    pivot: [f32; 3],
    tangents: TangentFn<'_>,
) -> Result<Vec<u8>, CookedMeshError> {
    if !mesh.is_consistent() {
        return Err(CookedMeshError::Source("its arrays disagree".into()));
    }
    if mesh.has_vertex_data() {
        return Err(CookedMeshError::Source(
            "a building mesh carries no colours or attributes".into(),
        ));
    }
    if mesh.positions.is_empty() || mesh.indices.is_empty() {
        return Err(CookedMeshError::Source("it draws nothing".into()));
    }
    let count = mesh.positions.len();
    if u32::try_from(count).is_err() {
        return Err(CookedMeshError::Source("more than 2^32 vertices".into()));
    }
    let narrowed = Narrowed {
        positions: mesh
            .positions
            .iter()
            .map(|p| {
                let p = p.as_vec3();
                [p.x - pivot[0], p.y - pivot[1], p.z - pivot[2]]
            })
            .collect(),
        normals: mesh
            .normals
            .iter()
            .map(|n| n.as_vec3().to_array())
            .collect(),
        uvs: mesh
            .uvs
            .iter()
            .map(|uv| [uv[0] as f32, uv[1] as f32])
            .collect(),
    };
    let tangents = tangents(&TangentInput {
        indices: &mesh.indices,
        positions: &narrowed.positions,
        normals: &narrowed.normals,
        uvs: &narrowed.uvs,
    })
    .map_err(CookedMeshError::Tangents)?;
    if tangents.len() != count {
        return Err(CookedMeshError::Tangents(
            "the generator answered a different number of tangents than vertices".into(),
        ));
    }
    let cut = cut_flags(mesh);

    // Reorder for the vertex cache and the fetch: the coder wants the locality
    // and the GPU gets it too. The unreferenced vertices drop out here.
    let mut indices = meshopt::optimize_vertex_cache(&mesh.indices, count);
    let ids: Vec<u32> = (0..count as u32).collect();
    let order = meshopt::optimize_vertex_fetch(&mut indices, &ids);

    let (pos_min, pos_max) = bounds_of(order.iter().map(|id| narrowed.positions[*id as usize]));
    let (uv_min, uv_max) = bounds_of(order.iter().map(|id| narrowed.uvs[*id as usize]));
    let pos_extent = [0, 1, 2].map(|a| pos_max[a] - pos_min[a]);
    let uv_extent = [0, 1].map(|a| uv_max[a] - uv_min[a]);

    let vertices: Vec<Packed> = order
        .iter()
        .map(|id| {
            let id = *id as usize;
            let p = narrowed.positions[id];
            let uv = narrowed.uvs[id];
            let t = tangents[id];
            let mut flags = 0;
            if cut.as_ref().is_some_and(|cut| cut[id]) {
                flags |= FLAG_CUT;
            }
            if t[3] < 0.0 {
                flags |= FLAG_TANGENT_FLIPPED;
            }
            let mut out = [0_u8; VERTEX_BYTES];
            for axis in 0..3 {
                let q = quantise(p[axis], pos_min[axis], pos_extent[axis]);
                out[axis * 2..axis * 2 + 2].copy_from_slice(&q.to_le_bytes());
            }
            out[6] = flags;
            for axis in 0..2 {
                let q = quantise(uv[axis], uv_min[axis], uv_extent[axis]);
                out[8 + axis * 2..10 + axis * 2].copy_from_slice(&q.to_le_bytes());
            }
            let n = oct_encode(narrowed.normals[id]);
            let tn = oct_encode([t[0], t[1], t[2]]);
            for (slot, value) in n.into_iter().chain(tn).enumerate() {
                out[12 + slot * 2..14 + slot * 2].copy_from_slice(&value.to_le_bytes());
            }
            out
        })
        .collect();
    let vertex_bytes = meshopt::encode_vertex_buffer(&vertices).map_err(|e| codec(&e))?;
    let wide = vertices.len() > usize::from(u16::MAX);
    let index_bytes =
        meshopt::encode_index_buffer(&indices, vertices.len()).map_err(|e| codec(&e))?;

    let mut flags = 0;
    if wide {
        flags |= RECORD_WIDE_INDICES;
    }
    if cut.is_some() {
        flags |= RECORD_HAS_CUT;
    }
    let mut out = Vec::with_capacity(HEADER_BYTES + vertex_bytes.len() + index_bytes.len());
    out.extend_from_slice(&(vertices.len() as u32).to_le_bytes());
    out.extend_from_slice(&(indices.len() as u32).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    for value in pos_min
        .into_iter()
        .chain(pos_extent)
        .chain(uv_min)
        .chain(uv_extent)
    {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&(vertex_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&vertex_bytes);
    out.extend_from_slice(&index_bytes);
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], CookedMeshError> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| CookedMeshError::Record("truncated".into()))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, CookedMeshError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32, CookedMeshError> {
        let value = f32::from_bits(self.u32()?);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(CookedMeshError::Record("a non-finite bound".into()))
        }
    }
}

/// Decode a record [`encode_mesh`] wrote.
///
/// # Errors
///
/// A record that is truncated, whose coded streams do not decode, whose bounds
/// are not numbers, or that has an index past its vertices.
pub fn decode_mesh(record: &[u8]) -> Result<CookedMesh, CookedMeshError> {
    let mut reader = Reader {
        bytes: record,
        at: 0,
    };
    let vertex_count = reader.u32()? as usize;
    let index_count = reader.u32()? as usize;
    let flags = reader.u32()?;
    if flags & !(RECORD_WIDE_INDICES | RECORD_HAS_CUT) != 0 {
        return Err(CookedMeshError::Record(format!("unknown flags {flags:#x}")));
    }
    if !index_count.is_multiple_of(3) || vertex_count == 0 || index_count == 0 {
        return Err(CookedMeshError::Record("no whole triangles".into()));
    }
    if (flags & RECORD_WIDE_INDICES == 0) != u16::try_from(vertex_count).is_ok() {
        return Err(CookedMeshError::Record(
            "the index width disagrees with the vertex count".into(),
        ));
    }
    let mut pos_min = [0.0; 3];
    let mut pos_extent = [0.0; 3];
    let mut uv_min = [0.0; 2];
    let mut uv_extent = [0.0; 2];
    for value in pos_min
        .iter_mut()
        .chain(&mut pos_extent)
        .chain(&mut uv_min)
        .chain(&mut uv_extent)
    {
        *value = reader.f32()?;
    }
    let vertex_len = reader.u32()? as usize;
    let vertex_bytes = reader.take(vertex_len)?;
    let index_bytes = &record[reader.at..];
    let vertices: Vec<Packed> =
        meshopt::decode_vertex_buffer(vertex_bytes, vertex_count).map_err(|e| codec(&e))?;
    let indices = if flags & RECORD_WIDE_INDICES == 0 {
        CookedIndices::U16(
            meshopt::decode_index_buffer::<u16>(index_bytes, index_count).map_err(|e| codec(&e))?,
        )
    } else {
        CookedIndices::U32(
            meshopt::decode_index_buffer::<u32>(index_bytes, index_count).map_err(|e| codec(&e))?,
        )
    };
    let in_range = match &indices {
        CookedIndices::U16(indices) => indices.iter().all(|i| usize::from(*i) < vertex_count),
        CookedIndices::U32(indices) => indices.iter().all(|i| (*i as usize) < vertex_count),
    };
    if !in_range {
        return Err(CookedMeshError::Record("an index past the vertices".into()));
    }
    let mut mesh = CookedMesh {
        positions: Vec::with_capacity(vertex_count),
        normals: Vec::with_capacity(vertex_count),
        tangents: Vec::with_capacity(vertex_count),
        uvs: Vec::with_capacity(vertex_count),
        cut: (flags & RECORD_HAS_CUT != 0).then(|| Vec::with_capacity(vertex_count)),
        indices,
    };
    let u16_at = |v: &Packed, at: usize| u16::from_le_bytes([v[at], v[at + 1]]);
    let i16_at = |v: &Packed, at: usize| i16::from_le_bytes([v[at], v[at + 1]]);
    for v in &vertices {
        mesh.positions
            .push([0, 1, 2].map(|a| dequantise(u16_at(v, a * 2), pos_min[a], pos_extent[a])));
        mesh.uvs
            .push([0, 1].map(|a| dequantise(u16_at(v, 8 + a * 2), uv_min[a], uv_extent[a])));
        mesh.normals
            .push(oct_decode([i16_at(v, 12), i16_at(v, 14)]));
        let t = oct_decode([i16_at(v, 16), i16_at(v, 18)]);
        let w = if v[6] & FLAG_TANGENT_FLIPPED != 0 {
            -1.0
        } else {
            1.0
        };
        mesh.tangents.push([t[0], t[1], t[2], w]);
        if let Some(cut) = &mut mesh.cut {
            cut.push([if v[6] & FLAG_CUT != 0 { 1.0 } else { 0.0 }, 0.0]);
        }
    }
    Ok(mesh)
}
