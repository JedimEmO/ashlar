//! A rigged glTF 2.0 character (`.glb`, or `.gltf` with its files beside it), with an
//! optional `.bodypack.ron` manifest, compiled into a `.bodypack` v3.
//!
//! What the file holds comes through as the file has it:
//! - The skeleton is every skinned mesh's joints, bound where the inverse bind matrices
//!   put them, in the space of the scene: a Z-up export's turn and an armature's scale
//!   (Mixamo's `0.01`) are taken into the bind, so the pack is in metres with `+Y` up. A
//!   bone bound with an uneven or mirroring scale is refused.
//! - Every vertex is put into that bind by its own skin, the skinned mesh node's own
//!   transform ignored as glTF says. More than four influences are cut to the four
//!   largest and renormalised.
//! - Vertices are joined where the file split them only for their UVs: two with another
//!   normal, other weights or another shape key's delta stay apart, so hard edges and
//!   closed lips keep.
//! - Shape keys on every mesh are kept, merged by name. A shape a manifest slider names,
//!   or one the manifest lists as `identity_morphs`, is baked at build; the rest stay
//!   live.
//! - Each primitive's material comes through with its factors, its base colour, normal,
//!   metallic-roughness, occlusion and emissive maps, and the base colour map's
//!   `KHR_texture_transform`. The manifest says which are skin.
//! - Vertex colours come through. So do the normals of a mesh other than the primary
//!   one whose file drew it otherwise than its faces lie, as hair cards are.
//! - Triangle strips and fans are made triangles; points and lines are refused.
//! - A skeleton with a pelvis, a head, arms and legs gives each face the humanoid region
//!   of the bone that moves it most. Any other is given a region a material.
//! - Bone roles come from their names (Rigify, Mixamo, UE, VRM, HM08) unless the manifest
//!   says otherwise; sockets are `socket_*` empty nodes and the manifest's own.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use ashlar_people::{
    AuxMorphPolicy, AuxSubmeshTemplate, BodyPack, BodyRegion, BodyRegionMask, BoneGrowth, BoneRole,
    BoneTemplate, CanonicalMesh, ColliderTemplate, FrameRule, HairClipMode, HeadSwapSpec,
    HeightPolicy, LandmarkRule, MorphCategory, MorphTargetDef, PackAlpha, PackDye, PackImage,
    PackMaterial, PackPart, PackSway, PackTrait, PbrFallback, RegionDef, SliderDef, SliderRule,
    SocketId, SocketTemplate, TwistDriver, ensure_hero_rig, infer_bone_role,
    populate_standard_landmarks,
};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

mod cuts;
pub use cuts::{GroomLibrary, Scalp};
mod eye;
mod figure;
pub use figure::FigureFrame;
mod groom;
mod identity;
pub use ashlar_people::FaceFrame;
pub use eye::IrisSource;
pub use groom::{Groom, GroomStyle};

/// What to do with the imported skin maps.
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Complexion {
    /// Use the original skin.
    #[default]
    Original,
    /// Bake age and complexion from the character into the measured face.
    Measured,
}

/// Optional `.bodypack.ron` sidecar manifest controlling how a glTF/Blender
/// character is compiled into a `.bodypack` v3 archive.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GltfPackManifest {
    /// Human-readable pack identifier.
    pub name: Option<String>,
    /// SPDX license identifier for the artwork. Defaults to `NOASSERTION`.
    pub license: Option<String>,
    /// Explicit primary mesh or node name (defaults to the largest skinned mesh).
    pub primary_mesh: Option<String>,
    /// Import only these meshes or nodes from the base. Leave empty for all.
    /// Parts read from another file or generated locally are independent.
    #[serde(default)]
    pub include_meshes: Vec<String>,
    /// Explicit bone-name → semantic [`BoneRole`] overrides.
    pub bone_roles: BTreeMap<String, BoneRole>,
    /// Twist bones by name, and the bone whose roll each takes a share of.
    pub twist_drivers: BTreeMap<String, GltfTwistSpec>,
    /// Pack-declared regions. Empty: humanoid regions for a humanoid skeleton, a region a
    /// material otherwise.
    pub regions: Vec<RegionDef>,
    /// glTF material name → region name in [`Self::regions`]. With `regions` given, every
    /// material must be mapped or named as a region.
    pub material_regions: BTreeMap<String, String>,
    /// glTF material names drawn with the people's skin shader, over their own maps.
    pub skin_materials: Vec<String>,
    /// Eye materials drawn with the iris in the character's appearance.
    #[serde(default)]
    pub irises: BTreeMap<String, IrisSource>,
    /// glTF material names drawn with the people's hair shader: the cards of a head of
    /// hair, cut out softly by their own map's alpha and lit as one mass of hair.
    pub hair_materials: Vec<String>,
    /// What of the character hangs loose and swings behind a bone: hair, a hem, soft
    /// flesh. Each names the glTF materials it moves and the bone it hangs from.
    pub sways: Vec<PackSway>,
    /// What of the character is put on and taken off: a head of hair, a dress, a pair of
    /// boots. Each names the glTF meshes or materials it is made of. What no part names
    /// is the body.
    pub parts: Vec<GltfPartSpec>,
    /// Where to fit a separate catalogue supplied at pack time.
    pub scalp: Option<Scalp>,
    /// The colours of the character a declaration sets by name: each name, such as
    /// `hair` or `dress`, and the glTF materials it dyes together.
    pub dyes: BTreeMap<String, Vec<String>>,
    /// What of the character follows the person a declaration describes: a slider their
    /// weight or their age moves, a dye their hair's colour sets. A person described
    /// once is then that person on this character as on any other. With
    /// [`Self::build_sliders`] on, those of [`build_traits`] are added.
    pub traits: Vec<PackTrait>,
    /// Pack-declared named sockets (in addition to any `socket_*` empty nodes in the glTF).
    pub sockets: Vec<GltfSocketSpec>,
    /// Pack-declared named landmarks (in addition to bone-derived landmarks).
    pub landmarks: BTreeMap<String, GltfLandmarkSpec>,
    /// Pack-declared custom sliders mapping named controls onto glTF shape keys, or
    /// growing pieces of the body about its bones.
    pub sliders: Vec<SliderDef>,
    /// Whether the pack is given the sliders of [`build_sliders`]: the lengths, widths
    /// and girths of a body, about the bones whose roles are known. On unless set off;
    /// a slider the manifest declares under one of their names is kept in its place.
    pub build_sliders: bool,
    /// Whether a character with a trunk and limbs is given the library's standard
    /// sockets, placed from its skeleton's roles and its skin: a grip in each hand, the
    /// back, the hips, the belt, the head and the rest. On unless set off; a socket the
    /// file or the manifest declares under one of their names is kept in its place.
    pub build_sockets: bool,
    /// Shape keys baked at build, as identity morphs, besides those a slider names. Every
    /// other shape key stays live.
    pub identity_morphs: Vec<String>,
    /// Landmarks in the neutral bind for building independent face sliders.
    pub face_frame: Option<FaceFrame>,
    /// Regional soft tissue landmarks. Adds independent identity shapes
    /// to the primary skin before the skeleton and wardrobe are fitted.
    pub figure_frame: Option<FigureFrame>,
    /// Bake fine facial detail into the skin's maps. Requires a measured
    /// face and unique, untransformed UVs for the face on the primary mesh.
    #[serde(default)]
    pub complexion: Complexion,
    /// Optional head-swap seam specification for shared-body composition.
    pub head_swap: Option<GltfHeadSwapSpec>,
    /// How tall the character is cooked. By default the size it was drawn at, stood on the
    /// ground; `Normalize` cooks it at each person's own height, as the library's people are.
    pub height_policy: HeightPolicy,
    /// When `true`, synthesizes missing `HeroRig` twist and eye bones.
    pub hero_rig: bool,
}

impl Default for GltfPackManifest {
    fn default() -> Self {
        Self {
            name: None,
            license: None,
            primary_mesh: None,
            include_meshes: Vec::new(),
            bone_roles: BTreeMap::new(),
            twist_drivers: BTreeMap::new(),
            regions: Vec::new(),
            material_regions: BTreeMap::new(),
            skin_materials: Vec::new(),
            irises: BTreeMap::new(),
            hair_materials: Vec::new(),
            sways: Vec::new(),
            parts: Vec::new(),
            scalp: None,
            dyes: BTreeMap::new(),
            traits: Vec::new(),
            build_sliders: true,
            build_sockets: true,
            sockets: Vec::new(),
            landmarks: BTreeMap::new(),
            sliders: Vec::new(),
            identity_morphs: Vec::new(),
            face_frame: None,
            figure_frame: None,
            complexion: Complexion::Original,
            head_swap: None,
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            hero_rig: false,
        }
    }
}

/// A part in a `.bodypack.ron` manifest: something of the character that is put on and
/// taken off. The cook writes it as a garment and leaves it out of the body.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GltfPartSpec {
    /// Its name, which names its file: lower-case letters, digits and hyphens.
    pub name: String,
    /// The slot it is worn in, such as `hair`, `torso` or `feet`.
    pub slot: String,
    /// What it is worn over: 0 lies on the skin, and a larger number is worn over a
    /// smaller.
    #[serde(default)]
    pub layer: u8,
    /// Another glTF the part is read from, by its path beside the manifest: a file of the
    /// same skeleton, such as the same character exported in other hair. `None` reads
    /// it from the character's own file. A part from another file names its meshes there.
    #[serde(default)]
    pub from: Option<String>,
    /// Grow this part on a measured scalp instead of importing hair meshes.
    #[serde(default)]
    pub groom: Option<Groom>,
    /// The glTF meshes it is made of, by the name of the mesh or of its node.
    #[serde(default)]
    pub meshes: Vec<String>,
    /// The glTF materials it is made of, by name: every surface drawn in one, on any
    /// mesh but the body's own.
    #[serde(default)]
    pub materials: Vec<String>,
    /// The regions of the body's skin it hides, by name, such as `feet` or `shin_l`.
    #[serde(default)]
    pub covers: Vec<String>,
    /// How it clips the hair under it.
    #[serde(default)]
    pub hair: HairClipMode,
}

/// A twist bone's driver in a `.bodypack.ron` manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfTwistSpec {
    /// The bone whose roll the twist bone takes a share of.
    pub source: String,
    /// The share, typically `0.5`.
    pub weight: f32,
}

/// Socket declaration in a `.bodypack.ron` manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfSocketSpec {
    /// Socket name (e.g. `"socket_hand_grip_r"`, `"socket_tail_tip"`).
    pub name: String,
    /// Parent bone name in the glTF skeleton.
    pub parent_bone: String,
    /// Offset from parent bone head in character bind space (metres).
    #[serde(default)]
    pub offset: [f32; 3],
    /// Forward (+Z) direction in character bind space.
    #[serde(default = "default_forward")]
    pub forward: [f32; 3],
    /// Up (+Y) hint in character bind space.
    #[serde(default = "default_up")]
    pub up: [f32; 3],
}

fn default_forward() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

fn default_up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

/// Landmark declaration in a `.bodypack.ron` manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfLandmarkSpec {
    /// Anchor bone name (uses nearest mesh vertex to bone head + offset).
    pub bone: String,
    /// Offset in character bind space (metres).
    #[serde(default)]
    pub offset: [f32; 3],
}

/// Where a character's head leaves its body, by region and bone names in
/// `.bodypack.ron`. With it the head is cooked apart from the body, and another
/// person's head can be put on the body. `head_swap: Some(())` is enough for a character
/// with a trunk and limbs: its head is then the skin of its scalp, face, ears and neck.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GltfHeadSwapSpec {
    /// Names of pack regions belonging to the swappable head/neck. With none named, a
    /// character whose skin is in the humanoid regions has the scalp, the face, the ears
    /// and the neck.
    #[serde(default)]
    pub head_regions: Vec<String>,
    /// Optional head bone name.
    #[serde(default)]
    pub head_bone: Option<String>,
    /// Distance past first neck ring held 100% to body shape (metres).
    #[serde(default = "default_held_m")]
    pub held_m: f32,
    /// Distance where shape becomes 100% head shape (metres).
    #[serde(default = "default_free_m")]
    pub free_m: f32,
}

fn default_held_m() -> f32 {
    0.015
}

fn default_free_m() -> f32 {
    0.07
}

/// Compile a `.glb` / `.gltf` file on disk (plus optional `.bodypack.ron`
/// manifest) into a validated `.bodypack` v3 [`BodyPack`]. The files its parts are read
/// `from` are found beside the manifest.
pub fn compile_gltf_pack(
    gltf_path: &Path,
    manifest_path: Option<&Path>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    compile_with_grooms(gltf_path, manifest_path, force_hero_rig, None)
}

/// Compile the same base with an optional independent catalogue of cuts.
///
/// # Errors
///
/// Reject incompatible measurements or parts as well as unreadable files.
pub fn compile_with_grooms(
    gltf_path: &Path,
    manifest_path: Option<&Path>,
    force_hero_rig: bool,
    grooms: Option<&GroomLibrary>,
) -> Result<BodyPack> {
    let mut manifest = if let Some(path) = manifest_path {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading manifest {}", path.display()))?;
        let m: GltfPackManifest = ron::from_str(&text)
            .with_context(|| format!("parsing manifest RON {}", path.display()))?;
        Some(m)
    } else {
        None
    };
    if let Some(cuts) = grooms {
        cuts.apply(
            manifest
                .as_mut()
                .context("a hair catalogue needs a base manifest")?,
        )?;
    }
    let bytes = std::fs::read(gltf_path)
        .with_context(|| format!("reading glTF {}", gltf_path.display()))?;
    let parsed = gltf::Gltf::from_slice(&bytes)
        .with_context(|| format!("parsing glTF {}", gltf_path.display()))?;
    let base_dir = gltf_path.parent();
    let buffers = load_gltf_buffers(&parsed, base_dir)?;
    let beside = manifest_path.and_then(Path::parent);
    let mut others: Vec<Other> = Vec::new();
    for from in manifest
        .iter()
        .flat_map(|manifest| &manifest.parts)
        .filter_map(|part| part.from.as_ref())
    {
        if others.iter().any(|other| other.name == *from) {
            continue;
        }
        let path = beside.map_or_else(|| Path::new(from).to_path_buf(), |dir| dir.join(from));
        let bytes =
            std::fs::read(&path).with_context(|| format!("reading glTF {}", path.display()))?;
        let parsed = gltf::Gltf::from_slice(&bytes)
            .with_context(|| format!("parsing glTF {}", path.display()))?;
        let dir = path.parent().map(Path::to_path_buf);
        others.push(Other {
            name: from.clone(),
            buffers: load_gltf_buffers(&parsed, dir.as_deref())?,
            doc: parsed.document,
            base_dir: dir,
        });
    }
    compile_gltf_document(
        &parsed.document,
        &buffers,
        base_dir,
        &others,
        manifest.as_ref(),
        force_hero_rig,
    )
}

/// Compile an in-memory `.glb` byte slice (plus optional manifest) into a
/// validated `.bodypack` v3 [`BodyPack`].
pub fn compile_gltf_slice(
    glb_bytes: &[u8],
    manifest: Option<&GltfPackManifest>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    compile_gltf_slices(glb_bytes, &[], manifest, force_hero_rig)
}

