//! Compact binary `.bodypack` format for canonical parametric humanoids.
//!
//! Layout:
//! - Magic: `b"MHPK"` (4 bytes)
//! - Format version: `u32` LE (currently `1`)
//! - Compression flag: `u8` (`0` = raw, `1` = zstd)
//! - BLAKE3 digest of uncompressed payload (32 bytes)
//! - Uncompressed payload length: `u32` LE
//! - Payload bytes (little-endian deterministic binary layout)
//!
//! Runtime decoding uses pure-Rust `ruzstd` so game binaries never pull C zstd.
//! Writing compressed packs is gated behind the `encode` feature.

use std::io::Read;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::mask::BodyRegion;

/// File magic header for `.bodypack` archives.
pub const BODY_PACK_MAGIC: [u8; 4] = *b"MHPK";
/// Current `.bodypack` binary format version.
pub const BODY_PACK_VERSION: u32 = 2;

/// Errors returned when decoding or encoding a `.bodypack` archive.
#[derive(Debug, Error)]
pub enum PackError {
    /// Header magic did not match `MHPK`.
    #[error("invalid .bodypack magic header")]
    InvalidMagic,
    /// Format version is unsupported.
    #[error("unsupported .bodypack version {0} (expected {BODY_PACK_VERSION})")]
    UnsupportedVersion(u32),
    /// Unknown compression mode tag.
    #[error("unsupported .bodypack compression tag {0}")]
    UnsupportedCompression(u8),
    /// Stored BLAKE3 digest did not match decoded payload.
    #[error("corrupted .bodypack payload: BLAKE3 checksum mismatch")]
    ChecksumMismatch,
    /// Decompression failed.
    #[error("failed to decompress .bodypack payload: {0}")]
    Decompress(String),
    /// Truncated or invalid binary stream.
    #[error("malformed .bodypack payload: {0}")]
    Malformed(String),
}

/// Complete canonical parametric humanoid core loaded from a `.bodypack`.
#[derive(Clone, Debug)]
pub struct BodyPack {
    /// Human-readable pack identifier (e.g. `"makehuman-hm08-anny"` or `"synthetic-v1"`).
    pub name: String,
    /// License metadata string (e.g. `"CC0-1.0 AND Apache-2.0"`).
    pub license: String,
    /// Canonical neutral rest mesh (quads or triangles).
    pub mesh: CanonicalMesh,
    /// Sparse quantized morph targets (identity phenotypes, `ARKit` expressions, correctives).
    pub morphs: Vec<MorphTargetDef>,
    /// Landmark-driven skeleton definition.
    pub bones: Vec<BoneTemplate>,
    /// Canonical equipment attachment sockets.
    pub sockets: Vec<SocketTemplate>,
    /// Auto-fitted capsule collider definitions.
    pub colliders: Vec<ColliderTemplate>,
    /// Optional left & right eyeball landmark definitions (from `helper-l/r-eye`).
    pub eyes: Option<[EyeTemplate; 2]>,
    /// Optional auxiliary canonical submeshes sharing `mesh.positions` (e.g. teeth, tongue).
    pub aux_submeshes: Vec<AuxSubmeshTemplate>,
}

/// Landmark rule computing an eyeball's deformed center and radius.
#[derive(Clone, Debug)]
pub struct EyeTemplate {
    /// Parent skeleton bone index (typically `head`).
    pub bone: u16,
    /// Canonical vertex indices belonging to the eyeball helper sphere.
    pub vertices: Vec<u32>,
}

/// Auxiliary anatomical submesh sharing `CanonicalMesh::positions` (teeth, tongue).
#[derive(Clone, Debug)]
pub struct AuxSubmeshTemplate {
    /// Submesh name (e.g. `"teeth"`, `"tongue"`).
    pub name: String,
    /// Material key (e.g. `"anatomy:teeth"`, `"anatomy:tongue"`).
    pub material_key: String,
    /// Quad indices referencing `CanonicalMesh::positions`.
    pub quads: Vec<[u32; 4]>,
}

