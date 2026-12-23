//! Unified Ashlar container for cooked people files (`.body`, `.head`, `.garment`):
//! 12-byte magic identifier, `u32` little-endian version, length-prefixed UTF-8 RON manifest,
//! and length-prefixed binary table of `meshopt`-coded meshes, sparse quantized morphs,
//! smallest-three 48-bit compressed animation clips, and bounded zstd inline image payloads.

use std::io::Read;

use glam::Quat;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{
    CookedClip, CookedDistant, CookedDrawn, CookedError, CookedImage, CookedMaterial, CookedMesh,
    CookedMorph, CookedPart, MapEncoding, PackedQuat, Shown,
};

/// Upper bound on any decompressed binary payload (256 MiB) to guard against zip bombs.
pub(crate) const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

const KIND_MESH: u8 = 0;
const KIND_IMAGE: u8 = 1;
const KIND_CLIP: u8 = 2;

const MESH_WIDE_INDICES: u32 = 1 << 0;
const MESH_HAS_TANGENTS: u32 = 1 << 1;
const MESH_HAS_UVS: u32 = 1 << 2;
const MESH_HAS_COLORS: u32 = 1 << 3;
const MESH_HAS_SKIN: u32 = 1 << 4;
const MESH_HAS_MORPHS: u32 = 1 << 5;

const IMAGE_RAW: u8 = 0;
const IMAGE_ZSTD: u8 = 1;

/// Manifest-side reference to a [`CookedDrawn`], with meshes and inline images stored in the
/// binary table.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct DrawnManifest {
    pub(crate) parts: Vec<super::CookedPart>,
    /// Binary-table record index for each mesh.
    pub(crate) meshes: Vec<u32>,
    pub(crate) materials: Vec<CookedMaterial>,
    pub(crate) images: Vec<ImageManifest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sways: Vec<super::CookedSway>,
}

/// Manifest-side metadata for one [`CookedImage`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors CookedImage sampler and colour-space flags"
)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ImageManifest {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) srgb: bool,
    pub(crate) mip_levels: u32,
    pub(crate) encoding: MapEncoding,
    /// The binary-table record holding the texels.
    pub(crate) blob: u32,
    pub(crate) repeat_u: bool,
    pub(crate) repeat_v: bool,
    pub(crate) filtered: bool,
    pub(crate) anisotropy: u16,
    /// The map file beside this one that holds the texels, in place of `blob`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) file: Option<String>,
}

/// The record a map held in a file of its own names: none.
const NO_BLOB: u32 = u32::MAX;

/// Manifest-side metadata for one [`CookedDistant`] piece.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct DistantManifest {
    pub(crate) shown: Shown,
    pub(crate) skin: bool,
    /// Binary-table record index per LOD mesh.
    pub(crate) levels: Vec<u32>,
}

/// Manifest-side metadata for one [`CookedClip`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ClipManifest {
    pub(crate) name: String,
    pub(crate) duration: f32,
    pub(crate) speed: f32,
    pub(crate) looped: bool,
    pub(crate) bones: u16,
    /// Binary-table record index holding compressed rotations, pelvis offsets, and travel.
    pub(crate) blob: u32,
    /// The shapes the clip moves, each with a weight a pose. Left out of the manifest
    /// of a clip with none, so a file written before clips had shapes reads as it did
    /// and one without them is written as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) shapes: Vec<super::CookedShapeTrack>,
}

/// Binary table builder collecting mesh, image, and clip records during encoding.
#[derive(Default)]
pub(crate) struct BinaryTable {
    records: Vec<u8>,
    count: u32,
}

impl BinaryTable {
    fn push_record(&mut self, kind: u8, payload: &[u8]) -> Result<u32, CookedError> {
        let len = u32::try_from(payload.len())
            .map_err(|_| CookedError::Encode("binary record exceeds 4 GiB".into()))?;
        let idx = self.count;
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| CookedError::Encode("binary table exceeds u32::MAX records".into()))?;
        self.records.push(kind);
        self.records.extend_from_slice(&len.to_le_bytes());
        self.records.extend_from_slice(payload);
        Ok(idx)
    }

    pub(crate) fn push_mesh(&mut self, mesh: &CookedMesh) -> Result<u32, CookedError> {
        let payload = encode_mesh(mesh)?;
        self.push_record(KIND_MESH, &payload)
    }

    pub(crate) fn push_image(&mut self, data: &[u8]) -> Result<u32, CookedError> {
        let payload = encode_image_blob(data)?;
        self.push_record(KIND_IMAGE, &payload)
    }

    pub(crate) fn push_clip(&mut self, clip: &CookedClip) -> Result<u32, CookedError> {
        let payload = encode_clip_blob(clip)?;
        self.push_record(KIND_CLIP, &payload)
    }

    /// A map's record: its texels in the table, or the name of the file that holds them.
    pub(crate) fn push_image_whole(
        &mut self,
        img: &CookedImage,
    ) -> Result<ImageManifest, CookedError> {
        let blob = if img.shared.is_some() {
            NO_BLOB
        } else {
            self.push_image(&img.data)?
        };
        Ok(ImageManifest {
            width: img.width,
            height: img.height,
            srgb: img.srgb,
            mip_levels: img.mip_levels,
            encoding: img.encoding,
            blob,
            repeat_u: img.repeat_u,
            repeat_v: img.repeat_v,
            filtered: img.filtered,
            anisotropy: img.anisotropy,
            file: img.shared.clone(),
        })
    }

    pub(crate) fn push_drawn(&mut self, drawn: &CookedDrawn) -> Result<DrawnManifest, CookedError> {
        let mut meshes = Vec::with_capacity(drawn.meshes.len());
        for mesh in &drawn.meshes {
            meshes.push(self.push_mesh(mesh)?);
        }
        let mut images = Vec::with_capacity(drawn.images.len());
        for img in &drawn.images {
            images.push(self.push_image_whole(img)?);
        }
        Ok(DrawnManifest {
            parts: drawn.parts.clone(),
            meshes,
            materials: drawn.materials.clone(),
            images,
            sways: drawn.sways.clone(),
        })
    }

    pub(crate) fn push_distant(
        &mut self,
        distant: &[CookedDistant],
    ) -> Result<Vec<DistantManifest>, CookedError> {
        let mut out = Vec::with_capacity(distant.len());
        for piece in distant {
            let mut levels = Vec::with_capacity(piece.levels.len());
            for mesh in &piece.levels {
                levels.push(self.push_mesh(mesh)?);
            }
            out.push(DistantManifest {
                shown: piece.shown,
                skin: piece.skin,
                levels,
            });
        }
        Ok(out)
    }

    pub(crate) fn push_clips(
        &mut self,
        clips: &[CookedClip],
    ) -> Result<Vec<ClipManifest>, CookedError> {
        let mut out = Vec::with_capacity(clips.len());
        for clip in clips {
            let blob = self.push_clip(clip)?;
            out.push(ClipManifest {
                name: clip.name.clone(),
                duration: clip.duration,
                speed: clip.speed,
                looped: clip.looped,
                bones: clip.bones,
                blob,
                shapes: clip.shapes.clone(),
            });
        }
        Ok(out)
    }
}