/// As [`compile_gltf_slice`], with the other `.glb` files the manifest's parts are read
/// `from`, each by the name a part gives it.
pub fn compile_gltf_slices(
    glb_bytes: &[u8],
    others: &[(&str, &[u8])],
    manifest: Option<&GltfPackManifest>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    let parsed = gltf::Gltf::from_slice(glb_bytes).context("parsing glTF slice")?;
    let buffers = load_gltf_buffers(&parsed, None)?;
    let others = others
        .iter()
        .map(|(name, bytes)| {
            let parsed = gltf::Gltf::from_slice(bytes)
                .with_context(|| format!("parsing the glTF slice `{name}`"))?;
            Ok(Other {
                name: (*name).to_owned(),
                buffers: load_gltf_buffers(&parsed, None)?,
                doc: parsed.document,
                base_dir: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    compile_gltf_document(
        &parsed.document,
        &buffers,
        None,
        &others,
        manifest,
        force_hero_rig,
    )
}

/// A glTF beside the character's own, which parts are read from.
struct Other {
    /// What a part's `from` calls it.
    name: String,
    doc: gltf::Document,
    buffers: Vec<Vec<u8>>,
    base_dir: Option<PathBuf>,
}

/// A mesh a part brings from another file, read into the character's bind.
struct Brought {
    /// Which of the manifest's parts it is of.
    part: usize,
    /// The glTF node and mesh it came from.
    from: [Option<String>; 2],
    /// The bone it hangs from.
    bone: u16,
    prims: Vec<Primitive>,
}

fn load_gltf_buffers(parsed: &gltf::Gltf, base_dir: Option<&Path>) -> Result<Vec<Vec<u8>>> {
    let mut buffers = Vec::new();
    for buffer in parsed.buffers() {
        match buffer.source() {
            gltf::buffer::Source::Bin => {
                let blob = parsed
                    .blob
                    .as_ref()
                    .context("glTF buffer references BIN chunk, but none is present")?;
                buffers.push(blob.clone());
            }
            gltf::buffer::Source::Uri(uri) => buffers.push(read_uri(uri, base_dir)?),
        }
    }
    Ok(buffers)
}

/// The bytes a glTF URI names: a base64 data URI, or a file beside the glTF.
fn read_uri(uri: &str, base_dir: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, b64) = rest
            .split_once(";base64,")
            .context("only base64 data URIs are supported in a glTF")?;
        return decode_base64(b64);
    }
    let dir = base_dir.context("a glTF URI cannot be resolved from an in-memory slice")?;
    let path = dir.join(uri);
    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a') + 26,
            b'0'..=b'9' => u32::from(b - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("invalid base64 byte {b:#x} in glTF data URI"),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// The skeleton, in the pack's bone order: each joint node's bind in scene space.
struct Skeleton {
    /// glTF node of each pack bone.
    nodes: Vec<usize>,
    /// Pack bone of each glTF node that is a joint.
    bone_of: HashMap<usize, u16>,
    parents: Vec<Option<u16>>,
    /// Each bone's bind, rigid: its place and turn in scene space.
    binds: Vec<Mat4>,
    /// Each bone's bind with its scale, as the inverse bind matrices give it.
    scaled: Vec<Mat4>,
}

impl Skeleton {
    fn bind_position(&self, bone: usize) -> Vec3 {
        self.binds[bone].w_axis.truncate()
    }

    fn bind_rotation(&self, bone: usize) -> Quat {
        Quat::from_mat4(&self.binds[bone]).normalize()
    }
}

/// A primitive read into the pack's bind: what every corner of its triangles carries.
struct Primitive {
    positions: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    uvs: Vec<Vec2>,
    /// The colour of each vertex, linear with alpha, for a primitive that has them.
    colors: Option<Vec<[f32; 4]>>,
    /// The four largest influences of each vertex, by pack bone, renormalised.
    influences: Vec<[(u16, f32); 4]>,
    triangles: Vec<[u32; 3]>,
    /// Each shape key by name, and its delta at each vertex in the bind.
    morphs: Vec<(String, Vec<Vec3>)>,
    material: u16,
    material_name: String,
}

/// How a vertex is told from another when vertices are joined: a quantised place, normal,
/// colour, influences and shape-key deltas. The UV is not in it; split UVs are kept per
/// face.
type WeldKey = (
    [i32; 3],
    [i16; 3],
    [u16; 4],
    [(u16, u16); 4],
    Vec<(u16, [i32; 3])>,
);

fn quantised(v: Vec3, by: f32) -> [i32; 3] {
    [
        (v.x * by).round() as i32,
        (v.y * by).round() as i32,
        (v.z * by).round() as i32,
    ]
}

fn weld_key(prim: &Primitive, vertex: usize, morph_ids: &[u16], face: usize) -> WeldKey {
    // With no normals glTF draws every face flat: no two faces share a vertex.
    let normal = match &prim.normals {
        Some(normals) => {
            let n = normals[vertex];
            [
                (n.x * 1000.0).round() as i16,
                (n.y * 1000.0).round() as i16,
                (n.z * 1000.0).round() as i16,
            ]
        }
        None => [i16::MIN, (face >> 15) as i16, (face & 0x7fff) as i16],
    };
    let mut joints = prim.influences[vertex].map(|(j, w)| (j, (w * 10_000.0).round() as u16));
    joints.sort_unstable();
    let mut shapes = Vec::new();
    for (k, (_, deltas)) in prim.morphs.iter().enumerate() {
        let d = deltas[vertex];
        if d.length_squared() > 1e-14 {
            shapes.push((morph_ids[k], quantised(d, 100_000.0)));
        }
    }
    shapes.sort_unstable();
    let color = prim.colors.as_ref().map_or([1000; 4], |colors| {
        colors[vertex].map(|channel| (channel.clamp(0.0, 1.0) * 1000.0).round() as u16)
    });
    (
        quantised(prim.positions[vertex], 100_000.0),
        normal,
        color,
        joints,
        shapes,
    )
}

/// The pack's vertices as they are gathered: each joined vertex's attributes, the UV pool
/// and each shape key's deltas by vertex.
#[derive(Default)]
struct Gathered {
    positions: Vec<Vec3>,
    /// The normal the file drew each vertex with, or zero for a primitive with none.
    normals: Vec<Vec3>,
    /// Each vertex's colour, white for a primitive with none.
    colors: Vec<[f32; 4]>,
    uvs: Vec<Vec2>,
    joint_indices: Vec<[u16; 4]>,
    joint_weights: Vec<[f32; 4]>,
    uv_pool: Vec<Vec2>,
    uv_dedup: HashMap<[u32; 2], u32>,
    morphs: BTreeMap<u16, Vec<(u32, Vec3)>>,
}

impl Gathered {
    fn push_uv(&mut self, uv: Vec2) -> u32 {
        let pool = &mut self.uv_pool;
        *self
            .uv_dedup
            .entry([uv.x.to_bits(), uv.y.to_bits()])
            .or_insert_with(|| {
                pool.push(uv);
                (pool.len() - 1) as u32
            })
    }

    /// Forgets the normals the file drew the vertices from `first` on with, where the
    /// faces `quads` give the same: a normal is kept only for a mesh shaded otherwise than
    /// its faces lie, hair cards lit as the scalp under them, and then for the whole mesh.
    /// A hard edge is already kept by its vertices staying apart.
    fn keep_drawn_normals(&mut self, first: usize, quads: &[Vec<[u32; 4]>]) {
        /// Further than this from what the faces give, a normal was drawn on purpose.
        const APART: f32 = 0.087;
        /// The share of a mesh's vertices that must be so for the mesh to keep its own.
        const SHARE: f32 = 0.01;
        let count = self.positions.len() - first;
        let mut smooth = vec![Vec3::ZERO; count];
        for quad in quads.iter().flatten() {
            let [a, b, c] = [quad[0], quad[1], quad[2]].map(|v| v as usize);
            let face = (self.positions[b] - self.positions[a])
                .cross(self.positions[c] - self.positions[a]);
            for vertex in [a, b, c] {
                if let Some(sum) = vertex.checked_sub(first).and_then(|v| smooth.get_mut(v)) {
                    *sum += face;
                }
            }
        }
        let drawn = &mut self.normals[first..];
        let apart = drawn
            .iter()
            .zip(&smooth)
            .filter(|(own, faces)| {
                own.try_normalize()
                    .zip(faces.try_normalize())
                    .is_some_and(|(own, faces)| own.angle_between(faces) > APART)
            })
            .count();
        if (apart as f32) <= SHARE * count as f32 {
            drawn.fill(Vec3::ZERO);
        }
    }

    /// The primitives of one mesh joined into one surface: each primitive's faces as quads
    /// of joined vertices, and each face's corners' UVs.
    fn weld(
        &mut self,
        prims: &[Primitive],
        morph_names: &[String],
    ) -> Vec<(Vec<[u32; 4]>, Vec<[u32; 4]>)> {
        let morph_id = |name: &str| morph_names.iter().position(|n| n == name).unwrap_or(0) as u16;
        let mut map: HashMap<WeldKey, u32> = HashMap::new();
        let mut out = Vec::with_capacity(prims.len());
        for prim in prims {
            let ids: Vec<u16> = prim.morphs.iter().map(|(n, _)| morph_id(n)).collect();
            let mut quads = Vec::with_capacity(prim.triangles.len());
            let mut face_uvs = Vec::with_capacity(prim.triangles.len());
            for (face, tri) in prim.triangles.iter().enumerate() {
                let mut topo = [0u32; 3];
                let mut corner_uvs = [0u32; 3];
                for (c, &v) in tri.iter().enumerate() {
                    let v = v as usize;
                    let key = weld_key(prim, v, &ids, face);
                    topo[c] = *map.entry(key).or_insert_with(|| {
                        let id = self.positions.len() as u32;
                        self.positions.push(prim.positions[v]);
                        self.normals
                            .push(prim.normals.as_ref().map_or(Vec3::ZERO, |n| n[v]));
                        self.colors
                            .push(prim.colors.as_ref().map_or([1.0; 4], |c| c[v]));
                        self.uvs.push(prim.uvs[v]);
                        self.joint_indices.push(prim.influences[v].map(|(j, _)| j));
                        self.joint_weights.push(prim.influences[v].map(|(_, w)| w));
                        for (k, (_, deltas)) in prim.morphs.iter().enumerate() {
                            if deltas[v].length_squared() > 1e-14 {
                                self.morphs.entry(ids[k]).or_default().push((id, deltas[v]));
                            }
                        }
                        id
                    });
                    corner_uvs[c] = self.push_uv(prim.uvs[v]);
                }
                quads.push([topo[0], topo[1], topo[2], topo[2]]);
                face_uvs.push([corner_uvs[0], corner_uvs[1], corner_uvs[2], corner_uvs[2]]);
            }
            out.push((quads, face_uvs));
        }
        out
    }
}

#[allow(clippy::too_many_lines)]
fn compile_gltf_document(
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    base_dir: Option<&Path>,
    others: &[Other],
    manifest: Option<&GltfPackManifest>,
    force_hero_rig: bool,
) -> Result<BodyPack> {
    let default_manifest = GltfPackManifest::default();
    let cfg = manifest.unwrap_or(&default_manifest);

    // 1. Each node's parent and its transform in the scene as the file rests it.
    let node_count = doc.nodes().len();
    let mut node_parent: Vec<Option<usize>> = vec![None; node_count];
    for node in doc.nodes() {
        for child in node.children() {
            node_parent[child.index()] = Some(node.index());
        }
    }
    let mut node_world: Vec<Mat4> = vec![Mat4::IDENTITY; node_count];
    let mut computed = vec![false; node_count];
    for i in 0..node_count {
        compute_node_world(doc, &node_parent, i, &mut node_world, &mut computed);
    }

    // 2. The primary mesh: the manifest's, or the skinned mesh with the most vertices.
    let mut mesh_nodes: Vec<gltf::Node<'_>> = doc.nodes().filter(|n| n.mesh().is_some()).collect();
    if !cfg.include_meshes.is_empty() {
        let selected = |node: &gltf::Node<'_>, name: &str| {
            node.name() == Some(name) || node.mesh().and_then(|mesh| mesh.name()) == Some(name)
        };
        for name in &cfg.include_meshes {
            anyhow::ensure!(
                mesh_nodes.iter().any(|n| selected(n, name)),
                "no mesh named {name} in the base"
            );
        }
        mesh_nodes.retain(|n| cfg.include_meshes.iter().any(|name| selected(n, name)));
    }
    if mesh_nodes.is_empty() {
        bail!("glTF contains no mesh nodes");
    }
    let vertices_of = |n: &gltf::Node<'_>| -> usize {
        n.mesh().map_or(0, |m| {
            m.primitives()
                .filter_map(|p| p.get(&gltf::Semantic::Positions).map(|a| a.count()))
                .sum()
        })
    };
    let primary_pos = if let Some(target_name) = &cfg.primary_mesh {
        mesh_nodes
            .iter()
            .position(|n| {
                n.name() == Some(target_name.as_str())
                    || n.mesh().and_then(|m| m.name()) == Some(target_name.as_str())
            })
            .with_context(|| format!("primary_mesh '{target_name}' not found in glTF"))?
    } else {
        mesh_nodes
            .iter()
            .enumerate()
            .max_by_key(|(_, n)| (n.skin().is_some(), vertices_of(n)))
            .map_or(0, |(idx, _)| idx)
    };
    let primary_node = mesh_nodes[primary_pos].clone();
    let primary_mesh = primary_node.mesh().context("primary node missing mesh")?;

    // 3. The skeleton: every skin's joints, bound by the inverse bind matrices.
    let ordered: Vec<gltf::Node<'_>> = std::iter::once(primary_node.clone())
        .chain(
            mesh_nodes
                .iter()
                .filter(|n| n.index() != primary_node.index())
                .cloned(),
        )
        .collect();
    let skeleton = extract_skeleton(doc, buffers, &ordered, &node_parent, &node_world)?;
    let bone_count = skeleton.nodes.len();
    let bone_names: Vec<String> = skeleton
        .nodes
        .iter()
        .map(|&n| {
            doc.nodes()
                .nth(n)
                .and_then(|node| node.name().map(str::to_owned))
                .unwrap_or_else(|| format!("bone_{n}"))
        })
        .collect();

    // 4. Every mesh's primitives in the bind, their materials gathered.
    if let Some(both) = cfg
        .hair_materials
        .iter()
        .find(|name| cfg.skin_materials.contains(name))
    {
        bail!("material `{both}` is named as skin and as hair; it is drawn as one of them");
    }
    let mut materials = Materials::new(buffers, base_dir, &cfg.skin_materials, &cfg.hair_materials);
    let mut read = Vec::with_capacity(ordered.len());
    for node in &ordered {
        read.push(read_mesh_node(
            node,
            buffers,
            &skeleton,
            &node_parent,
            &node_world,
            &mut materials,
        )?);
    }
    // What parts bring from other files, bound to this skeleton by the names of its bones.
    let mut brought: Vec<Brought> = Vec::new();
    for (index, part) in cfg.parts.iter().enumerate() {
        if let Some(style) = &part.groom {
            anyhow::ensure!(
                part.from.is_none() && part.meshes.is_empty() && part.materials.is_empty(),
                "part {} has both a groom and a source mesh",
                part.name
            );
            brought.push(style.build(index, &bone_names, &read[0], &mut materials)?);
            continue;
        }
        let Some(from) = &part.from else {
            continue;
        };
        let other = others
            .iter()
            .find(|other| other.name == *from)
            .with_context(|| {
                format!(
                    "part `{}` is read from `{from}`, which was not given",
                    part.name
                )
            })?;
        brought.extend(
            read_brought(index, part, other, &skeleton, &bone_names, &mut materials)
                .with_context(|| format!("part `{}`, read from `{from}`", part.name))?,
        );
    }
    let mut morph_names: Vec<String> = Vec::new();
    for prim in read
        .iter()
        .flatten()
        .chain(brought.iter().flat_map(|brought| &brought.prims))
    {
        for (name, _) in &prim.morphs {
            if !morph_names.contains(name) {
                morph_names.push(name.clone());
            }
        }
    }

    // 5. The primary mesh joined into one surface, its UVs kept per face corner.
    let mut gathered = Gathered::default();
    let primary_prims = &read[0];
    let welded = gathered.weld(primary_prims, &morph_names);
    let mut quads = Vec::new();
    let mut face_uvs = Vec::new();
    let mut face_materials = Vec::new();
    let mut face_material_names = Vec::new();
    for (prim, (q, f)) in primary_prims.iter().zip(welded) {
        face_materials.extend(std::iter::repeat_n(prim.material, q.len()));
        face_material_names.extend(std::iter::repeat_n(prim.material_name.clone(), q.len()));
        quads.extend(q);
        face_uvs.extend(f);
    }
    if gathered.positions.is_empty() || quads.is_empty() {
        bail!("primary glTF mesh had no triangles");
    }
    let body_vertices = gathered.positions.len();
    // The body's normals are worked out from its faces, as its shapes' are.
    gathered.normals.fill(Vec3::ZERO);

    // 6. The other meshes as parts sharing the pack's vertices, each joined on its own.
    let mut aux_submeshes = Vec::new();
    // The glTF mesh and node each came from, the material it is drawn in, and the part
    // that brought it from another file.
    let mut aux_sources: Vec<AuxSource> = Vec::new();
    let own = ordered.iter().zip(&read).skip(1).map(|(node, prims)| {
        let from = [
            node.name().map(str::to_owned),
            node.mesh().and_then(|m| m.name().map(str::to_owned)),
        ];
        let bone = joint_above(node.index(), &node_parent, &skeleton);
        (from, bone, prims, None)
    });
    let theirs = brought.iter().map(|brought| {
        (
            brought.from.clone(),
            brought.bone,
            &brought.prims,
            Some(brought.part),
        )
    });
    for (from, parent_bone, prims, part) in own.chain(theirs) {
        let named = from.iter().flatten().next().map_or("aux", String::as_str);
        // What a part brings is called after the part, so it shares no name with a mesh
        // of the character's own or of another part.
        let aux_name = part.map_or_else(
            || named.to_owned(),
            |part| format!("{}/{named}", cfg.parts[part].name),
        );
        let first = gathered.positions.len();
        let welded = gathered.weld(prims, &morph_names);
        let faces: Vec<Vec<[u32; 4]>> = welded.iter().map(|(q, _)| q.clone()).collect();
        gathered.keep_drawn_normals(first, &faces);
        for (pi, (prim, (q, f))) in prims.iter().zip(welded).enumerate() {
            let part_name = if pi == 0 {
                aux_name.clone()
            } else {
                format!("{aux_name}_{pi}")
            };
            let material = &materials.list[usize::from(prim.material)];
            aux_sources.push(AuxSource {
                from: from.clone(),
                material: prim.material_name.clone(),
                part,
            });
            aux_submeshes.push(AuxSubmeshTemplate {
                name: part_name,
                material_key: format!("pack:{}", prim.material),
                quads: q,
                face_uvs: f,
                default_bone: Some(parent_bone),
                recess_z: 0.0,
                fallback: PbrFallback {
                    base_color: material.base_color,
                    metallic: material.metallic,
                    roughness: material.roughness,
                    ior: 1.5,
                    clearcoat: 0.0,
                    clearcoat_roughness: 0.5,
                },
                morph_policy: AuxMorphPolicy::PackMatched,
                material: Some(prim.material),
            });
        }
    }
    let Gathered {
        positions,
        mut normals,
        mut colors,
        uvs,
        joint_indices,
        joint_weights,
        uv_pool,
        morphs: dense_morphs,
        ..
    } = gathered;
    // Neither is kept by a pack no part of which it changes.
    if normals.iter().all(|normal| *normal == Vec3::ZERO) {
        normals = Vec::new();
    }
    let one = 1.0_f32.to_bits();
    if colors
        .iter()
        .flatten()
        .all(|channel| channel.to_bits() == one)
    {
        colors = Vec::new();
    }
    let body = &positions[..body_vertices];

    // 7. Bones anchored on their nearest vertex of the body, the offset from it exact at
    //    rest.
    let figure = {
        let (lo, hi) = body
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), p| {
                (l.min(p.y), h.max(p.y))
            });
        (hi - lo).max(1e-3)
    };
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); bone_count];
    for (b, parent) in skeleton.parents.iter().enumerate() {
        if let Some(p) = parent {
            children[usize::from(*p)].push(b);
        }
    }
    let mut roles: Vec<Option<BoneRole>> = bone_names
        .iter()
        .map(|name| {
            cfg.bone_roles
                .get(name)
                .cloned()
                .or_else(|| infer_bone_role(name))
        })
        .collect();
    // A spine's bones are numbered up from the pelvis in the order they hang: Mixamo's
    // `Spine`, `Spine1` and `Spine2` are the first, second and third, where a name alone
    // would make `Spine1` the first as it is in SMPL's `spine1..3`.
    let mut level = 0u8;
    for (bone, role) in roles.iter_mut().enumerate() {
        if matches!(role, Some(BoneRole::Spine(_)))
            && !cfg.bone_roles.contains_key(&bone_names[bone])
        {
            *role = Some(BoneRole::Spine(level));
            level = level.saturating_add(1);
        }
    }
    let bone_by_name: HashMap<&str, u16> = bone_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i as u16))
        .collect();
    let find_bone = |name: &str, what: &str| -> Result<u16> {
        bone_by_name
            .get(name)
            .copied()
            .with_context(|| format!("{what} names `{name}`, which is no bone of the skeleton"))
    };
    let mut twists = vec![None; bone_count];
    for (twist, spec) in &cfg.twist_drivers {
        let bone = find_bone(twist, "a twist driver")?;
        twists[usize::from(bone)] = Some(TwistDriver {
            source_bone: find_bone(&spec.source, "a twist driver")?,
            weight: spec.weight,
        });
    }
    let bones: Vec<BoneTemplate> = (0..bone_count)
        .map(|b| {
            let head_at = skeleton.bind_position(b);
            let tail_at = if children[b].is_empty() {
                let along = skeleton.parents[b]
                    .map_or(figure * 0.05, |p| {
                        head_at.distance(skeleton.bind_position(usize::from(p))) * 0.5
                    })
                    .max(figure * 0.01);
                head_at + (skeleton.bind_rotation(b) * Vec3::Y) * along
            } else {
                children[b]
                    .iter()
                    .map(|&c| skeleton.bind_position(c))
                    .sum::<Vec3>()
                    / children[b].len() as f32
            };
            BoneTemplate {
                name: bone_names[b].clone(),
                parent: skeleton.parents[b],
                head: anchor_point(body, head_at),
                tail: anchor_point(body, tail_at),
                world_bind_rotation: skeleton.bind_rotation(b),
                role: roles[b].clone(),
                twist: twists[b],
            }
        })
        .collect();

    // 8. Shape keys: those a slider names, or the manifest lists, baked at build.
    let mut identity: BTreeSet<&str> = cfg.identity_morphs.iter().map(String::as_str).collect();
    for slider in &cfg.sliders {
        match &slider.rule {
            SliderRule::Direct { target, .. } => {
                identity.insert(target);
            }
            SliderRule::Bipolar { pos, neg, .. } => {
                identity.insert(pos);
                identity.insert(neg);
            }
            SliderRule::Contour => {
                identity.insert(&slider.name);
            }
            SliderRule::Facial { .. } | SliderRule::Complexion => {
                anyhow::bail!("measured sliders are generated with face_frame");
            }
            // It moves the body about its bones and names no shape.
            SliderRule::Reshape { .. } => {}
        }
    }
    let mut morphs = Vec::with_capacity(morph_names.len());
    for (id, name) in morph_names.iter().enumerate() {
        let mut dense = vec![Vec3::ZERO; positions.len()];
        for &(vertex, delta) in dense_morphs.get(&(id as u16)).into_iter().flatten() {
            dense[vertex as usize] = delta;
        }
        let category = if identity.contains(name.as_str()) {
            MorphCategory::Identity
        } else {
            MorphCategory::Expression
        };
        morphs.push(MorphTargetDef::from_dense(
            name.clone(),
            category,
            &dense,
            1e-6,
        ));
    }

    // 9. Regions.
    let humanoid = [
        BoneRole::Pelvis,
        BoneRole::Head,
        BoneRole::ThighLeft,
        BoneRole::ThighRight,
        BoneRole::UpperArmLeft,
        BoneRole::UpperArmRight,
    ]
    .iter()
    .all(|role| roles.contains(&Some(role.clone())));
    let (regions, face_regions, face_region_ids) = if !cfg.regions.is_empty() {
        let mut ids = Vec::with_capacity(quads.len());
        for name in &face_material_names {
            let region = cfg.material_regions.get(name).unwrap_or(name);
            let id = cfg
                .regions
                .iter()
                .position(|r| r.name == *region)
                .with_context(|| {
                    format!(
                        "material `{name}` is in no region of the manifest's ({}); map it with \
                         `material_regions`",
                        cfg.regions
                            .iter()
                            .map(|r| r.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?;
            ids.push(id as u16);
        }
        let legacy = ids
            .iter()
            .map(|&id| {
                cfg.regions[usize::from(id)]
                    .legacy
                    .unwrap_or(BodyRegion::Chest)
            })
            .collect();
        (cfg.regions.clone(), legacy, ids)
    } else if humanoid {
        let waist = waist_line(body, &roles, &skeleton);
        let regions: Vec<BodyRegion> = quads
            .iter()
            .map(|q| {
                face_region(
                    &q[..3],
                    &positions,
                    &joint_indices,
                    &joint_weights,
                    &roles,
                    &skeleton,
                    waist,
                )
            })
            .collect();
        let ids = regions.iter().map(|&r| u16::from(r as u8)).collect();
        (RegionDef::standard_humanoid(), regions, ids)
    } else {
        // A region a material. No face is in a humanoid region, so the humanoid tag each
        // face must carry is read by nothing.
        let mut regions: Vec<RegionDef> = Vec::new();
        let mut ids = Vec::with_capacity(quads.len());
        for name in &face_material_names {
            let id = regions
                .iter()
                .position(|r| r.name == *name)
                .unwrap_or_else(|| {
                    regions.push(RegionDef {
                        name: name.clone(),
                        legacy: None,
                    });
                    regions.len() - 1
                });
            ids.push(id as u16);
        }
        (regions, vec![BodyRegion::Chest; quads.len()], ids)
    };

    // 10. Sockets: `socket_*` empty nodes, at their bind under their bone, and the
    //     manifest's own.
    let mut sockets = Vec::new();
    let mut seen_sockets = BTreeSet::new();
    for node in doc.nodes() {
        let Some(name) = node.name() else {
            continue;
        };
        if node.mesh().is_some()
            || !name.starts_with("socket_")
            || skeleton.bone_of.contains_key(&node.index())
        {
            continue;
        }
        let parent_bone = joint_above(node.index(), &node_parent, &skeleton);
        let parent_node = skeleton.nodes[usize::from(parent_bone)];
        let relative = rigid(node_world[parent_node]).inverse() * rigid(node_world[node.index()]);
        let world = skeleton.binds[usize::from(parent_bone)] * relative;
        let (_, rot, pos) = world.to_scale_rotation_translation();
        let origin = anchor_point(body, pos);
        let mut forward_target = origin.clone();
        forward_target.offset += (rot * Vec3::Z).normalize_or(Vec3::Z);
        seen_sockets.insert(name.to_owned());
        sockets.push(SocketTemplate::named(
            name,
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint: (rot * Vec3::Y).normalize_or(Vec3::Y),
            },
        ));
    }
    for spec in &cfg.sockets {
        if !seen_sockets.insert(spec.name.clone()) {
            continue;
        }
        let parent_bone = find_bone(&spec.parent_bone, &format!("socket `{}`", spec.name))?;
        let base_pos = skeleton.bind_position(usize::from(parent_bone));
        let origin = anchor_point(body, base_pos + Vec3::from_array(spec.offset));
        let mut forward_target = origin.clone();
        forward_target.offset += Vec3::from_array(spec.forward).normalize_or(Vec3::Z);
        sockets.push(SocketTemplate::named(
            spec.name.clone(),
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint: Vec3::from_array(spec.up).normalize_or(Vec3::Y),
            },
        ));
    }

    if cfg.build_sockets && humanoid && cfg.regions.is_empty() {
        let shape = Figure {
            body,
            quads: &quads,
            regions: &face_regions,
            roles: &roles,
            skeleton: &skeleton,
        };
        for socket in standard_sockets(&shape) {
            if seen_sockets.insert(socket.name.clone()) {
                sockets.push(socket);
            }
        }
    }

    // 11. A capsule a bone, from the vertices it moves most.
    let mut bone_verts: HashMap<u16, BTreeSet<u32>> = HashMap::new();
    for q in &quads {
        for &vi in q {
            let (ji, jw) = (joint_indices[vi as usize], joint_weights[vi as usize]);
            let most = (0..4).max_by(|&a, &b| jw[a].total_cmp(&jw[b])).unwrap_or(0);
            bone_verts.entry(ji[most]).or_default().insert(vi);
        }
    }
    let colliders: Vec<ColliderTemplate> = bones
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let verts = bone_verts.get(&(i as u16))?;
            (verts.len() >= 3).then(|| ColliderTemplate {
                name: b.name.clone(),
                bone: i as u16,
                sample_vertices: verts.iter().step_by(2).copied().collect(),
            })
        })
        .collect();

    // 12. Named landmarks & optional head-swap spec.
    let mut landmarks = BTreeMap::new();
    for (lname, lspec) in &cfg.landmarks {
        let bone = find_bone(&lspec.bone, &format!("landmark `{lname}`"))?;
        let base_pos = skeleton.bind_position(usize::from(bone));
        landmarks.insert(
            lname.clone(),
            anchor_point(body, base_pos + Vec3::from_array(lspec.offset)),
        );
    }
    let head_swap = cfg.head_swap.as_ref().map(|hs| HeadSwapSpec {
        head_regions: if hs.head_regions.is_empty() && humanoid {
            [
                BodyRegion::Scalp,
                BodyRegion::Face,
                BodyRegion::Ears,
                BodyRegion::Neck,
            ]
            .map(|region| u16::from(region as u8))
            .to_vec()
        } else {
            hs.head_regions
                .iter()
                .filter_map(|name| {
                    regions
                        .iter()
                        .position(|r| r.name == *name)
                        .map(|i| i as u16)
                })
                .collect()
        },
        head_bone: hs
            .head_bone
            .as_deref()
            .and_then(|n| bone_by_name.get(n).copied()),
        held_m: hs.held_m,
        free_m: hs.free_m,
    });

    let parts = parts_of(cfg, &aux_submeshes, &aux_sources, &face_material_names)?;
    let (materials_list, images) = materials.finish();
    let mut sliders = cfg.sliders.clone();
    if cfg.build_sliders {
        sliders.extend(
            build_sliders(&bones)
                .into_iter()
                .filter(|built| !cfg.sliders.iter().any(|own| own.name == built.name)),
        );
    }
    let mut traits = cfg.traits.clone();
    if cfg.build_sliders {
        traits.extend(build_traits(&sliders, &cfg.traits));
    }
    let mut pack = BodyPack {
        name: cfg
            .name
            .clone()
            .or_else(|| primary_mesh.name().map(str::to_owned))
            .unwrap_or_else(|| "gltf-character".into()),
        license: cfg
            .license
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "NOASSERTION".into()),
        mesh: CanonicalMesh {
            positions,
            uvs,
            uv_pool,
            face_uvs,
            quads,
            face_regions,
            face_region_ids,
            joint_indices,
            joint_weights,
            face_materials,
            normals,
            colors,
        },
        regions,
        morphs,
        bones,
        sockets,
        colliders,
        eyes: None,
        aux_submeshes,
        landmarks,
        sliders,
        head_swap,
        height_policy: cfg.height_policy,
        materials: materials_list,
        images,
        sways: cfg.sways.clone(),
        parts,
        dyes: cfg
            .dyes
            .iter()
            .map(|(name, materials)| PackDye {
                name: name.clone(),
                materials: materials.clone(),
            })
            .collect(),
        traits,
    };
    if let Some(frame) = cfg.figure_frame {
        figure::add_sliders(frame, &mut pack, body_vertices)?;
    }
    if let Some(frame) = &cfg.face_frame {
        identity::add_sliders(*frame, &mut pack, body_vertices)?;
    }
    for (name, source) in &cfg.irises {
        let mut found = false;
        for material in pack.materials.iter_mut().filter(|mat| &mat.name == name) {
            let image = material
                .base_color_map
                .and_then(|i| pack.images.get(i as usize))
                .with_context(|| format!("missing eye colour map for {name}"))?;
            material.iris = Some(
                source
                    .layout(image)
                    .with_context(|| format!("measuring {name}"))?,
            );
            found = true;
        }
        anyhow::ensure!(found, "no material named {name} for an iris");
    }
    if matches!(cfg.complexion, Complexion::Measured) {
        let frame = cfg.face_frame.context("complexion needs face_frame")?;
        let mut found = false;
        for &index in &pack.mesh.face_materials {
            let material = &mut pack.materials[index as usize];
            if material.skin {
                material.complexion = Some(frame);
                found = true;
            }
        }
        anyhow::ensure!(found, "complexion needs a primary skin material");
        for control in FaceFrame::finishes() {
            anyhow::ensure!(
                !pack.sliders.iter().any(|s| s.name == control.name),
                "complexion conflicts with slider {}",
                control.name
            );
            pack.sliders.push(control);
        }
    }
    populate_standard_landmarks(&mut pack);
    if cfg.hero_rig || force_hero_rig {
        ensure_hero_rig(&mut pack);
    }
    pack.validate().context("validating compiled glTF pack")?;
    Ok(pack)
}

