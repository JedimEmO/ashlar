//! Two characters made here as `.glb` bytes, taken through `pack-gltf`, the cook, the
//! cooked file and a headless Bevy app, where the skin each is drawn with, skinned to the
//! bones the app poses from the cooked clip, lies where the source glTF's own skinning
//! puts it.
//!
//! - A quadruped with a tail, under an armature node turned from Z up and scaled by a
//!   half, its skinned mesh node moved and turned (which glTF says is not read), two
//!   materials, some vertices with six influences, two shape keys, a mane with a skin of
//!   its own, a socket on the tail and a cubic-spline walk. No bone has a humanoid name.
//! - A stylized biped 1.1 m tall with Mixamo's names, bound in a T-pose under Mixamo's
//!   armature of a hundredth, cooked at 1.75 m.
//!
//! The source skinning is worked out here from the glTF's own numbers, with every
//! influence a vertex has; the app's is worked out from the meshes, inverse bind poses
//! and joint transforms it holds.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "test geometry of a few hundred vertices, counted in the integers glTF stores"
)]

use std::path::{Path, PathBuf};

use ashlar_people::{
    BodyRegion, BodyRegionMask, BoneGrowth, BoneRole, CharacterSpec, HeightPolicy, Looseness,
    MorphCategory, PackAbility, PackSway, Recolor, SliderDef, SliderRule, SocketId,
    cooked::{CookedBody, CookedDrawn, CookedGarment, PartRole, Shown, sway_of_shape},
    decode_body_pack, encode_body_pack,
    eval::{GeneratedCharacter, generate_character},
};
use ashlar_people_anim::from_gltf;
use ashlar_people_bake::{ImportedClip, PeopleDetail, PeopleWorkshop};
use ashlar_people_bevy::{
    AnimatePlugin, AshlarPerson, ClothMaterial, DressPlugin, EyeMaterial, GarmentAsset,
    HairMaterial, Outfit, PersonAnimation, PersonBody, PersonFace, PersonLevel, PersonSpawned,
    SkinMaterial, Sways, socket_named,
};
use ashlar_people_cast::{
    DyeDraw, RoleId, RoleProfile, RoleTable, ShapeDraw, SliderDraw, WearDraw,
};
use ashlar_people_packer::gltf_pack::{
    GltfHeadSwapSpec, GltfPackManifest, GltfPartSpec, GltfSocketSpec, compile_gltf_slice,
    compile_gltf_slices,
};
use bevy::{
    mesh::{
        VertexAttributeValues,
        morph::MeshMorphWeights,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
};
use serde_json::{Value, json};

/// A millimetre, the most the app's skin may stray from the source's.
const MILLIMETRE: f32 = 0.001;

/// How a channel goes from key to key.
#[derive(Clone, Copy, PartialEq)]
enum Interp {
    Linear,
    Cubic,
}

/// One joint of a character, as it rests in the armature's space.
#[derive(Clone)]
struct Joint {
    name: String,
    parent: Option<usize>,
    at: Vec3,
    turn: Quat,
}

/// One primitive: vertices in the armature's space, as authored.
#[derive(Clone, Default)]
struct Prim {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    /// Every influence, by the joint's index in the character.
    influences: Vec<Vec<(usize, f32)>>,
    indices: Vec<u32>,
    material: usize,
    /// Each shape key's deltas, in the mesh's order of shape keys.
    morphs: Vec<Vec<Vec3>>,
    /// Draws a triangle strip rather than a list.
    strip: bool,
}

/// An animation channel: a joint, a path, keys and values (with tangents for a cubic).
struct Channel {
    joint: usize,
    rotation: bool,
    interp: Interp,
    times: Vec<f32>,
    /// Per key: `[in, value, out]` for a cubic, `[value]` for a linear, each 3 or 4 wide.
    values: Vec<Vec<f32>>,
}

struct Mesh {
    name: String,
    /// Joints of its skin, in the skin's order.
    skin: Vec<usize>,
    prims: Vec<Prim>,
    morph_names: Vec<String>,
}

struct Character {
    armature: (Vec3, Quat, f32),
    /// The skinned mesh node's own transform, which glTF says is not read.
    mesh_node: (Vec3, Quat),
    joints: Vec<Joint>,
    meshes: Vec<Mesh>,
    materials: Vec<(String, [f32; 4], Option<Vec<u8>>)>,
    clip: Vec<Channel>,
    /// Empty nodes: a name, the joint they hang from and where, in the armature's space.
    sockets: Vec<(String, usize, Vec3)>,
}

impl Character {
    fn armature(&self) -> Mat4 {
        let (t, r, s) = self.armature;
        Mat4::from_scale_rotation_translation(Vec3::splat(s), r, t)
    }

    /// Each joint's local transform at rest.
    fn rest_local(&self, j: usize) -> (Vec3, Quat) {
        let joint = &self.joints[j];
        match joint.parent {
            Some(p) => {
                let parent = &self.joints[p];
                (
                    parent.turn.inverse() * (joint.at - parent.at),
                    (parent.turn.inverse() * joint.turn).normalize(),
                )
            }
            None => (joint.at, joint.turn),
        }
    }

    /// Each joint's local transform at `t`, as the clip has it.
    fn local_at(&self, j: usize, t: f32) -> (Vec3, Quat) {
        let (mut at, mut turn) = self.rest_local(j);
        for channel in self.clip.iter().filter(|c| c.joint == j) {
            let v = sample(channel, t);
            if channel.rotation {
                turn = Quat::from_xyzw(v[0], v[1], v[2], v[3]).normalize();
            } else {
                at = Vec3::new(v[0], v[1], v[2]);
            }
        }
        (at, turn)
    }

    /// Each joint's transform in the scene at `t`, or at rest with `None`.
    fn worlds(&self, t: Option<f32>) -> Vec<Mat4> {
        let mut out: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for j in 0..self.joints.len() {
            let (at, turn) = t.map_or_else(|| self.rest_local(j), |t| self.local_at(j, t));
            let local = Mat4::from_rotation_translation(turn, at);
            let parent = self.joints[j].parent.map_or(self.armature(), |p| out[p]);
            out.push(parent * local);
        }
        out
    }

    /// Each vertex of each mesh, mesh after mesh and primitive after primitive, skinned at
    /// `t` with every influence it has, as glTF says: the inverse bind matrices are each
    /// joint's rest in the armature's space, where the vertices are authored.
    fn skinned(&self, t: f32) -> Vec<Vec3> {
        let now = self.worlds(Some(t));
        let rest = self.worlds(None);
        let armature = self.armature();
        let mut out = Vec::new();
        for mesh in &self.meshes {
            for prim in &mesh.prims {
                for (p, influences) in prim.positions.iter().zip(&prim.influences) {
                    let mut at = Vec3::ZERO;
                    for &(j, w) in influences {
                        let ibm = (armature.inverse() * rest[j]).inverse();
                        at += (now[j] * ibm).transform_point3(*p) * w;
                    }
                    out.push(at);
                }
            }
        }
        out
    }

    /// The vertices at rest in the scene.
    fn at_rest(&self) -> Vec<Vec3> {
        let armature = self.armature();
        self.meshes
            .iter()
            .flat_map(|m| &m.prims)
            .flat_map(|p| &p.positions)
            .map(|p| armature.transform_point3(*p))
            .collect()
    }

    /// The lowest and highest the first mesh's vertices are at rest, which the height
    /// policy measures.
    fn body_span(&self) -> (f32, f32) {
        let armature = self.armature();
        self.meshes[0]
            .prims
            .iter()
            .flat_map(|p| &p.positions)
            .map(|p| armature.transform_point3(*p).y)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), y| {
                (l.min(y), h.max(y))
            })
    }
}

/// The value of `channel` at `t`, by glTF's rules: a cubic is Hermite on the out-tangent
/// of the key before and the in-tangent of the key after, each times the span.
fn sample(channel: &Channel, t: f32) -> Vec<f32> {
    let value = |k: usize| match channel.interp {
        Interp::Cubic => channel.values[k * 3 + 1].clone(),
        Interp::Linear => channel.values[k].clone(),
    };
    let times = &channel.times;
    if t <= times[0] {
        return value(0);
    }
    if t >= times[times.len() - 1] {
        return value(times.len() - 1);
    }
    let hi = times.iter().position(|&k| k > t).expect("a key after");
    let lo = hi - 1;
    let span = times[hi] - times[lo];
    let s = (t - times[lo]) / span;
    let (v0, v1) = (value(lo), value(hi));
    let out: Vec<f32> = match channel.interp {
        Interp::Linear => {
            if channel.rotation {
                let q = Quat::from_slice(&v0).slerp(Quat::from_slice(&v1), s);
                q.to_array().to_vec()
            } else {
                v0.iter().zip(&v1).map(|(a, b)| a + (b - a) * s).collect()
            }
        }
        Interp::Cubic => {
            let b0 = &channel.values[lo * 3 + 2];
            let a1 = &channel.values[hi * 3];
            let (s2, s3) = (s * s, s * s * s);
            (0..v0.len())
                .map(|c| {
                    (2.0 * s3 - 3.0 * s2 + 1.0) * v0[c]
                        + (s3 - 2.0 * s2 + s) * span * b0[c]
                        + (-2.0 * s3 + 3.0 * s2) * v1[c]
                        + (s3 - s2) * span * a1[c]
                })
                .collect()
        }
    };
    if channel.rotation {
        Quat::from_slice(&out).normalize().to_array().to_vec()
    } else {
        out
    }
}

/// Buffer views and accessors over one binary chunk.
#[derive(Default)]
struct Bin {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn view(&mut self, data: &[u8]) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self.views
            .push(json!({ "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": data.len() }));
        self.bytes.extend_from_slice(data);
        self.views.len() - 1
    }

    fn floats(&mut self, values: &[f32], kind: &str, count: usize, bounds: bool) -> usize {
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&data);
        let mut accessor = json!({
            "bufferView": view, "componentType": 5126, "count": count, "type": kind
        });
        if bounds {
            let width = values.len() / count.max(1);
            let min: Vec<f32> = (0..width)
                .map(|c| {
                    values
                        .iter()
                        .skip(c)
                        .step_by(width)
                        .copied()
                        .fold(f32::INFINITY, f32::min)
                })
                .collect();
            let max: Vec<f32> = (0..width)
                .map(|c| {
                    values
                        .iter()
                        .skip(c)
                        .step_by(width)
                        .copied()
                        .fold(f32::NEG_INFINITY, f32::max)
                })
                .collect();
            accessor["min"] = json!(min);
            accessor["max"] = json!(max);
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn shorts(&mut self, values: &[u16], kind: &str, count: usize) -> usize {
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&data);
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5123, "count": count, "type": kind
        }));
        self.accessors.len() - 1
    }
}

/// The character as a `.glb`.
#[allow(clippy::too_many_lines)]
fn glb(character: &Character) -> Vec<u8> {
    glb_with(character, |_| {})
}

/// The character as a `.glb`, its JSON changed by `edit` first.
#[allow(clippy::too_many_lines)]
fn glb_with(character: &Character, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut bin = Bin::default();
    let mut nodes: Vec<Value> = Vec::new();
    let (at, turn, scale) = character.armature;
    nodes.push(json!({
        "name": "Armature", "translation": at.to_array(), "rotation": turn.to_array(),
        "scale": [scale, scale, scale], "children": []
    }));
    let joint_node = |j: usize| j + 1;
    for (j, joint) in character.joints.iter().enumerate() {
        let (t, r) = character.rest_local(j);
        nodes.push(
            json!({ "name": joint.name, "translation": t.to_array(), "rotation": r.to_array() }),
        );
        let parent = joint.parent.map_or(0, joint_node);
        nodes[parent]["children"]
            .as_array_mut()
            .map(|c| c.push(json!(joint_node(j))))
            .or_else(|| {
                nodes[parent]["children"] = json!([joint_node(j)]);
                Some(())
            });
    }
    let rest = character.worlds(None);
    let armature = character.armature();
    for (name, joint, at) in &character.sockets {
        let local = rest[*joint].inverse() * armature * Mat4::from_translation(*at);
        let (_, r, t) = local.to_scale_rotation_translation();
        let index = nodes.len();
        nodes.push(json!({ "name": name, "translation": t.to_array(), "rotation": r.to_array() }));
        let parent = joint_node(*joint);
        if nodes[parent]["children"].is_null() {
            nodes[parent]["children"] = json!([]);
        }
        nodes[parent]["children"]
            .as_array_mut()
            .expect("children")
            .push(json!(index));
    }

    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    for (name, color, png) in &character.materials {
        let mut pbr =
            json!({ "baseColorFactor": color, "metallicFactor": 0.0, "roughnessFactor": 0.6 });
        if let Some(png) = png {
            let view = bin.view(png);
            images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
            textures.push(json!({ "source": images.len() - 1 }));
            pbr["baseColorTexture"] = json!({ "index": textures.len() - 1 });
        }
        materials.push(json!({ "name": name, "pbrMetallicRoughness": pbr }));
    }

    let mut meshes = Vec::new();
    let mut skins = Vec::new();
    for mesh in &character.meshes {
        let mut prims = Vec::new();
        for prim in &mesh.prims {
            let n = prim.positions.len();
            let flat = |v: &[Vec3]| v.iter().flat_map(Vec3::to_array).collect::<Vec<f32>>();
            let pos = bin.floats(&flat(&prim.positions), "VEC3", n, true);
            let nrm = bin.floats(&flat(&prim.normals), "VEC3", n, false);
            let uv: Vec<f32> = prim.uvs.iter().flat_map(Vec2::to_array).collect();
            let uv = bin.floats(&uv, "VEC2", n, false);
            // Two sets of four: the second holds a vertex's fifth and sixth influence.
            let mut sets = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
            for influences in &prim.influences {
                for (set, (joints, weights)) in sets.iter_mut().enumerate() {
                    for k in 0..4 {
                        let (j, w) = influences
                            .get(set * 4 + k)
                            .copied()
                            .unwrap_or((mesh.skin[0], 0.0));
                        let local = mesh
                            .skin
                            .iter()
                            .position(|&s| s == j)
                            .expect("a joint of the skin");
                        joints.push(local as u16);
                        weights.push(w);
                    }
                }
            }
            let mut attributes = json!({ "POSITION": pos, "NORMAL": nrm, "TEXCOORD_0": uv });
            for (set, (joints, weights)) in sets.iter().enumerate() {
                attributes[format!("JOINTS_{set}")] = json!(bin.shorts(joints, "VEC4", n));
                attributes[format!("WEIGHTS_{set}")] = json!(bin.floats(weights, "VEC4", n, false));
            }
            let indices: Vec<u16> = prim.indices.iter().map(|&i| i as u16).collect();
            let idx = bin.shorts(&indices, "SCALAR", indices.len());
            let targets: Vec<Value> = prim
                .morphs
                .iter()
                .map(|deltas| json!({ "POSITION": bin.floats(&flat(deltas), "VEC3", n, true) }))
                .collect();
            let mut out = json!({
                "attributes": attributes, "indices": idx, "material": prim.material,
                "mode": if prim.strip { 5 } else { 4 }
            });
            if !targets.is_empty() {
                out["targets"] = json!(targets);
            }
            prims.push(out);
        }
        let mut entry = json!({ "name": mesh.name, "primitives": prims });
        if !mesh.morph_names.is_empty() {
            entry["extras"] = json!({ "targetNames": mesh.morph_names });
            entry["weights"] = json!(vec![0.0; mesh.morph_names.len()]);
        }
        meshes.push(entry);
        let ibms: Vec<f32> = mesh
            .skin
            .iter()
            .flat_map(|&j| (armature.inverse() * rest[j]).inverse().to_cols_array())
            .collect();
        let ibm = bin.floats(&ibms, "MAT4", mesh.skin.len(), false);
        skins.push(json!({
            "joints": mesh.skin.iter().map(|&j| joint_node(j)).collect::<Vec<_>>(),
            "inverseBindMatrices": ibm
        }));
        let (mt, mr) = character.mesh_node;
        let index = nodes.len();
        nodes.push(json!({
            "name": mesh.name, "mesh": meshes.len() - 1, "skin": skins.len() - 1,
            "translation": mt.to_array(), "rotation": mr.to_array()
        }));
        nodes[0]["children"]
            .as_array_mut()
            .expect("children")
            .push(json!(index));
    }

    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for channel in &character.clip {
        let input = bin.floats(&channel.times, "SCALAR", channel.times.len(), true);
        let values: Vec<f32> = channel.values.iter().flatten().copied().collect();
        let width = if channel.rotation { 4 } else { 3 };
        let output = bin.floats(
            &values,
            if channel.rotation { "VEC4" } else { "VEC3" },
            values.len() / width,
            false,
        );
        samplers.push(json!({
            "input": input, "output": output,
            "interpolation": if channel.interp == Interp::Cubic { "CUBICSPLINE" } else { "LINEAR" }
        }));
        channels.push(json!({
            "sampler": samplers.len() - 1,
            "target": { "node": joint_node(channel.joint), "path": if channel.rotation { "rotation" } else { "translation" } }
        }));
    }

    while !bin.bytes.len().is_multiple_of(4) {
        bin.bytes.push(0);
    }
    let mut doc = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": nodes,
        "meshes": meshes,
        "skins": skins,
        "materials": materials,
        "buffers": [{ "byteLength": bin.bytes.len() }],
        "bufferViews": bin.views,
        "accessors": bin.accessors,
        "animations": [{ "name": "walk", "samplers": samplers, "channels": channels }]
    });
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!([{}]);
    }
    edit(&mut doc);
    let mut json_bytes = serde_json::to_vec(&doc).expect("json");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin.bytes);
    out
}