/// Decoded binary table slices indexed by record number.
pub(crate) struct DecodedTable<'a> {
    records: Vec<(u8, &'a [u8])>,
}

impl<'a> DecodedTable<'a> {
    fn parse(
        bytes: &'a [u8],
        expected_count: usize,
        what: &'static str,
    ) -> Result<Self, CookedError> {
        let mut cursor = Cursor::new(bytes, what);
        let mut records = Vec::with_capacity(expected_count.min(4096));
        for _ in 0..expected_count {
            let kind = cursor.u8()?;
            let len = cursor.u32()? as usize;
            let payload = cursor.take(len)?;
            records.push((kind, payload));
        }
        if cursor.remaining() != 0 {
            return Err(CookedError::Decode {
                what,
                why: format!("{} trailing bytes in binary table", cursor.remaining()),
            });
        }
        Ok(Self { records })
    }

    fn get(
        &self,
        index: u32,
        expected_kind: u8,
        what: &'static str,
    ) -> Result<&'a [u8], CookedError> {
        let Some(&(kind, payload)) = self.records.get(index as usize) else {
            return Err(CookedError::Index {
                what: "binary record",
                index: index as usize,
                len: self.records.len(),
            });
        };
        if kind != expected_kind {
            return Err(CookedError::Decode {
                what,
                why: format!("binary record {index} has kind {kind}, expected {expected_kind}"),
            });
        }
        Ok(payload)
    }

    pub(crate) fn mesh(&self, index: u32, what: &'static str) -> Result<CookedMesh, CookedError> {
        let payload = self.get(index, KIND_MESH, what)?;
        decode_mesh(payload, what)
    }

    /// The map `img` records: with its texels, or naming the file that holds them.
    pub(crate) fn image_whole(
        &self,
        img: ImageManifest,
        what: &'static str,
    ) -> Result<CookedImage, CookedError> {
        let data = if img.file.is_some() {
            Vec::new()
        } else {
            self.image(img.blob, what)?
        };
        Ok(CookedImage {
            width: img.width,
            height: img.height,
            srgb: img.srgb,
            mip_levels: img.mip_levels,
            encoding: img.encoding,
            data,
            repeat_u: img.repeat_u,
            repeat_v: img.repeat_v,
            filtered: img.filtered,
            anisotropy: img.anisotropy,
            shared: img.file,
        })
    }

    pub(crate) fn image(&self, index: u32, what: &'static str) -> Result<Vec<u8>, CookedError> {
        let payload = self.get(index, KIND_IMAGE, what)?;
        decode_image_blob(payload, what)
    }

    pub(crate) fn drawn(
        &self,
        manifest: DrawnManifest,
        what: &'static str,
    ) -> Result<CookedDrawn, CookedError> {
        let mut meshes = Vec::with_capacity(manifest.meshes.len());
        for idx in manifest.meshes {
            meshes.push(self.mesh(idx, what)?);
        }
        let mut images = Vec::with_capacity(manifest.images.len());
        for img in manifest.images {
            images.push(self.image_whole(img, what)?);
        }
        Ok(CookedDrawn {
            parts: manifest.parts,
            meshes,
            materials: manifest.materials,
            images,
            sways: manifest.sways,
        })
    }

    pub(crate) fn distant(
        &self,
        manifest: Vec<DistantManifest>,
        what: &'static str,
    ) -> Result<Vec<CookedDistant>, CookedError> {
        let mut out = Vec::with_capacity(manifest.len());
        for piece in manifest {
            let mut levels = Vec::with_capacity(piece.levels.len());
            for idx in piece.levels {
                levels.push(self.mesh(idx, what)?);
            }
            out.push(CookedDistant {
                shown: piece.shown,
                skin: piece.skin,
                levels,
            });
        }
        Ok(out)
    }

    pub(crate) fn clips(
        &self,
        manifest: Vec<ClipManifest>,
        what: &'static str,
    ) -> Result<Vec<CookedClip>, CookedError> {
        let mut out = Vec::with_capacity(manifest.len());
        for item in manifest {
            let payload = self.get(item.blob, KIND_CLIP, what)?;
            let tracks = decode_clip_blob(payload, item.bones, what)?;
            out.push(CookedClip {
                name: item.name,
                duration: item.duration,
                speed: item.speed,
                looped: item.looped,
                bones: item.bones,
                rotations: tracks.rotations,
                pelvis_offsets: tracks.pelvis_offsets,
                travel: tracks.travel,
                contacts: tracks.contacts,
                shapes: item.shapes,
            });
        }
        Ok(out)
    }
}

