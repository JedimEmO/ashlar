//! The container every baked ashlar file shares: twelve identifying bytes, a
//! version, a length-prefixed RON manifest and a length-prefixed binary mesh
//! table. A building ([`crate::BakedBuilding`]) and a prop ([`crate::prop`])
//! are two manifests over one table, so a mesh reads the same way out of both
//! and a fix to the reader is a fix to both.
//!
//! The file kinds keep their own error types, because a message that says
//! "baked building" or "prop" is what a person reading a failed load wants;
//! [`ContainerError`] is what the shared half reports, and each kind turns it
//! into its own.
use std::collections::BTreeMap;

use glam::DVec3;
use serde::Serialize;

use crate::{FaceOrigin, FaceSource, TriangleMesh, VertexData};

/// What the shared half of a file refuses, before a kind names it.
#[derive(Debug)]
pub(crate) enum ContainerError {
    Identifier,
    Version(u32),
    Truncated(&'static str),
    Manifest(String),
    Mesh(String),
}

/// A file's two sections, not yet parsed: the kind decides what its manifest
/// is, and parses it before the table so a bad manifest is reported as one.
pub(crate) struct Sections<'a> {
    pub(crate) manifest: &'a str,
    pub(crate) count: usize,
    pub(crate) table: &'a [u8],
}

/// Split `bytes` into its sections, refusing an identifier that is not
/// `identifier` and a version that is not `version`.
pub(crate) fn open<'a>(
    bytes: &'a [u8],
    identifier: &[u8; 12],
    version: u32,
) -> Result<Sections<'a>, ContainerError> {
    let mut cursor = Cursor { bytes, at: 0 };
    if cursor.take(identifier.len(), "identifier")? != identifier {
        return Err(ContainerError::Identifier);
    }
    let found = cursor.u32("version")?;
    if found != version {
        return Err(ContainerError::Version(found));
    }
    let manifest_len = cursor.len("manifest length")?;
    let manifest = cursor.take(manifest_len, "manifest")?;
    let manifest = std::str::from_utf8(manifest)
        .map_err(|error| ContainerError::Manifest(error.to_string()))?;
    let count = cursor.len("mesh count")?;
    let table_len = cursor.len("mesh table length")?;
    let table = cursor.take(table_len, "mesh table")?;
    Ok(Sections {
        manifest,
        count,
        table,
    })
}

/// The version a file declares, once its identifier checks out. How a reader
/// that handles several tells which one it was given.
pub(crate) fn version_of(bytes: &[u8], identifier: &[u8; 12]) -> Result<u32, ContainerError> {
    let mut cursor = Cursor { bytes, at: 0 };
    if cursor.take(identifier.len(), "identifier")? != identifier {
        return Err(ContainerError::Identifier);
    }
    cursor.u32("version")
}

/// The whole file around a table already built as bytes.
pub(crate) fn write_raw(
    identifier: &[u8; 12],
    version: u32,
    manifest: &str,
    count: u64,
    table: &[u8],
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32 + manifest.len() + table.len());
    bytes.extend_from_slice(identifier);
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
    bytes.extend_from_slice(manifest.as_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&(table.len() as u64).to_le_bytes());
    bytes.extend_from_slice(table);
    bytes
}

/// The whole file: identifier, version, manifest and table.
pub(crate) fn write(
    identifier: &[u8; 12],
    version: u32,
    manifest: &str,
    table: &MeshTable,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32 + manifest.len() + table.bytes.len());
    bytes.extend_from_slice(identifier);
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
    bytes.extend_from_slice(manifest.as_bytes());
    bytes.extend_from_slice(&u64::from(table.count).to_le_bytes());
    bytes.extend_from_slice(&(table.bytes.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&table.bytes);
    bytes
}

/// The manifest as text. Indented, so it reads and diffs as a recipe does;
/// arrays stay on one line, and the bulk is in the table anyway.
pub(crate) fn manifest_text(manifest: &impl Serialize) -> Result<String, ContainerError> {
    let pretty = ron::ser::PrettyConfig::default()
        .indentor(" ")
        .compact_arrays(true);
    ron::ser::to_string_pretty(manifest, pretty)
        .map_err(|error| ContainerError::Manifest(error.to_string()))
}