/// A closed tube along a bone from `from` to `to`: rings at its ends and its middle,
/// `sides` round with the seam's vertices twice (once at `u = 0` and once at `u = 1`), and
/// a flat cap at each end, wound counterclockwise seen from outside as glTF draws a front
/// face. It is weighted to the bone and at its ends a share to the bones either side.
#[allow(clippy::too_many_arguments)]
fn tube(
    prim: &mut Prim,
    (from, to): (Vec3, Vec3),
    radius: f32,
    bone: usize,
    before: Option<usize>,
    after: Option<usize>,
    morph_count: usize,
) -> Vec<u32> {
    let axis = (to - from).normalize();
    let side = axis.any_orthonormal_vector();
    let other = axis.cross(side);
    let sides = 6u32;
    let influence = |ring: usize| match (ring, before, after) {
        (0, Some(b), _) => vec![(bone, 0.75), (b, 0.25)],
        (2, _, Some(a)) => vec![(bone, 0.75), (a, 0.25)],
        _ => vec![(bone, 1.0)],
    };
    let base = prim.positions.len() as u32;
    for (ring, t) in [0.0f32, 0.5, 1.0].into_iter().enumerate() {
        let centre = from.lerp(to, t);
        for s in 0..=sides {
            let angle = std::f32::consts::TAU * s as f32 / sides as f32;
            let out = side * angle.cos() + other * angle.sin();
            prim.positions.push(centre + out * radius);
            prim.normals.push(out);
            prim.uvs.push(Vec2::new(s as f32 / sides as f32, t * 0.5));
            prim.influences.push(influence(ring));
        }
    }
    let stride = sides + 1;
    let mut tri = Vec::new();
    for ring in 0..2 {
        for s in 0..sides {
            let a = base + ring * stride + s;
            let (b, c) = (a + 1, a + stride);
            let d = c + 1;
            tri.extend([a, b, c, b, d, c]);
        }
    }
    // The caps: a centre and the ring again with the cap's normal, so the edge is hard.
    for (ring, normal) in [(0usize, -axis), (2, axis)] {
        let centre = from.lerp(to, ring as f32 * 0.5);
        let first = prim.positions.len() as u32;
        prim.positions.push(centre);
        prim.normals.push(normal);
        prim.uvs.push(Vec2::new(0.5, 0.75));
        prim.influences.push(influence(ring));
        for s in 0..sides {
            let angle = std::f32::consts::TAU * s as f32 / sides as f32;
            let out = side * angle.cos() + other * angle.sin();
            prim.positions.push(centre + out * radius);
            prim.normals.push(normal);
            prim.uvs
                .push(Vec2::new(0.5, 0.75) + Vec2::new(angle.cos(), angle.sin()) * 0.2);
            prim.influences.push(influence(ring));
        }
        for s in 0..sides {
            let (a, b) = (first + 1 + s, first + 1 + (s + 1) % sides);
            // Seen from outside the cap, along `normal`, the rim runs counterclockwise.
            if ring == 0 {
                tri.extend([first, b, a]);
            } else {
                tri.extend([first, a, b]);
            }
        }
    }
    for _ in 0..morph_count {
        prim.morphs
            .iter_mut()
            .for_each(|deltas| deltas.resize(prim.positions.len(), Vec3::ZERO));
    }
    prim.indices.extend(&tri);
    (base..base + 3 * stride).collect()
}

/// A small PNG of `side` texels of one colour.
fn png(side: u32, rgba: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(side, side, image::Rgba(rgba));
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("a png");
    bytes
}

fn joint(name: &str, parent: Option<usize>, at: Vec3, turn: Quat) -> Joint {
    Joint {
        name: name.to_owned(),
        parent,
        at,
        turn,
    }
}

/// The quadruped, authored Z up in its armature's space: `+Z` up, `-Y` forward.
#[allow(clippy::too_many_lines)]
fn quadruped() -> Character {
    let q = Quat::IDENTITY;
    let tilt = Quat::from_rotation_x(0.3);
    let joints = vec![
        joint("Barrel", None, Vec3::new(0.0, 0.0, 1.4), q),
        joint("Withers", Some(0), Vec3::new(0.0, -0.7, 1.5), tilt),
        joint(
            "Skull",
            Some(1),
            Vec3::new(0.0, -1.1, 1.9),
            Quat::from_rotation_z(0.2) * tilt,
        ),
        joint("LegFrontL", Some(1), Vec3::new(0.25, -0.7, 1.1), q),
        joint("ShinFrontL", Some(3), Vec3::new(0.25, -0.7, 0.55), q),
        joint("LegFrontR", Some(1), Vec3::new(-0.25, -0.7, 1.1), q),
        joint("ShinFrontR", Some(5), Vec3::new(-0.25, -0.7, 0.55), q),
        joint("LegBackL", Some(0), Vec3::new(0.25, 0.6, 1.1), q),
        joint("ShinBackL", Some(7), Vec3::new(0.25, 0.6, 0.55), q),
        joint("LegBackR", Some(0), Vec3::new(-0.25, 0.6, 1.1), q),
        joint("ShinBackR", Some(9), Vec3::new(-0.25, 0.6, 0.55), q),
        joint(
            "tail_01",
            Some(0),
            Vec3::new(0.0, 0.8, 1.5),
            Quat::from_rotation_x(-0.4),
        ),
        joint(
            "tail_02",
            Some(11),
            Vec3::new(0.0, 1.2, 1.4),
            Quat::from_rotation_x(-0.7),
        ),
    ];
    let at = |j: usize| joints[j].at;
    let ends = |j: usize, to: Vec3| (at(j), to);
    let mut hide = Prim {
        material: 0,
        morphs: vec![Vec::new(), Vec::new()],
        ..Prim::default()
    };
    let mut horn = Prim {
        material: 1,
        morphs: vec![Vec::new(), Vec::new()],
        ..Prim::default()
    };
    let barrel = tube(
        &mut hide,
        // The trunk, from the rump to the withers.
        (at(0) + Vec3::new(0.0, 0.75, 0.0), at(1)),
        0.36,
        0,
        None,
        Some(1),
        2,
    );
    let _ = tube(&mut hide, ends(1, at(2)), 0.14, 1, Some(0), Some(2), 2);
    tube(
        &mut horn,
        ends(2, at(2) + Vec3::new(0.0, -0.35, -0.1)),
        0.11,
        2,
        Some(1),
        None,
        2,
    );
    for (leg, shin) in [(3, 4), (5, 6), (7, 8), (9, 10)] {
        let parent = joints[leg].parent;
        tube(
            &mut hide,
            // From inside the trunk down to the knee.
            (at(leg) + Vec3::new(0.0, 0.0, 0.2), at(shin)),
            0.08,
            leg,
            parent,
            Some(shin),
            2,
        );
        tube(
            &mut horn,
            ends(shin, at(shin) + Vec3::new(0.0, 0.0, -0.5)),
            0.06,
            shin,
            Some(leg),
            None,
            2,
        );
    }
    tube(&mut hide, ends(11, at(12)), 0.06, 11, Some(0), Some(12), 2);
    tube(
        &mut hide,
        ends(12, at(12) + Vec3::new(0.0, 0.35, -0.2)),
        0.04,
        12,
        Some(11),
        None,
        2,
    );
    for prim in [&mut hide, &mut horn] {
        for deltas in &mut prim.morphs {
            deltas.resize(prim.positions.len(), Vec3::ZERO);
        }
    }
    // The barrel's middle ring has six influences, the last two small: a vertex keeps the
    // four largest. Its first ring breathes and its underside, the belly, sags.
    for &v in &barrel {
        let v = v as usize;
        let ring = (v - barrel[0] as usize) / 7;
        if ring == 1 {
            hide.influences[v] = vec![
                (0, 0.62),
                (1, 0.2),
                (7, 0.1),
                (9, 0.076),
                (11, 0.002),
                (3, 0.002),
            ];
        }
        if ring == 0 {
            hide.morphs[0][v] = hide.normals[v] * 0.03;
        }
        if hide.normals[v].z < -0.4 {
            hide.morphs[1][v] = Vec3::new(0.0, 0.0, -0.04);
        }
    }
    // A mane over the neck with a skin of its own, its joints in another order, and a
    // shape key of its own.
    let mut mane = Prim {
        material: 0,
        morphs: vec![Vec::new()],
        ..Prim::default()
    };
    let lift = Vec3::new(0.0, 0.0, 0.3);
    tube(
        &mut mane,
        (at(1) + lift, at(2) + lift),
        0.05,
        1,
        None,
        Some(2),
        1,
    );
    mane.morphs[0] = mane.normals.iter().map(|n| *n * 0.02).collect();

    let tail_tip = at(12) + Vec3::new(0.0, 0.35, -0.2);
    let s = |a: f32| (a * 0.5).sin();
    let c = |a: f32| (a * 0.5).cos();
    let about_x = |a: f32| vec![s(a), 0.0, 0.0, c(a)];
    let rest_local = |j: usize| {
        let joint = &joints[j];
        let parent = joint.parent.map(|p| &joints[p]);
        parent.map_or((joint.at, joint.turn), |p| {
            (
                p.turn.inverse() * (joint.at - p.at),
                (p.turn.inverse() * joint.turn).normalize(),
            )
        })
    };
    let (barrel_at, _) = rest_local(0);
    let rest_turn = |j: usize| rest_local(j).1;
    let with = |j: usize, swing: Quat| (rest_turn(j) * swing).normalize().to_array().to_vec();
    let lift_by = |dz: f32| (barrel_at + Vec3::new(0.0, 0.0, dz)).to_array().to_vec();
    let zero3 = vec![0.0; 3];
    let clip = vec![
        // The barrel bobs, on a cubic spline with tangents of its own.
        Channel {
            joint: 0,
            rotation: false,
            interp: Interp::Cubic,
            times: vec![0.0, 0.5, 1.0],
            values: vec![
                zero3.clone(),
                lift_by(0.0),
                vec![0.0, 0.0, 0.12],
                vec![0.0, 0.0, -0.05],
                lift_by(0.04),
                vec![0.0, 0.0, -0.08],
                vec![0.0, 0.0, 0.1],
                lift_by(0.0),
                zero3.clone(),
            ],
        },
        // The legs swing, front and back opposed, on cubic splines.
        Channel {
            joint: 3,
            rotation: true,
            interp: Interp::Cubic,
            times: vec![0.0, 0.5, 1.0],
            values: vec![
                vec![0.0; 4],
                with(3, Quat::from_rotation_x(0.35)),
                about_x(-0.6),
                about_x(0.2),
                with(3, Quat::from_rotation_x(-0.35)),
                about_x(0.5),
                about_x(0.3),
                with(3, Quat::from_rotation_x(0.35)),
                vec![0.0; 4],
            ],
        },
        Channel {
            joint: 9,
            rotation: true,
            interp: Interp::Cubic,
            times: vec![0.0, 0.5, 1.0],
            values: vec![
                vec![0.0; 4],
                with(9, Quat::from_rotation_x(-0.3)),
                about_x(0.4),
                vec![0.0; 4],
                with(9, Quat::from_rotation_x(0.3)),
                about_x(-0.4),
                vec![0.0; 4],
                with(9, Quat::from_rotation_x(-0.3)),
                vec![0.0; 4],
            ],
        },
        // The tail wags, linearly.
        Channel {
            joint: 11,
            rotation: true,
            interp: Interp::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: vec![
                with(11, Quat::from_rotation_z(0.5)),
                with(11, Quat::from_rotation_z(-0.5)),
                with(11, Quat::from_rotation_z(0.5)),
            ],
        },
        Channel {
            joint: 2,
            rotation: true,
            interp: Interp::Cubic,
            times: vec![0.0, 1.0],
            values: vec![
                vec![0.0; 4],
                with(2, Quat::IDENTITY),
                vec![0.1, 0.0, 0.0, 0.0],
                vec![0.1, 0.0, 0.0, 0.0],
                with(2, Quat::from_rotation_y(0.4)),
                vec![0.0; 4],
            ],
        },
    ];
    Character {
        armature: (
            Vec3::new(0.3, 0.0, -0.2),
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2) * Quat::from_rotation_z(0.25),
            0.5,
        ),
        mesh_node: (Vec3::new(4.0, 1.0, -2.0), Quat::from_rotation_y(1.0)),
        joints,
        meshes: vec![
            Mesh {
                name: "Beast".into(),
                skin: (0..13).collect(),
                prims: vec![hide, horn],
                morph_names: vec!["Breathe".into(), "Belly".into()],
            },
            Mesh {
                name: "Mane".into(),
                skin: vec![2, 1],
                prims: vec![mane],
                morph_names: vec!["Flare".into()],
            },
        ],
        materials: vec![
            ("Hide".into(), [0.3, 0.07, 0.03, 1.0], None),
            (
                "Horn".into(),
                [1.0, 1.0, 1.0, 1.0],
                Some(png(4, [200, 180, 150, 255])),
            ),
        ],
        clip,
        sockets: vec![("socket_tail_tip".into(), 12, tail_tip)],
    }
}

/// The biped, 1.1 m tall in a T-pose, as Mixamo binds one: its joints under an armature
/// turned a quarter about `x` and scaled a hundredth, in centimetres.
#[allow(clippy::too_many_lines)]
fn biped() -> Character {
    let armature_turn = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let armature =
        Mat4::from_scale_rotation_translation(Vec3::splat(0.01), armature_turn, Vec3::ZERO);
    let to_arm = armature.inverse();
    // Placed in the scene in metres, `+Y` up; each joint's rest turn in the scene is a turn
    // about its own length, as Mixamo's are, taken into the armature.
    let mut joints = Vec::new();
    let mut add = |name: &str, parent: Option<usize>, world: Vec3, turn: Quat| {
        joints.push(joint(
            &format!("mixamorig:{name}"),
            parent,
            to_arm.transform_point3(world),
            (armature_turn.inverse() * turn).normalize(),
        ));
        joints.len() - 1
    };
    let q = Quat::IDENTITY;
    let hips = add("Hips", None, Vec3::new(0.0, 0.58, 0.0), q);
    let spine = add("Spine", Some(hips), Vec3::new(0.0, 0.66, 0.0), q);
    let spine1 = add(
        "Spine1",
        Some(spine),
        Vec3::new(0.0, 0.74, 0.0),
        Quat::from_rotation_x(0.1),
    );
    let spine2 = add("Spine2", Some(spine1), Vec3::new(0.0, 0.82, 0.0), q);
    let neck = add("Neck", Some(spine2), Vec3::new(0.0, 0.9, 0.0), q);
    let head = add("Head", Some(neck), Vec3::new(0.0, 0.95, 0.02), q);
    let mut arms = Vec::new();
    for (side, sign) in [("Left", 1.0f32), ("Right", -1.0)] {
        let out = Quat::from_rotation_z(-sign * std::f32::consts::FRAC_PI_2);
        let shoulder = add(
            &format!("{side}Shoulder"),
            Some(spine2),
            Vec3::new(sign * 0.05, 0.86, 0.0),
            out,
        );
        let arm = add(
            &format!("{side}Arm"),
            Some(shoulder),
            Vec3::new(sign * 0.13, 0.86, 0.0),
            out,
        );
        let fore = add(
            &format!("{side}ForeArm"),
            Some(arm),
            Vec3::new(sign * 0.3, 0.86, 0.0),
            out,
        );
        let hand = add(
            &format!("{side}Hand"),
            Some(fore),
            Vec3::new(sign * 0.45, 0.86, 0.0),
            out,
        );
        arms.push((shoulder, arm, fore, hand));
    }
    let mut legs = Vec::new();
    for (side, sign) in [("Left", 1.0f32), ("Right", -1.0)] {
        let down = Quat::from_rotation_z(std::f32::consts::PI);
        let up = add(
            &format!("{side}UpLeg"),
            Some(hips),
            Vec3::new(sign * 0.08, 0.54, 0.0),
            down,
        );
        let leg = add(
            &format!("{side}Leg"),
            Some(up),
            Vec3::new(sign * 0.08, 0.3, 0.0),
            down,
        );
        let foot = add(
            &format!("{side}Foot"),
            Some(leg),
            Vec3::new(sign * 0.08, 0.07, 0.0),
            down,
        );
        let toe = add(
            &format!("{side}ToeBase"),
            Some(foot),
            Vec3::new(sign * 0.08, 0.02, 0.08),
            q,
        );
        legs.push((up, leg, foot, toe));
    }
    let world = |j: usize| armature.transform_point3(joints[j].at);
    let mut skin = Prim::default();
    // Tubes in the scene's metres, taken into the armature's centimetres.
    let mut along = |from: Vec3, to: Vec3, r: f32, bone: usize, before, after| {
        let first = skin.positions.len();
        tube(&mut skin, (from, to), r, bone, before, after, 0);
        for v in first..skin.positions.len() {
            skin.positions[v] = to_arm.transform_point3(skin.positions[v]);
            skin.normals[v] = (armature_turn.inverse() * skin.normals[v]).normalize();
        }
    };
    // The pelvis, from below the hips' joint to the spine.
    along(
        world(hips) - Vec3::new(0.0, 0.08, 0.0),
        world(spine),
        0.09,
        hips,
        None,
        Some(spine),
    );
    along(
        world(spine),
        world(spine1),
        0.1,
        spine,
        Some(hips),
        Some(spine1),
    );
    along(
        world(spine1),
        world(spine2),
        0.1,
        spine1,
        Some(spine),
        Some(spine2),
    );
    along(
        world(spine2),
        world(neck),
        0.11,
        spine2,
        Some(spine1),
        Some(neck),
    );
    along(
        world(neck),
        world(head),
        0.04,
        neck,
        Some(spine2),
        Some(head),
    );
    along(
        world(head),
        world(head) + Vec3::new(0.0, 0.15, 0.0),
        0.08,
        head,
        Some(neck),
        None,
    );
    for &(shoulder, arm, fore, hand) in &arms {
        along(
            world(shoulder),
            world(arm),
            0.04,
            shoulder,
            Some(spine2),
            Some(arm),
        );
        along(
            world(arm),
            world(fore),
            0.035,
            arm,
            Some(shoulder),
            Some(fore),
        );
        along(world(fore), world(hand), 0.03, fore, Some(arm), Some(hand));
        let tip = world(hand) + (world(hand) - world(fore)).normalize() * 0.06;
        along(world(hand), tip, 0.025, hand, Some(fore), None);
    }
    for &(up, leg, foot, toe) in &legs {
        along(world(up), world(leg), 0.05, up, Some(hips), Some(leg));
        along(world(leg), world(foot), 0.04, leg, Some(up), Some(foot));
        along(world(foot), world(toe), 0.03, foot, Some(leg), Some(toe));
        along(
            world(toe),
            world(toe) + Vec3::new(0.0, 0.0, 0.05),
            0.02,
            toe,
            Some(foot),
            None,
        );
    }
    skin.material = 0;
    // The lowest vertex stands on the ground, so the figure is the 1.1 m it is drawn.
    let rest_local = |j: usize| {
        let joint = &joints[j];
        joint.parent.map_or((joint.at, joint.turn), |p| {
            let p = &joints[p];
            (
                p.turn.inverse() * (joint.at - p.at),
                (p.turn.inverse() * joint.turn).normalize(),
            )
        })
    };
    let turn_of = |j: usize, swing: Quat| (rest_local(j).1 * swing).normalize().to_array().to_vec();
    let (hips_at, _) = rest_local(hips);
    let linear = |joint, times: Vec<f32>, values| Channel {
        joint,
        rotation: true,
        interp: Interp::Linear,
        times,
        values,
    };
    let times = vec![0.0, 0.5, 1.0];
    let clip = vec![
        // The hips bob in the armature's centimetres, along its `-z`, the scene's up.
        Channel {
            joint: hips,
            rotation: false,
            interp: Interp::Linear,
            times: times.clone(),
            values: vec![
                hips_at.to_array().to_vec(),
                (hips_at + Vec3::new(0.0, 0.0, -3.0)).to_array().to_vec(),
                hips_at.to_array().to_vec(),
            ],
        },
        linear(
            arms[0].1,
            times.clone(),
            vec![
                turn_of(arms[0].1, q),
                turn_of(arms[0].1, Quat::from_rotation_x(0.9)),
                turn_of(arms[0].1, q),
            ],
        ),
        linear(
            arms[1].2,
            times.clone(),
            vec![
                turn_of(arms[1].2, q),
                turn_of(arms[1].2, Quat::from_rotation_z(0.8)),
                turn_of(arms[1].2, q),
            ],
        ),
        linear(
            legs[0].0,
            times.clone(),
            vec![
                turn_of(legs[0].0, Quat::from_rotation_x(0.4)),
                turn_of(legs[0].0, Quat::from_rotation_x(-0.4)),
                turn_of(legs[0].0, Quat::from_rotation_x(0.4)),
            ],
        ),
        linear(
            spine1,
            times.clone(),
            vec![
                turn_of(spine1, q),
                turn_of(spine1, Quat::from_rotation_y(0.3)),
                turn_of(spine1, q),
            ],
        ),
    ];
    Character {
        armature: (Vec3::ZERO, armature_turn, 0.01),
        mesh_node: (Vec3::ZERO, Quat::IDENTITY),
        joints,
        meshes: vec![Mesh {
            name: "Toon".into(),
            skin: (0..22).collect(),
            prims: vec![skin],
            morph_names: Vec::new(),
        }],
        materials: vec![("Toon".into(), [0.9, 0.7, 0.5, 1.0], None)],
        clip,
        sockets: Vec::new(),
    }
}