/// Write a unified Ashlar cooked container: 12-byte identifier, u32 LE version,
/// u64 LE manifest length + RON manifest, u64 LE record count, u64 LE table length + table.
pub(crate) fn write_container<M: Serialize>(
    identifier: &[u8; 12],
    version: u32,
    manifest: &M,
    table: &BinaryTable,
) -> Result<Vec<u8>, CookedError> {
    let pretty = ron::ser::PrettyConfig::default()
        .indentor(" ")
        .compact_arrays(true);
    let manifest_text = ron::ser::to_string_pretty(manifest, pretty)
        .map_err(|err| CookedError::Encode(err.to_string()))?;
    let manifest_bytes = manifest_text.as_bytes();
    let mut out = Vec::with_capacity(40 + manifest_bytes.len() + table.records.len());
    out.extend_from_slice(identifier);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&(manifest_bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(manifest_bytes);
    out.extend_from_slice(&u64::from(table.count).to_le_bytes());
    out.extend_from_slice(&(table.records.len() as u64).to_le_bytes());
    out.extend_from_slice(&table.records);
    Ok(out)
}

/// Open and parse a unified Ashlar cooked container into its RON manifest and binary table.
pub(crate) fn open_container<'a, M: DeserializeOwned>(
    bytes: &'a [u8],
    identifier: &[u8; 12],
    version: u32,
    what: &'static str,
) -> Result<(M, DecodedTable<'a>), CookedError> {
    let (magic, rest) = bytes
        .split_at_checked(12)
        .ok_or(CookedError::Magic { what })?;
    if magic != identifier {
        return Err(CookedError::Magic { what });
    }
    let (ver_bytes, rest) = rest
        .split_at_checked(4)
        .ok_or(CookedError::Magic { what })?;
    let found = u32::from_le_bytes([ver_bytes[0], ver_bytes[1], ver_bytes[2], ver_bytes[3]]);
    if found != version {
        return Err(CookedError::Version {
            what,
            found,
            expected: version,
        });
    }
    let mut cursor = Cursor::new(rest, what);
    let manifest_len = cursor.len_u64()?;
    let manifest_bytes = cursor.take(manifest_len)?;
    let manifest_str = std::str::from_utf8(manifest_bytes).map_err(|err| CookedError::Decode {
        what,
        why: err.to_string(),
    })?;
    let manifest: M = ron::from_str(manifest_str).map_err(|err| CookedError::Decode {
        what,
        why: err.to_string(),
    })?;
    let count = cursor.len_u64()?;
    let table_len = cursor.len_u64()?;
    let table_bytes = cursor.take(table_len)?;
    if cursor.remaining() != 0 {
        return Err(CookedError::Decode {
            what,
            why: format!(
                "{} trailing bytes after the binary table",
                cursor.remaining()
            ),
        });
    }
    // A record is at least five bytes, so a count beyond that is not a table.
    if count > table_len / 5 {
        return Err(CookedError::Decode {
            what,
            why: format!("{count} records cannot fit in {table_len} bytes"),
        });
    }
    let table = DecodedTable::parse(table_bytes, count, what)?;
    Ok((manifest, table))
}

// ---------------------------------------------------------------------------
// Mesh binary codec (`meshopt` vertex/index streams + sparse quantized morphs)
// ---------------------------------------------------------------------------

fn write_stream<T>(out: &mut Vec<u8>, data: &[T]) -> Result<(), CookedError> {
    let encoded = meshopt::encode_vertex_buffer(data)
        .map_err(|err| CookedError::Encode(format!("meshopt vertex encode: {err:?}")))?;
    let len = u32::try_from(encoded.len())
        .map_err(|_| CookedError::Encode("encoded vertex stream exceeds 4 GiB".into()))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&encoded);
    Ok(())
}

/// Most vertex bytes one byte of a `meshopt` vertex stream can stand for: a block of up to
/// 256 vertices spends at least two bits a byte of a vertex, even when that byte is zero.
const MESHOPT_VERTEX_BYTES_PER_BYTE: usize = 1024;

fn read_stream<T: Default + Clone>(
    cursor: &mut Cursor<'_>,
    count: usize,
    what: &'static str,
) -> Result<Vec<T>, CookedError> {
    let len = cursor.u32()? as usize;
    let bytes = cursor.take(len)?;
    // The decoder allocates `count` vertices before it reads a byte, so the count is held
    // against what the stream could hold first.
    let wanted = count.saturating_mul(size_of::<T>());
    if wanted as u64 > MAX_DECODED_BYTES
        || wanted > (len + 64).saturating_mul(MESHOPT_VERTEX_BYTES_PER_BYTE)
    {
        return Err(CookedError::Decode {
            what,
            why: format!("{count} vertices cannot be in a stream of {len} bytes"),
        });
    }
    meshopt::decode_vertex_buffer(bytes, count).map_err(|err| CookedError::Decode {
        what,
        why: format!("meshopt vertex decode: {err:?}"),
    })
}