/// Canonical neutral base cage (topology shared by all morphs and garments).
#[derive(Clone, Debug)]
pub struct CanonicalMesh {
    /// Neutral rest positions (Y-up, +Z forward, metres; feet at `y = 0`).
    pub positions: Vec<Vec3>,
    /// Canonical UV0 coordinates.
    pub uvs: Vec<Vec2>,
    /// Quad indices (`[a, b, c, d]`, CCW). Degenerate quads (`c == d`) are triangles.
    pub quads: Vec<[u32; 4]>,
    /// One [`BodyRegion`] tag per quad face.
    pub face_regions: Vec<BodyRegion>,
    /// Per-vertex skinning joint indices (up to 4 influences).
    pub joint_indices: Vec<[u16; 4]>,
    /// Per-vertex skinning joint weights (normalized to sum to 1.0).
    pub joint_weights: Vec<[f32; 4]>,
}

/// Semantic category of a morph target.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MorphCategory {
    /// Baked once on CPU during character generation (phenotypes, facial sculpt).
    Identity = 0,
    /// Preserved as live GPU / glTF runtime morph target (`ARKit` 52 facial shapes).
    Expression = 1,
    /// Pose-space corrective shape (shoulders, elbows, knees, hips).
    Corrective = 2,
}

impl MorphCategory {
    fn from_u8(v: u8) -> Result<Self, PackError> {
        match v {
            0 => Ok(Self::Identity),
            1 => Ok(Self::Expression),
            2 => Ok(Self::Corrective),
            other => Err(PackError::Malformed(format!(
                "invalid morph category {other}"
            ))),
        }
    }
}

/// Quantized sparse vertex displacement (`dx = d[0] * scale / 32767.0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SparseDelta {
    /// Index into `CanonicalMesh::positions`.
    pub vertex: u32,
    /// Signed 16-bit quantized displacement along XYZ.
    pub d: [i16; 3],
}

/// One named sparse morph target.
#[derive(Clone, Debug)]
pub struct MorphTargetDef {
    /// Canonical name (e.g. `"phenotype.weight"`, `"jawOpen"`).
    pub name: String,
    /// Whether this target is baked at generation time or kept live at runtime.
    pub category: MorphCategory,
    /// Peak displacement magnitude in metres corresponding to `i16::MAX`.
    pub scale: f32,
    /// Non-zero vertex displacements.
    pub deltas: Vec<SparseDelta>,
}

impl MorphTargetDef {
    /// Quantize dense vertex deltas into a compact [`MorphTargetDef`].
    pub fn from_dense(
        name: impl Into<String>,
        category: MorphCategory,
        dense_deltas: &[Vec3],
        epsilon: f32,
    ) -> Self {
        let mut max_abs = 0.0_f32;
        for &d in dense_deltas {
            max_abs = max_abs.max(d.x.abs()).max(d.y.abs()).max(d.z.abs());
        }
        let scale = if max_abs > epsilon { max_abs } else { 1.0 };
        let inv = f32::from(i16::MAX) / scale;
        let mut deltas = Vec::new();
        for (idx, &d) in dense_deltas.iter().enumerate() {
            if d.length_squared() > epsilon * epsilon {
                let qx = (d.x * inv).round().clamp(-32767.0, 32767.0) as i16;
                let qy = (d.y * inv).round().clamp(-32767.0, 32767.0) as i16;
                let qz = (d.z * inv).round().clamp(-32767.0, 32767.0) as i16;
                if qx != 0 || qy != 0 || qz != 0 {
                    deltas.push(SparseDelta {
                        vertex: idx as u32,
                        d: [qx, qy, qz],
                    });
                }
            }
        }
        Self {
            name: name.into(),
            category,
            scale,
            deltas,
        }
    }