/// A directory of the test's own.
fn scratch(test: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("ashlar-gltf-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a directory of its own");
    directory
}

fn app(assets: &Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: assets.to_string_lossy().into_owned(),
            ..default()
        },
        bevy::image::ImagePlugin::default(),
        bevy::mesh::MeshPlugin,
        bevy::transform::TransformPlugin,
    ));
    app.init_asset::<StandardMaterial>()
        .init_asset::<SkinMaterial>()
        .init_asset::<HairMaterial>()
        .init_asset::<EyeMaterial>()
        .init_asset::<ClothMaterial>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .add_plugins((DressPlugin, AnimatePlugin));
    app
}

/// Every skinned part under `person`, skinned on the CPU from what the app holds: each
/// vertex by its joints' global transforms and the inverse bind poses, in the person's
/// space. Each vertex comes with where it rests and its bones' weights by bone.
fn skinned_in_app(world: &mut World, person: Entity) -> Vec<(Vec3, Vec3, Vec<(usize, f32)>)> {
    let mut out = Vec::new();
    let mut pending = vec![person];
    let root = world
        .get::<GlobalTransform>(person)
        .expect("placed")
        .affine();
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        let (Some(mesh), Some(skinned)) = (
            world.get::<Mesh3d>(entity),
            world.get::<SkinnedMesh>(entity),
        ) else {
            continue;
        };
        // A piece of skin under something worn is there and not drawn.
        if world.get::<Visibility>(entity) == Some(&Visibility::Hidden) {
            continue;
        }
        let meshes = world.resource::<Assets<bevy::mesh::Mesh>>();
        let mesh = meshes.get(&mesh.0).expect("the mesh is loaded");
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(bevy::mesh::Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions");
        };
        let Some(VertexAttributeValues::Uint16x4(joints)) =
            mesh.attribute(bevy::mesh::Mesh::ATTRIBUTE_JOINT_INDEX)
        else {
            panic!("joints");
        };
        let Some(VertexAttributeValues::Float32x4(weights)) =
            mesh.attribute(bevy::mesh::Mesh::ATTRIBUTE_JOINT_WEIGHT)
        else {
            panic!("weights");
        };
        let poses = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
        let ibps = poses
            .get(&skinned.inverse_bindposes)
            .expect("inverse bind poses");
        let matrices: Vec<Mat4> = skinned
            .joints
            .iter()
            .zip(ibps.iter())
            .map(|(&joint, ibp)| {
                let at = world
                    .get::<GlobalTransform>(joint)
                    .expect("a joint")
                    .affine();
                Mat4::from(root.inverse() * at) * *ibp
            })
            .collect();
        for ((p, j), w) in positions.iter().zip(joints).zip(weights) {
            let p = Vec3::from_array(*p);
            let mut at = Vec3::ZERO;
            for k in 0..4 {
                at += matrices[usize::from(j[k])].transform_point3(p) * w[k];
            }
            let weights = (0..4)
                .filter(|&k| w[k] > 0.0)
                .map(|k| (usize::from(j[k]), w[k]))
                .collect();
            out.push((p, at, weights));
        }
    }
    out
}

/// How far apart two sets of bone weights are, the source's cut to its four largest and
/// renormalised as the pack keeps them.
fn weights_apart(source: &[(usize, f32)], drawn: &[(usize, f32)]) -> f32 {
    let mut kept = source.to_vec();
    kept.sort_by(|a, b| b.1.total_cmp(&a.1));
    kept.truncate(4);
    let sum: f32 = kept.iter().map(|(_, w)| w).sum();
    let of = |list: &[(usize, f32)], bone: usize, by: f32| {
        list.iter()
            .filter(|(b, _)| *b == bone)
            .map(|(_, w)| w / by)
            .sum::<f32>()
    };
    kept.iter()
        .chain(drawn)
        .map(|&(bone, _)| (of(&kept, bone, sum) - of(drawn, bone, 1.0)).abs())
        .sum()
}

/// The cooked body draws the source's surface whole, facing out: for each of the source's
/// meshes and materials, the part made of it has as many triangles and as much area, and
/// each of its triangles faces the way the source's normals there do.
fn surface_holds(character: &Character, body: &CookedBody, placed: &dyn Fn(Vec3) -> Vec3) {
    let every: Vec<usize> = (0..character.meshes.len()).collect();
    surfaces_hold(character, &every, &body.drawn, placed);
}

/// As [`surface_holds`], of those of the source's meshes that `drawn` was made from.
fn surfaces_hold(
    character: &Character,
    of: &[usize],
    drawn: &CookedDrawn,
    placed: &dyn Fn(Vec3) -> Vec3,
) {
    let armature = character.armature();
    let turn = character.armature.1;
    // The source's triangles by the cooked part they become: the first mesh's a part a
    // material, the others a part each primitive.
    let mut groups: Vec<(String, Vec<[(Vec3, Vec3); 3]>)> = Vec::new();
    for (m, mesh) in character.meshes.iter().enumerate() {
        if !of.contains(&m) {
            continue;
        }
        for (p, prim) in mesh.prims.iter().enumerate() {
            let name = if m == 0 {
                format!("body_{}", character.materials[prim.material].0)
            } else if p == 0 {
                mesh.name.clone()
            } else {
                format!("{}_{p}", mesh.name)
            };
            let triangles = prim.indices.chunks(3).map(|t| {
                [t[0], t[1], t[2]].map(|i| {
                    let i = i as usize;
                    (
                        placed(armature.transform_point3(prim.positions[i])),
                        turn * prim.normals[i],
                    )
                })
            });
            match groups.iter_mut().find(|(n, _)| *n == name) {
                Some((_, list)) => list.extend(triangles),
                None => groups.push((name, triangles.collect())),
            }
        }
    }
    let area = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a).length() * 0.5;
    for (name, source) in &groups {
        // The part, and the pieces cut from it for what is worn to hide.
        let cut = format!("{name}_");
        let cooked: Vec<[Vec3; 3]> = drawn
            .parts
            .iter()
            .filter(|part| {
                part.name == *name
                    || (matches!(part.shown, Shown::Uncovered(_)) && part.name.starts_with(&cut))
            })
            .flat_map(|part| {
                let mesh = &drawn.meshes[part.mesh as usize];
                mesh.indices.chunks(3).map(|t| {
                    [t[0], t[1], t[2]].map(|i| Vec3::from_array(mesh.positions[i as usize]))
                })
            })
            .collect();
        assert!(!cooked.is_empty(), "no cooked part `{name}`");
        assert_eq!(
            cooked.len(),
            source.len(),
            "`{name}` draws its every triangle"
        );
        let source_area: f32 = source.iter().map(|t| area(t.map(|(p, _)| p))).sum();
        let cooked_area: f32 = cooked.iter().copied().map(area).sum();
        assert!(
            (cooked_area - source_area).abs() < 1e-3 * source_area,
            "`{name}` covers {cooked_area} m², its source {source_area} m²"
        );
        // Each triangle by its corners, and which way it faces against a direction fixed
        // by its corners alone: the cooked one by its winding, the source's by its normals.
        // Where two tubes meet, two caps share their corners and face apart; each must be
        // there facing its own way.
        let key = |corners: [Vec3; 3]| {
            let mut sorted = corners.map(|p| {
                let q = (p * 1e4).round();
                ([q.x as i64, q.y as i64, q.z as i64], p)
            });
            sorted.sort_by_key(|(q, _)| *q);
            let reference = (sorted[1].1 - sorted[0].1).cross(sorted[2].1 - sorted[0].1);
            (sorted.map(|(q, _)| q), reference)
        };
        let mut wanted: Vec<([[i64; 3]; 3], bool)> = source
            .iter()
            .map(|t| {
                let (corners, reference) = key(t.map(|(p, _)| p));
                let outward: Vec3 = t.iter().map(|(_, n)| *n).sum();
                (corners, outward.dot(reference) > 0.0)
            })
            .collect();
        let mut drawn: Vec<([[i64; 3]; 3], bool)> = cooked
            .iter()
            .map(|t| {
                let (corners, reference) = key(*t);
                let facing = (t[1] - t[0]).cross(t[2] - t[0]);
                (corners, facing.dot(reference) > 0.0)
            })
            .collect();
        wanted.sort_unstable();
        drawn.sort_unstable();
        let wrong = wanted.iter().zip(&drawn).filter(|(a, b)| a != b).count();
        assert_eq!(
            wrong, 0,
            "{wrong} triangles of `{name}` are not the source's, or face against its normals"
        );
    }
}