fn encode_mesh(mesh: &CookedMesh) -> Result<Vec<u8>, CookedError> {
    let vcount = u32::try_from(mesh.positions.len())
        .map_err(|_| CookedError::Encode("mesh vertex count exceeds u32".into()))?;
    let icount = u32::try_from(mesh.indices.len())
        .map_err(|_| CookedError::Encode("mesh index count exceeds u32".into()))?;
    let wide = mesh.positions.len() > usize::from(u16::MAX);
    let mut flags = 0u32;
    if wide {
        flags |= MESH_WIDE_INDICES;
    }
    if !mesh.tangents.is_empty() {
        flags |= MESH_HAS_TANGENTS;
    }
    if !mesh.uvs.is_empty() {
        flags |= MESH_HAS_UVS;
    }
    if !mesh.colors.is_empty() {
        flags |= MESH_HAS_COLORS;
    }
    if !mesh.joint_indices.is_empty() {
        flags |= MESH_HAS_SKIN;
    }
    if !mesh.morphs.is_empty() {
        flags |= MESH_HAS_MORPHS;
    }

    let mut out = Vec::with_capacity(64 + mesh.positions.len() * 16);
    out.extend_from_slice(&vcount.to_le_bytes());
    out.extend_from_slice(&icount.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());

    if vcount > 0 {
        write_stream(&mut out, &mesh.positions)?;
        if mesh.normals.len() == mesh.positions.len() {
            write_stream(&mut out, &mesh.normals)?;
        } else {
            let zeros = vec![[0.0_f32; 3]; mesh.positions.len()];
            write_stream(&mut out, &zeros)?;
        }
        if flags & MESH_HAS_TANGENTS != 0 {
            write_stream(&mut out, &mesh.tangents)?;
        }
        if flags & MESH_HAS_UVS != 0 {
            write_stream(&mut out, &mesh.uvs)?;
        }
        if flags & MESH_HAS_COLORS != 0 {
            write_stream(&mut out, &mesh.colors)?;
        }
        if flags & MESH_HAS_SKIN != 0 {
            write_stream(&mut out, &mesh.joint_indices)?;
            write_stream(&mut out, &mesh.joint_weights)?;
        }
    }

    if icount > 0 {
        let encoded_idx = meshopt::encode_index_buffer(&mesh.indices, mesh.positions.len())
            .map_err(|err| CookedError::Encode(format!("meshopt index encode: {err:?}")))?;
        let idx_len = u32::try_from(encoded_idx.len())
            .map_err(|_| CookedError::Encode("encoded index stream exceeds 4 GiB".into()))?;
        out.extend_from_slice(&idx_len.to_le_bytes());
        out.extend_from_slice(&encoded_idx);
    }

    if flags & MESH_HAS_MORPHS != 0 {
        let morph_count = u32::try_from(mesh.morphs.len())
            .map_err(|_| CookedError::Encode("morph count exceeds u32".into()))?;
        out.extend_from_slice(&morph_count.to_le_bytes());
        for morph in &mesh.morphs {
            encode_sparse_morph(&mut out, morph)?;
        }
    }

    Ok(out)
}