    /// Decode one sparse delta back to a metres-space [`Vec3`].
    #[inline]
    pub fn decode_delta(&self, delta: SparseDelta) -> Vec3 {
        let factor = self.scale / f32::from(i16::MAX);
        Vec3::new(
            f32::from(delta.d[0]) * factor,
            f32::from(delta.d[1]) * factor,
            f32::from(delta.d[2]) * factor,
        )
    }
}

/// Rule computing a 3D landmark position from deformed mesh vertices.
#[derive(Clone, Debug, PartialEq)]
pub struct LandmarkRule {
    /// Canonical vertex indices averaged to locate the landmark.
    pub vertices: Vec<u32>,
    /// Optional fixed offset (metres) added after averaging.
    pub offset: Vec3,
}

impl LandmarkRule {
    /// Mean position of the referenced vertices plus `offset`.
    pub fn evaluate(&self, positions: &[Vec3]) -> Vec3 {
        if self.vertices.is_empty() {
            return self.offset;
        }
        let mut sum = Vec3::ZERO;
        let mut count = 0u32;
        for &v in &self.vertices {
            if let Some(&p) = positions.get(v as usize) {
                sum += p;
                count += 1;
            }
        }
        if count == 0 {
            self.offset
        } else {
            sum / (count as f32) + self.offset
        }
    }
}

/// Template describing one bone in the auto-fitted skeleton.
#[derive(Clone, Debug)]
pub struct BoneTemplate {
    /// Standardized humanoid bone name (e.g. `"hips"`, `"spine_01"`, `"hand_r"`).
    pub name: String,
    /// Parent bone index (`None` for root).
    pub parent: Option<u16>,
    /// Landmark rule computing the joint head (pivot) position.
    pub head: LandmarkRule,
    /// Landmark rule computing the joint tail (used to orient bone length/colliders).
    pub tail: LandmarkRule,
}

/// Canonical equipment attachment socket identifiers.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SocketId {
    /// Right-hand weapon / tool grip.
    HandGripR = 0,
    /// Left-hand weapon / off-hand grip.
    HandGripL = 1,
    /// Left forearm shield strap mount.
    ForearmShieldL = 2,
    /// Right forearm buckler/bracer mount.
    ForearmShieldR = 3,
    /// Primary back weapon / scabbard mount.
    BackPrimary = 4,
    /// Secondary crossed back weapon mount.
    BackSecondary = 5,
    /// Backpack / cloak clasp center on upper back.
    BackPack = 6,
    /// Left hip scabbard / pouch.
    HipLeft = 7,
    /// Right hip scabbard / pouch.
    HipRight = 8,
    /// Front belt buckle / sporran.
    BeltFront = 9,
    /// Rear belt pouch / quiver.
    BeltBack = 10,
    /// Head crown / helmet / hat anchor.
    HeadCrown = 11,
    /// Face visor / glasses bridge.
    FaceVisor = 12,
    /// Neck amulet / collar clasp.
    NeckPendant = 13,
    /// Left shoulder pauldron / mantle anchor.
    ShoulderL = 14,
    /// Right shoulder pauldron / mantle anchor.
    ShoulderR = 15,
    /// Front chest emblem / brooch.
    ChestEmblem = 16,
}