/// Runs the app until `done` holds, and fails after a few seconds of frames.
fn run_until(app: &mut App, mut done: impl FnMut(&mut World) -> bool) {
    for _ in 0..3000 {
        app.update();
        if done(app.world_mut()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the app did not get there");
}

/// Packs, cooks and spawns `character`, plays its walk at each of `times`, and holds the
/// app's skin to the source's; returns the pack, the cooked body and the app at the end.
#[allow(
    clippy::too_many_lines,
    reason = "pack, cook, file, app, then each time held to the source"
)]
fn through_the_app(
    test: &str,
    character: &Character,
    manifest: &GltfPackManifest,
    spec: &CharacterSpec,
    level: PersonLevel,
    times: &[f32],
) -> (ashlar_people::BodyPack, CookedBody, App, Entity, PathBuf) {
    let bytes = glb(character);
    let pack = compile_gltf_slice(&bytes, Some(manifest), false).expect("pack-gltf");
    let pack_bytes = encode_body_pack(&pack, true).expect("encodes");
    let pack = decode_body_pack(&pack_bytes).expect("decodes");
    let clips = from_gltf(&bytes, 30.0).expect("the clip reads");
    let detail = PeopleDetail {
        skin: 64,
        ..PeopleDetail::STREET
    };
    let workshop = PeopleWorkshop::new(pack.clone(), detail);
    let body = workshop
        .cook_body_with_clips(
            spec,
            &[],
            &[ImportedClip {
                clip: clips[0].clone(),
                looped: true,
            }],
        )
        .expect("cooks");
    let file = body.to_bytes().expect("the body encodes");
    let body = CookedBody::from_bytes(&file).expect("the body decodes");
    let directory = scratch(test);
    std::fs::write(directory.join("character.body"), &file).expect("writes");
    // To look at one: `ASHLAR_GLTF_CHARACTERS_OUT=dir cargo test ...`, then
    // `people-studio --body dir/quadruped.body`.
    if let Ok(out) = std::env::var("ASHLAR_GLTF_CHARACTERS_OUT") {
        let out = Path::new(&out);
        std::fs::create_dir_all(out).expect("the directory asked for");
        std::fs::write(out.join(format!("{test}.glb")), &bytes).expect("writes");
        std::fs::write(out.join(format!("{test}.body")), &file).expect("writes");
    }

    let mut app = app(&directory);
    let handle = app.world().resource::<AssetServer>().load("character.body");
    let person = app
        .world_mut()
        .spawn((
            PersonBody(handle),
            Transform::default(),
            Visibility::default(),
        ))
        .id();
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_some()
    });

    // Hidden once, so the clip is not blended in from the pose they were spawned in.
    app.world_mut()
        .entity_mut(person)
        .insert(Visibility::Hidden);
    app.update();
    let (low, high) = character.body_span();
    let scale = match pack.height_policy {
        HeightPolicy::Normalize { min_m, max_m } => {
            spec.phenotype.height_m.clamp(min_m, max_m) / (high - low)
        }
        HeightPolicy::PreserveAuthored { .. } => 1.0,
    };
    let ground = match pack.height_policy {
        HeightPolicy::PreserveAuthored { ground_y: false } => 0.0,
        _ => low,
    };
    let placed = |p: Vec3| (p - Vec3::Y * ground) * scale;
    let rest: Vec<Vec3> = character.at_rest().into_iter().map(placed).collect();
    let influences: Vec<Vec<(usize, f32)>> = character
        .meshes
        .iter()
        .flat_map(|m| &m.prims)
        .flat_map(|p| &p.influences)
        .cloned()
        .collect();
    surface_holds(character, &body, &placed);
    for (step, &t) in times.iter().enumerate() {
        {
            let mut entity = app.world_mut().entity_mut(person);
            // No visibility is worked out in this app: the person is shown by hand.
            entity.insert((Visibility::Inherited, InheritedVisibility::VISIBLE, level));
            let mut animation = entity.get_mut::<PersonAnimation>().expect("animated");
            animation.playing = false;
            animation.clip = Some("walk".into());
            animation.time = t;
        }
        app.update();
        let source: Vec<Vec3> = character.skinned(t).into_iter().map(placed).collect();
        let drawn = skinned_in_app(app.world_mut(), person);
        assert!(
            drawn.len() >= rest.len() / 2,
            "{} drawn of {}",
            drawn.len(),
            rest.len()
        );
        let mut worst = 0.0f32;
        for (at_rest, now, weights) in &drawn {
            // The source vertex a drawn one was made from rests where it rests, and of
            // those that do (where two tubes meet) the one its bones' weights are.
            let nearest = (0..rest.len())
                .filter(|&i| rest[i].distance(*at_rest) < 1e-4)
                .min_by(|&a, &b| {
                    weights_apart(&influences[a], weights)
                        .total_cmp(&weights_apart(&influences[b], weights))
                })
                .unwrap_or_else(|| panic!("no source vertex rests at {at_rest}"));
            worst = worst.max(now.distance(source[nearest]));
        }
        eprintln!(
            "{test} at {t:.3} s: {} vertices, the worst {:.4} mm off",
            drawn.len(),
            worst * 1000.0
        );
        assert!(
            worst < MILLIMETRE,
            "at {t} s (step {step}) a vertex is {:.3} mm from where the source skins it",
            worst * 1000.0
        );
    }
    (pack, body, app, person, directory)
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "what the pack, the cooked file and the app each hold of one character"
)]
fn a_quadruped_from_a_z_up_scaled_armature_moves_in_the_app_as_its_gltf_skins_it() {
    let character = quadruped();
    let manifest = GltfPackManifest {
        name: Some("test-quadruped".into()),
        height_policy: HeightPolicy::PreserveAuthored { ground_y: true },
        sliders: vec![SliderDef {
            name: "belly".into(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            rule: SliderRule::Direct {
                target: "Belly".into(),
                bias: 0.0,
            },
        }],
        ..GltfPackManifest::default()
    };
    let spec = CharacterSpec::default();
    let (pack, body, mut app, person, directory) = through_the_app(
        "quadruped",
        &character,
        &manifest,
        &spec,
        PersonLevel::Street,
        &[0.0, 10.0 / 30.0, 0.5, 22.0 / 30.0, 29.0 / 30.0],
    );

    // What the pack kept.
    assert!(!pack.has(PackAbility::HeadSeam));
    assert_eq!(pack.bones.len(), 13);
    assert_eq!(pack.bones[11].role, Some(BoneRole::Tail(0)));
    assert!(
        pack.bones
            .iter()
            .all(|b| !matches!(b.role, Some(BoneRole::Pelvis | BoneRole::Head)))
    );
    assert_eq!(pack.materials.len(), 2);
    assert_eq!(pack.images.len(), 1);
    assert_eq!(pack.materials[1].base_color_map, Some(0));
    assert_eq!(
        pack.regions
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Hide", "Horn"]
    );
    let category = |name: &str| {
        pack.morphs
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.category)
    };
    assert_eq!(category("Breathe"), Some(MorphCategory::Expression));
    assert_eq!(category("Belly"), Some(MorphCategory::Identity));
    assert_eq!(category("Flare"), Some(MorphCategory::Expression));
    // The mane rides its own skin's joints: the skull and the withers, not the barrel and
    // the withers as the body's skin would have them.
    let mane = pack
        .aux_submeshes
        .iter()
        .find(|a| a.name == "Mane")
        .expect("the mane");
    let mane_bones: std::collections::BTreeSet<u16> = mane
        .quads
        .iter()
        .flatten()
        .flat_map(|&v| {
            let (j, w) = (
                pack.mesh.joint_indices[v as usize],
                pack.mesh.joint_weights[v as usize],
            );
            (0..4).filter(move |&k| w[k] > 0.0).map(move |k| j[k])
        })
        .collect();
    assert_eq!(mane_bones, [1u16, 2].into_iter().collect());
    // Six influences are cut to the four largest, renormalised.
    let cut = pack
        .mesh
        .joint_weights
        .iter()
        .zip(&pack.mesh.joint_indices)
        .find(|(w, _)| (w[3] - 0.076 / 0.996).abs() < 1e-4)
        .expect("a vertex of six influences");
    assert!((cut.0.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    assert_eq!(cut.1.map(|j| j), [0, 1, 7, 9]);

    // What the cooked body holds: a part a material, the mane, the tail's socket.
    let names: Vec<&str> = body.drawn.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["body_Hide", "body_Horn", "Mane"]);
    // Each in its own material, the horn's with its map.
    let material = |part: usize| &body.drawn.materials[body.drawn.parts[part].material as usize];
    assert_eq!(material(0).base.base_color, [0.3, 0.07, 0.03, 1.0]);
    assert!(material(0).base.base_color_texture.is_none());
    let horn_map = material(1).base.base_color_texture.expect("the horn's map");
    let image = &body.drawn.images[horn_map as usize];
    assert_eq!((image.width, image.height), (4, 4));
    assert!(image.srgb);
    assert!(
        body.sockets
            .iter()
            .any(|s| s.name == "socket_tail_tip" && s.id.is_none())
    );
    assert!(!body.distant.is_empty(), "pieces for further off");
    // Its head is its body's, and the wardrobe's garments are cut for a trunk and limbs.
    let workshop = PeopleWorkshop::new(
        pack.clone(),
        PeopleDetail {
            skin: 64,
            ..PeopleDetail::STREET
        },
    );
    let refused = |result: Result<(), ashlar_people_bake::CookError>| {
        format!("{}", result.expect_err("refused"))
    };
    assert!(
        refused(
            workshop
                .cook_head(&spec, &spec, ashlar_people_bake::HairStyle::Bald, &[])
                .map(|_| ())
        )
        .contains("where its head and neck leave its body")
    );
    assert!(
        refused(
            workshop
                .cook_garments(&spec, &ashlar_people_wardrobe::WardrobeSpec::default())
                .map(|_| ())
        )
        .contains("the measures the wardrobe's garments are cut to")
    );

    // The live shapes are driven by name.
    app.world_mut().entity_mut(person).insert(PersonFace(vec![
        ("Breathe".into(), 0.8),
        ("Flare".into(), 0.5),
    ]));
    app.update();
    let ash = app.world().get::<AshlarPerson>(person).expect("spawned");
    assert_eq!(ash.morph_names, ["Breathe"]);
    let weights = |entity| match app.world().get::<MeshMorphWeights>(entity) {
        Some(MeshMorphWeights::Value { weights }) => weights.clone(),
        _ => Vec::new(),
    };
    assert_eq!(weights(ash.body_entity), [0.8]);
    let (mane_entity, mane_shapes) = ash
        .shaped_parts
        .first()
        .expect("the mane is shaped")
        .clone();
    assert_eq!(mane_shapes, ["Flare"]);
    assert_eq!(weights(mane_entity), [0.5]);

    // The tail's socket rides the tail.
    let mut state: bevy::ecs::system::SystemState<(
        Query<&Children>,
        Query<&ashlar_people_bevy::PersonSocket>,
        Query<&GlobalTransform>,
    )> = bevy::ecs::system::SystemState::new(app.world_mut());
    let (children, sockets, globals) = state.get(app.world()).expect("the queries");
    let tip =
        socket_named(person, "tail_tip", &children, &sockets).expect("the socket by its name");
    let at = globals.get(tip).expect("placed").translation();
    let (low, _) = character.body_span();
    let worlds = character.worlds(Some(29.0 / 30.0));
    let rest = character.worlds(None);
    let tail = 12;
    let source_tip = worlds[tail]
        * rest[tail].inverse()
        * character.armature()
        * Vec4::from((character.sockets[0].2, 1.0));
    let expected = source_tip.truncate() - Vec3::Y * low;
    assert!(
        at.distance(expected) < MILLIMETRE,
        "the tip at {at}, its source at {expected}"
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_stylized_mixamo_biped_cooked_taller_moves_in_the_app_as_its_gltf_skins_it() {
    let character = biped();
    // A socket a hand's breadth in front of the face, away from any vertex: its offset
    // from the vertex it is anchored to grows with the figure.
    let manifest = GltfPackManifest {
        name: Some("test-biped".into()),
        sockets: vec![GltfSocketSpec {
            name: "socket_lantern".into(),
            parent_bone: "mixamorig:Head".into(),
            offset: [0.0, 0.0, 0.3],
            forward: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
        }],
        // Cooked at a person's height and not its own, so every offset has to grow.
        height_policy: HeightPolicy::default(),
        ..GltfPackManifest::default()
    };
    let (low, high) = character.body_span();
    assert!(
        (high - low - 1.1).abs() < 0.05,
        "the figure is {} m",
        high - low
    );
    let spec = CharacterSpec::default();
    assert!((spec.phenotype.height_m - 1.75).abs() < 1e-6);
    let (pack, body, _app, _person, directory) = through_the_app(
        "biped",
        &character,
        &manifest,
        &spec,
        PersonLevel::Mid,
        &[0.0, 0.2, 0.5, 0.8],
    );
    assert!(!pack.has(PackAbility::HeadSeam));
    assert!(pack.has_humanoid_regions());
    // Not all chest: the head's front is the face, the feet are feet.
    let has = |region| pack.mesh.face_regions.contains(&region);
    for region in [
        ashlar_people::BodyRegion::Face,
        ashlar_people::BodyRegion::Feet,
        ashlar_people::BodyRegion::HandL,
        ashlar_people::BodyRegion::ThighR,
    ] {
        assert!(has(region), "{region:?}");
    }
    assert_eq!(
        pack.bones
            .iter()
            .find(|b| b.name == "mixamorig:Hips")
            .and_then(|b| b.role.clone()),
        Some(BoneRole::Pelvis)
    );
    assert!(
        ashlar_people_anim::Rig::from_cooked(&body.bones).is_some(),
        "a humanoid rig"
    );
    let lantern = body
        .sockets
        .iter()
        .find(|socket| socket.name == "socket_lantern")
        .expect("the manifest's socket is cooked");
    let scale = 1.75 / (high - low);
    let local = Vec3::from_array(lantern.translation);
    assert!(
        local.distance(Vec3::new(0.0, 0.0, 0.3 * scale)) < 1e-4,
        "the lantern {local} from the head, where {} is wanted",
        0.3 * scale
    );
    let _ = std::fs::remove_dir_all(directory);
}

/// One primitive of `positions`, `normals`, influences and shape-key deltas, drawn as
/// `indices`, in a character of two joints.
fn tiny(prim: Prim, morphs: usize) -> Character {
    Character {
        armature: (Vec3::ZERO, Quat::IDENTITY, 1.0),
        mesh_node: (Vec3::ZERO, Quat::IDENTITY),
        joints: vec![
            joint("a", None, Vec3::ZERO, Quat::IDENTITY),
            joint("b", Some(0), Vec3::Y, Quat::IDENTITY),
        ],
        meshes: vec![Mesh {
            name: "tiny".into(),
            skin: vec![0, 1],
            prims: vec![prim],
            morph_names: (0..morphs).map(|m| format!("m{m}")).collect(),
        }],
        materials: vec![("only".into(), [1.0; 4], None)],
        clip: vec![Channel {
            joint: 1,
            rotation: true,
            interp: Interp::Linear,
            times: vec![0.0],
            values: vec![vec![0.0, 0.0, 0.0, 1.0]],
        }],
        sockets: Vec::new(),
    }
}

/// A quad of two triangles at `z`, its corners at `x` and `y` of 0 and 1.
fn quad(prim: &mut Prim, z: f32, normal: Vec3, bone: usize) {
    let base = prim.positions.len() as u32;
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        prim.positions.push(Vec3::new(x, y, z));
        prim.normals.push(normal);
        prim.uvs.push(Vec2::new(x, y));
        prim.influences.push(vec![(bone, 1.0)]);
    }
    prim.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[test]
fn vertices_that_differ_only_in_their_uvs_join_and_a_hard_edge_or_a_shape_keeps_them_apart() {
    // Two faces meeting along an edge at a right angle, the edge's vertices twice: with
    // one normal they join, with each face's own they stay apart.
    let folded = |shared_normal: bool| {
        let mut prim = Prim::default();
        let up = Vec3::new(0.0, 0.0, 1.0);
        let side = Vec3::new(1.0, 0.0, 0.0);
        let blend = (up + side).normalize();
        for (corners, normal) in [
            (
                [
                    Vec3::new(0.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.0, 1.0, 0.0),
                ],
                up,
            ),
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, -1.0),
                    Vec3::new(1.0, 1.0, 0.0),
                ],
                side,
            ),
        ] {
            for (k, p) in corners.into_iter().enumerate() {
                prim.positions.push(p);
                prim.normals.push(
                    if shared_normal && (p.x - 1.0).abs() < 1e-6 && p.z.abs() < 1e-6 {
                        blend
                    } else {
                        normal
                    },
                );
                prim.uvs.push(Vec2::new(k as f32, normal.x));
                prim.influences.push(vec![(0, 1.0)]);
            }
        }
        prim.indices = (0..6).collect();
        let pack = compile_gltf_slice(&glb(&tiny(prim, 0)), None, false).expect("packs");
        pack.mesh.positions.len()
    };
    assert_eq!(
        folded(true),
        4,
        "smooth: the edge's two vertices are shared"
    );
    assert_eq!(folded(false), 6, "hard: each face keeps its own");

    // Closed lips: two quads resting on each other, on two bones, or on one bone with a
    // shape key that opens them, never become one.
    let mut lips = Prim::default();
    quad(&mut lips, 0.0, Vec3::Z, 0);
    quad(&mut lips, 0.0, Vec3::Z, 1);
    let pack = compile_gltf_slice(&glb(&tiny(lips, 0)), None, false).expect("packs");
    assert_eq!(
        pack.mesh.positions.len(),
        8,
        "other weights keep them apart"
    );
    let mut lips = Prim::default();
    quad(&mut lips, 0.0, Vec3::Z, 0);
    quad(&mut lips, 0.0, Vec3::Z, 0);
    lips.morphs = vec![
        (0..8)
            .map(|v| if v < 4 { Vec3::ZERO } else { Vec3::Y * 0.01 })
            .collect(),
    ];
    let pack = compile_gltf_slice(&glb(&tiny(lips, 1)), None, false).expect("packs");
    assert_eq!(
        pack.mesh.positions.len(),
        8,
        "a shape that parts them keeps them apart"
    );
    let opened = &pack.morphs[0];
    assert_eq!(opened.deltas.len(), 4);
}

#[test]
fn a_strip_is_made_triangles_and_lines_are_refused() {
    let mut strip = Prim::default();
    for (x, y) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0), (2.0, 0.0)] {
        strip.positions.push(Vec3::new(x, y, 0.0));
        strip.normals.push(Vec3::Z);
        strip.uvs.push(Vec2::new(x, y));
        strip.influences.push(vec![(0, 1.0)]);
    }
    strip.indices = (0..5).collect();
    strip.strip = true;
    let pack = compile_gltf_slice(&glb(&tiny(strip.clone(), 0)), None, false).expect("packs");
    assert_eq!(pack.mesh.quads.len(), 3);
    // Each triangle of the strip faces the same way.
    let first = |q: &[u32; 4]| {
        let [a, b, c] = [q[0], q[1], q[2]].map(|v| pack.mesh.positions[v as usize]);
        (b - a).cross(c - a).z.signum()
    };
    assert!(
        pack.mesh
            .quads
            .iter()
            .all(|q| (first(q) > 0.0) == (first(&pack.mesh.quads[0]) > 0.0))
    );

    // The same primitive as lines: mode 1.
    let bytes = glb_with(&tiny(strip, 0), |doc| {
        doc["meshes"][0]["primitives"][0]["mode"] = json!(1);
    });
    let err = compile_gltf_slice(&bytes, None, false).expect_err("lines are no surface");
    assert!(format!("{err:#}").contains("triangles"), "{err:#}");
}

#[test]
fn a_bone_bound_with_an_uneven_scale_is_refused() {
    let mut prim = Prim::default();
    quad(&mut prim, 0.0, Vec3::Z, 0);
    let mut character = tiny(prim, 0);
    character.armature.2 = 1.0;
    // The armature is stretched along `y` after the inverse bind matrices were written for
    // it unstretched: the bones are bound stretched.
    let bytes = glb_with(&character, |doc| {
        doc["nodes"][0]["scale"] = json!([1.0, 2.0, 1.0]);
    });
    let err = compile_gltf_slice(&bytes, None, false).expect_err("refused");
    assert!(format!("{err:#}").contains("uneven scale"), "{err:#}");
}

#[test]
fn a_mesh_under_a_mirroring_node_faces_the_way_it_is_drawn() {
    // A skinned quad, and beside it a quad with no skin under a node mirrored along `x`,
    // which glTF draws with its winding reversed.
    let mut body = Prim::default();
    quad(&mut body, 0.0, Vec3::Z, 0);
    let mut mirrored = Prim::default();
    quad(&mut mirrored, 2.0, Vec3::Z, 0);
    let mut character = tiny(body, 0);
    character.meshes.push(Mesh {
        name: "mirror".into(),
        skin: vec![0, 1],
        prims: vec![mirrored],
        morph_names: Vec::new(),
    });
    let bytes = glb_with(&character, |doc| {
        for node in doc["nodes"].as_array_mut().expect("nodes") {
            if node["name"] == "mirror" {
                node.as_object_mut().expect("a node").remove("skin");
                node["scale"] = json!([-1.0, 1.0, 1.0]);
            }
        }
    });
    let pack = compile_gltf_slice(&bytes, None, false).expect("packs");
    let part = pack
        .aux_submeshes
        .iter()
        .find(|a| a.name == "mirror")
        .expect("the mirrored part");
    for quad in &part.quads {
        let [a, b, c] = [quad[0], quad[1], quad[2]].map(|v| pack.mesh.positions[v as usize]);
        assert!(a.x <= 0.0 && b.x <= 0.0 && c.x <= 0.0, "it is mirrored");
        assert!(
            (b - a).cross(c - a).z > 0.0,
            "it faces +z as it is drawn, not -z as its indices alone wind"
        );
    }
}

/// Makes every frame of `app` from here on `seconds` long.
fn frame_of(app: &mut App, seconds: f32) {
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f32(seconds),
    ));
}

/// Holds `person` in their walk at `t` and sees that everything the app draws of them is
/// where its source skins it. The sources are some meshes of some characters of one
/// skeleton: the body's, and those of what is worn. The frame is next to no time long, so
/// the pose is the clip's at that time and nothing of the frames before.
fn held_to(
    app: &mut App,
    person: Entity,
    t: f32,
    sources: &[(&Character, &[usize])],
    placed: &dyn Fn(Vec3) -> Vec3,
) {
    frame_of(app, 1e-6);
    {
        let mut entity = app.world_mut().entity_mut(person);
        // No visibility is worked out in this app: the person is shown by hand.
        entity.insert((
            Visibility::Inherited,
            InheritedVisibility::VISIBLE,
            PersonLevel::Street,
        ));
        let mut animation = entity.get_mut::<PersonAnimation>().expect("animated");
        animation.playing = false;
        animation.clip = Some("walk".into());
        animation.time = t;
    }
    app.update();
    // Each source vertex: where it rests, where it is skinned at `t`, and its bones.
    let mut rest = Vec::new();
    let mut now = Vec::new();
    let mut influences: Vec<&[(usize, f32)]> = Vec::new();
    for (character, meshes) in sources {
        let (at_rest, skinned) = (character.at_rest(), character.skinned(t));
        let mut first = 0;
        for (m, mesh) in character.meshes.iter().enumerate() {
            for prim in &mesh.prims {
                if meshes.contains(&m) {
                    let of = first..first + prim.positions.len();
                    rest.extend(at_rest[of.clone()].iter().map(|p| placed(*p)));
                    now.extend(skinned[of].iter().map(|p| placed(*p)));
                    influences.extend(prim.influences.iter().map(Vec::as_slice));
                }
                first += prim.positions.len();
            }
        }
    }
    let mut worst = (0.0f32, Vec3::ZERO);
    for (at_rest, drawn, weights) in &skinned_in_app(app.world_mut(), person) {
        // The source vertex a drawn one was made from rests where it rests, and of
        // those that do (where two tubes meet) the one its bones' weights are.
        let nearest = (0..rest.len())
            .filter(|&i| rest[i].distance(*at_rest) < 1e-4)
            .min_by(|&a, &b| {
                weights_apart(influences[a], weights)
                    .total_cmp(&weights_apart(influences[b], weights))
            })
            .unwrap_or_else(|| panic!("no source vertex rests at {at_rest}"));
        if drawn.distance(now[nearest]) > worst.0 {
            worst = (drawn.distance(now[nearest]), *at_rest);
        }
    }
    assert!(
        worst.0 < MILLIMETRE,
        "at {t} s the vertex that rests at {} is {:.3} mm from where the source skins it",
        worst.1,
        worst.0 * 1000.0
    );
}

/// The biped with a hat and boots of its own, each a mesh beside its body's: the hat in
/// felt, with a shape that lifts it, and the boots in leather with soles of rubber.
fn dressed_biped() -> Character {
    let mut character = biped();
    let armature = character.armature();
    let to_arm = armature.inverse();
    let turn = character.armature.1;
    // Tubes in the scene's metres, each round a bone and placed off where it rests.
    let tubes = |character: &Character,
                 material: usize,
                 shapes: usize,
                 tubes: &[(&str, Vec3, Vec3, f32)]| {
        let mut prim = Prim {
            material,
            morphs: vec![Vec::new(); shapes],
            ..Prim::default()
        };
        for &(bone, from, to, radius) in tubes {
            let bone = character
                .joints
                .iter()
                .position(|joint| joint.name == format!("mixamorig:{bone}"))
                .expect("a bone of the biped");
            let at = armature.transform_point3(character.joints[bone].at);
            let first = prim.positions.len();
            tube(
                &mut prim,
                (at + from, at + to),
                radius,
                bone,
                None,
                None,
                shapes,
            );
            for v in first..prim.positions.len() {
                prim.positions[v] = to_arm.transform_point3(prim.positions[v]);
                prim.normals[v] = (turn.inverse() * prim.normals[v]).normalize();
            }
        }
        prim
    };
    let up = |metres: f32| Vec3::new(0.0, metres, 0.0);
    // Clear of the top of the head, so no vertex of the hat rests where one of the body does.
    let mut hat = tubes(&character, 1, 1, &[("Head", up(0.16), up(0.23), 0.1)]);
    // Its shape lifts all of it a centimetre.
    let lift = to_arm.transform_vector3(up(0.01));
    hat.morphs[0].iter_mut().for_each(|delta| *delta = lift);
    let shafts = tubes(
        &character,
        2,
        0,
        &[
            ("LeftLeg", up(-0.2), up(-0.05), 0.055),
            ("RightLeg", up(-0.2), up(-0.05), 0.055),
        ],
    );
    let under = |z: f32| Vec3::new(0.0, -0.045, z);
    let soles = tubes(
        &character,
        3,
        0,
        &[
            ("LeftFoot", under(-0.02), under(0.1), 0.02),
            ("RightFoot", under(-0.02), under(0.1), 0.02),
        ],
    );
    let skin: Vec<usize> = (0..character.joints.len()).collect();
    character.meshes.push(Mesh {
        name: "Hat".into(),
        skin: skin.clone(),
        prims: vec![hat],
        morph_names: vec!["Tip".into()],
    });
    character.meshes.push(Mesh {
        name: "Boots".into(),
        skin,
        prims: vec![shafts, soles],
        morph_names: Vec::new(),
    });
    character.materials.extend([
        ("Felt".into(), [0.2, 0.3, 0.2, 1.0], None),
        ("Leather".into(), [0.3, 0.2, 0.1, 1.0], None),
        (
            "Rubber".into(),
            [1.0, 1.0, 1.0, 1.0],
            Some(png(4, [12, 12, 12, 255])),
        ),
    ]);
    character
}