fn decode_mesh(bytes: &[u8], what: &'static str) -> Result<CookedMesh, CookedError> {
    let mut cursor = Cursor::new(bytes, what);
    let vcount = cursor.u32()? as usize;
    let icount = cursor.u32()? as usize;
    let flags = cursor.u32()?;

    let (positions, normals, tangents, uvs, colors, joint_indices, joint_weights) = if vcount > 0 {
        let positions: Vec<[f32; 3]> = read_stream(&mut cursor, vcount, what)?;
        let normals: Vec<[f32; 3]> = read_stream(&mut cursor, vcount, what)?;
        let tangents = if flags & MESH_HAS_TANGENTS != 0 {
            read_stream(&mut cursor, vcount, what)?
        } else {
            Vec::new()
        };
        let uvs = if flags & MESH_HAS_UVS != 0 {
            read_stream(&mut cursor, vcount, what)?
        } else {
            Vec::new()
        };
        let colors = if flags & MESH_HAS_COLORS != 0 {
            read_stream(&mut cursor, vcount, what)?
        } else {
            Vec::new()
        };
        let (ji, jw) = if flags & MESH_HAS_SKIN != 0 {
            (
                read_stream(&mut cursor, vcount, what)?,
                read_stream(&mut cursor, vcount, what)?,
            )
        } else {
            (Vec::new(), Vec::new())
        };
        (positions, normals, tangents, uvs, colors, ji, jw)
    } else {
        (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    };

    let indices = if icount > 0 {
        let idx_len = cursor.u32()? as usize;
        let idx_bytes = cursor.take(idx_len)?;
        // The decoder asserts whole triangles and writes three indices a step, and it
        // spends at least one byte a triangle, so both are checked before it runs.
        if !icount.is_multiple_of(3) || icount / 3 > idx_len {
            return Err(CookedError::Decode {
                what,
                why: format!("{icount} indices cannot be in a stream of {idx_len} bytes"),
            });
        }
        if flags & MESH_WIDE_INDICES == 0 {
            meshopt::decode_index_buffer::<u16>(idx_bytes, icount)
                .map_err(|err| CookedError::Decode {
                    what,
                    why: format!("meshopt u16 index decode: {err:?}"),
                })?
                .into_iter()
                .map(u32::from)
                .collect()
        } else {
            meshopt::decode_index_buffer::<u32>(idx_bytes, icount).map_err(|err| {
                CookedError::Decode {
                    what,
                    why: format!("meshopt u32 index decode: {err:?}"),
                }
            })?
        }
    } else {
        Vec::new()
    };

    let morphs = if flags & MESH_HAS_MORPHS != 0 {
        decode_morphs(&mut cursor, vcount, what)?
    } else {
        Vec::new()
    };
    if cursor.remaining() != 0 {
        return Err(CookedError::Decode {
            what,
            why: format!("{} trailing bytes in a mesh", cursor.remaining()),
        });
    }

    Ok(CookedMesh {
        positions,
        normals,
        tangents,
        uvs,
        colors,
        joint_indices,
        joint_weights,
        indices,
        morphs,
    })
}

/// Reads a mesh's morphs, each as many deltas as the mesh has vertices.
fn decode_morphs(
    cursor: &mut Cursor<'_>,
    vcount: usize,
    what: &'static str,
) -> Result<Vec<CookedMorph>, CookedError> {
    let morph_count = cursor.u32()? as usize;
    // Each morph is written whole, a position and a normal a vertex once decoded.
    let each = vcount.saturating_mul(24) as u64;
    if morph_count.saturating_mul(12) > cursor.remaining()
        || (morph_count as u64).saturating_mul(each) > MAX_DECODED_BYTES
    {
        return Err(CookedError::Decode {
            what,
            why: format!("{morph_count} morphs of {vcount} vertices are too many"),
        });
    }
    let mut morphs = Vec::with_capacity(morph_count);
    for _ in 0..morph_count {
        morphs.push(decode_sparse_morph(cursor, vcount, what)?);
    }
    Ok(morphs)
}

/// Quantize a morph target sparsely: only vertices with non-trivial position or normal
/// deltas are written, using `i16` scaled by per-target peak magnitude.
fn encode_sparse_morph(out: &mut Vec<u8>, morph: &CookedMorph) -> Result<(), CookedError> {
    let name_bytes = morph.name.as_bytes();
    let name_len = u32::try_from(name_bytes.len())
        .map_err(|_| CookedError::Encode("morph name exceeds u32".into()))?;
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(name_bytes);

    if morph.positions.len() != morph.normals.len() {
        return Err(CookedError::Encode(format!(
            "morph `{}` has {} position and {} normal deltas",
            morph.name,
            morph.positions.len(),
            morph.normals.len()
        )));
    }
    let len = morph.positions.len();
    let mut pos_max = 0.0_f32;
    let mut norm_max = 0.0_f32;
    let mut active: Vec<u32> = Vec::new();
    for i in 0..len {
        let dp = morph.positions[i];
        let dn = morph.normals[i];
        let p_mag = dp[0].abs().max(dp[1].abs()).max(dp[2].abs());
        let n_mag = dn[0].abs().max(dn[1].abs()).max(dn[2].abs());
        if p_mag > 1e-6 || n_mag > 1e-5 {
            pos_max = pos_max.max(p_mag);
            norm_max = norm_max.max(n_mag);
            active.push(u32::try_from(i).unwrap_or(u32::MAX));
        }
    }
    let count = u32::try_from(active.len())
        .map_err(|_| CookedError::Encode("sparse morph count exceeds u32".into()))?;
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&pos_max.to_le_bytes());
    out.extend_from_slice(&norm_max.to_le_bytes());

    let quant = |v: f32, scale: f32| -> i16 {
        if scale <= 0.0 {
            0
        } else {
            ((v / scale).clamp(-1.0, 1.0) * 32_767.0).round() as i16
        }
    };
    for &idx in &active {
        out.extend_from_slice(&idx.to_le_bytes());
        let dp = morph.positions[idx as usize];
        let dn = morph.normals[idx as usize];
        for c in dp {
            out.extend_from_slice(&quant(c, pos_max).to_le_bytes());
        }
        for c in dn {
            out.extend_from_slice(&quant(c, norm_max).to_le_bytes());
        }
    }
    Ok(())
}

fn decode_sparse_morph(
    cursor: &mut Cursor<'_>,
    vcount: usize,
    what: &'static str,
) -> Result<CookedMorph, CookedError> {
    let name_len = cursor.u32()? as usize;
    let name_bytes = cursor.take(name_len)?;
    let name = std::str::from_utf8(name_bytes)
        .map_err(|err| CookedError::Decode {
            what,
            why: err.to_string(),
        })?
        .to_owned();
    let sparse_count = cursor.u32()? as usize;
    let pos_max = cursor.f32()?;
    let norm_max = cursor.f32()?;
    if !pos_max.is_finite() || !norm_max.is_finite() || pos_max < 0.0 || norm_max < 0.0 {
        return Err(CookedError::Decode {
            what,
            why: "non-finite morph scale".into(),
        });
    }
    let mut positions = vec![[0.0_f32; 3]; vcount];
    let mut normals = vec![[0.0_f32; 3]; vcount];
    let dequant = |q: i16, scale: f32| f32::from(q) / 32_767.0 * scale;
    for _ in 0..sparse_count {
        let idx = cursor.u32()? as usize;
        if idx >= vcount {
            return Err(CookedError::Index {
                what: "morph vertex",
                index: idx,
                len: vcount,
            });
        }
        let qp = [cursor.i16()?, cursor.i16()?, cursor.i16()?];
        let qn = [cursor.i16()?, cursor.i16()?, cursor.i16()?];
        positions[idx] = qp.map(|q| dequant(q, pos_max));
        normals[idx] = qn.map(|q| dequant(q, norm_max));
    }
    Ok(CookedMorph {
        name,
        positions,
        normals,
    })
}

// ---------------------------------------------------------------------------
// Image binary blob codec (optional zstd, bounded decode)
// ---------------------------------------------------------------------------

#[allow(
    clippy::unnecessary_wraps,
    reason = "returns Result when the `encode` feature compresses with zstd"
)]
fn encode_image_blob(data: &[u8]) -> Result<Vec<u8>, CookedError> {
    #[cfg(feature = "encode")]
    if data.len() >= 64 {
        let compressed =
            zstd::bulk::compress(data, 9).map_err(|err| CookedError::Encode(err.to_string()))?;
        if compressed.len() < data.len() {
            let mut out = Vec::with_capacity(1 + compressed.len());
            out.push(IMAGE_ZSTD);
            out.extend_from_slice(&compressed);
            return Ok(out);
        }
    }
    let mut out = Vec::with_capacity(1 + data.len());
    out.push(IMAGE_RAW);
    out.extend_from_slice(data);
    Ok(out)
}