/// Where an auxiliary submesh came from.
struct AuxSource {
    /// The names of its glTF node and mesh.
    from: [Option<String>; 2],
    /// The name of the material it is drawn in.
    material: String,
    /// The part that brought it from another file, by its place in the manifest.
    part: Option<usize>,
}

/// The parts the manifest declares, each made of the submeshes its meshes and materials
/// name in the character's own file, or of those it brought from another. `sources` has
/// where each of `aux` came from; `body_materials` are the materials of the body's own
/// mesh, a face each.
fn parts_of(
    cfg: &GltfPackManifest,
    aux: &[AuxSubmeshTemplate],
    sources: &[AuxSource],
    body_materials: &[String],
) -> Result<Vec<PackPart>> {
    let mut parts = Vec::with_capacity(cfg.parts.len());
    for (index, spec) in cfg.parts.iter().enumerate() {
        let mut covers = BodyRegionMask::NONE;
        for region in &spec.covers {
            let Some(region) = BodyRegion::from_name(region) else {
                bail!(
                    "part `{}` covers `{region}`, which is no region of a body",
                    spec.name
                );
            };
            covers = covers.with(region);
        }
        let made = |meshes: Vec<String>| PackPart {
            name: spec.name.clone(),
            slot: spec.slot.clone(),
            layer: spec.layer,
            meshes,
            covers,
            hair: spec.hair,
        };
        if spec.from.is_some() || spec.groom.is_some() {
            // Read and checked where it was brought.
            let meshes = aux
                .iter()
                .zip(sources)
                .filter(|(_, source)| source.part == Some(index))
                .map(|(aux, _)| aux.name.clone())
                .collect();
            parts.push(made(meshes));
            continue;
        }
        if let Some(own) = spec
            .materials
            .iter()
            .find(|name| body_materials.contains(name))
        {
            bail!(
                "part `{}` names the material `{own}`, which the body's own mesh is drawn in; \
                 a part is made of other meshes than the body's",
                spec.name
            );
        }
        let own = || sources.iter().filter(|source| source.part.is_none());
        let named = |source: &AuxSource| {
            source.part.is_none()
                && (source
                    .from
                    .iter()
                    .flatten()
                    .any(|name| spec.meshes.contains(name))
                    || spec.materials.contains(&source.material))
        };
        let meshes: Vec<String> = aux
            .iter()
            .zip(sources)
            .filter(|(_, source)| named(source))
            .map(|(aux, _)| aux.name.clone())
            .collect();
        for mesh in &spec.meshes {
            if !own().any(|source| source.from.iter().flatten().any(|name| name == mesh)) {
                bail!(
                    "part `{}` names the mesh `{mesh}`, which the glTF does not have beside \
                     the body's own",
                    spec.name
                );
            }
        }
        for material in &spec.materials {
            if !own().any(|source| source.material == *material) {
                bail!(
                    "part `{}` names the material `{material}`, which no mesh beside the \
                     body's own is drawn in",
                    spec.name
                );
            }
        }
        parts.push(made(meshes));
    }
    Ok(parts)
}