/// The manifest that makes the hat and the boots of [`dressed_biped`] parts: the hat named
/// by its material, the boots by their mesh, and the hat hung loose from the head.
fn dressed_manifest() -> GltfPackManifest {
    GltfPackManifest {
        name: Some("test-dressed".into()),
        parts: vec![
            GltfPartSpec {
                name: "hat".into(),
                slot: "head".into(),
                layer: 1,
                materials: vec!["Felt".into()],
                ..GltfPartSpec::default()
            },
            GltfPartSpec {
                name: "boots".into(),
                slot: "feet".into(),
                meshes: vec!["Boots".into()],
                covers: vec!["feet".into()],
                ..GltfPartSpec::default()
            },
        ],
        // All of the hat hangs loose: it is held ten metres above the head.
        sways: vec![PackSway {
            name: "brim".into(),
            materials: vec!["Felt".into()],
            bone: "mixamorig:Head".into(),
            loose: Looseness::Hanging {
                top: 10.0,
                drop: 0.5,
            },
            rate: 2.0,
            damping: 0.4,
            reach: 0.05,
        }],
        ..GltfPackManifest::default()
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one character through the pack, the cook and a change of clothes in the app"
)]
fn a_character_puts_on_and_takes_off_the_parts_its_pack_declares() {
    let character = dressed_biped();
    let bytes = glb(&character);
    let pack = compile_gltf_slice(&bytes, Some(&dressed_manifest()), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");

    // A part is the submeshes its mesh or its material names, and a pack keeps it.
    let part = |name: &str| pack.part(name).expect("the part is declared");
    assert_eq!(pack.parts.len(), 2);
    assert_eq!(part("hat").meshes, ["Hat"]);
    assert_eq!((part("hat").slot.as_str(), part("hat").layer), ("head", 1));
    assert_eq!(part("boots").meshes, ["Boots", "Boots_1"]);
    assert!(part("boots").covers.contains(BodyRegion::Feet));
    assert_eq!(
        pack.part_of("Boots_1").map(|p| p.name.as_str()),
        Some("boots")
    );
    // With nothing asked for a character wears the first part of each slot, what lies
    // on the skin first; a part that is not the pack's and two in one slot are refused.
    let worn = |asked: &[&str]| {
        pack.worn(asked).map(|parts| {
            parts
                .into_iter()
                .map(|part| part.name.as_str())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(worn(&[]).expect("the first of each slot"), ["boots", "hat"]);
    assert_eq!(worn(&["hat"]).expect("the hat alone"), ["hat"]);
    let no_cape = worn(&["cape"]).expect_err("no cape").to_string();
    assert!(
        no_cape.contains("cape") && no_cape.contains("hat, boots"),
        "{no_cape}"
    );

    let clips = from_gltf(&bytes, 30.0).expect("the clip reads");
    let walk = [ImportedClip {
        clip: clips[0].clone(),
        looped: true,
    }];
    let detail = PeopleDetail {
        skin: 64,
        ..PeopleDetail::STREET
    };
    let workshop = PeopleWorkshop::new(pack.clone(), detail);
    let spec = CharacterSpec::default();
    let body = workshop
        .cook_body_wearing(&spec, &[], &[], &walk)
        .expect("the body cooks");
    let garments = workshop
        .cook_parts(&spec, &["hat", "boots"])
        .expect("the parts cook");
    let [hat, boots] = garments.as_slice() else {
        panic!("a garment a part, not {}", garments.len());
    };

    // The body is the body alone, each part is its own meshes whole, and each fits it.
    let (low, _) = character.body_span();
    let placed = |p: Vec3| p - Vec3::Y * low;
    surfaces_hold(&character, &[0], &body.drawn, &placed);
    surfaces_hold(&character, &[1], &hat.drawn, &placed);
    surfaces_hold(&character, &[2], &boots.drawn, &placed);
    // The wardrobe can dress this body, so its skin is cut wherever a garment may cover
    // it: each cut is a piece of its own, shown until something worn covers it. The
    // boots cover the feet.
    let pieces: Vec<&str> = body
        .drawn
        .parts
        .iter()
        .map(|part| part.name.as_str())
        .collect();
    assert_eq!(
        pieces,
        [
            "body_Toon",
            "body_Toon_waist",
            "body_Toon_hips",
            "body_Toon_shins",
            "body_Toon_feet",
            "body_Toon_shoulders",
            "body_Toon_arms",
        ]
    );
    assert_eq!(body.drawn.parts[0].shown, Shown::Always);
    assert_eq!(
        body.drawn.parts[4].shown,
        Shown::Uncovered(BodyRegion::Feet.bit())
    );
    assert_eq!(body.drawn.parts[0].role, PartRole::Body);
    // Far off each cut is a piece too, shown as it is near, and the rest another.
    let far = PeopleWorkshop::new(pack.clone(), PeopleDetail::STREET)
        .cook_body_wearing(&spec, &[], &[], &walk)
        .expect("the body cooks for the street");
    let far_shown: Vec<Shown> = far.distant.iter().map(|piece| piece.shown).collect();
    let near_shown: Vec<Shown> = body.drawn.parts.iter().map(|part| part.shown).collect();
    assert_eq!(far_shown, near_shown);
    for piece in &far.distant {
        assert!(piece.levels.iter().all(|level| !level.indices.is_empty()));
    }
    assert_eq!((hat.drawn.parts.len(), boots.drawn.parts.len()), (1, 2));
    assert_eq!((hat.slot.as_str(), hat.layer_order), ("head", 1));
    assert_eq!((boots.slot.as_str(), boots.layer_order), ("feet", 0));
    assert!(boots.covers.contains(BodyRegion::Feet) && hat.covers.is_empty());
    assert_eq!((hat.fits, boots.fits), (body.fit(), body.fit()));
    // What is worn does not change what fits: a body cooked wearing its hat is the same
    // body to a garment.
    let hatted = workshop
        .cook_body_wearing(&spec, &["hat"], &[], &walk)
        .expect("the body cooks");
    assert_eq!(hatted.fit(), body.fit());
    assert_eq!(
        hatted.drawn.parts.len(),
        7,
        "a part worn is not in the body"
    );

    // What swings goes with the part it is of: the hat holds its sway and the shapes of
    // it, after its own shape, and the body and the boots hold none.
    assert!(body.drawn.sways.is_empty() && boots.drawn.sways.is_empty());
    assert_eq!(hat.drawn.sways.len(), 1);
    assert_eq!(hat.drawn.sways[0].name, "brim");
    let hat_shapes: Vec<&str> = hat.drawn.meshes[hat.drawn.parts[0].mesh as usize]
        .morphs
        .iter()
        .map(|morph| morph.name.as_str())
        .collect();
    assert_eq!(hat_shapes[0], "Tip");
    assert_eq!(
        hat_shapes
            .iter()
            .filter(|name| sway_of_shape(name).is_some())
            .count(),
        4
    );

    // A part the pack does not have is refused, by the names of those it has.
    let refused = |err: ashlar_people_bake::CookError| err.to_string();
    let unknown = refused(workshop.cook_parts(&spec, &["cape"]).expect_err("no cape"));
    assert!(
        unknown.contains("cape") && unknown.contains("hat") && unknown.contains("boots"),
        "{unknown}"
    );
    let unknown = refused(
        workshop
            .cook_body_wearing(&spec, &["cape"], &[], &[])
            .expect_err("no cape"),
    );
    assert!(unknown.contains("cape"), "{unknown}");

    // In the app, from files, as a game holds them.
    let directory = scratch("dressed");
    let write = |name: &str, bytes: Vec<u8>| {
        std::fs::write(directory.join(name), bytes).expect("writes");
    };
    write("character.body", body.to_bytes().expect("the body encodes"));
    for (name, garment) in [("hat", hat), ("boots", boots)] {
        let file = garment.to_bytes().expect("the garment encodes");
        // The file holds its shapes at the file's own precision, and all else as cooked.
        let read = CookedGarment::from_bytes(&file).expect("the garment decodes");
        assert_eq!(
            (read.slot.as_str(), read.layer_order, read.fits, read.covers),
            (
                garment.slot.as_str(),
                garment.layer_order,
                garment.fits,
                garment.covers
            )
        );
        assert_eq!(read.drawn.sways, garment.drawn.sways);
        assert_eq!(read.drawn.parts, garment.drawn.parts);
        surfaces_hold(
            &character,
            &[if name == "hat" { 1 } else { 2 }],
            &read.drawn,
            &placed,
        );
        write(&format!("character.{name}.garment"), file);
    }
    let mut app = app(&directory);
    let server = app.world().resource::<AssetServer>().clone();
    let worn =
        |name: &str| -> Handle<GarmentAsset> { server.load(format!("character.{name}.garment")) };
    let (hat_file, boots_file) = (worn("hat"), worn("boots"));
    let person = app
        .world_mut()
        .spawn((
            PersonBody(server.load("character.body")),
            Outfit(vec![hat_file.clone(), boots_file.clone()]),
            Transform::default(),
            Visibility::default(),
        ))
        .id();
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_some()
    });
    app.world_mut()
        .entity_mut(person)
        .insert(Visibility::Hidden);
    app.update();

    // Where each of the source's meshes rests and is skinned, and whether the app draws
    // any of one.
    let at_rest = |mesh: usize| -> Vec<Vec3> {
        let armature = character.armature();
        character.meshes[mesh]
            .prims
            .iter()
            .flat_map(|prim| &prim.positions)
            .map(|p| placed(armature.transform_point3(*p)))
            .collect()
    };
    let (hat_rest, boots_rest) = (at_rest(1), at_rest(2));
    let draws = |world: &mut World, rest: &[Vec3]| {
        skinned_in_app(world, person)
            .iter()
            .any(|(at, _, _)| rest.iter().any(|p| p.distance(*at) < 1e-4))
    };
    // Everything drawn is where the source skins it, the body and what is worn alike.
    let holds =
        |app: &mut App, t: f32| held_to(app, person, t, &[(&character, &[0, 1, 2])], &placed);
    holds(&mut app, 0.2);
    assert!(draws(app.world_mut(), &hat_rest) && draws(app.world_mut(), &boots_rest));
    // The skin of the feet, but for the ring it shares with the shins: hidden in boots.
    let skin_of = |name: &str| -> Vec<Vec3> {
        let part = body
            .drawn
            .parts
            .iter()
            .find(|part| part.name == name)
            .expect("the piece");
        body.drawn.meshes[part.mesh as usize]
            .positions
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect()
    };
    let rest_of_skin: Vec<Vec3> = body
        .drawn
        .parts
        .iter()
        .filter(|part| part.name != "body_Toon_feet")
        .flat_map(|part| skin_of(&part.name))
        .collect();
    let feet_rest: Vec<Vec3> = skin_of("body_Toon_feet")
        .into_iter()
        .filter(|p| {
            rest_of_skin
                .iter()
                .chain(&boots_rest)
                .all(|other| other.distance(*p) > 1e-3)
        })
        .collect();
    assert!(feet_rest.len() > 8, "the feet have skin of their own");
    assert!(
        !draws(app.world_mut(), &feet_rest),
        "the feet are hidden in the boots"
    );

    // The hat's own shape is driven by name with the face's, and its sway swings it when
    // the head moves.
    let weights = |app: &App, entity| match app.world().get::<MeshMorphWeights>(entity) {
        Some(MeshMorphWeights::Value { weights }) => weights.clone(),
        _ => Vec::new(),
    };
    let shaped = |app: &App| {
        app.world()
            .get::<AshlarPerson>(person)
            .expect("spawned")
            .shaped_parts
            .clone()
    };
    let [(hat_entity, names)] = shaped(&app).try_into().expect("one shaped part, the hat");
    assert_eq!(names, hat_shapes);
    assert!(app.world().get::<Sways>(person).is_some(), "the hat swings");
    app.world_mut()
        .entity_mut(person)
        .insert(PersonFace(vec![("Tip".into(), 0.6)]));
    app.update();
    assert!((weights(&app, hat_entity)[0] - 0.6).abs() < 1e-6);
    // Carried a metre a second at sixty frames a second, then stopped dead: the hat goes
    // on, and comes to rest again.
    frame_of(&mut app, 1.0 / 60.0);
    let mut at = 0.0;
    let mut swung = Vec::new();
    for frame in 0..240 {
        if frame < 30 {
            at += 1.0 / 60.0;
        }
        app.world_mut()
            .entity_mut(person)
            .insert(Transform::from_xyz(at, 0.0, 0.0));
        app.update();
        swung.push(
            weights(&app, hat_entity)[1..]
                .iter()
                .fold(0.0f32, |most, weight| most.max(weight.abs())),
        );
    }
    let most = swung.iter().copied().fold(0.0, f32::max);
    assert!(
        most > 0.01 && most <= 0.05,
        "the hat was left {most} m from where it rests, and reaches 0.05 m"
    );
    let last = swung[swung.len() - 1];
    assert!(last < 1e-3, "the hat is still {last} m from where it rests");
    // Put back where they stood and hidden once, so no foot is held where they walked.
    app.world_mut()
        .entity_mut(person)
        .insert((Transform::default(), Visibility::Hidden));
    app.update();

    // The boots come off and the hat stays, swinging.
    let wear = |app: &mut App, outfit: Vec<Handle<GarmentAsset>>| {
        frame_of(app, 1e-6);
        app.world_mut().entity_mut(person).insert(Outfit(outfit));
        for _ in 0..3 {
            app.update();
        }
    };
    wear(&mut app, vec![hat_file.clone()]);
    assert!(draws(app.world_mut(), &hat_rest) && !draws(app.world_mut(), &boots_rest));
    assert!(
        draws(app.world_mut(), &feet_rest),
        "the feet are bare with the boots off"
    );
    assert_eq!(shaped(&app).len(), 1);
    assert!(app.world().get::<Sways>(person).is_some());
    holds(&mut app, 0.5);

    // With the hat off nothing of the person has a shape or swings.
    wear(&mut app, Vec::new());
    assert!(!draws(app.world_mut(), &hat_rest) && !draws(app.world_mut(), &boots_rest));
    assert_eq!(shaped(&app), Vec::new());
    assert!(app.world().get::<Sways>(person).is_none());
    holds(&mut app, 0.8);

    // And both go on again, in another order.
    wear(&mut app, vec![boots_file, hat_file]);
    assert!(draws(app.world_mut(), &hat_rest) && draws(app.world_mut(), &boots_rest));
    assert!(!draws(app.world_mut(), &feet_rest));
    assert_eq!(shaped(&app).len(), 1);
    assert!(app.world().get::<Sways>(person).is_some());
    holds(&mut app, 0.2);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_part_is_made_of_what_the_character_has_beside_its_body() {
    let bytes = glb(&dressed_biped());
    let refused = |edit: &dyn Fn(&mut GltfPackManifest)| {
        let mut manifest = dressed_manifest();
        edit(&mut manifest);
        format!(
            "{:#}",
            compile_gltf_slice(&bytes, Some(&manifest), false).expect_err("refused")
        )
    };
    // The body's own material is the body.
    let own = refused(&|m| m.parts[0].materials = vec!["Toon".into()]);
    assert!(own.contains("hat") && own.contains("Toon"), "{own}");
    let mesh = refused(&|m| m.parts[1].meshes = vec!["Cape".into()]);
    assert!(mesh.contains("boots") && mesh.contains("Cape"), "{mesh}");
    let material = refused(&|m| m.parts[0].materials = vec!["Silk".into()]);
    assert!(material.contains("Silk"), "{material}");
    let region = refused(&|m| m.parts[1].covers = vec!["tail".into()]);
    assert!(region.contains("tail"), "{region}");
    // One mesh is of one part, and a part has a name of its own that can name a file.
    let twice = refused(&|m| m.parts[0].meshes = vec!["Boots".into()]);
    assert!(twice.contains("Boots"), "{twice}");
    let same = refused(&|m| m.parts[1].name = "hat".into());
    assert!(same.contains("hat"), "{same}");
    let name = refused(&|m| m.parts[0].name = "Top Hat".into());
    assert!(name.contains("Top Hat"), "{name}");
}

/// The biped in a cap: another file of the same character, whose `Hat` is flat and wide
/// and drawn in a felt of its own, with the picture the first file's soles have.
fn capped_biped() -> Character {
    let mut character = biped();
    let armature = character.armature();
    let to_arm = armature.inverse();
    let turn = character.armature.1;
    let head = character
        .joints
        .iter()
        .position(|joint| joint.name == "mixamorig:Head")
        .expect("a head");
    let at = armature.transform_point3(character.joints[head].at);
    let mut cap = Prim {
        material: 1,
        ..Prim::default()
    };
    tube(
        &mut cap,
        (
            at + Vec3::new(0.0, 0.16, 0.0),
            at + Vec3::new(0.0, 0.19, 0.0),
        ),
        0.13,
        head,
        None,
        None,
        0,
    );
    for v in 0..cap.positions.len() {
        cap.positions[v] = to_arm.transform_point3(cap.positions[v]);
        cap.normals[v] = (turn.inverse() * cap.normals[v]).normalize();
    }
    character.meshes.push(Mesh {
        name: "Hat".into(),
        skin: (0..character.joints.len()).collect(),
        prims: vec![cap],
        morph_names: Vec::new(),
    });
    character.materials.push((
        "Felt".into(),
        [0.5, 0.1, 0.1, 1.0],
        Some(png(4, [12, 12, 12, 255])),
    ));
    character
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "two files of one character through the pack, the cook and the app"
)]
fn a_part_is_read_from_another_file_of_the_same_skeleton() {
    let character = dressed_biped();
    let capped = capped_biped();
    let (bytes, cap_bytes) = (glb(&character), glb(&capped));
    let mut manifest = dressed_manifest();
    manifest.parts.push(GltfPartSpec {
        name: "cap".into(),
        slot: "head".into(),
        layer: 1,
        from: Some("cap.glb".into()),
        meshes: vec!["Hat".into()],
        ..GltfPartSpec::default()
    });
    let others: [(&str, &[u8]); 1] = [("cap.glb", &cap_bytes)];
    let pack = compile_gltf_slices(&bytes, &others, Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");

    // The cap is a part beside the hat, called after itself, and the hat is the first
    // file's own. They share a slot, so one is worn.
    let part = |name: &str| pack.part(name).expect("the part is declared");
    assert_eq!(part("hat").meshes, ["Hat"]);
    assert_eq!(part("cap").meshes, ["cap/Hat"]);
    let worn: Vec<&str> = pack
        .worn::<&str>(&[])
        .expect("the first of each slot")
        .into_iter()
        .map(|part| part.name.as_str())
        .collect();
    assert_eq!(worn, ["boots", "hat"]);
    let both = pack
        .worn(&["hat", "cap"])
        .expect_err("two on one head")
        .to_string();
    assert!(both.contains("hat") && both.contains("cap"), "{both}");
    // Each file's felt is a material of its own under the one name, and the picture both
    // files hold is held once.
    let felts: Vec<[f32; 4]> = pack
        .materials
        .iter()
        .filter(|material| material.name == "Felt")
        .map(|material| material.base_color)
        .collect();
    assert_eq!(felts.len(), 2, "a felt a file");
    let apart: f32 = (0..3).map(|c| (felts[0][c] - felts[1][c]).abs()).sum();
    assert!(apart > 0.1, "each in its own colour");
    assert_eq!(pack.images.len(), 1, "one picture, held once");

    let clips = from_gltf(&bytes, 30.0).expect("the clip reads");
    let walk = [ImportedClip {
        clip: clips[0].clone(),
        looped: true,
    }];
    let detail = PeopleDetail {
        skin: 64,
        ..PeopleDetail::STREET
    };
    let workshop = PeopleWorkshop::new(pack.clone(), detail);
    let spec = CharacterSpec::default();
    let body = workshop
        .cook_body_wearing(&spec, &["cap"], &[], &walk)
        .expect("the body cooks");
    let garments = workshop
        .cook_parts(&spec, &["cap", "hat"])
        .expect("the parts cook");
    let [cap, hat] = garments.as_slice() else {
        panic!("a garment a part, not {}", garments.len());
    };
    assert_eq!((cap.fits, hat.fits), (body.fit(), body.fit()));
    assert_eq!(cap.drawn.parts.len(), 1);
    assert_eq!(cap.drawn.parts[0].name, "cap/Hat");
    // The cap is the second file's mesh whole, where that file rests it, and it swings
    // as the manifest says felt does.
    let (low, _) = character.body_span();
    let placed = |p: Vec3| p - Vec3::Y * low;
    let cooked = &cap.drawn.meshes[cap.drawn.parts[0].mesh as usize];
    let source = &capped.meshes[1].prims[0];
    assert_eq!(cooked.indices.len(), source.indices.len());
    let armature = capped.armature();
    let rests: Vec<Vec3> = source
        .positions
        .iter()
        .map(|p| placed(armature.transform_point3(*p)))
        .collect();
    for position in &cooked.positions {
        let position = Vec3::from_array(*position);
        assert!(
            rests.iter().any(|rest| rest.distance(position) < 1e-4),
            "no vertex of the cap rests at {position}"
        );
    }
    assert_eq!(cap.drawn.sways.len(), 1);
    assert_eq!(hat.drawn.sways.len(), 1);

    // In the app the cap moves with the head it is on, and the hat goes on in its place.
    let directory = scratch("capped");
    let write = |name: &str, bytes: Vec<u8>| {
        std::fs::write(directory.join(name), bytes).expect("writes");
    };
    write("character.body", body.to_bytes().expect("the body encodes"));
    write("character.cap.garment", cap.to_bytes().expect("encodes"));
    write("character.hat.garment", hat.to_bytes().expect("encodes"));
    let mut app = app(&directory);
    let server = app.world().resource::<AssetServer>().clone();
    let cap_file: Handle<GarmentAsset> = server.load("character.cap.garment");
    let hat_file: Handle<GarmentAsset> = server.load("character.hat.garment");
    let person = app
        .world_mut()
        .spawn((
            PersonBody(server.load("character.body")),
            Outfit(vec![cap_file]),
            Transform::default(),
            Visibility::default(),
        ))
        .id();
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_some()
    });
    app.world_mut()
        .entity_mut(person)
        .insert(Visibility::Hidden);
    app.update();
    for t in [0.2, 0.5] {
        held_to(
            &mut app,
            person,
            t,
            &[(&character, &[0]), (&capped, &[1])],
            &placed,
        );
    }
    app.world_mut()
        .entity_mut(person)
        .insert(Outfit(vec![hat_file]));
    for _ in 0..3 {
        app.update();
    }
    held_to(&mut app, person, 0.8, &[(&character, &[0, 1])], &placed);
    let _ = std::fs::remove_dir_all(directory);

    // A file that was not given, a mesh it does not have, a material named there and a
    // bone the character does not have are refused, each by its name.
    let refused = |others: &[(&str, &[u8])], edit: &dyn Fn(&mut GltfPartSpec)| {
        let mut manifest = manifest.clone();
        edit(manifest.parts.last_mut().expect("the cap"));
        format!(
            "{:#}",
            compile_gltf_slices(&bytes, others, Some(&manifest), false).expect_err("refused")
        )
    };
    let missing = refused(&[], &|_| {});
    assert!(missing.contains("cap.glb"), "{missing}");
    let mesh = refused(&others, &|part| part.meshes = vec!["Hood".into()]);
    assert!(mesh.contains("Hood"), "{mesh}");
    let material = refused(&others, &|part| part.materials = vec!["Felt".into()]);
    assert!(material.contains("meshes"), "{material}");
    let stranger = glb_with(&capped, |doc| {
        let head = doc["nodes"]
            .as_array_mut()
            .expect("nodes")
            .iter_mut()
            .find(|node| node["name"] == "mixamorig:Head")
            .expect("a head");
        head["name"] = json!("Skull");
    });
    let bone = refused(&[("cap.glb", &stranger)], &|_| {});
    assert!(bone.contains("Skull"), "{bone}");
}

/// For each part of the body of `spec` and of its parts `worn`, cooked: its name, the
/// colour it is drawn in, which is its material's colour times its map where the map is
/// one colour all over, and how much of the character it covers.
fn drawn_colours(
    workshop: &PeopleWorkshop,
    spec: &CharacterSpec,
    worn: &[&str],
) -> Vec<(String, Vec3, f32)> {
    let body = workshop
        .cook_body_wearing(spec, &[], &[], &[])
        .expect("the body cooks");
    let garments = workshop.cook_parts(spec, worn).expect("the parts cook");
    std::iter::once(&body.drawn)
        .chain(garments.iter().map(|garment| &garment.drawn))
        .flat_map(|drawn| {
            drawn.parts.iter().map(|part| {
                let mesh = &drawn.meshes[part.mesh as usize];
                let area: f32 = mesh
                    .indices
                    .chunks(3)
                    .map(|t| {
                        let [a, b, c] = [t[0], t[1], t[2]]
                            .map(|i| Vec3::from_array(mesh.positions[i as usize]));
                        (b - a).cross(c - a).length() * 0.5
                    })
                    .sum();
                let material = &drawn.materials[part.material as usize].base;
                let [red, green, blue, _] = material.base_color;
                let map = material.base_color_texture.map_or(Vec3::ONE, |at| {
                    let image = &drawn.images[at as usize];
                    assert!(image.srgb, "a colour map");
                    Vec3::from_array(std::array::from_fn(|channel| {
                        let written = f32::from(image.data[channel]) / 255.0;
                        if written <= 0.04045 {
                            written / 12.92
                        } else {
                            ((written + 0.055) / 1.055).powf(2.4)
                        }
                    }))
                });
                (part.name.clone(), Vec3::new(red, green, blue) * map, area)
            })
        })
        .collect()
}

#[test]
fn a_character_is_dyed_by_the_names_its_pack_gives_its_colours() {
    let character = dressed_biped();
    let bytes = glb(&character);
    let mut manifest = dressed_manifest();
    manifest.dyes.insert(
        "cloth".into(),
        vec!["Felt".into(), "Leather".into(), "Rubber".into()],
    );
    let pack = compile_gltf_slice(&bytes, Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");
    assert_eq!(pack.dyes.len(), 1, "a pack keeps its dyes");

    let workshop = PeopleWorkshop::new(pack.clone(), PeopleDetail::STREET);
    let cooked = |spec: &CharacterSpec| drawn_colours(&workshop, spec, &["hat", "boots"]);
    let of = |parts: &[(String, Vec3, f32)], name: &str| {
        let (_, colour, area) = parts
            .iter()
            .find(|(part, ..)| part == name)
            .unwrap_or_else(|| panic!("no part `{name}`"));
        (*colour, *area)
    };
    let light = |colour: Vec3| Recolor::luminance(colour.to_array());
    let plain = cooked(&CharacterSpec::default());
    let texel = ((12.0f32 / 255.0 + 0.055) / 1.055).powf(2.4);
    let (was_leather, was_rubber) = (of(&plain, "Boots").0, of(&plain, "Boots_1").0);
    assert!(
        (was_rubber.x / texel - 1.0).abs() < 1e-3,
        "the soles' map is read"
    );

    // A dye makes what is worn together the colour asked for: the hat by itself, and the
    // boots' leather and their soles together, each in the tint asked for and as much
    // lighter than the other as it was made. The soles have a map, which is dyed with
    // them.
    let green = Vec3::new(0.05, 0.3, 0.1);
    let mut spec = CharacterSpec::default();
    spec.dyes.insert("cloth".into(), green.to_array());
    let dyed = cooked(&spec);
    let (felt, _) = of(&dyed, "Hat");
    assert!(felt.distance(green) < 1e-3, "the felt is {felt}");
    let ((leather, leather_area), (rubber, rubber_area)) =
        (of(&dyed, "Boots"), of(&dyed, "Boots_1"));
    let mean = (leather * leather_area + rubber * rubber_area) / (leather_area + rubber_area);
    assert!(
        mean.distance(green) < 2e-3,
        "the boots are {mean} on average"
    );
    let kept = (light(leather) / light(rubber)) / (light(was_leather) / light(was_rubber));
    assert!(
        (kept - 1.0).abs() < 0.02,
        "the leather is {kept} as light against the soles"
    );
    for (name, colour) in [("leather", leather), ("soles", rubber)] {
        let tint = colour / light(colour) - green / light(green);
        assert!(tint.length() < 0.02, "the {name} are {tint} off the green");
    }
    // What the dye does not name is as it was.
    assert_eq!(of(&dyed, "body_Toon"), of(&plain, "body_Toon"));

    // A material is dyed by its own name in place of the dye it is in, and the rest of
    // the dye stays as the dye made it.
    let tan = Vec3::new(0.4, 0.25, 0.1);
    spec.dyes.insert("Leather".into(), tan.to_array());
    let dyed = cooked(&spec);
    assert!(of(&dyed, "Boots").0.distance(tan) < 1e-3);
    assert!(of(&dyed, "Boots_1").0.distance(rubber) < 1e-6);
    assert!(of(&dyed, "Hat").0.distance(felt) < 1e-6);

    // A material asked for the colour it was made in is left as it was made.
    let mut same = CharacterSpec::default();
    same.dyes.insert("Rubber".into(), was_rubber.to_array());
    same.dyes.insert("Leather".into(), was_leather.to_array());
    let dyed = cooked(&same);
    assert!(of(&dyed, "Boots_1").0.distance(was_rubber) < 1e-4);
    assert!(of(&dyed, "Boots").0.distance(was_leather) < 1e-5);

    // A name that is no dye and no material is refused, with those the pack has.
    spec.dyes.insert("silk".into(), [1.0, 0.0, 0.0]);
    let refused = workshop
        .cook_parts(&spec, &["hat"])
        .expect_err("no silk")
        .to_string();
    assert!(
        refused.contains("silk") && refused.contains("cloth") && refused.contains("Felt"),
        "{refused}"
    );
    let refused = workshop
        .cook_body_wearing(&spec, &[], &[], &[])
        .expect_err("no silk")
        .to_string();
    assert!(refused.contains("silk"), "{refused}");
    // A dye of a material the pack does not have is refused when the pack is made.
    manifest.dyes.insert("silk".into(), vec!["Silk".into()]);
    let unknown = format!(
        "{:#}",
        compile_gltf_slice(&bytes, Some(&manifest), false).expect_err("no silk")
    );
    assert!(unknown.contains("Silk"), "{unknown}");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one body, held against itself with one slider moved at a time"
)]
fn a_character_with_a_trunk_and_limbs_is_reshaped_about_its_bones() {
    let character = biped();
    let bytes = glb(&character);
    let manifest = GltfPackManifest {
        name: Some("test-built".into()),
        ..GltfPackManifest::default()
    };
    let pack = compile_gltf_slice(&bytes, Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");
    // The skeleton's roles give it the sliders of a build, which a pack keeps.
    let named: Vec<&str> = pack
        .sliders
        .iter()
        .map(|slider| slider.name.as_str())
        .collect();
    for wanted in [
        "build.size",
        "build.legs",
        "build.arms",
        "build.torso",
        "build.neck",
        "build.shoulders",
        "build.hips",
        "build.chest",
        "build.waist",
        "build.head",
        "build.head_length",
        "build.head_width",
        "build.hands",
        "build.feet",
        "build.weight",
        "build.muscle",
    ] {
        assert!(named.contains(&wanted), "{wanted} of {named:?}");
    }

    let made = |sliders: &[(&str, f32)]| {
        let mut spec = CharacterSpec::default();
        for (name, value) in sliders {
            spec.sliders.insert((*name).to_owned(), *value);
        }
        generate_character(&pack, &spec, BodyRegionMask::NONE).expect("the character is made")
    };
    let at = |made: &GeneratedCharacter, bone: &str| {
        let bone = format!("mixamorig:{bone}");
        made.skeleton
            .bones
            .iter()
            .find(|found| found.name == bone)
            .unwrap_or_else(|| panic!("no bone {bone}"))
            .world_position
    };
    let index = |made: &GeneratedCharacter, bone: &str| {
        let bone = format!("mixamorig:{bone}");
        made.skeleton
            .bones
            .iter()
            .position(|found| found.name == bone)
            .expect("the bone") as u16
    };
    let lowest = |made: &GeneratedCharacter| {
        made.body_mesh
            .positions
            .iter()
            .fold(f32::INFINITY, |low, position| low.min(position.y))
    };
    let plain = made(&[]);
    assert!(lowest(&plain).abs() < 1e-5, "it stands on the ground");
    // A slider at rest moves nothing at all.
    let rested = made(&[("build.legs", 0.0), ("build.weight", 0.0)]);
    assert_eq!(rested.body_mesh.positions, plain.body_mesh.positions);
    assert_eq!(at(&rested, "LeftFoot"), at(&plain, "LeftFoot"));

    // A larger body is larger all over by one share, and stands on the ground.
    let large = made(&[("build.size", 1.0)]);
    let across =
        |made: &GeneratedCharacter, from: &str, to: &str| at(made, from).distance(at(made, to));
    for (from, to) in [
        ("LeftUpLeg", "LeftLeg"),
        ("Hips", "Head"),
        ("LeftHand", "RightHand"),
        ("LeftFoot", "LeftToeBase"),
    ] {
        let grew = across(&large, from, to) / across(&plain, from, to);
        assert!(
            (grew - 1.08).abs() < 1e-4,
            "{from} to {to} is {grew} as far"
        );
    }
    assert!(
        lowest(&large).abs() < 1e-5,
        "larger, it stands on the ground"
    );
    let tall = |made: &GeneratedCharacter| {
        made.body_mesh
            .positions
            .iter()
            .fold(f32::NEG_INFINITY, |high, position| high.max(position.y))
    };
    let grew = tall(&large) / tall(&plain);
    assert!((grew - 1.08).abs() < 1e-4, "it is {grew} as tall");

    // A wider head is wider and no taller, and nothing below it has moved.
    let wide = made(&[("build.head_width", 1.0)]);
    let head = index(&plain, "Head");
    let span = |made: &GeneratedCharacter, axis: usize| {
        let (mut least, mut most) = (f32::INFINITY, f32::NEG_INFINITY);
        for (vertex, position) in made.body_mesh.positions.iter().enumerate() {
            if made.body_mesh.joint_indices[vertex][0] == head
                && made.body_mesh.joint_weights[vertex][0] > 0.99
            {
                least = least.min(position[axis]);
                most = most.max(position[axis]);
            }
        }
        most - least
    };
    let (across, up) = (
        span(&wide, 0) / span(&plain, 0),
        span(&wide, 1) / span(&plain, 1),
    );
    assert!((across - 1.07).abs() < 1e-3, "the head is {across} as wide");
    assert!((up - 1.0).abs() < 1e-3, "the head is {up} as tall");
    assert_eq!(at(&wide, "Neck"), at(&plain, "Neck"));

    // Longer legs: the thigh and the calf are each a share longer, the foot is the foot
    // it was and stands on the ground, and all above the hips is carried up as it was.
    let long = made(&[("build.legs", 1.0)]);
    let between =
        |made: &GeneratedCharacter, from: &str, to: &str| at(made, from).distance(at(made, to));
    for (from, to) in [("LeftUpLeg", "LeftLeg"), ("RightLeg", "RightFoot")] {
        let grew = between(&long, from, to) / between(&plain, from, to);
        assert!((grew - 1.12).abs() < 1e-4, "{from} is {grew} as long");
    }
    for (from, to) in [
        ("LeftFoot", "LeftToeBase"),
        ("Hips", "Head"),
        ("Spine2", "LeftHand"),
    ] {
        let grew = between(&long, from, to) / between(&plain, from, to);
        assert!(
            (grew - 1.0).abs() < 1e-4,
            "{from} to {to} is {grew} as long"
        );
    }
    assert!(lowest(&long).abs() < 1e-5, "it stands on the ground");
    let legs = between(&plain, "LeftUpLeg", "LeftLeg") + between(&plain, "LeftLeg", "LeftFoot");
    let risen = at(&long, "Hips").y - at(&plain, "Hips").y;
    assert!((risen - 0.12 * legs).abs() < 1e-4, "the hips rose {risen}");
    // A vertex of the skin goes with the bones it is skinned to: one all the head's is
    // carried up whole, and one all the foot's stays.
    let all_of = |made: &GeneratedCharacter, bone: u16| -> Vec<usize> {
        (0..made.body_mesh.positions.len())
            .filter(|&vertex| {
                made.body_mesh.joint_indices[vertex]
                    .iter()
                    .zip(made.body_mesh.joint_weights[vertex])
                    .any(|(joint, weight)| *joint == bone && weight > 0.999)
            })
            .collect()
    };
    let head = all_of(&plain, index(&plain, "Head"));
    let foot = all_of(&plain, index(&plain, "LeftFoot"));
    assert!(head.len() > 8 && foot.len() > 4, "vertices to follow");
    for &vertex in &head {
        let moved = long.body_mesh.positions[vertex] - plain.body_mesh.positions[vertex];
        assert!(
            moved.distance(Vec3::Y * risen) < 1e-4,
            "a head vertex moved {moved}"
        );
    }
    for &vertex in &foot {
        let moved = long.body_mesh.positions[vertex] - plain.body_mesh.positions[vertex];
        assert!(moved.length() < 1e-4, "a foot vertex moved {moved}");
    }

    // More weight: the thigh is a share thicker about its own bone and no longer, the
    // knee is where it was under a hip the wider pelvis moved out, and the head is the
    // head it was.
    let heavy = made(&[("build.weight", 1.0)]);
    let thigh = all_of(&plain, index(&plain, "LeftUpLeg"));
    assert!(thigh.len() > 4, "vertices of the thigh");
    let out = |made: &GeneratedCharacter, vertex: usize| {
        let (hip, knee) = (at(made, "LeftUpLeg"), at(made, "LeftLeg"));
        let along = (knee - hip).normalize();
        let from = made.body_mesh.positions[vertex] - hip;
        (from - along * from.dot(along)).length()
    };
    for &vertex in &thigh {
        let grew = out(&heavy, vertex) / out(&plain, vertex);
        assert!((grew - 1.14).abs() < 2e-3, "the thigh is {grew} as thick");
    }
    let grew = between(&heavy, "LeftUpLeg", "LeftLeg") / between(&plain, "LeftUpLeg", "LeftLeg");
    assert!((grew - 1.0).abs() < 1e-4, "the thigh is {grew} as long");
    let hip = at(&heavy, "LeftUpLeg").x / at(&plain, "LeftUpLeg").x;
    assert!((hip - 1.10).abs() < 1e-3, "the hip is {hip} as far out");
    for &vertex in &head {
        let grew = (heavy.body_mesh.positions[vertex] - at(&heavy, "Head")).length()
            / (plain.body_mesh.positions[vertex] - at(&plain, "Head")).length();
        assert!((grew - 1.0).abs() < 1e-3, "the head is {grew} as large");
    }

    // A hand grows whole, and a slider is held inside its range.
    let handed = made(&[("build.hands", 5.0)]);
    let hand = all_of(&plain, index(&plain, "LeftHand"));
    assert!(hand.len() > 4, "vertices of the hand");
    for &vertex in &hand {
        let grew = (handed.body_mesh.positions[vertex] - at(&handed, "LeftHand")).length()
            / (plain.body_mesh.positions[vertex] - at(&plain, "LeftHand")).length();
        assert!((grew - 1.10).abs() < 1e-3, "the hand is {grew} as large");
    }

    // A slider the manifest declares under one of these names is kept, and a manifest
    // can ask for none of them.
    let own = GltfPackManifest {
        sliders: vec![SliderDef {
            name: "build.legs".into(),
            min: 0.0,
            max: 2.0,
            default: 0.0,
            rule: SliderRule::Reshape {
                bones: vec![BoneGrowth {
                    bone: "mixamorig:LeftLeg".into(),
                    length: 0.5,
                    width: 0.0,
                    depth: 0.0,
                }],
            },
        }],
        ..manifest.clone()
    };
    let pack = compile_gltf_slice(&bytes, Some(&own), false).expect("pack-gltf");
    let legs: Vec<&SliderDef> = pack
        .sliders
        .iter()
        .filter(|slider| slider.name == "build.legs")
        .collect();
    assert_eq!(legs.len(), 1);
    assert!((legs[0].max - 2.0).abs() < 1e-6, "the manifest's own");
    let none = GltfPackManifest {
        build_sliders: false,
        ..manifest.clone()
    };
    let pack = compile_gltf_slice(&bytes, Some(&none), false).expect("pack-gltf");
    assert_eq!(pack.sliders, Vec::new());
    // A slider that grows a bone the skeleton lacks is refused.
    let lost = GltfPackManifest {
        sliders: vec![SliderDef {
            name: "tail".into(),
            min: -1.0,
            max: 1.0,
            default: 0.0,
            rule: SliderRule::Reshape {
                bones: vec![BoneGrowth {
                    bone: "Tail".into(),
                    length: 0.5,
                    width: 0.0,
                    depth: 0.0,
                }],
            },
        }],
        ..manifest
    };
    let refused = format!(
        "{:#}",
        compile_gltf_slice(&bytes, Some(&lost), false).expect_err("no tail")
    );
    assert!(refused.contains("Tail"), "{refused}");
}

#[test]
fn a_declaration_names_only_what_differs_from_the_default() {
    let spec: CharacterSpec = ron::from_str(
        r#"(
            sliders: {"build.legs": 0.6, "build.shoulders": -0.4},
            dyes: {"hair": (0.156, 0.023, 0.006)},
        )"#,
    )
    .expect("a spec of two fields");
    let mut wanted = CharacterSpec::default();
    wanted.sliders.insert("build.legs".into(), 0.6);
    wanted.sliders.insert("build.shoulders".into(), -0.4);
    wanted.dyes.insert("hair".into(), [0.156, 0.023, 0.006]);
    assert_eq!(spec, wanted);
    // A slider that reshapes, as a manifest declares it.
    let slider: SliderDef = ron::from_str(
        r#"(name: "tail", min: -1.0, max: 1.0,
            rule: Reshape(bones: [(bone: "tail_01", length: 0.3, width: 0.1, depth: 0.1)]))"#,
    )
    .expect("a slider");
    assert_eq!(
        slider.rule,
        SliderRule::Reshape {
            bones: vec![BoneGrowth {
                bone: "tail_01".into(),
                length: 0.3,
                width: 0.1,
                depth: 0.1,
            }],
        }
    );
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one role through its draws, its refusals and the cook"
)]
fn people_are_cast_on_a_character_by_the_names_its_pack_declares() {
    let character = dressed_biped();
    let capped = capped_biped();
    let (bytes, cap_bytes) = (glb(&character), glb(&capped));
    let mut manifest = dressed_manifest();
    manifest.parts.push(GltfPartSpec {
        name: "cap".into(),
        slot: "head".into(),
        layer: 1,
        from: Some("cap.glb".into()),
        meshes: vec!["Hat".into()],
        ..GltfPartSpec::default()
    });
    manifest
        .dyes
        .insert("cloth".into(), vec!["Felt".into(), "Rubber".into()]);
    let others: [(&str, &[u8]); 1] = [("cap.glb", &cap_bytes)];
    let pack = compile_gltf_slices(&bytes, &others, Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");

    // A role as a game writes it: the names are the pack's own.
    let table: RoleTable = ron::from_str(
        r#"(roles: {
            "walker": (
                id: "walker",
                sliders: {
                    "build.legs": (range: (-0.5, 0.5)),
                    "build.weight": (range: (-1.0, 1.0), centred: true),
                },
                dyes: {
                    "cloth": Of(colours: [(0.3, 0.02, 0.02), (0.02, 0.2, 0.05), (0.02, 0.05, 0.3)]),
                    "Leather": As("cloth"),
                },
                wears: {"head": (parts: ["hat", "cap"], bare: 0.25)},
            ),
        })"#,
    )
    .expect("a table of one role");
    let role = table.get("walker").expect("the role");
    let colours = [[0.3, 0.02, 0.02], [0.02, 0.2, 0.05], [0.02, 0.05, 0.3]];

    // A seed is a person, and the same person each time.
    let cast = |seed: u64| {
        table
            .cast_on(seed, "walker", &pack)
            .expect("a person is cast")
    };
    assert_eq!(cast(7), cast(7));
    let (mut hats, mut caps, mut bare) = (0, 0, 0);
    let mut legs = Vec::new();
    for seed in 0..96 {
        let person = cast(seed);
        let leg = person.spec.sliders["build.legs"];
        let weight = person.spec.sliders["build.weight"];
        assert!((-0.5..=0.5).contains(&leg) && (-1.0..=1.0).contains(&weight));
        legs.push(leg);
        // A colour with no blend is one of those written, and the leather is the cloth's.
        let cloth = person.spec.dyes["cloth"];
        assert!(colours.contains(&cloth), "{cloth:?}");
        assert_eq!(person.spec.dyes["Leather"], cloth);
        // The feet are no slot of the role, so they wear the pack's first part for them,
        // and what lies on the skin comes first.
        assert_eq!(person.wears[0], "boots");
        match person.wears.get(1).map(String::as_str) {
            Some("hat") => hats += 1,
            Some("cap") => caps += 1,
            None => bare += 1,
            other => panic!("on the head: {other:?}"),
        }
    }
    assert!(hats > 20 && caps > 20 && bare > 8, "{hats} {caps} {bare}");
    let (least, most) = legs
        .iter()
        .fold((f32::MAX, f32::MIN), |(least, most), leg| {
            (least.min(*leg), most.max(*leg))
        });
    assert!(least < -0.4 && most > 0.4, "legs from {least} to {most}");

    // Something more drawn for the role changes nothing else of anybody.
    let mut more = role.clone();
    more.sliders.insert(
        "build.arms".into(),
        SliderDraw {
            range: [-1.0, 1.0],
            centred: false,
        },
    );
    more.dyes.insert(
        "Felt".into(),
        DyeDraw::Of {
            colours: vec![[0.5; 3]],
            blend: 0.0,
        },
    );
    more.wears.insert(
        "feet".into(),
        WearDraw {
            parts: vec!["boots".into()],
            bare: 1.0,
        },
    );
    for seed in 0..16 {
        let (was, now) = (cast(seed), more.cast_on(seed, &pack).expect("cast"));
        assert_eq!(
            now.spec.sliders["build.legs"],
            was.spec.sliders["build.legs"]
        );
        assert_eq!(now.spec.dyes["cloth"], was.spec.dyes["cloth"]);
        assert_eq!(now.gait, was.gait);
        // Nobody wears boots now, and the head is as it was.
        assert!(!now.wears.contains(&"boots".to_owned()));
        assert_eq!(now.wears.first(), was.wears.get(1));
    }

    // A blend draws between two of the colours.
    let mut blended = role.clone();
    blended.dyes.insert(
        "cloth".into(),
        DyeDraw::Of {
            colours: colours.to_vec(),
            blend: 1.0,
        },
    );
    let between = (0..32)
        .filter(|seed| {
            let cloth = blended.cast_on(*seed, &pack).expect("cast").spec.dyes["cloth"];
            !colours.contains(&cloth)
        })
        .count();
    assert!(between > 12, "{between} of 32 lie between two colours");

    // A role that names what the pack lacks is refused, with what the pack has.
    let refused = |edit: &dyn Fn(&mut RoleProfile)| {
        let mut wrong = role.clone();
        edit(&mut wrong);
        wrong.check(&pack).expect_err("refused").to_string()
    };
    let slider = refused(&|role| {
        role.sliders.insert(
            "build.wings".into(),
            SliderDraw {
                range: [0.0, 1.0],
                centred: false,
            },
        );
    });
    assert!(
        slider.contains("build.wings") && slider.contains("build.legs"),
        "{slider}"
    );
    let dye = refused(&|role| {
        role.dyes.insert(
            "scales".into(),
            DyeDraw::Of {
                colours: vec![[0.1; 3]],
                blend: 0.0,
            },
        );
    });
    assert!(dye.contains("scales") && dye.contains("cloth"), "{dye}");
    let colour = refused(&|role| {
        role.dyes.insert(
            "cloth".into(),
            DyeDraw::Of {
                colours: vec![[0.1; 3], [0.2, -0.5, 0.1], [0.3; 3]],
                blend: 0.0,
            },
        );
    });
    assert!(colour.contains("no colour"), "{colour}");
    let other = refused(&|role| {
        role.dyes.insert("Felt".into(), DyeDraw::As("fur".into()));
    });
    assert!(other.contains("fur"), "{other}");
    let slot = refused(&|role| {
        role.wears.insert(
            "feet".into(),
            WearDraw {
                parts: vec!["hat".into()],
                bare: 0.0,
            },
        );
    });
    assert!(slot.contains("`hat`") && slot.contains("head"), "{slot}");
    let part = refused(&|role| {
        role.wears
            .get_mut("head")
            .expect("head")
            .parts
            .push("crown".into());
    });
    assert!(
        part.contains("crown") && part.contains("hat, cap"),
        "{part}"
    );
    let missing = table
        .cast_on(1, "rider", &pack)
        .expect_err("no such role")
        .to_string();
    assert!(
        missing.contains("rider") && missing.contains("walker"),
        "{missing}"
    );
    assert_eq!(role.id, RoleId::from("walker"));

    // A person cast is a person cooked: the body, and what they wear cut for it.
    let workshop = PeopleWorkshop::new(pack.clone(), PeopleDetail::STREET);
    let person = cast(3);
    let worn: Vec<&str> = person.wears.iter().map(String::as_str).collect();
    let body = workshop
        .cook_body_wearing(&person.spec, &worn, &[], &[])
        .expect("the body cooks");
    assert_ne!(body.drawn.parts.len(), 0, "the body has its skin");
    let garments = workshop
        .cook_parts(&person.spec, &worn)
        .expect("the parts cook");
    assert_eq!(garments.len(), worn.len());
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one pack through its build, its dyes, a role and a refusal"
)]
fn a_person_described_once_is_that_person_on_a_character_of_your_own() {
    use ashlar_people::{PackTrait, PersonColour, PersonMeasure};
    let character = dressed_biped();
    let mut manifest = dressed_manifest();
    manifest.name = Some("test-followed".into());
    manifest
        .dyes
        .insert("fur".into(), vec!["Felt".into(), "Rubber".into()]);
    // The hat and the boots are this character's hair, and its legs follow its age.
    manifest.traits = vec![
        PackTrait::Dye {
            follows: PersonColour::Hair,
            dye: "fur".into(),
        },
        PackTrait::Slider {
            follows: PersonMeasure::Age,
            slider: "build.legs".into(),
            from: [10.0, 20.0],
            to: [-0.5, 0.0],
        },
    ];
    let pack = compile_gltf_slice(&glb(&character), Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");
    // The build's own sliders follow a person without a word in the manifest.
    assert!(pack.traits.iter().any(|followed| matches!(
        followed,
        PackTrait::Slider { follows: PersonMeasure::Weight, slider, .. } if slider == "build.weight"
    )));

    let made = |spec: &CharacterSpec| {
        generate_character(&pack, spec, BodyRegionMask::NONE)
            .expect("made")
            .body_mesh
            .positions
    };
    let breadth =
        |points: &[Vec3]| points.iter().map(|p| p.z.abs()).sum::<f32>() / points.len() as f32;
    let top = |points: &[Vec3]| points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let plain = CharacterSpec::default();
    let mut heavy = plain.clone();
    heavy.phenotype.weight = 1.0;
    let mut slight = plain.clone();
    slight.phenotype.weight = -1.0;
    assert!(
        breadth(&made(&heavy)) > breadth(&made(&plain)) * 1.05
            && breadth(&made(&slight)) < breadth(&made(&plain)) * 0.97,
        "heavy {} m, plain {} m, slight {} m deep",
        breadth(&made(&heavy)),
        breadth(&made(&plain)),
        breadth(&made(&slight))
    );
    // Weight is the slider, no more: a spec that names the slider is taken as named.
    let mut named = plain.clone();
    named.sliders.insert("build.weight".into(), 1.0);
    assert_eq!(made(&heavy), made(&named));
    let mut held = heavy.clone();
    held.sliders.insert("build.weight".into(), 0.0);
    assert_eq!(made(&held), made(&plain));
    // A child's legs are short, a grown person's as made, and nobody's longer for age.
    let mut child = plain.clone();
    child.phenotype.age = 10.0;
    let mut old = plain.clone();
    old.phenotype.age = 80.0;
    assert!(top(&made(&child)) < top(&made(&plain)) - 0.02);
    assert_eq!(made(&old), made(&plain));

    // Their hair's colour is the dye's, unless the spec names the dye. The character as
    // it was made is the person a spec describes when it says nothing.
    assert!(pack.dyes_of(&plain).is_empty());
    let mut red = plain.clone();
    red.appearance.hair_color = [0.28, 0.13, 0.05];
    assert_eq!(pack.dyes_of(&red)["fur"], [0.28, 0.13, 0.05]);
    red.dyes.insert("fur".into(), [0.1, 0.1, 0.1]);
    assert_eq!(pack.dyes_of(&red)["fur"], [0.1, 0.1, 0.1]);
    let workshop = PeopleWorkshop::new(
        pack.clone(),
        PeopleDetail {
            skin: 64,
            ..PeopleDetail::STREET
        },
    );
    let mut fair = plain.clone();
    fair.appearance.hair_color = [0.50, 0.42, 0.26];
    let mut dark = plain.clone();
    dark.appearance.hair_color = [0.02, 0.018, 0.016];
    let felt = |spec: &CharacterSpec| {
        let hat = workshop
            .cook_parts(spec, &["hat"])
            .expect("the hat cooks")
            .remove(0);
        let part = &hat.drawn.parts[0];
        hat.drawn.materials[part.material as usize].base.base_color
    };
    assert!(felt(&fair)[0] > felt(&dark)[0] * 4.0);

    // One role, written for nobody's pack, casts the same person here as on no pack.
    let role: RoleProfile = ron::from_str(r#"(id: "anyone", age_range: (30.0, 40.0))"#)
        .expect("a role names only what sets its people apart");
    for seed in 0..8 {
        let (here, nowhere) = (role.cast_on(seed, &pack).expect("cast"), role.cast(seed));
        assert_eq!(here.spec, nowhere.spec);
        assert_eq!(here.gait, nowhere.gait);
        assert!((30.0..=40.0).contains(&here.spec.phenotype.age));
        // No hair is grown on a face of its own, and it wears its pack's first parts.
        assert_eq!(here.hair, ashlar_people_bake::HairStyle::Bald);
        assert_eq!(here.wears, ["boots", "hat"]);
        assert_eq!(
            here.wardrobe,
            ashlar_people_wardrobe::WardrobeSpec::nothing()
        );
    }

    // A trait that moves nothing of the pack is refused by name.
    manifest.traits.push(PackTrait::Slider {
        follows: PersonMeasure::Sex,
        slider: "build.bust".into(),
        from: [-1.0, 1.0],
        to: [-1.0, 1.0],
    });
    let refused = format!(
        "{:#}",
        compile_gltf_slice(&glb(&character), Some(&manifest), false).expect_err("refused")
    );
    assert!(
        refused.contains("build.bust") && refused.contains("no slider"),
        "{refused}"
    );
}

#[test]
fn a_role_holds_shapes_of_any_pack_where_its_people_rest() {
    // A quadruped is no person of the library's, and has shapes of its own.
    let bytes = glb(&quadruped());
    let manifest = GltfPackManifest {
        name: Some("test-quadruped".into()),
        ..GltfPackManifest::default()
    };
    let pack = compile_gltf_slice(&bytes, Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");
    let role: RoleProfile = ron::from_str(
        r#"(id: "herd", shapes: [(shapes: ["Breathe", "Belly"], range: (0.2, 0.8))])"#,
    )
    .expect("a role");

    // One draw is given to every shape of it, and differs from one animal to the next.
    let mut seen = Vec::new();
    for seed in 0..24 {
        let animal = role.cast_on(seed, &pack).expect("cast");
        let (breathe, belly) = (
            animal.spec.sculpt_overrides["Breathe"],
            animal.spec.sculpt_overrides["Belly"],
        );
        assert_eq!(breathe.to_bits(), belly.to_bits());
        assert!((0.2..=0.8).contains(&breathe));
        assert!(animal.wears.is_empty() && animal.spec.dyes.is_empty());
        seen.push(breathe);
    }
    let (least, most) = seen
        .iter()
        .fold((f32::MAX, f32::MIN), |(least, most), held| {
            (least.min(*held), most.max(*held))
        });
    assert!(least < 0.3 && most > 0.7, "held from {least} to {most}");

    // The shape is in the body the animal rests in.
    let plain =
        generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE).expect("made");
    let held = generate_character(
        &pack,
        &role.cast_on(3, &pack).expect("cast").spec,
        BodyRegionMask::NONE,
    )
    .expect("made");
    let moved = plain
        .body_mesh
        .positions
        .iter()
        .zip(&held.body_mesh.positions)
        .filter(|(was, now)| was.distance(**now) > 1e-4)
        .count();
    assert!(moved > 0, "the shapes move the resting body");

    // A shape the pack lacks, and one held twice, are refused.
    let mut wrong = role.clone();
    wrong.shapes[0].shapes.push("Snarl".into());
    let lacking = wrong.check(&pack).expect_err("refused").to_string();
    assert!(
        lacking.contains("Snarl") && lacking.contains("Breathe"),
        "{lacking}"
    );
    let mut twice = role.clone();
    twice.shapes.push(ShapeDraw {
        shapes: vec!["Belly".into()],
        range: [0.0, 1.0],
        centred: false,
    });
    let twice = twice.check(&pack).expect_err("refused").to_string();
    assert!(twice.contains("two draws"), "{twice}");
}

#[test]
fn a_character_with_a_trunk_and_limbs_has_the_standard_sockets() {
    let character = biped();
    let bytes = glb(&character);
    let manifest = GltfPackManifest {
        name: Some("test-socketed".into()),
        // One of its own under a standard name is kept where the manifest puts it.
        sockets: vec![GltfSocketSpec {
            name: "socket_head_crown".into(),
            parent_bone: "mixamorig:Head".into(),
            offset: [0.0, 0.5, 0.0],
            forward: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
        }],
        ..GltfPackManifest::default()
    };
    let pack = compile_gltf_slice(&bytes, Some(&manifest), false).expect("pack-gltf");
    let made = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
        .expect("the character is made");
    let at = |bone: &str| {
        let bone = format!("mixamorig:{bone}");
        made.skeleton
            .bones
            .iter()
            .find(|found| found.name == bone)
            .unwrap_or_else(|| panic!("no bone {bone}"))
            .world_position
    };
    let socket = |id: SocketId| {
        made.sockets
            .get(id)
            .unwrap_or_else(|| panic!("no socket {}", id.node_name()))
    };
    // Every standard socket is there, each once.
    for id in SocketId::ALL {
        let named = pack
            .sockets
            .iter()
            .filter(|s| s.name == id.node_name())
            .count();
        assert_eq!(named, 1, "{}", id.node_name());
        let _ = socket(id);
    }
    // A grip is in its own hand, past the wrist and short of the fingertips, on the
    // side its hand is on; its forward is to the front and its up across the arm.
    for (id, hand, forearm) in [
        (SocketId::HandGripR, "RightHand", "RightForeArm"),
        (SocketId::HandGripL, "LeftHand", "LeftForeArm"),
    ] {
        let grip = socket(id);
        let (wrist, elbow) = (at(hand), at(forearm));
        let along = (wrist - elbow).normalize();
        let out = (grip.world_translation - wrist).dot(along);
        assert!(
            (0.0..0.2).contains(&out) && grip.world_translation.distance(wrist) < 0.2,
            "{} is {out} m past the wrist",
            id.node_name()
        );
        assert_eq!(grip.world_translation.x > 0.0, wrist.x > 0.0);
        let (forward, up) = (grip.world_rotation * Vec3::Z, grip.world_rotation * Vec3::Y);
        assert!(forward.z > 0.9, "{} faces {forward}", id.node_name());
        assert!(
            up.dot(along).abs() < 0.1 && up.y > 0.0,
            "{} is up {up}",
            id.node_name()
        );
    }
    // The back is behind the spine and the chest's emblem before it; the hips are either
    // side of the pelvis; the manifest's crown is the manifest's.
    let spine = at("Spine2");
    assert!(socket(SocketId::BackPrimary).world_translation.z < spine.z);
    assert!(socket(SocketId::ChestEmblem).world_translation.z > spine.z);
    assert!(socket(SocketId::HipLeft).world_translation.x > at("Hips").x);
    assert!(socket(SocketId::HipRight).world_translation.x < at("Hips").x);
    let crown = socket(SocketId::HeadCrown).world_translation;
    assert!(
        (crown.y - (at("Head").y + 0.5)).abs() < 1e-3,
        "the crown is at {crown}"
    );

    // Set off, a character has the sockets it brings and no others.
    let bare = GltfPackManifest {
        build_sockets: false,
        ..manifest
    };
    let pack = compile_gltf_slice(&bytes, Some(&bare), false).expect("pack-gltf");
    assert_eq!(pack.sockets.len(), 1);
}

#[test]
fn a_character_with_a_trunk_and_limbs_wears_what_the_wardrobe_cuts() {
    use ashlar_people_wardrobe::{TorsoStyle, WardrobeSpec};

    let character = biped();
    let manifest = GltfPackManifest {
        name: Some("test-garbed".into()),
        ..GltfPackManifest::default()
    };
    let pack = compile_gltf_slice(&glb(&character), Some(&manifest), false).expect("pack-gltf");
    // No bone of it has a name of the library's; the pattern finds each by its role.
    assert!(pack.has(PackAbility::Measures) && !pack.has(PackAbility::HeadSeam));
    let made = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
        .expect("the character is made");
    for (theirs, ours) in [
        ("pelvis", "Hips"),
        ("spine_01", "Spine"),
        ("spine_03", "Spine2"),
        ("upperarm_l", "LeftArm"),
        ("lowerarm_r", "RightForeArm"),
        ("thigh_l", "LeftUpLeg"),
        ("calf_r", "RightLeg"),
    ] {
        let found = made.skeleton.find_standard(theirs).expect("a bone");
        assert_eq!(
            made.skeleton.bones[usize::from(found)].name,
            format!("mixamorig:{ours}")
        );
    }
    assert_eq!(made.skeleton.find_standard("thumb_01_l"), None);

    let workshop = PeopleWorkshop::new(
        pack,
        PeopleDetail {
            skin: 64,
            ..PeopleDetail::STREET
        },
    )
    .with_sleeve_roots(true);
    let spec = CharacterSpec::default();
    let body = workshop
        .cook_body_wearing(&spec, &[], &[], &[])
        .expect("the body cooks");
    let wardrobe = WardrobeSpec {
        torso: TorsoStyle::Tunic,
        ..WardrobeSpec::nothing()
    };
    let garments = workshop
        .cook_garments(&spec, &wardrobe)
        .expect("the tunic is cut");
    let [tunic] = garments.as_slice() else {
        panic!("one garment, not {}", garments.len());
    };
    assert_eq!(tunic.slot, "torso");
    assert_eq!(tunic.fits, body.fit());
    let waist = BodyRegion::Abdomen.bit().with(BodyRegion::LowerBack);
    assert_eq!(tunic.covers.0 & waist.0, waist.0);

    // The new cut shares no bit with any of the original face regions.
    let roots = BodyRegionMask::SLEEVE_ROOTS;
    assert!(
        BodyRegion::ALL
            .iter()
            .all(|region| !roots.contains(*region))
    );
    assert_eq!(tunic.covers.0 & roots.0, roots.0);
    assert!(body.drawn.parts.iter().any(|part| part.name.ends_with("_sleeve_roots")
        && matches!(part.shown, ashlar_people::cooked::Shown::Uncovered(mask) if mask == roots)));
    let mut short = wardrobe.clone();
    short.jacket = Some(ashlar_people_wardrobe::JacketPattern {
        sleeve_length: 0.18,
        ..ashlar_people_wardrobe::JacketPattern::tunic()
    });
    let cropped = workshop
        .cook_garments(&spec, &short)
        .expect("crop the sleeves");
    assert_eq!(cropped[0].covers.0 & roots.0, 0);

    // The cloth lies outside the skin it covers: round the trunk, no vertex of the waist
    // stands further out than the cloth beside it.
    let vertices = |drawn: &CookedDrawn, wanted: &dyn Fn(&str) -> bool| -> Vec<Vec3> {
        drawn
            .parts
            .iter()
            .filter(|part| wanted(&part.name))
            .flat_map(|part| drawn.meshes[part.mesh as usize].positions.iter())
            .map(|&p| Vec3::from(p))
            .collect()
    };
    let skin = vertices(&body.drawn, &|name| name.ends_with("_waist"));
    let cloth = vertices(&tunic.drawn, &|_| true);
    assert!(skin.len() > 8 && cloth.len() > 100);
    let round = |p: Vec3| (p.x.atan2(p.z), p.x.hypot(p.z));
    for &at in &skin {
        let (angle, radius) = round(at);
        let beside = cloth
            .iter()
            .filter(|p| (p.y - at.y).abs() < 0.03)
            .map(|&p| round(p))
            .filter(|(other, _)| {
                let apart = (other - angle).rem_euclid(std::f32::consts::TAU);
                apart.min(std::f32::consts::TAU - apart) < 0.25
            })
            .map(|(_, radius)| radius)
            .fold(0.0_f32, f32::max);
        assert!(
            beside > radius,
            "skin at {at} is {radius} m out and the cloth beside it {beside} m"
        );
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one character through the pack, the cook of its body and two heads, and the app"
)]
fn a_character_that_says_where_its_head_leaves_it_is_a_body_and_a_head() {
    let character = dressed_biped();
    let mut manifest = dressed_manifest();
    manifest.name = Some("test-headed".into());
    // The hat is no part here: only the head's bone moves it, so it is the head's.
    manifest.parts.retain(|part| part.name == "boots");
    manifest.sways.clear();
    manifest.head_swap = Some(GltfHeadSwapSpec {
        head_regions: Vec::new(),
        head_bone: None,
        held_m: 0.015,
        free_m: 0.07,
    });
    let pack = compile_gltf_slice(&glb(&character), Some(&manifest), false).expect("pack-gltf");
    let pack = decode_body_pack(&encode_body_pack(&pack, true).expect("encodes")).expect("decodes");
    // A seam is not a generated face: the character is drawn in its own materials.
    assert!(pack.has(PackAbility::HeadSeam) && pack.has(PackAbility::Measures));
    assert!(!pack.has(PackAbility::GeneratedFace) && !pack.has(PackAbility::FigureShapes));

    let clips = from_gltf(&glb(&character), 30.0).expect("the clip reads");
    let walk = [ImportedClip {
        clip: clips[0].clone(),
        looped: true,
    }];
    let workshop = PeopleWorkshop::new(
        pack,
        PeopleDetail {
            skin: 64,
            ..PeopleDetail::STREET
        },
    );
    let spec = CharacterSpec::default();
    let body = workshop
        .cook_body_wearing(&spec, &["boots"], &[], &walk)
        .expect("the body cooks");
    let head = workshop
        .cook_head_wearing(&spec, &spec, &[])
        .expect("the head cooks");
    let boots = workshop
        .cook_parts(&spec, &["boots"])
        .expect("the boots cook")
        .remove(0);

    // The head is the skin above the seam, which an expression is set on, and the hat.
    // The body is the rest and has no face. Together they are the source's surfaces.
    assert!(
        body.drawn
            .parts
            .iter()
            .all(|part| part.role != PartRole::Body && part.name != "Hat")
    );
    let head_parts: Vec<(&str, PartRole)> = head
        .drawn
        .parts
        .iter()
        .map(|part| (part.name.as_str(), part.role))
        .collect();
    assert_eq!(
        head_parts,
        [("body_Toon", PartRole::Body), ("Hat", PartRole::Other)]
    );
    assert_eq!(head.fits, body.fit());
    assert_eq!(head.distant.len(), 1, "one piece far off, always shown");
    let (low, _) = character.body_span();
    let placed = |p: Vec3| p - Vec3::Y * low;
    let mut whole = body.drawn.clone();
    whole.append(head.drawn.clone());
    surfaces_hold(&character, &[0, 1], &whole, &placed);
    let skin = |drawn: &CookedDrawn, role: Option<PartRole>| -> Vec<Vec3> {
        drawn
            .parts
            .iter()
            .filter(|part| part.name.starts_with("body_") && role.is_none_or(|r| part.role == r))
            .flat_map(|part| drawn.meshes[part.mesh as usize].positions.iter())
            .map(|p| Vec3::from_array(*p))
            .collect()
    };
    let (below, above) = (
        skin(&body.drawn, None),
        skin(&head.drawn, Some(PartRole::Body)),
    );

    // Another person's head on this body: a larger one. It fits the same body, it is
    // larger, and along the seam it is the body's own.
    let mut theirs = spec.clone();
    theirs.sliders.insert("build.head".into(), 1.0);
    let other = workshop
        .cook_head_wearing(&spec, &theirs, &[])
        .expect("another's head cooks");
    assert_eq!(other.fits, body.fit());
    let larger = skin(&other.drawn, Some(PartRole::Body));
    assert_eq!(larger.len(), above.len());
    let width = |points: &[Vec3]| points.iter().map(|p| p.x.abs()).fold(0.0_f32, f32::max);
    assert!(
        width(&larger) > width(&above) * 1.03,
        "a head {} m wide against {} m",
        width(&larger),
        width(&above)
    );
    let mut on_seam = 0;
    for (own, grown) in above.iter().zip(&larger) {
        if below.iter().any(|p| p.distance(*own) < 1e-5) {
            on_seam += 1;
            assert!(
                own.distance(*grown) < 1e-5,
                "the seam moved {} m at {own}",
                own.distance(*grown)
            );
        }
    }
    // What is worn under that head is cut for the same body.
    let under = workshop
        .cook_parts_under(&spec, &theirs, &["boots"])
        .expect("the boots cook under another's head");
    assert_eq!(under[0].fits, body.fit());
    // The tubes of this character meet at the middle of their caps and nowhere else.
    assert!(on_seam >= 1, "{on_seam} vertices on the seam");

    // In the app, from files, as a game holds them: a recipe names the head.
    let directory = scratch("headed");
    let write = |name: &str, bytes: Vec<u8>| {
        std::fs::write(directory.join(name), bytes).expect("writes");
    };
    write("character.body", body.to_bytes().expect("the body encodes"));
    write("character.head", head.to_bytes().expect("the head encodes"));
    write(
        "character.boots.garment",
        boots.to_bytes().expect("the boots encode"),
    );
    let recipe = ashlar_people::cooked::PersonRecipe {
        body: "character.body".into(),
        head: Some("character.head".into()),
        garments: vec!["character.boots.garment".into()],
    };
    write(
        "character.person",
        recipe.to_bytes().expect("the recipe encodes"),
    );
    let mut app = app(&directory);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn((
            ashlar_people_bevy::PersonFile(server.load("character.person")),
            Transform::default(),
            Visibility::default(),
        ))
        .id();
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_some()
    });
    app.world_mut()
        .entity_mut(person)
        .insert(Visibility::Hidden);
    app.update();
    held_to(&mut app, person, 0.2, &[(&character, &[0, 1, 2])], &placed);
    let hat_rest: Vec<Vec3> = {
        let armature = character.armature();
        character.meshes[1]
            .prims
            .iter()
            .flat_map(|prim| &prim.positions)
            .map(|p| placed(armature.transform_point3(*p)))
            .collect()
    };
    let drawn = skinned_in_app(app.world_mut(), person);
    for wanted in [&hat_rest, &above] {
        assert!(
            wanted
                .iter()
                .all(|p| drawn.iter().any(|(at, _, _)| at.distance(*p) < 1e-4)),
            "the head is drawn"
        );
    }
    // The face is the head's, with its shapes.
    let ash = app.world().get::<AshlarPerson>(person).expect("spawned");
    assert_eq!(ash.morph_names, head.morph_names);
}