impl SocketId {
    /// Convert raw `u8` tag into a [`SocketId`].
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::HandGripR),
            1 => Some(Self::HandGripL),
            2 => Some(Self::ForearmShieldL),
            3 => Some(Self::ForearmShieldR),
            4 => Some(Self::BackPrimary),
            5 => Some(Self::BackSecondary),
            6 => Some(Self::BackPack),
            7 => Some(Self::HipLeft),
            8 => Some(Self::HipRight),
            9 => Some(Self::BeltFront),
            10 => Some(Self::BeltBack),
            11 => Some(Self::HeadCrown),
            12 => Some(Self::FaceVisor),
            13 => Some(Self::NeckPendant),
            14 => Some(Self::ShoulderL),
            15 => Some(Self::ShoulderR),
            16 => Some(Self::ChestEmblem),
            _ => None,
        }
    }

    /// Canonical glTF/Bevy node name for this socket.
    pub const fn node_name(self) -> &'static str {
        match self {
            Self::HandGripR => "socket_hand_grip_r",
            Self::HandGripL => "socket_hand_grip_l",
            Self::ForearmShieldL => "socket_forearm_shield_l",
            Self::ForearmShieldR => "socket_forearm_shield_r",
            Self::BackPrimary => "socket_back_primary",
            Self::BackSecondary => "socket_back_secondary",
            Self::BackPack => "socket_backpack",
            Self::HipLeft => "socket_hip_l",
            Self::HipRight => "socket_hip_r",
            Self::BeltFront => "socket_belt_front",
            Self::BeltBack => "socket_belt_back",
            Self::HeadCrown => "socket_head_crown",
            Self::FaceVisor => "socket_face_visor",
            Self::NeckPendant => "socket_neck_pendant",
            Self::ShoulderL => "socket_shoulder_l",
            Self::ShoulderR => "socket_shoulder_r",
            Self::ChestEmblem => "socket_chest_emblem",
        }
    }
}

/// Orientation rule for a socket frame computed from body landmarks.
#[derive(Clone, Debug)]
pub struct FrameRule {
    /// Forward (+Z) hint landmark (direction from origin to this landmark).
    pub forward_target: LandmarkRule,
    /// Up (+Y) hint vector in character space.
    pub up_hint: Vec3,
}

/// Template defining one landmark-anchored rigid attachment socket.
#[derive(Clone, Debug)]
pub struct SocketTemplate {
    /// Canonical socket identifier.
    pub id: SocketId,
    /// Skeleton bone index this socket attaches to.
    pub parent_bone: u16,
    /// Surface/joint landmark computing the socket's rest-pose world origin.
    pub origin: LandmarkRule,
    /// Orientation basis rule.
    pub frame: FrameRule,
}

/// Template defining an auto-fitted body capsule collider along a bone segment.
#[derive(Clone, Debug)]
pub struct ColliderTemplate {
    /// Human-readable collider name (e.g. `"torso_upper"`, `"thigh_l"`).
    pub name: String,
    /// Parent skeleton bone index.
    pub bone: u16,
    /// Vertices sampled around the segment to measure deformed body radius.
    pub sample_vertices: Vec<u32>,
}

// ============================================================================
// Binary Serialization (`.bodypack` v1)
// ============================================================================