/// A face origin whose index would collide with the two bits that store its
/// kind: the one thing a consistent mesh can hold that the table cannot.
pub(crate) fn origin_overflows(mesh: &TriangleMesh) -> bool {
    mesh.sources.iter().any(|source| {
        matches!(source.origin, FaceOrigin::Cutter(k) | FaceOrigin::Damage(k) if k & ORIGIN_KIND != 0)
    })
}

/// A mesh a renderer can draw: normals and UVs for every position, whole
/// triangles, one face source each, every UV finite. The table can hold a
/// collider's bare positions and indices, and an element or batch that points
/// at one would reach a tangent generator with no normals to read.
pub(crate) fn drawable(mesh: TriangleMesh) -> Result<TriangleMesh, ContainerError> {
    if !mesh.is_consistent() {
        return Err(ContainerError::Mesh(
            "a drawn mesh's normals, UVs, indices or face sources disagree".into(),
        ));
    }
    if mesh.uvs.iter().flatten().any(|uv| !uv.is_finite()) {
        return Err(ContainerError::Mesh("a non-finite value in uvs".into()));
    }
    Ok(mesh)
}

// ------------------------------------------------------------------ mesh table

/// One mesh record: four `u32` words (vertices, indices, faces, and flags) then
/// positions, normals and UVs as `f32`, indices as `u32`, and one face source
/// per triangle as an operand `u32` and an origin `u32` whose top two bits are
/// the kind.
///
/// The flags word was a plain "normals and UVs are present" boolean before
/// meshes carried vertex data, and every file written then holds 0 or 1 in it,
/// so the two new bits read every older record exactly as it was written:
///
/// - bit 0, [`SHADED`]: normals and UVs follow the positions;
/// - bit 1, [`COLOURED`]: after the face sources, one RGBA `f32` quad per
///   vertex;
/// - bit 2, [`ATTRIBUTED`]: after those, a `u32` count of named attributes, and
///   each as a `u32` name length, the UTF-8 name, a `u32` kind
///   ([`VertexData`]'s variant, in declaration order) and its values;
/// - bit 3, [`BODY_ONLY`]: the face sources are absent and every face reads
///   back as `FaceSource::BODY`. Only a prop's table sets it.
///
/// A mesh with no vertex data sets neither new bit and writes the bytes it
/// always did.
#[derive(Default)]
pub(crate) struct MeshTable {
    bytes: Vec<u8>,
    count: u32,
    /// Every record written so far, by a hash of its bytes, with where it
    /// starts and ends: a part a coarser level did not change is the same mesh
    /// at every level, and the file stores it once.
    seen: std::collections::HashMap<u64, Vec<(u32, usize, usize)>>,
}

const SHADED: u32 = 1;
const COLOURED: u32 = 1 << 1;
const ATTRIBUTED: u32 = 1 << 2;
/// Bit 3, [`BODY_ONLY`]: every face is a plain body face of operand 0 and the
/// face sources are not stored. A prop's faces all are, and the sources were
/// eight bytes a triangle that nothing reads.
const BODY_ONLY: u32 = 1 << 3;

const ORIGIN_BODY: u32 = 0;
const ORIGIN_CUTTER: u32 = 1 << 30;
const ORIGIN_DAMAGE: u32 = 2 << 30;
const ORIGIN_KIND: u32 = 3 << 30;

/// The kind word of each [`VertexData`] variant, and how many `f32` or `u32`
/// words one value of it is.
fn kind_of(data: &VertexData) -> (u32, usize) {
    match data {
        VertexData::F32(_) => (0, 1),
        VertexData::F32x2(_) => (1, 2),
        VertexData::F32x3(_) => (2, 3),
        VertexData::F32x4(_) => (3, 4),
        VertexData::U32(_) => (4, 1),
    }
}

impl MeshTable {
    pub(crate) fn push(&mut self, mesh: &TriangleMesh) -> u32 {
        self.record(
            &mesh.positions,
            Some((&mesh.normals, &mesh.uvs)),
            &mesh.indices,
            &mesh.sources,
            Some(mesh),
            false,
        )
    }