/// Unpacks a zstd frame of at most [`MAX_DECODED_BYTES`] with the C library, into a buffer
/// of the size the frame says it holds. A frame that does not say is read as a stream.
#[cfg(feature = "zstd_c")]
fn decompress(payload: &[u8], what: &'static str) -> Result<Vec<u8>, CookedError> {
    let bad = |why: String| CookedError::Decompress { what, why };
    let Ok(Some(size)) = zstd::zstd_safe::get_frame_content_size(payload) else {
        let stream =
            zstd::stream::read::Decoder::new(payload).map_err(|err| bad(err.to_string()))?;
        return bounded(stream, what);
    };
    if size > MAX_DECODED_BYTES {
        return Err(bad("image blob exceeded maximum decoded size".into()));
    }
    let size = usize::try_from(size).map_err(|err| bad(err.to_string()))?;
    zstd::bulk::decompress(payload, size).map_err(|err| bad(err.to_string()))
}

/// Unpacks a zstd frame of at most [`MAX_DECODED_BYTES`] in pure Rust.
#[cfg(not(feature = "zstd_c"))]
fn decompress(payload: &[u8], what: &'static str) -> Result<Vec<u8>, CookedError> {
    let stream = ruzstd::decoding::StreamingDecoder::new(payload).map_err(|err| {
        CookedError::Decompress {
            what,
            why: format!("{err:?}"),
        }
    })?;
    bounded(stream, what)
}

/// Reads all of `stream`, unless it is more than [`MAX_DECODED_BYTES`].
fn bounded(stream: impl Read, what: &'static str) -> Result<Vec<u8>, CookedError> {
    let bad = |why: String| CookedError::Decompress { what, why };
    let mut raw = Vec::new();
    stream
        .take(MAX_DECODED_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|err| bad(err.to_string()))?;
    if raw.len() as u64 > MAX_DECODED_BYTES {
        return Err(bad("image blob exceeded maximum decoded size".into()));
    }
    Ok(raw)
}

fn decode_image_blob(bytes: &[u8], what: &'static str) -> Result<Vec<u8>, CookedError> {
    let (&kind, payload) = bytes.split_first().ok_or_else(|| CookedError::Decode {
        what,
        why: "empty image blob".into(),
    })?;
    match kind {
        IMAGE_RAW => Ok(payload.to_vec()),
        IMAGE_ZSTD => decompress(payload, what),
        other => Err(CookedError::Decode {
            what,
            why: format!("unknown image blob codec {other}"),
        }),
    }
}

// ---------------------------------------------------------------------------
// Clip binary codec (static-track stripping + smallest-three 48-bit quats)
// ---------------------------------------------------------------------------

/// Bit of a contact byte for the left foot down.
const CONTACT_LEFT: u8 = 1 << 0;
/// Bit of a contact byte for the right foot down.
const CONTACT_RIGHT: u8 = 1 << 1;