/// The meshes `part` names in `other`, read into the character's bind: each vertex by its
/// own skin's inverse bind matrices onto the bones of `skeleton` that its joints are
/// called after.
fn read_brought<'a>(
    index: usize,
    part: &GltfPartSpec,
    other: &'a Other,
    skeleton: &Skeleton,
    bone_names: &[String],
    materials: &mut Materials<'a>,
) -> Result<Vec<Brought>> {
    if !part.materials.is_empty() {
        bail!("a part from another file names its meshes there, not its materials");
    }
    if part.meshes.is_empty() {
        bail!("it names no mesh of that file");
    }
    let doc = &other.doc;
    let node_count = doc.nodes().len();
    let mut node_parent: Vec<Option<usize>> = vec![None; node_count];
    for node in doc.nodes() {
        for child in node.children() {
            node_parent[child.index()] = Some(node.index());
        }
    }
    let mut node_world: Vec<Mat4> = vec![Mat4::IDENTITY; node_count];
    let mut computed = vec![false; node_count];
    for i in 0..node_count {
        compute_node_world(doc, &node_parent, i, &mut node_world, &mut computed);
    }
    // The character's skeleton as this file's nodes hold it: a node is the bone it is
    // called after.
    let bone_by_name: HashMap<&str, u16> = bone_names
        .iter()
        .enumerate()
        .map(|(bone, name)| (name.as_str(), bone as u16))
        .collect();
    let mut bone_of = HashMap::new();
    let mut nodes = vec![usize::MAX; bone_names.len()];
    for node in doc.nodes() {
        if let Some(&bone) = node.name().and_then(|name| bone_by_name.get(name)) {
            bone_of.insert(node.index(), bone);
            nodes[usize::from(bone)] = node.index();
        }
    }
    let theirs = Skeleton {
        nodes,
        bone_of,
        parents: skeleton.parents.clone(),
        binds: skeleton.binds.clone(),
        scaled: skeleton.scaled.clone(),
    };
    materials.enter(&other.buffers, other.base_dir.as_deref());
    let mut out = Vec::new();
    for name in &part.meshes {
        let found: Vec<gltf::Node<'_>> = doc
            .nodes()
            .filter(|node| {
                node.mesh().is_some_and(|mesh| {
                    node.name() == Some(name.as_str()) || mesh.name() == Some(name.as_str())
                })
            })
            .collect();
        if found.is_empty() {
            bail!("it names the mesh `{name}`, which that file does not have");
        }
        for node in found {
            if let Some(skin) = node.skin() {
                if let Some(joint) = skin
                    .joints()
                    .find(|joint| !theirs.bone_of.contains_key(&joint.index()))
                {
                    bail!(
                        "its mesh `{name}` is skinned to `{}`, which is no bone of the character",
                        joint.name().unwrap_or("a bone with no name")
                    );
                }
            } else {
                let mut above = node_parent[node.index()];
                while above.is_some_and(|n| !theirs.bone_of.contains_key(&n)) {
                    above = above.and_then(|n| node_parent[n]);
                }
                if above.is_none() {
                    bail!("its mesh `{name}` has no skin and hangs from no bone of the character");
                }
            }
            let prims = read_mesh_node(
                &node,
                &other.buffers,
                &theirs,
                &node_parent,
                &node_world,
                materials,
            )?;
            out.push(Brought {
                part: index,
                from: [
                    node.name().map(str::to_owned),
                    node.mesh().and_then(|mesh| mesh.name().map(str::to_owned)),
                ],
                bone: joint_above(node.index(), &node_parent, &theirs),
                prims,
            });
        }
    }
    Ok(out)
}

/// The height of the waist of a body with a trunk, as the wardrobe draws the line its
/// garments are hemmed and belted at: 45 parts in a hundred of the way from the pelvis
/// to the first bone of the spine, and between 51 and 60 parts in a hundred of the way
/// up the body. `None` for a skeleton without those two bones.
fn waist_line(body: &[Vec3], roles: &[Option<BoneRole>], skeleton: &Skeleton) -> Option<f32> {
    let at = |wanted: BoneRole| {
        roles
            .iter()
            .position(|role| role.as_ref() == Some(&wanted))
            .map(|bone| skeleton.bind_position(bone).y)
    };
    let (pelvis, spine) = (at(BoneRole::Pelvis)?, at(BoneRole::Spine(0))?);
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for position in body {
        low = low.min(position.y);
        high = high.max(position.y);
    }
    let height = high - low;
    (height > 0.0)
        .then(|| (pelvis + (spine - pelvis) * 0.45).clamp(low + 0.51 * height, low + 0.60 * height))
}

/// The humanoid region of a face: that of the bone moving its corners most, or of the
/// nearest bone above it that has one. The front of the head is the face and its back the
/// scalp; the front of the torso is the chest and the abdomen, its back the back.
///
/// The hips end at `waist`. Skin above it that the pelvis or a thigh moves is the
/// abdomen's or the lower back's: on a skeleton whose pelvis sits high it is what a
/// tunic hemmed at the waist covers, and what trousers do not.
fn face_region(
    corners: &[u32],
    positions: &[Vec3],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    roles: &[Option<BoneRole>],
    skeleton: &Skeleton,
    waist: Option<f32>,
) -> BodyRegion {
    let mut weight_of: BTreeMap<u16, f32> = BTreeMap::new();
    let mut centre = Vec3::ZERO;
    for &v in corners {
        let v = v as usize;
        centre += positions[v];
        for k in 0..4 {
            *weight_of.entry(joints[v][k]).or_default() += weights[v][k];
        }
    }
    centre /= corners.len() as f32;
    let mut bone = weight_of
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(&b, _)| usize::from(b));
    loop {
        let front = centre.z >= skeleton.bind_position(bone).z;
        let side = |front_region, back_region| if front { front_region } else { back_region };
        let found = match &roles[bone] {
            Some(BoneRole::Head | BoneRole::Jaw | BoneRole::EyeLeft | BoneRole::EyeRight) => {
                Some(side(BodyRegion::Face, BodyRegion::Scalp))
            }
            Some(BoneRole::Ear { .. }) => Some(BodyRegion::Ears),
            Some(BoneRole::Neck(_)) => Some(BodyRegion::Neck),
            Some(BoneRole::Pelvis | BoneRole::Root) => Some(BodyRegion::Pelvis),
            Some(BoneRole::Spine(0)) => Some(side(BodyRegion::Abdomen, BodyRegion::LowerBack)),
            Some(BoneRole::Spine(_)) => Some(side(BodyRegion::Chest, BodyRegion::UpperBack)),
            Some(BoneRole::ClavicleLeft) => Some(BodyRegion::ShoulderL),
            Some(BoneRole::ClavicleRight) => Some(BodyRegion::ShoulderR),
            Some(BoneRole::UpperArmLeft) => Some(BodyRegion::UpperArmL),
            Some(BoneRole::UpperArmRight) => Some(BodyRegion::UpperArmR),
            Some(BoneRole::LowerArmLeft) => Some(BodyRegion::ForearmL),
            Some(BoneRole::LowerArmRight) => Some(BodyRegion::ForearmR),
            Some(BoneRole::HandLeft) => Some(BodyRegion::HandL),
            Some(BoneRole::HandRight) => Some(BodyRegion::HandR),
            Some(BoneRole::Finger { left, .. }) => Some(if *left {
                BodyRegion::HandL
            } else {
                BodyRegion::HandR
            }),
            Some(BoneRole::ThighLeft) => Some(BodyRegion::ThighL),
            Some(BoneRole::ThighRight) => Some(BodyRegion::ThighR),
            Some(BoneRole::CalfLeft) => Some(BodyRegion::ShinL),
            Some(BoneRole::CalfRight) => Some(BodyRegion::ShinR),
            Some(
                BoneRole::FootLeft | BoneRole::FootRight | BoneRole::ToeLeft | BoneRole::ToeRight,
            ) => Some(BodyRegion::Feet),
            _ => None,
        };
        if let Some(region) = found {
            let hips = matches!(
                region,
                BodyRegion::Pelvis | BodyRegion::ThighL | BodyRegion::ThighR
            );
            return if hips && waist.is_some_and(|waist| centre.y > waist) {
                side(BodyRegion::Abdomen, BodyRegion::LowerBack)
            } else {
                region
            };
        }
        match skeleton.parents[bone] {
            Some(parent) => bone = usize::from(parent),
            None => return BodyRegion::Pelvis,
        }
    }
}

/// The transform without its scale.
fn rigid(matrix: Mat4) -> Mat4 {
    let (_, rotation, translation) = matrix.to_scale_rotation_translation();
    Mat4::from_rotation_translation(rotation.normalize(), translation)
}

/// The nearest bone at or above `node`, or the first bone.
fn joint_above(node: usize, parents: &[Option<usize>], skeleton: &Skeleton) -> u16 {
    let mut at = Some(node);
    while let Some(n) = at {
        if let Some(&bone) = skeleton.bone_of.get(&n) {
            return bone;
        }
        at = parents[n];
    }
    0
}

fn compute_node_world(
    doc: &gltf::Document,
    parents: &[Option<usize>],
    idx: usize,
    out: &mut [Mat4],
    done: &mut [bool],
) {
    if done[idx] {
        return;
    }
    let parent_m = if let Some(p) = parents[idx] {
        compute_node_world(doc, parents, p, out, done);
        out[p]
    } else {
        Mat4::IDENTITY
    };
    let Some(node) = doc.nodes().nth(idx) else {
        done[idx] = true;
        return;
    };
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    out[idx] = parent_m * local;
    done[idx] = true;
}

/// A skin's joints and inverse bind matrices.
fn skin_joints(skin: &gltf::Skin<'_>, buffers: &[Vec<u8>]) -> Result<(Vec<usize>, Vec<Mat4>)> {
    let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
    let reader = skin.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
    let ibms: Vec<Mat4> = reader.read_inverse_bind_matrices().map_or_else(
        || vec![Mat4::IDENTITY; joints.len()],
        |it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
    );
    let name = skin.name().unwrap_or("?");
    if ibms.len() != joints.len() {
        bail!(
            "skin `{name}` has {} inverse bind matrices for {} joints",
            ibms.len(),
            joints.len()
        );
    }
    if ibms.iter().any(|m| m.determinant().abs() < 1e-12) {
        bail!("skin `{name}` has a singular inverse bind matrix");
    }
    Ok((joints, ibms))
}

/// Puts `n` in `order` after the joints above it, if it is a joint not yet placed.
fn place(
    n: usize,
    parents: &[Option<usize>],
    is_joint: &[bool],
    placed: &mut [bool],
    order: &mut Vec<usize>,
) {
    if placed[n] || !is_joint[n] {
        return;
    }
    placed[n] = true;
    let mut up = parents[n];
    while let Some(p) = up {
        if is_joint[p] {
            place(p, parents, is_joint, placed, order);
            break;
        }
        up = parents[p];
    }
    order.push(n);
}