/// Encode an [`BodyPack`] into deterministic `.bodypack` binary bytes.
///
/// Pass `compress = true` (requires the `encode` feature) to Zstandard-compress
/// the payload; otherwise writes an uncompressed `.bodypack` readable anywhere.
pub fn encode_body_pack(pack: &BodyPack, compress: bool) -> Result<Vec<u8>, PackError> {
    let raw = serialize_payload(pack);
    let digest = blake3::hash(&raw);

    let (comp_tag, body) = if compress {
        #[cfg(feature = "encode")]
        {
            let compressed =
                zstd::bulk::compress(&raw, 9).map_err(|e| PackError::Decompress(e.to_string()))?;
            (1u8, compressed)
        }
        #[cfg(not(feature = "encode"))]
        {
            return Err(PackError::UnsupportedCompression(1));
        }
    } else {
        (0u8, raw.clone())
    };

    let mut out = Vec::with_capacity(4 + 4 + 1 + 32 + 4 + body.len());
    out.extend_from_slice(&BODY_PACK_MAGIC);
    out.extend_from_slice(&BODY_PACK_VERSION.to_le_bytes());
    out.push(comp_tag);
    out.extend_from_slice(digest.as_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decode and integrity-check a `.bodypack` binary archive (pure Rust).
pub fn decode_body_pack(bytes: &[u8]) -> Result<BodyPack, PackError> {
    if bytes.len() < 45 {
        return Err(PackError::Malformed("file shorter than header".into()));
    }
    if bytes[0..4] != BODY_PACK_MAGIC {
        return Err(PackError::InvalidMagic);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != BODY_PACK_VERSION {
        return Err(PackError::UnsupportedVersion(version));
    }
    let comp_tag = bytes[8];
    let expected_hash = &bytes[9..41];
    let uncompressed_len =
        u32::from_le_bytes([bytes[41], bytes[42], bytes[43], bytes[44]]) as usize;
    let payload_slice = &bytes[45..];

    let raw: Vec<u8> = match comp_tag {
        0 => payload_slice.to_vec(),
        1 => {
            let mut stream = ruzstd::decoding::StreamingDecoder::new(payload_slice)
                .map_err(|e| PackError::Decompress(format!("{e:?}")))?;
            let mut decoded = Vec::with_capacity(uncompressed_len);
            stream
                .read_to_end(&mut decoded)
                .map_err(|e| PackError::Decompress(e.to_string()))?;
            decoded
        }
        other => return Err(PackError::UnsupportedCompression(other)),
    };

    if raw.len() != uncompressed_len {
        return Err(PackError::Malformed(format!(
            "uncompressed length mismatch: got {}, header says {uncompressed_len}",
            raw.len()
        )));
    }
    let actual_hash = blake3::hash(&raw);
    if actual_hash.as_bytes() != expected_hash {
        return Err(PackError::ChecksumMismatch);
    }

    deserialize_payload(&raw)
}

fn write_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn write_vec3(buf: &mut Vec<u8>, v: Vec3) {
    buf.extend_from_slice(&v.x.to_le_bytes());
    buf.extend_from_slice(&v.y.to_le_bytes());
    buf.extend_from_slice(&v.z.to_le_bytes());
}

fn write_landmark(buf: &mut Vec<u8>, rule: &LandmarkRule) {
    buf.extend_from_slice(&(rule.vertices.len() as u32).to_le_bytes());
    for &v in &rule.vertices {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    write_vec3(buf, rule.offset);
}

fn serialize_payload(pack: &BodyPack) -> Vec<u8> {
    let mut b = Vec::new();
    write_str(&mut b, &pack.name);
    write_str(&mut b, &pack.license);

    // CanonicalMesh
    let m = &pack.mesh;
    b.extend_from_slice(&(m.positions.len() as u32).to_le_bytes());
    for &p in &m.positions {
        write_vec3(&mut b, p);
    }
    for &uv in &m.uvs {
        b.extend_from_slice(&uv.x.to_le_bytes());
        b.extend_from_slice(&uv.y.to_le_bytes());
    }
    for &ji in &m.joint_indices {
        for j in ji {
            b.extend_from_slice(&j.to_le_bytes());
        }
    }
    for &jw in &m.joint_weights {
        for w in jw {
            b.extend_from_slice(&w.to_le_bytes());
        }
    }
    b.extend_from_slice(&(m.quads.len() as u32).to_le_bytes());
    for &q in &m.quads {
        for idx in q {
            b.extend_from_slice(&idx.to_le_bytes());
        }
    }
    for &r in &m.face_regions {
        b.push(r as u8);
    }

    // Morphs
    b.extend_from_slice(&(pack.morphs.len() as u32).to_le_bytes());
    for morph in &pack.morphs {
        write_str(&mut b, &morph.name);
        b.push(morph.category as u8);
        b.extend_from_slice(&morph.scale.to_le_bytes());
        b.extend_from_slice(&(morph.deltas.len() as u32).to_le_bytes());
        for d in &morph.deltas {
            b.extend_from_slice(&d.vertex.to_le_bytes());
            b.extend_from_slice(&d.d[0].to_le_bytes());
            b.extend_from_slice(&d.d[1].to_le_bytes());
            b.extend_from_slice(&d.d[2].to_le_bytes());
        }
    }

    // Bones
    b.extend_from_slice(&(pack.bones.len() as u32).to_le_bytes());
    for bone in &pack.bones {
        write_str(&mut b, &bone.name);
        b.extend_from_slice(&bone.parent.unwrap_or(u16::MAX).to_le_bytes());
        write_landmark(&mut b, &bone.head);
        write_landmark(&mut b, &bone.tail);
    }

    // Sockets
    b.extend_from_slice(&(pack.sockets.len() as u32).to_le_bytes());
    for sock in &pack.sockets {
        b.push(sock.id as u8);
        b.extend_from_slice(&sock.parent_bone.to_le_bytes());
        write_landmark(&mut b, &sock.origin);
        write_landmark(&mut b, &sock.frame.forward_target);
        write_vec3(&mut b, sock.frame.up_hint);
    }

    // Colliders
    b.extend_from_slice(&(pack.colliders.len() as u32).to_le_bytes());
    for col in &pack.colliders {
        write_str(&mut b, &col.name);
        b.extend_from_slice(&col.bone.to_le_bytes());
        b.extend_from_slice(&(col.sample_vertices.len() as u32).to_le_bytes());
        for &v in &col.sample_vertices {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }

    // Eyes (optional pair: left, right)
    if let Some([left, right]) = &pack.eyes {
        b.push(1);
        for eye in [left, right] {
            b.extend_from_slice(&eye.bone.to_le_bytes());
            b.extend_from_slice(&(eye.vertices.len() as u32).to_le_bytes());
            for &v in &eye.vertices {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
    } else {
        b.push(0);
    }

    // Auxiliary submeshes (teeth, tongue)
    b.extend_from_slice(&(pack.aux_submeshes.len() as u32).to_le_bytes());
    for aux in &pack.aux_submeshes {
        write_str(&mut b, &aux.name);
        write_str(&mut b, &aux.material_key);
        b.extend_from_slice(&(aux.quads.len() as u32).to_le_bytes());
        for &q in &aux.quads {
            for idx in q {
                b.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }

    b
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], PackError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| PackError::Malformed("offset overflow".into()))?;
        if end > self.bytes.len() {
            return Err(PackError::Malformed("unexpected EOF".into()));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, PackError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PackError> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn i16(&mut self) -> Result<i16, PackError> {
        let s = self.take(2)?;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> Result<u32, PackError> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn f32(&mut self) -> Result<f32, PackError> {
        let s = self.take(4)?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn vec3(&mut self) -> Result<Vec3, PackError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn string(&mut self) -> Result<String, PackError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|e| PackError::Malformed(format!("invalid UTF-8: {e}")))
    }

    fn landmark(&mut self) -> Result<LandmarkRule, PackError> {
        let n = self.u32()? as usize;
        let mut vertices = Vec::with_capacity(n);
        for _ in 0..n {
            vertices.push(self.u32()?);
        }
        let offset = self.vec3()?;
        Ok(LandmarkRule { vertices, offset })
    }
}

#[allow(clippy::too_many_lines)]
fn deserialize_payload(raw: &[u8]) -> Result<BodyPack, PackError> {
    let mut r = Reader::new(raw);
    let name = r.string()?;
    let license = r.string()?;

    let v_count = r.u32()? as usize;
    let mut positions = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        positions.push(r.vec3()?);
    }
    let mut uvs = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        uvs.push(Vec2::new(r.f32()?, r.f32()?));
    }
    let mut joint_indices = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_indices.push([r.u16()?, r.u16()?, r.u16()?, r.u16()?]);
    }
    let mut joint_weights = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_weights.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
    }

    let q_count = r.u32()? as usize;
    let mut quads = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    let mut face_regions = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        let tag = r.u8()?;
        let region = BodyRegion::from_u8(tag)
            .ok_or_else(|| PackError::Malformed(format!("invalid body region {tag}")))?;
        face_regions.push(region);
    }

    let m_count = r.u32()? as usize;
    let mut morphs = Vec::with_capacity(m_count);
    for _ in 0..m_count {
        let m_name = r.string()?;
        let category = MorphCategory::from_u8(r.u8()?)?;
        let scale = r.f32()?;
        let d_count = r.u32()? as usize;
        let mut deltas = Vec::with_capacity(d_count);
        for _ in 0..d_count {
            deltas.push(SparseDelta {
                vertex: r.u32()?,
                d: [r.i16()?, r.i16()?, r.i16()?],
            });
        }
        morphs.push(MorphTargetDef {
            name: m_name,
            category,
            scale,
            deltas,
        });
    }

    let b_count = r.u32()? as usize;
    let mut bones = Vec::with_capacity(b_count);
    for _ in 0..b_count {
        let b_name = r.string()?;
        let raw_parent = r.u16()?;
        let parent = if raw_parent == u16::MAX {
            None
        } else {
            Some(raw_parent)
        };
        let head = r.landmark()?;
        let tail = r.landmark()?;
        bones.push(BoneTemplate {
            name: b_name,
            parent,
            head,
            tail,
        });
    }

    let s_count = r.u32()? as usize;
    let mut sockets = Vec::with_capacity(s_count);
    for _ in 0..s_count {
        let tag = r.u8()?;
        let id = SocketId::from_u8(tag)
            .ok_or_else(|| PackError::Malformed(format!("invalid socket id {tag}")))?;
        let parent_bone = r.u16()?;
        let origin = r.landmark()?;
        let forward_target = r.landmark()?;
        let up_hint = r.vec3()?;
        sockets.push(SocketTemplate {
            id,
            parent_bone,
            origin,
            frame: FrameRule {
                forward_target,
                up_hint,
            },
        });
    }

    let c_count = r.u32()? as usize;
    let mut colliders = Vec::with_capacity(c_count);
    for _ in 0..c_count {
        let c_name = r.string()?;
        let bone = r.u16()?;
        let sample_count = r.u32()? as usize;
        let mut sample_vertices = Vec::with_capacity(sample_count);
        for _ in 0..sample_count {
            sample_vertices.push(r.u32()?);
        }
        colliders.push(ColliderTemplate {
            name: c_name,
            bone,
            sample_vertices,
        });
    }

    let has_eyes = r.u8()? != 0;
    let eyes = if has_eyes {
        let mut pair = Vec::with_capacity(2);
        for _ in 0..2 {
            let bone = r.u16()?;
            let vn = r.u32()? as usize;
            let mut vertices = Vec::with_capacity(vn);
            for _ in 0..vn {
                vertices.push(r.u32()?);
            }
            pair.push(EyeTemplate { bone, vertices });
        }
        let right = pair
            .pop()
            .ok_or_else(|| PackError::Malformed("missing right eye".into()))?;
        let left = pair
            .pop()
            .ok_or_else(|| PackError::Malformed("missing left eye".into()))?;
        Some([left, right])
    } else {
        None
    };

    let aux_count = r.u32()? as usize;
    let mut aux_submeshes = Vec::with_capacity(aux_count);
    for _ in 0..aux_count {
        let aux_name = r.string()?;
        let material_key = r.string()?;
        let qn = r.u32()? as usize;
        let mut aux_quads = Vec::with_capacity(qn);
        for _ in 0..qn {
            aux_quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
        }
        aux_submeshes.push(AuxSubmeshTemplate {
            name: aux_name,
            material_key,
            quads: aux_quads,
        });
    }

    Ok(BodyPack {
        name,
        license,
        mesh: CanonicalMesh {
            positions,
            uvs,
            quads,
            face_regions,
            joint_indices,
            joint_weights,
        },
        morphs,
        bones,
        sockets,
        colliders,
        eyes,
        aux_submeshes,
    })
}