/// Writes a clip: frame, travel and contact counts, then each bone's track, the pelvis
/// offsets, the travel and the contacts.
///
/// A bone is written once when every frame packs to the same [`PackedQuat`] code, so a
/// track is static only when it moves less than the codec can show, about `1e-4` rad
/// (0.006°) at most, judged over every frame; a slow sway of a hundredth of a degree is
/// kept.
fn encode_clip_blob(clip: &CookedClip) -> Result<Vec<u8>, CookedError> {
    let bones = usize::from(clip.bones);
    let frames = clip.pelvis_offsets.len();
    if clip.rotations.len() != frames * bones {
        return Err(CookedError::Encode(format!(
            "clip `{}` rotation count {} does not match {} frames × {} bones",
            clip.name,
            clip.rotations.len(),
            frames,
            bones
        )));
    }
    if !clip.contacts.is_empty() && clip.contacts.len() != frames {
        return Err(CookedError::Encode(format!(
            "clip `{}` has {} contact flags for {} frames",
            clip.name,
            clip.contacts.len(),
            frames
        )));
    }
    let count = |len: usize| {
        u32::try_from(len).map_err(|_| CookedError::Encode("clip count exceeds u32".into()))
    };
    let mut out = Vec::with_capacity(16 + frames * 16 + bones * 7);
    out.extend_from_slice(&count(frames)?.to_le_bytes());
    out.extend_from_slice(&count(clip.travel.len())?.to_le_bytes());
    out.extend_from_slice(&count(clip.contacts.len())?.to_le_bytes());

    let mut track = Vec::with_capacity(frames);
    for bone in 0..bones {
        track.clear();
        track.extend(
            (0..frames)
                .map(|f| PackedQuat::encode(Quat::from_array(clip.rotations[f * bones + bone]))),
        );
        match track.first() {
            Some(first) if track.iter().any(|code| code != first) => {
                out.push(0);
                for code in &track {
                    out.extend_from_slice(&code.0);
                }
            }
            first => {
                out.push(1);
                out.extend_from_slice(&first.copied().unwrap_or(PackedQuat::IDENTITY).0);
            }
        }
    }

    for offset in &clip.pelvis_offsets {
        for c in offset {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for &t in &clip.travel {
        out.extend_from_slice(&t.to_le_bytes());
    }
    for &[left, right] in &clip.contacts {
        out.push(if left { CONTACT_LEFT } else { 0 } | if right { CONTACT_RIGHT } else { 0 });
    }
    Ok(out)
}

/// A clip's tracks as [`decode_clip_blob`] reads them.
struct ClipTracks {
    rotations: Vec<[f32; 4]>,
    pelvis_offsets: Vec<[f32; 3]>,
    travel: Vec<f32>,
    contacts: Vec<[bool; 2]>,
}

fn decode_clip_blob(
    bytes: &[u8],
    bones_u16: u16,
    what: &'static str,
) -> Result<ClipTracks, CookedError> {
    let mut cursor = Cursor::new(bytes, what);
    let frames = cursor.u32()? as usize;
    let travel_len = cursor.u32()? as usize;
    let contacts_len = cursor.u32()? as usize;
    let bones = usize::from(bones_u16);
    let bad = |why: String| CookedError::Decode { what, why };

    // Every count is held against the bytes that are left before anything is allocated:
    // each frame has a pelvis offset of twelve bytes, each bone at least seven.
    let fixed = frames
        .checked_mul(12)
        .and_then(|n| n.checked_add(travel_len.checked_mul(4)?))
        .and_then(|n| n.checked_add(contacts_len))
        .and_then(|n| n.checked_add(bones.checked_mul(7)?))
        .ok_or_else(|| bad("clip counts overflow".into()))?;
    if fixed > cursor.remaining() {
        return Err(bad(format!(
            "clip of {frames} frames and {bones} bones needs {fixed} bytes, {} are left",
            cursor.remaining()
        )));
    }
    if (travel_len != 0 && travel_len != frames) || (contacts_len != 0 && contacts_len != frames) {
        return Err(bad(format!(
            "clip of {frames} frames has {travel_len} travel and {contacts_len} contact entries"
        )));
    }
    let total_rots = frames
        .checked_mul(bones)
        .filter(|&n| (n as u64).saturating_mul(16) <= MAX_DECODED_BYTES)
        .ok_or_else(|| {
            bad(format!(
                "clip of {frames} frames by {bones} bones is too large"
            ))
        })?;

    let mut rotations = vec![[0.0, 0.0, 0.0, 1.0]; total_rots];
    let code = |cursor: &mut Cursor<'_>| -> Result<[f32; 4], CookedError> {
        let raw = cursor.take(6)?;
        let mut bytes = [0u8; 6];
        bytes.copy_from_slice(raw);
        Ok(PackedQuat(bytes).decode().to_array())
    };
    for bone in 0..bones {
        match cursor.u8()? {
            1 => {
                let q = code(&mut cursor)?;
                for f in 0..frames {
                    rotations[f * bones + bone] = q;
                }
            }
            0 => {
                for f in 0..frames {
                    rotations[f * bones + bone] = code(&mut cursor)?;
                }
            }
            flag => return Err(bad(format!("invalid clip track flag {flag}"))),
        }
    }

    let mut pelvis_offsets = Vec::with_capacity(frames);
    for _ in 0..frames {
        pelvis_offsets.push([cursor.f32()?, cursor.f32()?, cursor.f32()?]);
    }
    let mut travel = Vec::with_capacity(travel_len);
    for _ in 0..travel_len {
        travel.push(cursor.f32()?);
    }
    let mut contacts = Vec::with_capacity(contacts_len);
    for _ in 0..contacts_len {
        let flags = cursor.u8()?;
        if flags & !(CONTACT_LEFT | CONTACT_RIGHT) != 0 {
            return Err(bad(format!("invalid contact flags {flags:#x}")));
        }
        contacts.push([flags & CONTACT_LEFT != 0, flags & CONTACT_RIGHT != 0]);
    }
    if cursor.remaining() != 0 {
        return Err(bad(format!(
            "{} trailing bytes in clip",
            cursor.remaining()
        )));
    }
    Ok(ClipTracks {
        rotations,
        pelvis_offsets,
        travel,
        contacts,
    })
}

// ---------------------------------------------------------------------------
// Bounds-checked little-endian cursor
// ---------------------------------------------------------------------------

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    what: &'static str,
}

impl<'a> Cursor<'a> {
    const fn new(bytes: &'a [u8], what: &'static str) -> Self {
        Self { bytes, at: 0, what }
    }