/// The joints of every skin of `meshes`, parents first, each bound where its skin's
/// inverse bind matrix puts it in the scene.
///
/// A skin's bind is in its mesh's space, which glTF does not place; it is placed where the
/// skin's root-most joint is as the file rests it, which is where the mesh is drawn when
/// the file rests in its bind pose. A joint two skins share is bound by the first.
#[allow(
    clippy::too_many_lines,
    reason = "each skin's binds, the joints in order, then each bind checked"
)]
fn extract_skeleton(
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    meshes: &[gltf::Node<'_>],
    node_parent: &[Option<usize>],
    node_world: &[Mat4],
) -> Result<Skeleton> {
    let mut is_joint = vec![false; node_parent.len()];
    let mut scaled_bind: HashMap<usize, Mat4> = HashMap::new();
    for node in meshes {
        let Some(skin) = node.skin() else {
            continue;
        };
        let (joints, ibms) = skin_joints(&skin, buffers)?;
        // The root-most joint: the one with fewest joints of this skin above it.
        let depth = |n: usize| {
            let mut d = 0;
            let mut at = node_parent[n];
            while let Some(p) = at {
                if joints.contains(&p) {
                    d += 1;
                }
                at = node_parent[p];
            }
            d
        };
        let root = (0..joints.len())
            .min_by_key(|&i| depth(joints[i]))
            .unwrap_or(0);
        let placed = node_world[joints[root]] * ibms[root];
        for (i, &joint) in joints.iter().enumerate() {
            is_joint[joint] = true;
            scaled_bind
                .entry(joint)
                .or_insert(placed * ibms[i].inverse());
        }
    }
    if scaled_bind.is_empty() {
        // Nothing skinned: one bone where the primary mesh is, which every vertex follows.
        let root = meshes[0].index();
        is_joint[root] = true;
        scaled_bind.insert(root, node_world[root]);
    }

    // Parents first.
    let mut order = Vec::new();
    let mut placed = vec![false; node_parent.len()];
    for n in 0..node_parent.len() {
        place(n, node_parent, &is_joint, &mut placed, &mut order);
    }
    let bone_of: HashMap<usize, u16> = order
        .iter()
        .enumerate()
        .map(|(b, &n)| (n, b as u16))
        .collect();
    let parents: Vec<Option<u16>> = order
        .iter()
        .map(|&n| {
            let mut up = node_parent[n];
            while let Some(p) = up {
                if let Some(&b) = bone_of.get(&p) {
                    return Some(b);
                }
                up = node_parent[p];
            }
            None
        })
        .collect();
    let mut binds = Vec::with_capacity(order.len());
    let mut scaled = Vec::with_capacity(order.len());
    for &n in &order {
        let bind = scaled_bind[&n];
        let (scale, rotation, translation) = bind.to_scale_rotation_translation();
        let name = doc
            .nodes()
            .nth(n)
            .and_then(|node| node.name().map(str::to_owned))
            .unwrap_or_else(|| format!("node {n}"));
        if bind.determinant() <= 0.0 {
            bail!(
                "bone `{name}` is bound mirrored (scale {scale}); apply the scale in the source \
                 before export"
            );
        }
        if scale.max_element() - scale.min_element() > 1e-3 * scale.max_element() {
            bail!(
                "bone `{name}` is bound with an uneven scale {scale}; apply the scale in the \
                 source before export"
            );
        }
        if !rotation.is_finite() || !translation.is_finite() {
            bail!("bone `{name}` has a bind that is not finite");
        }
        binds.push(Mat4::from_rotation_translation(
            rotation.normalize(),
            translation,
        ));
        scaled.push(bind);
    }
    Ok(Skeleton {
        nodes: order,
        bone_of,
        parents,
        binds,
        scaled,
    })
}

/// Reads one mesh node's primitives into the pack's bind: each vertex skinned by its own
/// skin's inverse bind matrices onto the skeleton's binds, or for a mesh with no skin hung
/// rigidly from the bone above it.
#[allow(clippy::too_many_lines)]
fn read_mesh_node(
    node: &gltf::Node<'_>,
    buffers: &[Vec<u8>],
    skeleton: &Skeleton,
    node_parent: &[Option<usize>],
    node_world: &[Mat4],
    materials: &mut Materials<'_>,
) -> Result<Vec<Primitive>> {
    let mesh = node.mesh().context("a mesh node without a mesh")?;
    let mesh_name = mesh.name().or(node.name()).unwrap_or("mesh").to_owned();
    let target_names = extract_mesh_target_names(&mesh);
    // Each skin joint's pack bone, and the matrix taking the mesh's space to the pack's
    // bind for a vertex wholly on it.
    let skin = node.skin();
    let (joint_bones, joint_matrices): (Vec<u16>, Vec<Mat4>) = if let Some(skin) = &skin {
        let (joints, ibms) = skin_joints(skin, buffers)?;
        joints
            .iter()
            .zip(&ibms)
            .map(|(j, ibm)| {
                let bone = skeleton.bone_of[j];
                (bone, skeleton.scaled[usize::from(bone)] * *ibm)
            })
            .unzip()
    } else {
        let bone = joint_above(node.index(), node_parent, skeleton);
        let bone_node = skeleton.nodes[usize::from(bone)];
        let relative = node_world[bone_node].inverse() * node_world[node.index()];
        (
            vec![bone],
            vec![skeleton.scaled[usize::from(bone)] * relative],
        )
    };

    let mut out = Vec::new();
    for (pi, prim) in mesh.primitives().enumerate() {
        let what = format!("primitive {pi} of mesh `{mesh_name}`");
        let reader = prim.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let Some(pos_iter) = reader.read_positions() else {
            continue;
        };
        let raw_pos: Vec<Vec3> = pos_iter.map(Vec3::from_array).collect();
        let n = raw_pos.len();
        let raw_normals: Option<Vec<Vec3>> = reader
            .read_normals()
            .map(|it| it.map(Vec3::from_array).collect());
        let uvs: Vec<Vec2> = reader.read_tex_coords(0).map_or_else(
            || vec![Vec2::ZERO; n],
            |tc| tc.into_f32().map(Vec2::from_array).collect(),
        );
        let colors: Option<Vec<[f32; 4]>> = reader
            .read_colors(0)
            .map(|colors| colors.into_rgba_f32().collect());
        if colors.as_ref().is_some_and(|colors| colors.len() != n) {
            bail!("{what} has a colour for some of its vertices and not for others");
        }
        // Every set of joints and weights, merged by joint and cut to the four largest.
        let mut sets: Vec<(Vec<[u16; 4]>, Vec<[f32; 4]>)> = Vec::new();
        if skin.is_some() {
            let mut set = 0;
            while let (Some(j), Some(w)) = (reader.read_joints(set), reader.read_weights(set)) {
                sets.push((j.into_u16().collect(), w.into_f32().collect()));
                set += 1;
            }
        }
        let mut influences = Vec::with_capacity(n);
        for v in 0..n {
            let mut all: Vec<(u16, f32)> = Vec::new();
            for (joints, weights) in &sets {
                let (Some(j), Some(w)) = (joints.get(v), weights.get(v)) else {
                    bail!("{what} has fewer joints or weights than positions");
                };
                for k in 0..4 {
                    if w[k] <= 0.0 {
                        continue;
                    }
                    if usize::from(j[k]) >= joint_bones.len() {
                        bail!(
                            "{what} names joint {} of a skin of {}",
                            j[k],
                            joint_bones.len()
                        );
                    }
                    match all.iter_mut().find(|(local, _)| *local == j[k]) {
                        Some((_, total)) => *total += w[k],
                        None => all.push((j[k], w[k])),
                    }
                }
            }
            if all.is_empty() {
                all.push((0, 1.0));
            }
            all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            all.truncate(4);
            let sum: f32 = all.iter().map(|(_, w)| w).sum();
            let mut four = [(0u16, 0.0f32); 4];
            for (slot, (local, w)) in all.iter().enumerate() {
                four[slot] = (*local, w / sum);
            }
            influences.push(four);
        }
        // Into the bind, blended by the vertex's own influences.
        let matrices: Vec<Mat4> = influences
            .iter()
            .map(|four| {
                four.iter()
                    .filter(|(_, w)| *w > 0.0)
                    .fold(Mat4::ZERO, |m, &(local, w)| {
                        m + joint_matrices[usize::from(local)] * w
                    })
            })
            .collect();
        let positions: Vec<Vec3> = raw_pos
            .iter()
            .zip(&matrices)
            .map(|(p, m)| m.transform_point3(*p))
            .collect();
        let normals: Option<Vec<Vec3>> = raw_normals.map(|normals| {
            normals
                .iter()
                .zip(&matrices)
                .map(|(nrm, m)| {
                    (Mat3::from_mat4(*m).inverse().transpose() * *nrm).normalize_or(Vec3::Y)
                })
                .collect()
        });
        let mut morphs: Vec<(String, Vec<Vec3>)> = Vec::new();
        for (ti, (disp, _, _)) in reader.read_morph_targets().enumerate() {
            let Some(disp) = disp else {
                continue;
            };
            let deltas: Vec<Vec3> = disp
                .zip(&matrices)
                .map(|(d, m)| m.transform_vector3(Vec3::from_array(d)))
                .collect();
            if deltas.len() != n {
                bail!(
                    "{what}'s shape key {ti} has {} deltas for {n} vertices",
                    deltas.len()
                );
            }
            let name = target_names
                .get(ti)
                .cloned()
                .unwrap_or_else(|| format!("morph_{ti}"));
            match morphs.iter_mut().find(|(known, _)| *known == name) {
                Some((_, existing)) => {
                    for (e, d) in existing.iter_mut().zip(deltas) {
                        *e += d;
                    }
                }
                None => morphs.push((name, deltas)),
            }
        }
        let indices: Vec<u32> = reader
            .read_indices()
            .map_or_else(|| (0..n as u32).collect(), |idx| idx.into_u32().collect());
        if let Some(&bad) = indices.iter().find(|&&i| i as usize >= n) {
            bail!("{what} names vertex {bad} of {n}");
        }
        let mut triangles = triangles_of(prim.mode(), &indices).with_context(|| what.clone())?;
        // glTF draws a face counterclockwise under a transform that keeps handedness and
        // clockwise under one that mirrors it: a mirrored face is turned to wind as the
        // pack's every face does.
        for triangle in &mut triangles {
            if matrices[triangle[0] as usize].determinant() < 0.0 {
                triangle.swap(1, 2);
            }
        }
        // A face wound against the normals the file gives its corners is drawn as wound,
        // with its normals worked out from its winding: said, as an exporter seldom
        // writes such a mesh by mistake.
        if let Some(normals) = &normals {
            let against = triangles
                .iter()
                .filter(|t| {
                    let [a, b, c] = t.map(|v| positions[v as usize]);
                    let given: Vec3 = t.iter().map(|&v| normals[v as usize]).sum();
                    (b - a).cross(c - a).dot(given) < 0.0
                })
                .count();
            if against * 2 > triangles.len() {
                eprintln!(
                    "warning: {what} winds {against} of its {} faces against its normals; \
                     they face the way they wind",
                    triangles.len()
                );
            }
        }
        let material = materials.material(&prim.material())?;
        let material_name = materials.list[usize::from(material)].name.clone();
        // The pack names bones, not a skin's joints.
        let influences = influences
            .into_iter()
            .map(|four| four.map(|(local, w)| (joint_bones[usize::from(local)], w)))
            .collect();
        out.push(Primitive {
            positions,
            normals,
            uvs,
            colors,
            influences,
            triangles,
            morphs,
            material,
            material_name,
        });
    }
    Ok(out)
}

/// A primitive's triangles in the order it draws them: a list as it is, a strip and a fan
/// unrolled with their winding kept. Degenerate triangles are dropped.
fn triangles_of(mode: gltf::mesh::Mode, indices: &[u32]) -> Result<Vec<[u32; 3]>> {
    use gltf::mesh::Mode;
    let mut out = Vec::new();
    match mode {
        Mode::Triangles => {
            if !indices.len().is_multiple_of(3) {
                bail!("a triangle list of {} indices", indices.len());
            }
            out.extend(indices.as_chunks::<3>().0.iter().copied());
        }
        Mode::TriangleStrip => {
            for i in 2..indices.len() {
                let (a, b, c) = (indices[i - 2], indices[i - 1], indices[i]);
                out.push(if i % 2 == 0 { [a, b, c] } else { [b, a, c] });
            }
        }
        Mode::TriangleFan => {
            for i in 2..indices.len() {
                out.push([indices[0], indices[i - 1], indices[i]]);
            }
        }
        other => bail!("it draws {other:?}; a character's surface must be triangles"),
    }
    out.retain(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
    Ok(out)
}

/// What a map is changed by before it is stored: glTF's normal scale, applied to the
/// normals' slope, and its occlusion strength.
#[derive(Clone, Copy, PartialEq)]
enum Tweak {
    None,
    NormalScale(f32),
    Occlusion(f32),
}

/// How a glTF material's alpha is used.
fn pack_alpha(material: &gltf::Material<'_>) -> PackAlpha {
    match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => PackAlpha::Opaque,
        gltf::material::AlphaMode::Mask => PackAlpha::Mask(material.alpha_cutoff().unwrap_or(0.5)),
        gltf::material::AlphaMode::Blend => PackAlpha::Blend,
    }
}

/// The pack's materials and maps, gathered from the glTF's as primitives use them.
struct Materials<'a> {
    buffers: &'a [Vec<u8>],
    base_dir: Option<&'a Path>,
    skin: &'a [String],
    hair: &'a [String],
    list: Vec<PackMaterial>,
    /// Which file is being read: the character's own is the first.
    file: usize,
    by_gltf: HashMap<(usize, Option<usize>), u16>,
    images: Vec<PackImage>,
    image_of: Vec<((usize, usize, bool, u32, u32), u32)>,
    decoded: HashMap<usize, image::RgbaImage>,
}

impl<'a> Materials<'a> {
    fn new(
        buffers: &'a [Vec<u8>],
        base_dir: Option<&'a Path>,
        skin: &'a [String],
        hair: &'a [String],
    ) -> Self {
        Self {
            buffers,
            base_dir,
            skin,
            hair,
            list: Vec::new(),
            file: 0,
            by_gltf: HashMap::new(),
            images: Vec::new(),
            image_of: Vec::new(),
            decoded: HashMap::new(),
        }
    }

    fn finish(self) -> (Vec<PackMaterial>, Vec<PackImage>) {
        (self.list, self.images)
    }

    /// Reads another file from here on. Its materials and maps are its own, whatever
    /// they are numbered; a map that is the same picture as one already held is held
    /// once.
    fn enter(&mut self, buffers: &'a [Vec<u8>], base_dir: Option<&'a Path>) {
        self.buffers = buffers;
        self.base_dir = base_dir;
        self.file += 1;
        self.decoded.clear();
    }