    /// A prop's mesh: the same record, but with no face sources when every
    /// face is a plain body face, which is what a generator's faces are.
    pub(crate) fn push_prop(&mut self, mesh: &TriangleMesh) -> u32 {
        self.record(
            &mesh.positions,
            Some((&mesh.normals, &mesh.uvs)),
            &mesh.indices,
            &mesh.sources,
            Some(mesh),
            true,
        )
    }

    pub(crate) fn push_collider(&mut self, positions: &[DVec3], indices: &[u32]) -> u32 {
        self.record(positions, None, indices, &[], None, false)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a mesh's counts are u32 by the index type, and positions narrow to f32 by design"
    )]
    fn record(
        &mut self,
        positions: &[DVec3],
        shading: Option<(&Vec<DVec3>, &Vec<[f64; 2]>)>,
        indices: &[u32],
        sources: &[FaceSource],
        vertex_data: Option<&TriangleMesh>,
        omit_body_sources: bool,
    ) -> u32 {
        let colors = vertex_data.and_then(|mesh| mesh.colors.as_ref());
        let attributes = vertex_data
            .map(|mesh| &mesh.attributes)
            .filter(|attributes| !attributes.is_empty());
        let mut flags = 0;
        if shading.is_some() {
            flags |= SHADED;
        }
        if colors.is_some() {
            flags |= COLOURED;
        }
        if attributes.is_some() {
            flags |= ATTRIBUTED;
        }
        let body_only = omit_body_sources
            && shading.is_some()
            && !sources.is_empty()
            && sources.iter().all(|source| *source == FaceSource::BODY);
        if body_only {
            flags |= BODY_ONLY;
        }
        let start = self.bytes.len();
        let out = &mut self.bytes;
        for count in [
            positions.len() as u32,
            indices.len() as u32,
            sources.len() as u32,
            flags,
        ] {
            out.extend_from_slice(&count.to_le_bytes());
        }
        let floats = |out: &mut Vec<u8>, values: &mut dyn Iterator<Item = f64>| {
            for value in values {
                out.extend_from_slice(&(value as f32).to_le_bytes());
            }
        };
        floats(out, &mut positions.iter().flat_map(DVec3::to_array));
        if let Some((normals, uvs)) = shading {
            floats(out, &mut normals.iter().flat_map(DVec3::to_array));
            floats(out, &mut uvs.iter().flatten().copied());
        }
        for index in indices {
            out.extend_from_slice(&index.to_le_bytes());
        }
        for source in sources.iter().filter(|_| !body_only) {
            out.extend_from_slice(&source.operand.to_le_bytes());
            let origin = match source.origin {
                FaceOrigin::Cutter(k) => ORIGIN_CUTTER | k,
                FaceOrigin::Damage(k) => ORIGIN_DAMAGE | k,
                FaceOrigin::Body => ORIGIN_BODY,
            };
            out.extend_from_slice(&origin.to_le_bytes());
        }
        for value in colors.into_iter().flatten().flatten() {
            out.extend_from_slice(&value.to_le_bytes());
        }
        if let Some(attributes) = attributes {
            out.extend_from_slice(&(attributes.len() as u32).to_le_bytes());
            for (name, data) in attributes {
                out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                out.extend_from_slice(name.as_bytes());
                out.extend_from_slice(&kind_of(data).0.to_le_bytes());
                data.write_words(out);
            }
        }
        let end = self.bytes.len();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in &self.bytes[start..end] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let earlier = self.seen.get(&hash).and_then(|records| {
            records
                .iter()
                .find(|(_, from, to)| self.bytes[*from..*to] == self.bytes[start..end])
        });
        if let Some((index, _, _)) = earlier {
            let index = *index;
            self.bytes.truncate(start);
            return index;
        }
        self.seen
            .entry(hash)
            .or_default()
            .push((self.count, start, end));
        self.count += 1;
        self.count - 1
    }
}

impl VertexData {
    /// Every value as little-endian words, in order.
    fn write_words(&self, out: &mut Vec<u8>) {
        match self {
            Self::F32(values) => values.iter().for_each(|v| out.extend(v.to_le_bytes())),
            Self::F32x2(values) => values
                .iter()
                .flatten()
                .for_each(|v| out.extend(v.to_le_bytes())),
            Self::F32x3(values) => values
                .iter()
                .flatten()
                .for_each(|v| out.extend(v.to_le_bytes())),
            Self::F32x4(values) => values
                .iter()
                .flatten()
                .for_each(|v| out.extend(v.to_le_bytes())),
            Self::U32(values) => values.iter().for_each(|v| out.extend(v.to_le_bytes())),
        }
    }