    const fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], CookedError> {
        let end = self
            .at
            .checked_add(len)
            .ok_or_else(|| CookedError::Decode {
                what: self.what,
                why: "integer overflow reading length".into(),
            })?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| CookedError::Decode {
                what: self.what,
                why: format!("truncated payload: needed {len}, have {}", self.remaining()),
            })?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, CookedError> {
        Ok(self.take(1)?[0])
    }

    fn i16(&mut self) -> Result<i16, CookedError> {
        let b = self.take(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, CookedError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32, CookedError> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn len_u64(&mut self) -> Result<usize, CookedError> {
        let b = self.take(8)?;
        let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        usize::try_from(n).map_err(|_| CookedError::Decode {
            what: self.what,
            why: "section length exceeds platform address space".into(),
        })
    }
}

/// Canonicalize `-0.0` to `+0.0` before hashing so identical geometry never hashes differently.
#[inline]
pub(crate) fn canonical_f32_bits(value: f32) -> [u8; 4] {
    let clean = if value == 0.0 { 0.0_f32 } else { value };
    clean.to_bits().to_le_bytes()
}

/// Validate a safe relative asset path beside or beneath a cooked file (rejects empty,
/// leading `/`, `\`, `#`, `:`, `.`, and `..`).
pub(crate) fn validate_relative_path(name: &str) -> Result<(), CookedError> {
    let leaves = name.is_empty()
        || name.starts_with('/')
        || name.contains(['\\', '#', ':'])
        || name
            .split('/')
            .any(|step| step.is_empty() || step == "." || step == "..");
    if leaves {
        Err(CookedError::Name(name.to_owned()))
    } else {
        Ok(())
    }
}

/// Check that a [`CookedPart`] matches its referenced mesh's morph count.
pub(crate) fn check_part_morphs(part: &CookedPart, mesh: &CookedMesh) -> Result<(), CookedError> {
    if usize::from(part.morph_weights) != mesh.morphs.len() {
        return Err(CookedError::Index {
            what: "morph target",
            index: usize::from(part.morph_weights),
            len: mesh.morphs.len(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh() -> CookedMesh {
        CookedMesh {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
            ..CookedMesh::default()
        }
    }

    fn with_u32(mut bytes: Vec<u8>, at: usize, value: u32) -> Vec<u8> {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    }

    #[test]
    fn a_mesh_record_with_counts_its_bytes_cannot_hold_is_refused_before_decoding() {
        let bytes = encode_mesh(&mesh()).expect("it encodes");
        decode_mesh(&bytes, "body").expect("the record as written reads");
        // An index count that is not whole triangles would trip the decoder's assert.
        for icount in [4, 5, 1] {
            let bent = with_u32(bytes.clone(), 4, icount);
            assert!(decode_mesh(&bent, "body").is_err(), "{icount} indices");
        }
        // Counts far past what the record holds are refused, not allocated.
        let huge = with_u32(bytes.clone(), 0, u32::MAX);
        assert!(decode_mesh(&huge, "body").is_err());
        let many = with_u32(bytes.clone(), 4, 3 * 1_000_000);
        assert!(decode_mesh(&many, "body").is_err());
        let mut longer = bytes;
        longer.push(0);
        assert!(decode_mesh(&longer, "body").is_err(), "a trailing byte");
    }

    #[test]
    fn a_morph_count_past_the_record_is_refused() {
        let mut mesh = mesh();
        mesh.morphs.push(CookedMorph {
            name: "a".into(),
            positions: vec![[0.0, 0.1, 0.0]; 3],
            normals: vec![[0.0; 3]; 3],
        });
        let bytes = encode_mesh(&mesh).expect("it encodes");
        decode_mesh(&bytes, "body").expect("the record as written reads");
        // The morph count sits right after the index stream; find it as the only `1u32`
        // after which the morph's name follows.
        let at = bytes
            .windows(9)
            .position(|w| w == [1, 0, 0, 0, 1, 0, 0, 0, b'a'])
            .expect("the morph count");
        let bent = with_u32(bytes, at, u32::MAX);
        assert!(decode_mesh(&bent, "body").is_err());
    }

    #[test]
    fn a_clip_record_with_counts_its_bytes_cannot_hold_is_refused() {
        let clip = CookedClip {
            name: "idle".into(),
            duration: 1.0 / 30.0,
            speed: 0.0,
            looped: true,
            bones: 2,
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; 4],
            pelvis_offsets: vec![[0.0; 3]; 2],
            travel: Vec::new(),
            contacts: vec![[true, false]; 2],
            shapes: Vec::new(),
        };
        let bytes = encode_clip_blob(&clip).expect("it encodes");
        decode_clip_blob(&bytes, 2, "motion").expect("the record as written reads");
        for (at, value) in [(0, u32::MAX), (0, 3), (4, 1), (8, u32::MAX), (8, 1)] {
            let bent = with_u32(bytes.clone(), at, value);
            assert!(
                decode_clip_blob(&bent, 2, "motion").is_err(),
                "{value} at {at}"
            );
        }
        assert!(
            decode_clip_blob(&bytes, u16::MAX, "motion").is_err(),
            "more bones than bytes"
        );
        let mut flags = bytes.clone();
        *flags.last_mut().expect("a contact byte") = 0x04;
        assert!(
            decode_clip_blob(&flags, 2, "motion").is_err(),
            "unknown contact bits"
        );
        let mut longer = bytes;
        longer.push(0);
        assert!(
            decode_clip_blob(&longer, 2, "motion").is_err(),
            "a trailing byte"
        );
    }

    #[cfg(feature = "encode")]
    #[test]
    fn a_packed_image_reads_back_and_one_cut_short_is_refused() {
        let texels: Vec<u8> = (0..40_000_u32).map(|at| (at / 97) as u8).collect();
        let packed = encode_image_blob(&texels).expect("it packs");
        assert_eq!(packed[0], IMAGE_ZSTD);
        assert_eq!(
            decode_image_blob(&packed, "body").expect("it reads"),
            texels
        );
        assert!(decode_image_blob(&packed[..packed.len() / 2], "body").is_err());
        // A frame that says it holds more than any map may is refused before it is read.
        let mut huge = vec![IMAGE_ZSTD, 0x28, 0xb5, 0x2f, 0xfd, 0xe0];
        huge.extend_from_slice(&(MAX_DECODED_BYTES * 4).to_le_bytes());
        huge.extend_from_slice(&packed[14..]);
        assert!(decode_image_blob(&huge, "body").is_err());
    }

    #[test]
    fn a_table_count_past_its_bytes_is_refused() {
        let mut table = BinaryTable::default();
        table.push_mesh(&mesh()).expect("it encodes");
        let bytes = write_container(b"ABCDEFGHIJKL", 1, &(), &table).expect("it writes");
        let ((), read): ((), _) =
            open_container(&bytes, b"ABCDEFGHIJKL", 1, "body").expect("it reads");
        read.mesh(0, "body").expect("its mesh");
        let manifest_end = bytes.len() - table.records.len() - 16;
        let mut bent = bytes.clone();
        bent[manifest_end..manifest_end + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(open_container::<()>(&bent, b"ABCDEFGHIJKL", 1, "body").is_err());
        let mut longer = bytes;
        longer.push(0);
        assert!(open_container::<()>(&longer, b"ABCDEFGHIJKL", 1, "body").is_err());
    }
}