    /// The pack material a glTF material became.
    fn material(&mut self, material: &gltf::Material<'_>) -> Result<u16> {
        if let Some(&id) = self.by_gltf.get(&(self.file, material.index())) {
            return Ok(id);
        }
        let name = material.name().map_or_else(
            || {
                material
                    .index()
                    .map_or_else(|| "default".to_owned(), |i| format!("material_{i}"))
            },
            str::to_owned,
        );
        let what = format!("material `{name}`");
        let pbr = material.pbr_metallic_roughness();
        let mut map = |info: Option<(gltf::Texture<'_>, u32)>,
                       srgb: bool,
                       tweak: Tweak|
         -> Result<Option<u32>> {
            let Some((texture, set)) = info else {
                return Ok(None);
            };
            if set != 0 {
                bail!("{what} reads a map through UV set {set}; only the first is kept");
            }
            self.image(&texture, srgb, tweak)
                .map(Some)
                .with_context(|| what.clone())
        };
        let base_color_map = map(
            pbr.base_color_texture()
                .map(|i| (i.texture(), i.tex_coord())),
            true,
            Tweak::None,
        )?;
        // `KHR_texture_transform`, as Bevy's own loader reads it: the base colour map's
        // for the whole material.
        let uv_transform = pbr
            .base_color_texture()
            .and_then(|info| info.texture_transform())
            .map_or_else(ashlar_people::uv_identity, |transform| {
                glam::Affine2::from_scale_angle_translation(
                    transform.scale().into(),
                    -transform.rotation(),
                    transform.offset().into(),
                )
                .to_cols_array()
            });
        let metallic_roughness_map = map(
            pbr.metallic_roughness_texture()
                .map(|i| (i.texture(), i.tex_coord())),
            false,
            Tweak::None,
        )?;
        let normal = material.normal_texture();
        let normal_map = map(
            normal.as_ref().map(|n| (n.texture(), n.tex_coord())),
            false,
            normal
                .as_ref()
                .map_or(Tweak::None, |n| Tweak::NormalScale(n.scale())),
        )?;
        let occlusion = material.occlusion_texture();
        let occlusion_map = map(
            occlusion.as_ref().map(|o| (o.texture(), o.tex_coord())),
            false,
            occlusion
                .as_ref()
                .map_or(Tweak::None, |o| Tweak::Occlusion(o.strength())),
        )?;
        let emissive_map = map(
            material
                .emissive_texture()
                .map(|i| (i.texture(), i.tex_coord())),
            true,
            Tweak::None,
        )?;
        let alpha = pack_alpha(material);
        let pack = PackMaterial {
            skin: self.skin.contains(&name),
            complexion: None,
            iris: None,
            hair: self.hair.contains(&name),
            name,
            base_color: pbr.base_color_factor(),
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            emissive: material.emissive_factor(),
            alpha,
            double_sided: material.double_sided(),
            base_color_map,
            normal_map,
            metallic_roughness_map,
            occlusion_map,
            emissive_map,
            uv_transform,
        };
        let id = self.list.len() as u16;
        self.list.push(pack);
        self.by_gltf.insert((self.file, material.index()), id);
        Ok(id)
    }

    /// The pack image a glTF texture became, decoded once and changed by `tweak`.
    fn image(&mut self, texture: &gltf::Texture<'_>, srgb: bool, tweak: Tweak) -> Result<u32> {
        let source = texture.source();
        let index = source.index();
        let (tag, value) = match tweak {
            Tweak::None => (0, 0),
            Tweak::NormalScale(s) => (1, s.to_bits()),
            Tweak::Occlusion(s) => (2, s.to_bits()),
        };
        let key = (self.file, index, srgb, tag, value);
        if let Some(&(_, id)) = self.image_of.iter().find(|(k, _)| *k == key) {
            return Ok(id);
        }
        if !self.decoded.contains_key(&index) {
            let bytes = match source.source() {
                gltf::image::Source::View { view, .. } => {
                    let buffer = self
                        .buffers
                        .get(view.buffer().index())
                        .context("an image's buffer")?;
                    buffer
                        .get(view.offset()..view.offset() + view.length())
                        .context("an image's view reads past its buffer")?
                        .to_vec()
                }
                gltf::image::Source::Uri { uri, .. } => read_uri(uri, self.base_dir)?,
            };
            let decoded = image::load_from_memory(&bytes)
                .with_context(|| format!("decoding image {index}"))?
                .to_rgba8();
            self.decoded.insert(index, decoded);
        }
        let mut rgba = self.decoded[&index].clone();
        match tweak {
            Tweak::NormalScale(scale) if (scale - 1.0).abs() > 1e-4 => {
                for px in rgba.pixels_mut() {
                    let unit = |c: u8| f32::from(c) / 127.5 - 1.0;
                    let n = Vec3::new(
                        unit(px[0]) * scale,
                        unit(px[1]) * scale,
                        unit(px[2]).max(0.0),
                    )
                    .normalize_or(Vec3::Z);
                    let byte = |v: f32| ((v + 1.0) * 127.5).round().clamp(0.0, 255.0) as u8;
                    px[0] = byte(n.x);
                    px[1] = byte(n.y);
                    px[2] = byte(n.z);
                }
            }
            Tweak::Occlusion(strength) if (strength - 1.0).abs() > 1e-4 => {
                for px in rgba.pixels_mut() {
                    let ao = f32::from(px[0]) / 255.0;
                    px[0] = ((1.0 + strength * (ao - 1.0)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
            _ => {}
        }
        let sampler = texture.sampler();
        let repeats =
            |mode: gltf::texture::WrappingMode| mode != gltf::texture::WrappingMode::ClampToEdge;
        let image = PackImage {
            name: source
                .name()
                .map_or_else(|| format!("image_{index}"), str::to_owned),
            width: rgba.width(),
            height: rgba.height(),
            srgb,
            repeat_u: repeats(sampler.wrap_s()),
            repeat_v: repeats(sampler.wrap_t()),
            rgba: rgba.into_raw(),
        };
        // A second file of one character holds many of the first's pictures again.
        let held = (self.file > 0)
            .then(|| {
                self.images.iter().position(|held| {
                    (held.width, held.height, held.srgb) == (image.width, image.height, image.srgb)
                        && (held.repeat_u, held.repeat_v) == (image.repeat_u, image.repeat_v)
                        && held.rgba == image.rgba
                })
            })
            .flatten();
        let id = held.unwrap_or(self.images.len()) as u32;
        if held.is_none() {
            self.images.push(image);
        }
        self.image_of.push((key, id));
        Ok(id)
    }
}

/// Bones by name, and what a unit of a slider adds to the length, the width and the
/// depth of each one's piece.
type Grown<'a> = (&'a [&'a str], [f32; 3]);

/// The slider `name`, from `-1.0` to `1.0` and at rest at nought, that grows the pieces
/// `grown` names. None when it names no bone.
fn reshape_slider(name: &str, grown: &[Grown<'_>]) -> Option<SliderDef> {
    let bones: Vec<BoneGrowth> = grown
        .iter()
        .flat_map(|(names, [length, width, depth])| {
            names.iter().map(|bone| BoneGrowth {
                bone: (*bone).to_owned(),
                length: *length,
                width: *width,
                depth: *depth,
            })
        })
        .collect();
    (!bones.is_empty()).then(|| SliderDef {
        name: name.to_owned(),
        min: -1.0,
        max: 1.0,
        default: 0.0,
        rule: SliderRule::Reshape { bones },
    })
}

/// What of [`build_sliders`] follows the person a declaration describes: their weight,
/// their muscle, and how broad their shoulders and their hips are, each over the whole
/// of its slider. The character as it was made is the person a declaration describes
/// when it says nothing, so each slider rests where that person's measure is. One of
/// `sliders` that a trait of `declared` already moves is left to the manifest.
#[must_use]
pub fn build_traits(sliders: &[SliderDef], declared: &[PackTrait]) -> Vec<PackTrait> {
    use ashlar_people::PersonMeasure;
    let nobody = ashlar_people::CharacterSpec::default();
    [
        (PersonMeasure::Weight, "build.weight"),
        (PersonMeasure::Muscle, "build.muscle"),
        (PersonMeasure::ShoulderWidth, "build.shoulders"),
        (PersonMeasure::HipWidth, "build.hips"),
    ]
    .into_iter()
    .filter(|(_, name)| sliders.iter().any(|slider| slider.name == *name))
    .filter(|(_, name)| {
        !declared
            .iter()
            .any(|own| matches!(own, PackTrait::Slider { slider, .. } if slider == name))
    })
    .map(|(follows, name)| {
        let rests = follows.of(&nobody);
        PackTrait::Slider {
            follows,
            slider: name.to_owned(),
            from: [-1.0, 1.0],
            to: [-1.0 - rests, 1.0 - rests],
        }
    })
    .collect()
}

/// The sliders every character with a trunk and limbs can have, whatever shapes its
/// maker gave it: each grows pieces of the body about the bones of `bones` whose roles
/// are known, from `-1.0` to `1.0` and at rest at nought. A slider none of whose bones
/// the skeleton has is left out.
///
/// `build.size` is the whole body, larger or smaller in the same proportions.
/// `build.legs`, `build.arms`, `build.torso` and `build.neck` are lengths.
/// `build.shoulders` and `build.hips` are the widths of the frame, `build.chest` and
/// `build.waist` the trunk about its upper and lower spine, and `build.head`,
/// `build.hands` and `build.feet` sizes. `build.head_length` and `build.head_width` are
/// the shape of the head, and of the face with it. `build.weight` is girth all over, most about the
/// trunk and the thighs, and `build.muscle` is girth about the limbs, the chest and the
/// neck.
#[must_use]
pub fn build_sliders(bones: &[BoneTemplate]) -> Vec<SliderDef> {
    use BoneRole as Role;
    let of = |wanted: &dyn Fn(&Role) -> bool| -> Vec<&str> {
        bones
            .iter()
            .filter(|bone| bone.role.as_ref().is_some_and(wanted))
            .map(|bone| bone.name.as_str())
            .collect()
    };
    let thighs = of(&|role| matches!(role, Role::ThighLeft | Role::ThighRight));
    let calves = of(&|role| matches!(role, Role::CalfLeft | Role::CalfRight));
    let upper_arms = of(&|role| matches!(role, Role::UpperArmLeft | Role::UpperArmRight));
    let forearms = of(&|role| matches!(role, Role::LowerArmLeft | Role::LowerArmRight));
    let collars = of(&|role| matches!(role, Role::ClavicleLeft | Role::ClavicleRight));
    let hands = of(&|role| matches!(role, Role::HandLeft | Role::HandRight));
    let feet = of(&|role| matches!(role, Role::FootLeft | Role::FootRight));
    let pelvis = of(&|role| matches!(role, Role::Pelvis));
    let necks = of(&|role| matches!(role, Role::Neck(_)));
    let head = of(&|role| matches!(role, Role::Head));
    // The spine from the lowest up: its last bone is the chest, the rest the waist.
    let mut spine: Vec<(u8, &str)> = bones
        .iter()
        .filter_map(|bone| match bone.role {
            Some(Role::Spine(level)) => Some((level, bone.name.as_str())),
            _ => None,
        })
        .collect();
    spine.sort_unstable();
    let spine: Vec<&str> = spine.into_iter().map(|(_, name)| name).collect();
    let (waist, chest) = spine.split_at(spine.len().saturating_sub(1));

    let slider = reshape_slider;
    let long = |by: f32| [by, 0.0, 0.0];
    let round = |by: f32| [0.0, by, by];
    let whole = |by: f32| [by, by, by];
    [
        slider(
            "build.legs",
            &[(&thighs, long(0.12)), (&calves, long(0.12))],
        ),
        slider(
            "build.arms",
            &[(&upper_arms, long(0.10)), (&forearms, long(0.10))],
        ),
        slider("build.torso", &[(&spine, long(0.10))]),
        slider("build.neck", &[(&necks, long(0.25))]),
        slider(
            "build.shoulders",
            &[(&collars, long(0.18)), (chest, [0.0, 0.05, 0.0])],
        ),
        slider("build.hips", &[(&pelvis, [0.0, 0.12, 0.04])]),
        slider("build.chest", &[(chest, [0.0, 0.08, 0.12])]),
        slider("build.waist", &[(waist, round(0.10))]),
        slider(
            "build.size",
            &[
                (&pelvis, whole(0.08)),
                (&spine, whole(0.08)),
                (&necks, whole(0.08)),
                (&head, whole(0.08)),
                (&collars, whole(0.08)),
                (&upper_arms, whole(0.08)),
                (&forearms, whole(0.08)),
                (&hands, whole(0.08)),
                (&thighs, whole(0.08)),
                (&calves, whole(0.08)),
                (&feet, whole(0.08)),
            ],
        ),
        slider("build.head", &[(&head, whole(0.08))]),
        slider("build.head_length", &[(&head, long(0.07))]),
        slider("build.head_width", &[(&head, [0.0, 0.07, 0.0])]),
        slider("build.hands", &[(&hands, whole(0.10))]),
        slider("build.feet", &[(&feet, whole(0.10))]),
        slider(
            "build.weight",
            &[
                (&pelvis, [0.0, 0.10, 0.14]),
                (&spine, [0.0, 0.10, 0.16]),
                (&necks, round(0.10)),
                (&thighs, round(0.14)),
                (&calves, round(0.10)),
                (&upper_arms, round(0.14)),
                (&forearms, round(0.08)),
            ],
        ),
        slider(
            "build.muscle",
            &[
                (&collars, long(0.04)),
                (chest, round(0.06)),
                (&necks, round(0.08)),
                (&upper_arms, round(0.12)),
                (&forearms, round(0.08)),
                (&thighs, round(0.08)),
                (&calves, round(0.06)),
            ],
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A humanoid character as it rests, for placing sockets on: its skin, the humanoid
/// region of each face, and its bones with their roles.
struct Figure<'a> {
    body: &'a [Vec3],
    quads: &'a [[u32; 4]],
    regions: &'a [BodyRegion],
    roles: &'a [Option<BoneRole>],
    skeleton: &'a Skeleton,
}

impl Figure<'_> {
    fn bone(&self, wanted: &dyn Fn(&BoneRole) -> bool) -> Option<u16> {
        self.roles
            .iter()
            .position(|role| role.as_ref().is_some_and(wanted))
            .map(|bone| bone as u16)
    }

    /// The vertex of `region` furthest along `toward`, and `out` from it. A direction
    /// with nothing sideways in it is looked along down the middle of the body, within
    /// `middle` of it: the front of a chest is between the breasts, and the back of one
    /// between the shoulder blades.
    fn extreme(
        &self,
        region: BodyRegion,
        toward: Vec3,
        out: Vec3,
        middle: f32,
    ) -> Option<LandmarkRule> {
        let furthest = |within: f32| {
            let mut best: Option<(u32, f32)> = None;
            for (quad, found) in self.quads.iter().zip(self.regions) {
                if *found != region {
                    continue;
                }
                for &vertex in quad {
                    let at = self.body[vertex as usize];
                    if at.x.abs() > within {
                        continue;
                    }
                    let along = at.dot(toward);
                    if best.is_none_or(|(_, most)| along > most) {
                        best = Some((vertex, along));
                    }
                }
            }
            best
        };
        let centred = (toward.x.abs() < 1e-6).then(|| furthest(middle)).flatten();
        centred
            .or_else(|| furthest(f32::INFINITY))
            .map(|(vertex, _)| LandmarkRule {
                vertices: vec![vertex],
                offset: out,
            })
    }

    /// The grip of the hand `hand` at the end of the forearm `forearm`: in the palm,
    /// between the wrist and where the fingers begin, and framed by the arm as it rests
    /// so that a body resting with its arms down holds a thing as one resting with its
    /// arms out does. Forward is across the palm to the front, and up is across the arm.
    fn grip(&self, hand: u16, forearm: u16, unit: f32) -> (LandmarkRule, FrameRule) {
        let wrist = self.skeleton.bind_position(usize::from(hand));
        let fingers: Vec<Vec3> = (0..self.skeleton.parents.len())
            .filter(|&bone| self.skeleton.parents[bone] == Some(hand))
            .map(|bone| self.skeleton.bind_position(bone))
            .collect();
        let along =
            (wrist - self.skeleton.bind_position(usize::from(forearm))).normalize_or(Vec3::X);
        let palm = if fingers.is_empty() {
            wrist + along * (0.05 * unit)
        } else {
            let roots = fingers.iter().sum::<Vec3>() / fingers.len() as f32;
            wrist.lerp(roots, 0.6)
        };
        let forward = (Vec3::Z - along * along.dot(Vec3::Z)).normalize_or(Vec3::Z);
        let mut up = along.cross(forward).normalize_or(Vec3::Y);
        if up.y < 0.0 {
            up = -up;
        }
        let origin = anchor_point(self.body, palm + (forward - up) * (0.02 * unit));
        let mut forward_target = origin.clone();
        forward_target.offset += forward;
        (
            origin,
            FrameRule {
                forward_target,
                up_hint: up,
            },
        )
    }
}

/// The library's standard sockets on a humanoid character from a file, where the
/// library's own pack has them: by the regions of its skin and the roles of its bones. A
/// socket whose bone or region the character lacks is left out.
#[allow(clippy::too_many_lines, reason = "a table of seventeen sockets")]
fn standard_sockets(figure: &Figure<'_>) -> Vec<SocketTemplate> {
    use BodyRegion as Region;
    use BoneRole as Role;
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for position in figure.body {
        low = low.min(position.y);
        high = high.max(position.y);
    }
    // The library's distances are a 1.7 m person's.
    let unit = if high > low { (high - low) / 1.7 } else { 1.0 };
    let facing = |origin: LandmarkRule, forward: Vec3| {
        let mut forward_target = origin.clone();
        forward_target.offset += forward;
        (
            origin,
            FrameRule {
                forward_target,
                up_hint: Vec3::Y,
            },
        )
    };
    let on = |region: Region, toward: Vec3, out: Vec3, forward: Vec3| {
        figure
            .extreme(region, toward, out * unit, 0.015 * unit)
            .map(|origin| facing(origin, forward))
    };
    let chest = (0..=u8::MAX)
        .rev()
        .find_map(|level| figure.bone(&|role| *role == Role::Spine(level)));
    let pelvis = figure.bone(&|role| *role == Role::Pelvis);
    let head = figure.bone(&|role| *role == Role::Head);
    let hand = |hand: Role, forearm: Role| {
        let hand = figure.bone(&|role| *role == hand)?;
        let forearm = figure.bone(&|role| *role == forearm)?;
        Some((hand, figure.grip(hand, forearm, unit)))
    };
    let shoulder = |role: Role, side: f32| {
        let bone = figure.bone(&|found| *found == role)?;
        let at = figure.skeleton.bind_position(usize::from(bone))
            + Vec3::new(0.02 * side, 0.04, 0.0) * unit;
        Some((bone, facing(anchor_point(figure.body, at), Vec3::Z)))
    };
    let back = on(
        Region::UpperBack,
        Vec3::new(0.0, 0.1, -1.0),
        Vec3::new(0.0, 0.0, -0.02),
        Vec3::NEG_Z,
    );
    let front = on(
        Region::Chest,
        Vec3::new(0.0, 0.1, 1.0),
        Vec3::new(0.0, 0.0, 0.015),
        Vec3::Z,
    );
    let placed: [(SocketId, Option<u16>, Option<(LandmarkRule, FrameRule)>); 13] = [
        (
            SocketId::ForearmShieldL,
            figure.bone(&|role| *role == Role::LowerArmLeft),
            on(
                Region::ForearmL,
                Vec3::new(0.8, 0.2, -0.4),
                Vec3::new(0.02, 0.0, 0.0),
                Vec3::X,
            ),
        ),
        (
            SocketId::ForearmShieldR,
            figure.bone(&|role| *role == Role::LowerArmRight),
            on(
                Region::ForearmR,
                Vec3::new(-0.8, 0.2, -0.4),
                Vec3::new(-0.02, 0.0, 0.0),
                Vec3::NEG_X,
            ),
        ),
        (SocketId::BackPrimary, chest, back.clone()),
        (SocketId::BackSecondary, chest, back.clone()),
        (SocketId::BackPack, chest, back),
        (
            SocketId::HipLeft,
            pelvis,
            on(Region::Pelvis, Vec3::X, Vec3::new(0.02, 0.0, 0.0), Vec3::Z),
        ),
        (
            SocketId::HipRight,
            pelvis,
            on(
                Region::Pelvis,
                Vec3::NEG_X,
                Vec3::new(-0.02, 0.0, 0.0),
                Vec3::Z,
            ),
        ),
        (
            SocketId::BeltFront,
            pelvis,
            on(
                Region::Pelvis,
                Vec3::new(0.0, 0.1, 1.0),
                Vec3::new(0.0, 0.0, 0.015),
                Vec3::Z,
            ),
        ),
        (
            SocketId::BeltBack,
            pelvis,
            on(
                Region::Pelvis,
                Vec3::new(0.0, 0.1, -1.0),
                Vec3::new(0.0, 0.0, -0.015),
                Vec3::NEG_Z,
            ),
        ),
        (
            SocketId::HeadCrown,
            head,
            on(Region::Scalp, Vec3::Y, Vec3::ZERO, Vec3::Z),
        ),
        (
            SocketId::FaceVisor,
            head,
            on(Region::Face, Vec3::Z, Vec3::new(0.0, 0.01, 0.01), Vec3::Z),
        ),
        (SocketId::NeckPendant, chest, front.clone()),
        (SocketId::ChestEmblem, chest, front),
    ];
    let mut sockets = Vec::new();
    for (id, grip) in [
        (
            SocketId::HandGripR,
            hand(Role::HandRight, Role::LowerArmRight),
        ),
        (
            SocketId::HandGripL,
            hand(Role::HandLeft, Role::LowerArmLeft),
        ),
    ] {
        if let Some((bone, (origin, frame))) = grip {
            sockets.push(SocketTemplate::standard(id, bone, origin, frame));
        }
    }
    for (id, bone, place) in placed {
        if let (Some(bone), Some((origin, frame))) = (bone, place) {
            sockets.push(SocketTemplate::standard(id, bone, origin, frame));
        }
    }
    for (id, place) in [
        (SocketId::ShoulderL, shoulder(Role::UpperArmLeft, 1.0)),
        (SocketId::ShoulderR, shoulder(Role::UpperArmRight, -1.0)),
    ] {
        if let Some((bone, (origin, frame))) = place {
            sockets.push(SocketTemplate::standard(id, bone, origin, frame));
        }
    }
    sockets
}

fn anchor_point(positions: &[Vec3], world: Vec3) -> LandmarkRule {
    if let Some((best_idx, _)) = positions.iter().enumerate().min_by(|(_, a), (_, b)| {
        a.distance_squared(world)
            .total_cmp(&b.distance_squared(world))
    }) {
        LandmarkRule {
            vertices: vec![best_idx as u32],
            offset: world - positions[best_idx],
        }
    } else {
        LandmarkRule {
            vertices: Vec::new(),
            offset: world,
        }
    }
}

fn extract_mesh_target_names(mesh: &gltf::Mesh<'_>) -> Vec<String> {
    let Some(raw) = mesh.extras().as_ref().map(|e| e.get()) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    val.get("targetNames")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ashlar_people::{
        CharacterSpec, HeightPolicy, RegionDef, SliderDef, SliderRule, decode_body_pack,
        encode_body_pack, generate_character,
    };
    use glam::{Mat4, Quat, Vec2, Vec3};
    use gltf_json as json;
    use json::validation::Checked::Valid;
    use json::validation::USize64;

    use super::*;

    /// Build a self-contained binary `.glb` for a non-humanoid tailed character:
    /// - 4 bones with non-identity bind rotations (`pelvis` -> `head`, `tail_01` -> `tail_02`)
    /// - Empty socket node `socket_tail_tip` parented under `tail_02`
    /// - Split-seam UV prism with 2 morph targets (`tail_stretch` identity + `jawOpen` expression)
    #[allow(clippy::too_many_lines)]
    fn build_non_humanoid_test_glb() -> Vec<u8> {
        let mut bin = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();

        let mut push_view = |data: &[u8], target: Option<json::buffer::Target>| {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            bin.extend_from_slice(data);
            let idx = views.len() as u32;
            views.push(json::buffer::View {
                buffer: json::Index::new(0),
                byte_length: USize64::from(data.len()),
                byte_offset: Some(USize64::from(offset)),
                byte_stride: None,
                name: None,
                target: target.map(Valid),
                extensions: None,
                extras: None,
            });
            json::Index::new(idx)
        };

        let mut push_acc = |view: json::Index<json::buffer::View>,
                            count: usize,
                            ct: json::accessor::ComponentType,
                            ty: json::accessor::Type,
                            min: Option<json::Value>,
                            max: Option<json::Value>| {
            let idx = accessors.len() as u32;
            accessors.push(json::Accessor {
                buffer_view: Some(view),
                byte_offset: Some(USize64::from(0usize)),
                count: USize64::from(count),
                component_type: Valid(json::accessor::GenericComponentType(ct)),
                extensions: None,
                extras: None,
                type_: Valid(ty),
                min,
                max,
                name: None,
                normalized: false,
                sparse: None,
            });
            json::Index::new(idx)
        };

        // 8 vertices with a deliberate UV seam (vertices 4..8 duplicate positions 0..4 with U=1.0).
        let positions = [
            Vec3::new(-0.2, 0.0, 0.2),
            Vec3::new(0.2, 0.0, 0.2),
            Vec3::new(0.2, 1.0, 0.2),
            Vec3::new(-0.2, 1.0, 0.2),
            // Same X/Y on seam with distinct UVs (simulating UV seam split)
            Vec3::new(-0.2, 0.0, 0.2),
            Vec3::new(0.2, 0.0, -0.5), // tail tip
            Vec3::new(0.2, 1.0, -0.2),
            Vec3::new(-0.2, 1.0, 0.2),
        ];
        let uvs = [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.8, 0.2),
            Vec2::new(0.8, 0.9),
            Vec2::new(1.0, 1.0),
        ];
        let joints: [[u16; 4]; 8] = [
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [1, 0, 0, 0],
            [1, 0, 0, 0],
            [0, 0, 0, 0],
            [3, 0, 0, 0], // tail tip bound to tail_02 (joint 3)
            [2, 0, 0, 0],
            [1, 0, 0, 0],
        ];
        let weights: [[f32; 4]; 8] = [[1.0, 0.0, 0.0, 0.0]; 8];
        let indices: [u16; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

        // Shape key 0: tail_stretch (pulls vertex 5 along -Z)
        let mut morph_tail = [Vec3::ZERO; 8];
        morph_tail[5] = Vec3::new(0.0, 0.0, -0.35);
        // Shape key 1: jawOpen (drops head vertex 2/3)
        let mut morph_jaw = [Vec3::ZERO; 8];
        morph_jaw[2] = Vec3::new(0.0, -0.04, 0.0);

        let pack_v3 = |xs: &[Vec3]| -> Vec<u8> {
            xs.iter()
                .flat_map(|v| [v.x.to_le_bytes(), v.y.to_le_bytes(), v.z.to_le_bytes()].concat())
                .collect()
        };
        let pack_v2 = |xs: &[Vec2]| -> Vec<u8> {
            xs.iter()
                .flat_map(|v| [v.x.to_le_bytes(), v.y.to_le_bytes()].concat())
                .collect()
        };

        let pos_view = push_view(
            &pack_v3(&positions),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let pos_acc = push_acc(
            pos_view,
            positions.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![-0.2, 0.0, -0.5])),
            Some(json::Value::from(vec![0.2, 1.0, 0.2])),
        );
        let uv_view = push_view(&pack_v2(&uvs), Some(json::buffer::Target::ArrayBuffer));
        let uv_acc = push_acc(
            uv_view,
            uvs.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec2,
            None,
            None,
        );
        let joint_bytes: Vec<u8> = joints
            .iter()
            .flat_map(|q| q.iter().flat_map(|x| x.to_le_bytes()))
            .collect();
        let joint_view = push_view(&joint_bytes, Some(json::buffer::Target::ArrayBuffer));
        let joint_acc = push_acc(
            joint_view,
            joints.len(),
            json::accessor::ComponentType::U16,
            json::accessor::Type::Vec4,
            None,
            None,
        );
        let weight_bytes: Vec<u8> = weights
            .iter()
            .flat_map(|q| q.iter().flat_map(|x| x.to_le_bytes()))
            .collect();
        let weight_view = push_view(&weight_bytes, Some(json::buffer::Target::ArrayBuffer));
        let weight_acc = push_acc(
            weight_view,
            weights.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec4,
            None,
            None,
        );
        let idx_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx_view = push_view(&idx_bytes, Some(json::buffer::Target::ElementArrayBuffer));
        let idx_acc = push_acc(
            idx_view,
            indices.len(),
            json::accessor::ComponentType::U16,
            json::accessor::Type::Scalar,
            None,
            None,
        );

        let mt0_view = push_view(
            &pack_v3(&morph_tail),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let mt0_acc = push_acc(
            mt0_view,
            morph_tail.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![0.0, 0.0, -0.35])),
            Some(json::Value::from(vec![0.0, 0.0, 0.0])),
        );
        let mt1_view = push_view(
            &pack_v3(&morph_jaw),
            Some(json::buffer::Target::ArrayBuffer),
        );
        let mt1_acc = push_acc(
            mt1_view,
            morph_jaw.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            Some(json::Value::from(vec![0.0, -0.04, 0.0])),
            Some(json::Value::from(vec![0.0, 0.0, 0.0])),
        );

        // Non-identity bind rotations!
        let r_pelvis = Quat::from_rotation_x(0.25);
        let r_head = Quat::from_rotation_y(0.15);
        let r_tail1 = Quat::from_rotation_x(-0.45);
        let r_tail2 = Quat::from_rotation_x(-0.65);
        let ibms = [
            Mat4::from_rotation_translation(r_pelvis, Vec3::new(0.0, 0.5, 0.0)).inverse(),
            Mat4::from_rotation_translation(r_head, Vec3::new(0.0, 0.9, 0.0)).inverse(),
            Mat4::from_rotation_translation(r_tail1, Vec3::new(0.0, 0.4, -0.2)).inverse(),
            Mat4::from_rotation_translation(r_tail2, Vec3::new(0.0, 0.2, -0.5)).inverse(),
        ];
        let ibm_bytes: Vec<u8> = ibms
            .iter()
            .flat_map(|m| m.to_cols_array().into_iter().flat_map(f32::to_le_bytes))
            .collect();
        let ibm_view = push_view(&ibm_bytes, None);
        let ibm_acc = push_acc(
            ibm_view,
            ibms.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Mat4,
            None,
            None,
        );

        let normals = [Vec3::Z; 8];
        let normal_view = push_view(&pack_v3(&normals), Some(json::buffer::Target::ArrayBuffer));
        let normal_acc = push_acc(
            normal_view,
            normals.len(),
            json::accessor::ComponentType::F32,
            json::accessor::Type::Vec3,
            None,
            None,
        );
        let mut attributes = BTreeMap::new();
        attributes.insert(Valid(json::mesh::Semantic::Positions), pos_acc);
        attributes.insert(Valid(json::mesh::Semantic::Normals), normal_acc);
        attributes.insert(Valid(json::mesh::Semantic::TexCoords(0)), uv_acc);
        attributes.insert(Valid(json::mesh::Semantic::Joints(0)), joint_acc);
        attributes.insert(Valid(json::mesh::Semantic::Weights(0)), weight_acc);

        let mesh_extras = json::extras::RawValue::from_string(
            serde_json::json!({ "targetNames": ["tail_stretch", "jawOpen"] }).to_string(),
        )
        .ok();

        let nodes = vec![
            // 0: pelvis
            json::Node {
                name: Some("pelvis".into()),
                children: Some(vec![json::Index::new(1), json::Index::new(2)]),
                translation: Some([0.0, 0.5, 0.0]),
                rotation: Some(json::scene::UnitQuaternion(r_pelvis.to_array())),
                ..Default::default()
            },
            // 1: head
            json::Node {
                name: Some("head".into()),
                translation: Some([0.0, 0.4, 0.0]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_pelvis.inverse() * r_head).to_array(),
                )),
                ..Default::default()
            },
            // 2: tail_01
            json::Node {
                name: Some("tail_01".into()),
                children: Some(vec![json::Index::new(3)]),
                translation: Some([0.0, -0.1, -0.2]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_pelvis.inverse() * r_tail1).to_array(),
                )),
                ..Default::default()
            },
            // 3: tail_02
            json::Node {
                name: Some("tail_02".into()),
                children: Some(vec![json::Index::new(4)]),
                translation: Some([0.0, -0.2, -0.3]),
                rotation: Some(json::scene::UnitQuaternion(
                    (r_tail1.inverse() * r_tail2).to_array(),
                )),
                ..Default::default()
            },
            // 4: empty socket node `socket_tail_tip`
            json::Node {
                name: Some("socket_tail_tip".into()),
                translation: Some([0.0, 0.0, -0.1]),
                ..Default::default()
            },
            // 5: skinned mesh node
            json::Node {
                name: Some("creature_body".into()),
                mesh: Some(json::Index::new(0)),
                skin: Some(json::Index::new(0)),
                ..Default::default()
            },
        ];

        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let root = json::Root {
            asset: json::Asset {
                version: "2.0".into(),
                ..Default::default()
            },
            buffers: vec![json::Buffer {
                byte_length: USize64::from(bin.len()),
                extensions: None,
                extras: None,
                name: None,
                uri: None,
            }],
            buffer_views: views,
            accessors,
            materials: vec![json::Material {
                name: Some("chassis".into()),
                ..Default::default()
            }],
            meshes: vec![json::Mesh {
                name: Some("creature_body".into()),
                extras: mesh_extras,
                primitives: vec![json::mesh::Primitive {
                    attributes,
                    indices: Some(idx_acc),
                    material: Some(json::Index::new(0)),
                    mode: Valid(json::mesh::Mode::Triangles),
                    targets: Some(vec![
                        json::mesh::MorphTarget {
                            positions: Some(mt0_acc),
                            normals: None,
                            tangents: None,
                        },
                        json::mesh::MorphTarget {
                            positions: Some(mt1_acc),
                            normals: None,
                            tangents: None,
                        },
                    ]),
                    extensions: None,
                    extras: None,
                }],
                weights: Some(vec![0.0, 0.0]),
                extensions: None,
            }],
            nodes,
            skins: vec![json::Skin {
                inverse_bind_matrices: Some(ibm_acc),
                joints: vec![
                    json::Index::new(0),
                    json::Index::new(1),
                    json::Index::new(2),
                    json::Index::new(3),
                ],
                name: Some("creature_rig".into()),
                skeleton: Some(json::Index::new(0)),
                extensions: None,
                extras: None,
            }],
            scenes: vec![json::Scene {
                name: Some("Scene".into()),
                nodes: vec![json::Index::new(0), json::Index::new(5)],
                extensions: None,
                extras: None,
            }],
            scene: Some(json::Index::new(0)),
            ..Default::default()
        };

        let mut json_bytes = json::serialize::to_vec(&root).expect("serialize test glTF");
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        glb
    }

    #[test]
    fn long_hair_takes_the_upper_back_motion_only_below_the_neck() {
        let glb = build_non_humanoid_test_glb();
        // The synthetic skeleton has a pelvis immediately below the head.
        let mut manifest:GltfPackManifest=ron::from_str(r#"(
            include_meshes:["creature_body"],
            parts:[(name:"waves",slot:"hair",groom:Some((bone:"head", drape:Some("pelvis"), centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Waves,material:"Combed")))],
        )"#).expect("groom with a drape joint");
        let compile = |m: &GltfPackManifest| compile_gltf_slice(&glb, Some(m), false);
        let pack = compile(&manifest).expect("two bone groom");
        let hair = pack
            .aux_submeshes
            .iter()
            .find(|m| m.name == pack.parts[0].meshes[0])
            .expect("hair");
        let head = pack
            .bones
            .iter()
            .position(|b| b.name == "head")
            .expect("head joint");
        let mut roots = 0;
        let mut ends = 0;
        for &index in hair.quads.iter().flatten() {
            let at = index as usize;
            let p = pack.mesh.positions[at];
            let w = pack.mesh.joint_weights[at];
            let joints = pack.mesh.joint_indices[at];
            let carried: f32 = joints
                .into_iter()
                .zip(w)
                .filter_map(|(i, f)| (usize::from(i) == head).then_some(f))
                .sum();
            assert!((w.into_iter().sum::<f32>() - 1.).abs() < 0.0001);
            if p.y > 1.6 {
                assert!((carried - 1.).abs() < 0.0001);
                roots += 1;
            } else if p.y < 1.4 && p.z < -0.1 {
                assert!(carried < 0.15);
                ends += 1;
            }
        }
        assert!(roots > 100 && ends > 100);
        manifest.parts[0].groom.as_mut().expect("long waves").drape = Some("missing".into());
        assert!(
            compile(&manifest)
                .expect_err("unknown drape joint")
                .to_string()
                .contains("missing")
        );
    }

    #[test]
    fn measured_grooms_fit_one_base_and_share_their_atlas() {
        let glb = build_non_humanoid_test_glb();
        let mut manifest: GltfPackManifest = ron::from_str(r#"(
            include_meshes:["creature_body"],
            parts:[
                (name:"up", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Knot,material:"Combed"))),
                (name:"down", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Plait,material:"Combed",seed:4294967295))),
                (name:"bob", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Bob,material:"Combed",seed:4294967295))),
                (name:"crop", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Crop,material:"Combed",seed:4294967295))),
                (name:"crown", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Crown,material:"Combed",seed:4294967295))),
                (name:"coils", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Coils,material:"Combed",seed:4294967295))),
                (name:"waves", slot:"hair", groom:Some((bone:"head",centre:(0.,1.6,0.),radii:(0.077,0.09,0.095),style:Waves,material:"Combed",seed:4294967295))),
            ],
        )"#).expect("parse the measured scalp");
        let compile = |m: &GltfPackManifest| compile_gltf_slice(&glb, Some(m), false);
        let first = compile(&manifest).expect("dress the head");
        let bytes = encode_body_pack(&first, true).expect("encode the body");
        let pack = decode_body_pack(&bytes).expect("decode the body");
        assert_eq!(pack.parts.len(), 7);
        assert_ne!(pack.parts[0].meshes, pack.parts[1].meshes);
        assert_eq!(
            pack.images
                .iter()
                .filter(|im| im.name == "groom/Combed")
                .count(),
            1
        );
        let head = pack
            .bones
            .iter()
            .position(|b| b.name == "head")
            .expect("head bone");
        for part in &pack.parts {
            assert_eq!(part.meshes.len(), 1);
            let mesh = pack
                .aux_submeshes
                .iter()
                .find(|m| m.name == part.meshes[0])
                .expect("the removable hair mesh");
            let mat = &pack.materials[mesh.material.expect("the hair material") as usize];
            assert!(mat.hair);
            for (map, srgb) in [
                (mat.base_color_map, true),
                (mat.normal_map, false),
                (mat.metallic_roughness_map, false),
            ] {
                let image = &pack.images[map.expect("a fibre map") as usize];
                assert_eq!(image.srgb, srgb);
                assert_eq!((image.width, image.height), (1024, 512));
            }
            let used: std::collections::HashSet<_> = mesh.quads.iter().flatten().collect();
            assert!(mesh.quads.len() > 1000);
            assert!(
                used.len() < mesh.quads.len(),
                "hair patches must share vertices"
            );
            for &i in mesh.quads.iter().flatten() {
                let at = i as usize;
                assert!(pack.mesh.positions[at].is_finite());
                assert_eq!(usize::from(pack.mesh.joint_indices[at][0]), head);
                assert!((pack.mesh.joint_weights[at][0] - 1.).abs() < 1e-6);
            }
        }
        manifest.parts[0].meshes.push("creature_body".into());
        assert!(
            compile(&manifest)
                .expect_err("mixed source")
                .to_string()
                .contains("both a groom")
        );
        manifest.parts[0].meshes.clear();
        manifest.parts[0].groom.as_mut().expect("the knot").radii[2] = 0.;
        assert!(
            compile(&manifest)
                .expect_err("flat skull")
                .to_string()
                .contains("radii")
        );
        manifest.include_meshes.push("misprint".into());
        assert!(
            compile(&manifest)
                .expect_err("missing mesh")
                .to_string()
                .contains("misprint")
        );
    }
    #[test]
    fn imported_art_does_not_inherit_the_packers_license() {
        let glb = build_non_humanoid_test_glb();
        for (license, expected) in [
            (None, "NOASSERTION"),
            (Some(" "), "NOASSERTION"),
            (Some("LicenseRef-Studio"), "LicenseRef-Studio"),
        ] {
            let manifest = GltfPackManifest {
                license: license.map(String::from),
                ..Default::default()
            };
            let pack = compile_gltf_slice(&glb, Some(&manifest), false).expect("compile glb");
            assert_eq!(pack.license, expected);
        }
    }

    #[test]
    fn non_humanoid_gltf_compiles_round_trips_and_evaluates_cleanly() {
        let glb = build_non_humanoid_test_glb();
        let manifest = GltfPackManifest {
            name: Some("stylized-tailed-creature-v1".into()),
            license: Some("MIT".into()),
            regions: vec![
                RegionDef {
                    name: "chassis".into(),
                    legacy: None,
                },
                RegionDef {
                    name: "tail".into(),
                    legacy: None,
                },
            ],
            sliders: vec![SliderDef {
                name: "tail_length".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                rule: SliderRule::Direct {
                    target: "tail_stretch".into(),
                    bias: 0.0,
                },
            }],
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            ..Default::default()
        };

        let pack = compile_gltf_slice(&glb, Some(&manifest), false).expect("compile glb");
        assert_eq!(pack.name, "stylized-tailed-creature-v1");
        // Welded 2 seam duplicates (verts 4 and 7 share positions with 0 and 3) -> 6 topo verts!
        assert_eq!(pack.mesh.positions.len(), 6);
        assert!(pack.mesh.uv_pool.len() >= 8);
        assert_eq!(pack.mesh.face_uvs.len(), 4);
        assert_eq!(pack.bones.len(), 4);
        assert_eq!(pack.bones[2].role, Some(BoneRole::Tail(0)));
        assert_eq!(pack.bones[3].role, Some(BoneRole::Tail(1)));

        // Round-trip through .bodypack v3 binary format.
        let bytes = encode_body_pack(&pack, true).expect("encode v3");
        let decoded = decode_body_pack(&bytes).expect("decode v3");

        // Evaluate neutral vs custom `tail_length = 1.0`.
        let mut spec = CharacterSpec::default();
        spec.phenotype.asymmetry = 0.0;
        let neutral = generate_character(&decoded, &spec, ashlar_people::BodyRegionMask::NONE)
            .expect("eval neutral");
        spec.sliders.insert("tail_length".into(), 1.0);
        let stretched = generate_character(&decoded, &spec, ashlar_people::BodyRegionMask::NONE)
            .expect("eval stretched");

        // Non-identity pelvis rotation preserved accurately!
        let expected_pelvis_rot = Quat::from_rotation_x(0.25);
        assert!(
            neutral.skeleton.bones[0]
                .world_rotation
                .dot(expected_pelvis_rot)
                .abs()
                > 0.999
        );
        // Custom socket auto-discovered from `socket_tail_tip` node!
        assert!(neutral.sockets.by_name("socket_tail_tip").is_some());
        // Split-seam UVs survived cleanly (both U=0.0 and U=1.0 present on render mesh!).
        assert!(neutral.body_mesh.uvs.iter().any(|uv| uv.x < 0.01));
        assert!(neutral.body_mesh.uvs.iter().any(|uv| uv.x > 0.99));
        // Custom slider moved tail tip by ~0.35 m along -Z!
        let min_z_neutral = neutral
            .body_mesh
            .positions
            .iter()
            .map(|p| p.z)
            .fold(f32::INFINITY, f32::min);
        let min_z_stretched = stretched
            .body_mesh
            .positions
            .iter()
            .map(|p| p.z)
            .fold(f32::INFINITY, f32::min);
        assert!(
            (min_z_neutral - min_z_stretched - 0.35).abs() < 1e-3,
            "tail slider should stretch by 0.35 m, got {}",
            min_z_neutral - min_z_stretched
        );
        // Runtime expression morph survived evaluation.
        assert!(
            neutral
                .body_mesh
                .morph_targets
                .iter()
                .any(|m| m.name == "jawOpen")
        );
    }

    #[test]
    fn what_a_manifest_says_hangs_loose_is_cooked_with_the_shapes_that_swing_it() {
        use ashlar_people::{
            Looseness,
            cooked::{CookedBody, sway_of_shape},
        };
        use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};

        let glb = build_non_humanoid_test_glb();
        let plain = compile_gltf_slice(&glb, None, false).expect("compile glb");
        let material = plain.materials[0].name.clone();
        // All of the creature hangs loose from its head: it is held ten metres up.
        let manifest = |material: &str| GltfPackManifest {
            sways: vec![PackSway {
                name: "tail".into(),
                materials: vec![material.to_owned()],
                bone: "head".into(),
                loose: Looseness::Hanging {
                    top: 10.0,
                    drop: 0.5,
                },
                rate: 2.0,
                damping: 0.4,
                reach: 0.05,
            }],
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            ..Default::default()
        };
        let asked = manifest(&material);
        let pack = compile_gltf_slice(&glb, Some(&asked), false).expect("compile glb");
        assert_eq!(pack.sways, asked.sways);
        let bytes = encode_body_pack(&pack, true).expect("encode .bodypack");
        let pack = decode_body_pack(&bytes).expect("decode .bodypack");
        assert_eq!(pack.sways, asked.sways, "a pack keeps its sways");

        let mut spec = CharacterSpec::default();
        spec.phenotype.asymmetry = 0.0;
        let body = PeopleWorkshop::new(pack, PeopleDetail::STREET)
            .cook_body(&spec, &[])
            .expect("cook the body");
        let body =
            CookedBody::from_bytes(&body.to_bytes().expect("encode .body")).expect("decode .body");
        let [sway] = body.drawn.sways.as_slice() else {
            panic!("one sway is cooked, not {:?}", body.drawn.sways);
        };
        assert_eq!(sway.name, "tail");
        assert_eq!(body.bones[usize::from(sway.bone)].name, "head");
        assert!((sway.rate - 2.0).abs() < 1e-6 && (sway.reach - 0.05).abs() < 1e-6);
        // The part drawn in that material holds the four shapes of what hangs, each a
        // metre long where it is loosest, and its weights count them.
        let part = body
            .drawn
            .parts
            .iter()
            .find(|part| {
                let mesh = &body.drawn.meshes[part.mesh as usize];
                mesh.morphs
                    .iter()
                    .any(|morph| sway_of_shape(&morph.name).is_some())
            })
            .expect("a part is swung");
        let mesh = &body.drawn.meshes[part.mesh as usize];
        let shapes: Vec<&str> = mesh
            .morphs
            .iter()
            .filter(|morph| sway_of_shape(&morph.name).is_some())
            .map(|morph| morph.name.as_str())
            .collect();
        assert_eq!(
            shapes,
            [
                "sway:tail:+x",
                "sway:tail:-x",
                "sway:tail:+z",
                "sway:tail:-z"
            ]
        );
        assert_eq!(usize::from(part.morph_weights), mesh.morphs.len());
        for morph in mesh
            .morphs
            .iter()
            .filter(|m| sway_of_shape(&m.name).is_some())
        {
            let furthest = morph
                .positions
                .iter()
                .map(|delta| Vec3::from_array(*delta).length())
                .fold(0.0, f32::max);
            assert!((furthest - 1.0).abs() < 1e-3, "{}: {furthest}", morph.name);
        }

        // A sway of a material the character does not have is refused, by its name.
        let refused =
            compile_gltf_slice(&glb, Some(&manifest("fur")), false).expect_err("no such material");
        let said = format!("{refused:#}");
        assert!(said.contains("tail") && said.contains("fur"), "{said}");
    }

    #[test]
    fn non_humanoid_glb_cooks_end_to_end_through_people_workshop() {
        use ashlar_people::cooked::{CookedBody, CookedClip, PersonRecipe};
        use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};

        let glb = build_non_humanoid_test_glb();
        let manifest = GltfPackManifest {
            name: Some("stylized-tailed-creature-v1".into()),
            license: Some("MIT".into()),
            regions: vec![
                RegionDef {
                    name: "chassis".into(),
                    legacy: None,
                },
                RegionDef {
                    name: "tail".into(),
                    legacy: None,
                },
            ],
            sliders: vec![SliderDef {
                name: "tail_length".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                rule: SliderRule::Direct {
                    target: "tail_stretch".into(),
                    bias: 0.0,
                },
            }],
            height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
            ..Default::default()
        };

        // 1. Compile Blender-style non-humanoid GLB into `.bodypack` v3.
        let pack = compile_gltf_slice(&glb, Some(&manifest), false).expect("compile glb");
        let pack_bytes = encode_body_pack(&pack, true).expect("encode .bodypack v3");
        let decoded_pack = decode_body_pack(&pack_bytes).expect("decode .bodypack v3");

        // 2. Cook body via pure Bevy-free `ashlar-people-bake::PeopleWorkshop`.
        let workshop = PeopleWorkshop::new(decoded_pack, PeopleDetail::STREET);
        let mut spec = CharacterSpec::default();
        spec.phenotype.asymmetry = 0.0;
        spec.sliders.insert("tail_length".into(), 0.75);
        let cooked_body = workshop
            .cook_body(&spec, &[])
            .expect("cook non-humanoid body");

        // 3. Round-trip cooked `.body` v5 binary format.
        let body_bytes = cooked_body.to_bytes().expect("encode .body");
        let reloaded_body = CookedBody::from_bytes(&body_bytes).expect("decode .body");
        assert_eq!(reloaded_body.bones.len(), 4);
        assert!(
            !reloaded_body.drawn.meshes.is_empty()
                && reloaded_body
                    .drawn
                    .meshes
                    .iter()
                    .all(|m| !m.positions.is_empty())
        );

        // 4. Round-trip a clip on the body's own skeleton, and a `.person` recipe.
        let bone_count = reloaded_body.bones.len();
        let frames = 12;
        let idle = CookedClip {
            name: "idle".into(),
            duration: 0.4,
            speed: 0.0,
            looped: true,
            bones: u16::try_from(bone_count).expect("small skeleton"),
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; frames * bone_count],
            pelvis_offsets: vec![[0.0, 0.0, 0.0]; frames],
            travel: Vec::new(),
            contacts: Vec::new(),
            shapes: Vec::new(),
        };
        let mut moving = reloaded_body;
        moving.clips = vec![idle];
        let moving_bytes = moving.to_bytes().expect("encode .body with a clip");
        let decoded = CookedBody::from_bytes(&moving_bytes).expect("decode .body with a clip");
        assert_eq!(decoded.clips.len(), 1);
        assert_eq!(decoded.clips[0].name, "idle");
        assert_eq!(decoded.clips[0].bones, 4);

        let recipe = PersonRecipe {
            body: "creature.body".into(),
            head: None,
            garments: Vec::new(),
        };
        let recipe_bytes = recipe.to_bytes().expect("encode .person");
        let decoded_recipe = PersonRecipe::from_bytes(&recipe_bytes).expect("decode .person");
        assert_eq!(decoded_recipe, recipe);
    }
}