#[test]
fn people_of_one_pack_hold_its_maps_once() {
    let bytes = glb(&dressed_biped());
    let pack = compile_gltf_slice(&bytes, Some(&dressed_manifest()), false).expect("pack-gltf");
    let workshop = PeopleWorkshop::new(
        pack,
        PeopleDetail {
            skin: 64,
            ..PeopleDetail::STREET
        },
    );
    let directory = scratch("shared-maps");
    let mut names = std::collections::BTreeSet::new();
    for (person, seed) in [("ada", 1), ("bea", 2)] {
        let spec = CharacterSpec {
            seed,
            ..CharacterSpec::default()
        };
        let mut boots = workshop
            .cook_parts(&spec, &["boots"])
            .expect("the boots cook")
            .remove(0);
        let whole = boots.drawn.images.clone();
        let taken = boots.drawn.share_maps(0);
        assert_eq!(taken.len(), 1, "the sole's map");
        for (name, map) in taken {
            assert_eq!(map, whole[0]);
            std::fs::write(
                directory.join(&name),
                map.to_map_bytes().expect("the map encodes"),
            )
            .expect("writes");
            names.insert(name);
        }
        // The garment's file names the map and holds none of it.
        let file = boots.to_bytes().expect("the garment encodes");
        let read = CookedGarment::from_bytes(&file).expect("the garment decodes");
        assert_eq!(read.drawn.images, boots.drawn.images);
        assert_eq!(read.drawn.images[0].data.len(), 0);
        std::fs::write(directory.join(format!("{person}.boots.garment")), file).expect("writes");
    }
    let [name] = names
        .into_iter()
        .collect::<Vec<_>>()
        .try_into()
        .expect("one map, named once");

    // In the app both pairs of boots draw with the one image, loaded from the one file.
    let mut app = app(&directory);
    app.update();
    let before = app.world().resource::<Assets<Image>>().len();
    let server = app.world().resource::<AssetServer>().clone();
    let pairs: [Handle<GarmentAsset>; 2] =
        ["ada", "bea"].map(|person| server.load(format!("{person}.boots.garment")));
    run_until(&mut app, |_| {
        pairs
            .iter()
            .all(|pair| server.is_loaded_with_dependencies(pair))
    });
    let images = app.world().resource::<Assets<Image>>();
    assert_eq!(images.len(), before + 1, "one image for both");
    let map = server
        .get_handle::<Image>(name.clone())
        .expect("the map file is what was loaded");
    let image = images.get(&map).expect("the map is an image");
    assert_eq!((image.width(), image.height()), (4, 4));
    let _ = std::fs::remove_dir_all(directory);
}