    /// `count` values of the kind `kind` names off `cursor`.
    fn read(kind: u32, count: usize, cursor: &mut Cursor<'_>) -> Result<Self, ContainerError> {
        let width = match kind {
            0 | 4 => 1,
            1 => 2,
            2 => 3,
            3 => 4,
            _ => {
                return Err(ContainerError::Mesh(format!(
                    "vertex data of unknown kind {kind}"
                )));
            }
        };
        let needed = count
            .checked_mul(width * 4)
            .ok_or(ContainerError::Truncated("vertex attributes"))?;
        if needed > cursor.remaining() {
            return Err(ContainerError::Truncated("vertex attributes"));
        }
        if kind == 4 {
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(cursor.u32("vertex attributes")?);
            }
            return Ok(Self::U32(values));
        }
        let mut floats = Vec::with_capacity(count * width);
        for _ in 0..count * width {
            floats.push(cursor.finite("vertex attributes")?);
        }
        Ok(match width {
            1 => Self::F32(floats),
            2 => Self::F32x2(floats.as_chunks::<2>().0.to_vec()),
            3 => Self::F32x3(floats.as_chunks::<3>().0.to_vec()),
            _ => Self::F32x4(floats.as_chunks::<4>().0.to_vec()),
        })
    }
}

pub(crate) fn read_table(bytes: &[u8], count: usize) -> Result<Vec<TriangleMesh>, ContainerError> {
    let mut cursor = Cursor { bytes, at: 0 };
    // A record is at least its sixteen bytes of counts.
    let mut meshes = Vec::with_capacity(count.min(bytes.len() / 16));
    for _ in 0..count {
        let vertices = cursor.u32("mesh vertex count")? as usize;
        let indices = cursor.u32("mesh index count")? as usize;
        let faces = cursor.u32("mesh face count")? as usize;
        let flags = cursor.u32("mesh flags")?;
        if flags & !(SHADED | COLOURED | ATTRIBUTED | BODY_ONLY) != 0 {
            return Err(ContainerError::Mesh(format!(
                "unknown mesh flags {flags:#x}"
            )));
        }
        let shaded = flags & SHADED != 0;
        let coloured = flags & COLOURED != 0;
        let body_only = flags & BODY_ONLY != 0;
        if body_only && (!shaded || faces * 3 != indices) {
            return Err(ContainerError::Mesh(
                "a mesh with no face sources is not whole triangles".into(),
            ));
        }
        // Every array's bytes are checked against what is left before anything
        // is reserved for it, so a corrupt count is a refusal and never an
        // allocation the size of the count.
        let per_vertex = 12 + if shaded { 20 } else { 0 } + if coloured { 16 } else { 0 };
        let needed = vertices
            .checked_mul(per_vertex)
            .and_then(|bytes| bytes.checked_add(indices.checked_mul(4)?))
            .and_then(|bytes| {
                bytes.checked_add(if body_only { 0 } else { faces.checked_mul(8)? })
            })
            .ok_or(ContainerError::Truncated("mesh arrays"))?;
        if needed > cursor.remaining() {
            return Err(ContainerError::Truncated("mesh arrays"));
        }
        let positions = cursor.vec3s(vertices, "positions")?;
        let (normals, uvs) = if shaded {
            let normals = cursor.vec3s(vertices, "normals")?;
            let mut uvs = Vec::with_capacity(vertices);
            for _ in 0..vertices {
                uvs.push([f64::from(cursor.f32("uvs")?), f64::from(cursor.f32("uvs")?)]);
            }
            (normals, uvs)
        } else {
            (Vec::new(), Vec::new())
        };
        let mut index_list = Vec::with_capacity(indices);
        for _ in 0..indices {
            let index = cursor.u32("indices")?;
            if index as usize >= vertices {
                return Err(ContainerError::Mesh(format!(
                    "index {index} past {vertices} vertices"
                )));
            }
            index_list.push(index);
        }
        let mut sources = Vec::with_capacity(faces);
        if body_only {
            sources.resize(faces, FaceSource::BODY);
        }
        for _ in 0..if body_only { 0 } else { faces } {
            let operand = cursor.u32("face sources")?;
            let origin = cursor.u32("face sources")?;
            let index = origin & !ORIGIN_KIND;
            let origin = match origin & ORIGIN_KIND {
                ORIGIN_CUTTER => FaceOrigin::Cutter(index),
                ORIGIN_DAMAGE => FaceOrigin::Damage(index),
                _ => FaceOrigin::Body,
            };
            sources.push(FaceSource { operand, origin });
        }
        if shaded && faces * 3 != indices {
            return Err(ContainerError::Mesh(format!(
                "{faces} face sources for {indices} indices"
            )));
        }
        let (colors, attributes) = read_vertex_data(&mut cursor, flags, vertices)?;
        meshes.push(TriangleMesh {
            positions,
            normals,
            uvs,
            indices: index_list,
            sources,
            colors,
            attributes,
        });
    }
    Ok(meshes)
}

/// A record's colours and named attributes, whichever its flags say follow.
fn read_vertex_data(
    cursor: &mut Cursor<'_>,
    flags: u32,
    vertices: usize,
) -> Result<(Option<Vec<[f32; 4]>>, BTreeMap<String, VertexData>), ContainerError> {
    let colors = if flags & COLOURED == 0 {
        None
    } else {
        let mut colors = Vec::with_capacity(vertices);
        for _ in 0..vertices {
            colors.push([
                cursor.finite("colors")?,
                cursor.finite("colors")?,
                cursor.finite("colors")?,
                cursor.finite("colors")?,
            ]);
        }
        Some(colors)
    };
    let mut attributes = BTreeMap::new();
    if flags & ATTRIBUTED != 0 {
        let count = cursor.u32("vertex attribute count")?;
        for _ in 0..count {
            let length = cursor.u32("vertex attribute name")? as usize;
            let name = std::str::from_utf8(cursor.take(length, "vertex attribute name")?)
                .map_err(|error| ContainerError::Mesh(error.to_string()))?
                .to_owned();
            let kind = cursor.u32("vertex attribute kind")?;
            let data = VertexData::read(kind, vertices, cursor)?;
            if attributes.insert(name, data).is_some() {
                return Err(ContainerError::Mesh(
                    "a vertex attribute named twice".into(),
                ));
            }
        }
    }
    Ok((colors, attributes))
}

pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, len: usize, what: &'static str) -> Result<&'a [u8], ContainerError> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(ContainerError::Truncated(what))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, ContainerError> {
        let bytes = self.take(4, what)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn f32(&mut self, what: &'static str) -> Result<f32, ContainerError> {
        Ok(f32::from_bits(self.u32(what)?))
    }

    /// An `f32` that must be a number: vertex data has no use for anything
    /// else, and a shader handed a NaN draws garbage rather than failing.
    fn finite(&mut self, what: &'static str) -> Result<f32, ContainerError> {
        let value = self.f32(what)?;
        if value.is_finite() {
            Ok(value)
        } else {
            Err(ContainerError::Mesh(format!(
                "a non-finite value in {what}"
            )))
        }
    }

    fn len(&mut self, what: &'static str) -> Result<usize, ContainerError> {
        let bytes = self.take(8, what)?;
        let mut word = [0; 8];
        word.copy_from_slice(bytes);
        usize::try_from(u64::from_le_bytes(word)).map_err(|_| ContainerError::Truncated(what))
    }

    fn vec3s(&mut self, count: usize, what: &'static str) -> Result<Vec<DVec3>, ContainerError> {
        let mut out = Vec::with_capacity(count.min(self.bytes.len() / 12 + 1));
        for _ in 0..count {
            let x = self.f32(what)?;
            let y = self.f32(what)?;
            let z = self.f32(what)?;
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return Err(ContainerError::Mesh(format!(
                    "a non-finite value in {what}"
                )));
            }
            out.push(DVec3::new(f64::from(x), f64::from(y), f64::from(z)));
        }
        Ok(out)
    }
}
