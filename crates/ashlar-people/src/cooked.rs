//! A cooked person: the file a content step writes and a game loads.
//!
//! Making a person takes the body pack, the skin bake, the tailor and a take retargeted
//! onto their skeleton. A game should need none of that. A [`CookedPerson`] is what is
//! left when the making is done: a skeleton, meshes, maps, materials and clips, as plain
//! data with no reference to how they were made.
//!
//! The file is a header and a Zstandard frame of the `postcard` encoding of the struct.
//! Reading it needs no C library; writing it needs the `encode` feature.

use std::io::Read;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::SocketId;

/// The first four bytes of a cooked person.
pub const COOKED_MAGIC: [u8; 4] = *b"APRS";
/// The version of the layout. A file of another version is refused.
pub const COOKED_VERSION: u32 = 3;
/// The extension a cooked person is written under.
pub const COOKED_EXTENSION: &str = "person";

/// Why a cooked person was not read or written.
#[derive(Debug, Error)]
pub enum CookedError {
    /// The file is shorter than its header or does not start with [`COOKED_MAGIC`].
    #[error("not a cooked person")]
    NotAPerson,
    /// The file was written by another version of this crate.
    #[error("cooked person version {found}, and this reader takes {COOKED_VERSION}")]
    Version {
        /// The version the file names.
        found: u32,
    },
    /// The Zstandard frame did not decode.
    #[error("the cooked person did not decompress: {0}")]
    Decompress(String),
    /// The bytes inside the frame are not a [`CookedPerson`].
    #[error("the cooked person did not decode: {0}")]
    Decode(String),
    /// The person did not encode.
    #[error("the person did not encode: {0}")]
    Encode(String),
    /// An index in the file points past the end of the list it indexes.
    #[error("the cooked person names {what} {index} of {len}")]
    Index {
        /// What kind of thing is indexed.
        what: &'static str,
        /// The index found.
        index: usize,
        /// How many there are.
        len: usize,
    },
    /// A map does not hold the bytes its size, levels and encoding come to.
    #[error(
        "map {image} of the cooked person holds {found} bytes, and its levels come to {expected}"
    )]
    Map {
        /// Which image.
        image: usize,
        /// The bytes it holds.
        found: usize,
        /// The bytes its levels come to.
        expected: usize,
    },
}

/// A person, ready to spawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedPerson {
    /// The skeleton, parents before children.
    pub bones: Vec<CookedBone>,
    /// One inverse bind matrix a bone, column-major. Every bone is a joint of the skin,
    /// in the bones' order.
    pub inverse_bindposes: Vec<[f32; 16]>,
    /// Places on the skeleton where a game can attach things.
    pub sockets: Vec<CookedSocket>,
    /// What is drawn.
    pub parts: Vec<CookedPart>,
    /// The meshes the parts name.
    pub meshes: Vec<CookedMesh>,
    /// The materials the parts name.
    pub materials: Vec<CookedMaterial>,
    /// The maps the materials name.
    pub images: Vec<CookedImage>,
    /// The names of the body's morph targets, in order.
    pub morph_names: Vec<String>,
    /// The clips the person can play, retargeted onto this skeleton.
    pub clips: Vec<CookedClip>,
}

/// One bone of a cooked skeleton.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBone {
    /// The bone's name.
    pub name: String,
    /// Its parent, as an index into the bones, or `None` for a root.
    pub parent: Option<u16>,
    /// Rest translation from the parent.
    pub translation: [f32; 3],
    /// Rest rotation from the parent, as `xyzw`.
    pub rotation: [f32; 4],
    /// Its rotation when the person stands at rest, as `xyzw`.
    pub relaxed: [f32; 4],
    /// How far it is moved when the person stands at rest.
    pub relaxed_offset: [f32; 3],
}

/// A place on the skeleton where a game can attach something.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedSocket {
    /// Which socket it is.
    pub id: SocketId,
    /// The bone it hangs from.
    pub bone: u16,
    /// Translation from the bone.
    pub translation: [f32; 3],
    /// Rotation from the bone, as `xyzw`.
    pub rotation: [f32; 4],
}

/// One drawn piece of a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedPart {
    /// Its name, such as `human_body` or `linen_tunic_upper`.
    pub name: String,
    /// Its mesh, as an index into the meshes.
    pub mesh: u32,
    /// Its material, as an index into the materials.
    pub material: u32,
    /// How it follows the skeleton.
    pub attach: CookedAttach,
    /// Whether it casts a shadow.
    pub casts_shadows: bool,
    /// The distance from the camera, in metres, past which it is not drawn. `None` for
    /// a part drawn at any distance.
    pub visible_to: Option<f32>,
    /// How many morph weights it carries. Zero for a part with no morph targets.
    pub morph_weights: u16,
    /// What the animation needs to know it by.
    pub role: PartRole,
}

/// How a part follows the skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CookedAttach {
    /// Skinned to the joints.
    Skin,
    /// Rigid, hung from one bone.
    Bone {
        /// The bone, as an index into the bones.
        bone: u16,
        /// Translation from the bone.
        translation: [f32; 3],
        /// Rotation from the bone, as `xyzw`.
        rotation: [f32; 4],
        /// Scale.
        scale: [f32; 3],
    },
}

/// The parts the animation drives by more than the skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartRole {
    /// The body, whose morph weights are the face's expression.
    Body,
    /// The lashes, whose two morph weights follow the lids.
    Lashes,
    /// Anything else.
    Other,
}

/// A triangle mesh.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CookedMesh {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Normals.
    pub normals: Vec<[f32; 3]>,
    /// Tangents with their sign in `w`. Empty when the mesh has none.
    pub tangents: Vec<[f32; 4]>,
    /// Texture coordinates. Empty when the mesh has none.
    pub uvs: Vec<[f32; 2]>,
    /// Vertex colours, linear. Empty when the mesh has none.
    pub colors: Vec<[f32; 4]>,
    /// The four joints of each vertex. Empty for a rigid mesh.
    pub joint_indices: Vec<[u16; 4]>,
    /// Their weights. Empty for a rigid mesh.
    pub joint_weights: Vec<[f32; 4]>,
    /// Three indices a triangle.
    pub indices: Vec<u32>,
    /// Morph targets.
    pub morphs: Vec<CookedMorph>,
}

/// One morph target of a mesh: a difference for every vertex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedMorph {
    /// Its name, such as `eyeBlinkLeft`.
    pub name: String,
    /// How far each position moves.
    pub positions: Vec<[f32; 3]>,
    /// How far each normal moves.
    pub normals: Vec<[f32; 3]>,
}

/// How a map's texels are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapEncoding {
    /// Four bytes a texel: red, green, blue and alpha. Every adapter samples it.
    #[default]
    Rgba8,
    /// BC7, sixteen bytes a block of four by four texels, which is a byte a texel.
    /// Desktop adapters sample it; phones do not.
    Bc7,
}

impl MapEncoding {
    /// The bytes of one level `width` by `height` texels.
    #[must_use]
    pub const fn level_bytes(self, width: u32, height: u32) -> usize {
        match self {
            Self::Rgba8 => width as usize * height as usize * 4,
            Self::Bc7 => width.div_ceil(4) as usize * height.div_ceil(4) as usize * 16,
        }
    }
}

impl CookedImage {
    /// The size of level `level` in texels; a side stops halving at one.
    #[must_use]
    pub fn level_size(&self, level: u32) -> (u32, u32) {
        let side = |side: u32| side.checked_shr(level).unwrap_or(0).max(1);
        (side(self.width), side(self.height))
    }

    /// The bytes `data` holds when every level is there.
    #[must_use]
    pub fn expected_bytes(&self) -> usize {
        (0..self.mip_levels.max(1))
            .map(|level| {
                let (width, height) = self.level_size(level);
                self.encoding.level_bytes(width, height)
            })
            .sum()
    }
}

/// A map with its mips and how it is sampled.
#[allow(
    clippy::struct_excessive_bools,
    reason = "it mirrors Bevy's own type, whose switches are independent of one another"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookedImage {
    /// Width of the first level in pixels.
    pub width: u32,
    /// Height of the first level in pixels.
    pub height: u32,
    /// Whether the bytes are sRGB colour or plain data.
    pub srgb: bool,
    /// How many levels `data` holds, the first included.
    pub mip_levels: u32,
    /// How `data` holds its texels.
    pub encoding: MapEncoding,
    /// The texels in `encoding`, level after level.
    pub data: Vec<u8>,
    /// Whether it repeats along `u`.
    pub repeat_u: bool,
    /// Whether it repeats along `v`.
    pub repeat_v: bool,
    /// Whether it is filtered, between texels and between levels, or read to the nearest.
    pub filtered: bool,
    /// The largest anisotropy to sample it with.
    pub anisotropy: u16,
}

/// A material: Bevy's standard one, and which of the people's shaders extends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedMaterial {
    /// The shader over the standard material.
    pub kind: MaterialKind,
    /// The standard material's values.
    pub base: CookedStandard,
}

/// Which shader a material is drawn with, and that shader's own values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaterialKind {
    /// Bevy's standard material alone.
    Standard,
    /// Skin.
    Skin {
        /// Melanin, scatter, vellus sheen and pore relief.
        params: [f32; 4],
    },
    /// Hair.
    Hair {
        /// Anisotropy, strand jitter, root darkening and back light.
        params: [f32; 4],
        /// Linear pigment, and in `w` whether card edges are soft.
        tint: [f32; 4],
    },
    /// Eye.
    Eye {
        /// Refraction depth and iris radius.
        params: [f32; 4],
    },
    /// Cloth.
    Cloth {
        /// Sheen strength.
        params: [f32; 4],
    },
}

/// How a material's alpha is used.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CookedAlpha {
    /// Ignored.
    Opaque,
    /// Cut out below a threshold.
    Mask(f32),
    /// Blended.
    Blend,
    /// Blended, with colour already multiplied by alpha.
    Premultiplied,
    /// Cut out by coverage.
    AlphaToCoverage,
    /// Added.
    Add,
    /// Multiplied.
    Multiply,
}

/// The values of a Bevy standard material that a person's parts set.
///
/// A field Bevy's material has and this has not is at Bevy's default.
#[allow(
    clippy::struct_excessive_bools,
    reason = "it mirrors Bevy's own type, whose switches are independent of one another"
)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedStandard {
    /// Base colour, linear.
    pub base_color: [f32; 4],
    /// Base colour map.
    pub base_color_texture: Option<u32>,
    /// Emissive colour, linear.
    pub emissive: [f32; 4],
    /// Emissive map.
    pub emissive_texture: Option<u32>,
    /// Perceptual roughness.
    pub perceptual_roughness: f32,
    /// Metallic.
    pub metallic: f32,
    /// Metallic and roughness map.
    pub metallic_roughness_texture: Option<u32>,
    /// Reflectance.
    pub reflectance: f32,
    /// Specular tint, linear.
    pub specular_tint: [f32; 4],
    /// Diffuse transmission.
    pub diffuse_transmission: f32,
    /// Specular transmission.
    pub specular_transmission: f32,
    /// Thickness.
    pub thickness: f32,
    /// Index of refraction.
    pub ior: f32,
    /// Attenuation distance.
    pub attenuation_distance: f32,
    /// Attenuation colour, linear.
    pub attenuation_color: [f32; 4],
    /// Normal map.
    pub normal_map_texture: Option<u32>,
    /// Whether the normal map's green is flipped.
    pub flip_normal_map_y: bool,
    /// Occlusion map.
    pub occlusion_texture: Option<u32>,
    /// Clearcoat.
    pub clearcoat: f32,
    /// Clearcoat perceptual roughness.
    pub clearcoat_perceptual_roughness: f32,
    /// Anisotropy strength.
    pub anisotropy_strength: f32,
    /// Anisotropy rotation.
    pub anisotropy_rotation: f32,
    /// Whether both faces are lit.
    pub double_sided: bool,
    /// Which face is culled: 0 none, 1 front, 2 back.
    pub cull: u8,
    /// Whether it is drawn unlit.
    pub unlit: bool,
    /// Whether fog applies.
    pub fog_enabled: bool,
    /// How alpha is used.
    pub alpha: CookedAlpha,
    /// Depth bias.
    pub depth_bias: f32,
    /// The texture transform: the 2 by 2 matrix by columns, then the translation.
    pub uv_transform: [f32; 6],
}

/// A clip retargeted onto the person's skeleton.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedClip {
    /// What it is called.
    pub name: String,
    /// Length in seconds.
    pub duration: f32,
    /// Speed over the ground its feet agree with, metres a second.
    pub speed: f32,
    /// Whether it repeats.
    pub looped: bool,
    /// How many bones a pose has.
    pub bones: u16,
    /// Poses at even intervals: for each, a rotation a bone as `xyzw`.
    pub rotations: Vec<[f32; 4]>,
    /// The pelvis's offset in each pose.
    pub pelvis_offsets: Vec<[f32; 3]>,
}

impl CookedPerson {
    /// Checks that every index in the person points at something.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] naming the first that does not.
    pub fn check(&self) -> Result<(), CookedError> {
        let index = |what, index: usize, len: usize| {
            if index < len {
                Ok(())
            } else {
                Err(CookedError::Index { what, index, len })
            }
        };
        let bones = self.bones.len();
        for bone in &self.bones {
            if let Some(parent) = bone.parent {
                index("bone", usize::from(parent), bones)?;
            }
        }
        if self.inverse_bindposes.len() != bones {
            return Err(CookedError::Index {
                what: "inverse bind pose",
                index: self.inverse_bindposes.len(),
                len: bones,
            });
        }
        for socket in &self.sockets {
            index("bone", usize::from(socket.bone), bones)?;
        }
        for part in &self.parts {
            index("mesh", part.mesh as usize, self.meshes.len())?;
            index("material", part.material as usize, self.materials.len())?;
            if let CookedAttach::Bone { bone, .. } = part.attach {
                index("bone", usize::from(bone), bones)?;
            }
        }
        for material in &self.materials {
            let base = &material.base;
            for texture in [
                base.base_color_texture,
                base.emissive_texture,
                base.metallic_roughness_texture,
                base.normal_map_texture,
                base.occlusion_texture,
            ]
            .into_iter()
            .flatten()
            {
                index("image", texture as usize, self.images.len())?;
            }
        }
        for (image, map) in self.images.iter().enumerate() {
            let expected = map.expected_bytes();
            if map.data.len() != expected {
                return Err(CookedError::Map {
                    image,
                    found: map.data.len(),
                    expected,
                });
            }
        }
        Ok(())
    }

    /// Reads a cooked person from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked person of this version, or when
    /// an index in it points at nothing.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (magic, rest) = bytes.split_at_checked(4).ok_or(CookedError::NotAPerson)?;
        if magic != COOKED_MAGIC {
            return Err(CookedError::NotAPerson);
        }
        let (version, frame) = rest.split_at_checked(4).ok_or(CookedError::NotAPerson)?;
        let found = u32::from_le_bytes([version[0], version[1], version[2], version[3]]);
        if found != COOKED_VERSION {
            return Err(CookedError::Version { found });
        }
        let mut stream = ruzstd::decoding::StreamingDecoder::new(frame)
            .map_err(|error| CookedError::Decompress(format!("{error:?}")))?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|error| CookedError::Decompress(error.to_string()))?;
        let person: Self =
            postcard::from_bytes(&raw).map_err(|error| CookedError::Decode(error.to_string()))?;
        person.check()?;
        Ok(person)
    }

    /// Writes the person as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the person does not encode or compress.
    #[cfg(feature = "encode")]
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        let raw =
            postcard::to_allocvec(self).map_err(|error| CookedError::Encode(error.to_string()))?;
        let frame = zstd::bulk::compress(&raw, 9)
            .map_err(|error| CookedError::Encode(error.to_string()))?;
        let mut bytes = Vec::with_capacity(8 + frame.len());
        bytes.extend_from_slice(&COOKED_MAGIC);
        bytes.extend_from_slice(&COOKED_VERSION.to_le_bytes());
        bytes.extend_from_slice(&frame);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard() -> CookedStandard {
        CookedStandard {
            base_color: [1.0; 4],
            base_color_texture: Some(0),
            emissive: [0.0; 4],
            emissive_texture: None,
            perceptual_roughness: 0.5,
            metallic: 0.0,
            metallic_roughness_texture: None,
            reflectance: 0.5,
            specular_tint: [1.0; 4],
            diffuse_transmission: 0.0,
            specular_transmission: 0.0,
            thickness: 0.0,
            ior: 1.5,
            attenuation_distance: f32::INFINITY,
            attenuation_color: [1.0; 4],
            normal_map_texture: None,
            flip_normal_map_y: false,
            occlusion_texture: None,
            clearcoat: 0.0,
            clearcoat_perceptual_roughness: 0.5,
            anisotropy_strength: 0.0,
            anisotropy_rotation: 0.0,
            double_sided: false,
            cull: 2,
            unlit: false,
            fog_enabled: true,
            alpha: CookedAlpha::Mask(0.5),
            depth_bias: 0.0,
            uv_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }

    fn person() -> CookedPerson {
        CookedPerson {
            bones: vec![
                CookedBone {
                    name: "pelvis".into(),
                    parent: None,
                    translation: [0.0, 1.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                },
                CookedBone {
                    name: "head".into(),
                    parent: Some(0),
                    translation: [0.0, 0.6, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                },
            ],
            inverse_bindposes: vec![[0.0; 16]; 2],
            sockets: Vec::new(),
            parts: vec![CookedPart {
                name: "human_body".into(),
                mesh: 0,
                material: 0,
                attach: CookedAttach::Skin,
                casts_shadows: true,
                visible_to: None,
                morph_weights: 1,
                role: PartRole::Body,
            }],
            meshes: vec![CookedMesh {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                indices: vec![0, 1, 2],
                morphs: vec![CookedMorph {
                    name: "eyeBlinkLeft".into(),
                    positions: vec![[0.0, 0.1, 0.0]; 3],
                    normals: vec![[0.0; 3]; 3],
                }],
                ..CookedMesh::default()
            }],
            materials: vec![CookedMaterial {
                kind: MaterialKind::Skin {
                    params: [0.3, 0.5, 0.2, 0.4],
                },
                base: standard(),
            }],
            images: vec![CookedImage {
                width: 2,
                height: 2,
                srgb: true,
                mip_levels: 2,
                encoding: MapEncoding::Rgba8,
                data: vec![128; 20],
                repeat_u: true,
                repeat_v: false,
                filtered: true,
                anisotropy: 8,
            }],
            morph_names: vec!["eyeBlinkLeft".into()],
            clips: vec![CookedClip {
                name: "idle".into(),
                duration: 1.0,
                speed: 0.0,
                looped: true,
                bones: 2,
                rotations: vec![[0.0, 0.0, 0.0, 1.0]; 4],
                pelvis_offsets: vec![[0.0; 3]; 2],
            }],
        }
    }

    #[cfg(feature = "encode")]
    #[test]
    fn a_person_written_is_the_person_read() {
        let person = person();
        let bytes = person.to_bytes().expect("it encodes");
        assert_eq!(bytes[..4], COOKED_MAGIC);
        assert_eq!(
            CookedPerson::from_bytes(&bytes).expect("it decodes"),
            person
        );
    }

    #[cfg(feature = "encode")]
    #[test]
    fn another_version_is_refused_by_its_number() {
        let mut bytes = person().to_bytes().expect("it encodes");
        bytes[4] = 9;
        assert!(matches!(
            CookedPerson::from_bytes(&bytes),
            Err(CookedError::Version { found: 9 })
        ));
    }

    #[test]
    fn bytes_that_are_not_a_person_are_refused() {
        assert!(matches!(
            CookedPerson::from_bytes(b"APR"),
            Err(CookedError::NotAPerson)
        ));
        assert!(matches!(
            CookedPerson::from_bytes(b"nope, not at all"),
            Err(CookedError::NotAPerson)
        ));
    }

    #[test]
    fn a_map_short_of_its_levels_is_refused() {
        let mut person = person();
        person.images[0].data.pop();
        assert!(matches!(
            person.check(),
            Err(CookedError::Map {
                image: 0,
                found: 19,
                expected: 20
            })
        ));
    }

    #[test]
    fn a_block_compressed_level_is_a_byte_a_texel_and_never_under_a_block() {
        assert_eq!(MapEncoding::Bc7.level_bytes(256, 256), 256 * 256);
        assert_eq!(MapEncoding::Bc7.level_bytes(2, 1), 16);
        assert_eq!(MapEncoding::Rgba8.level_bytes(2, 1), 8);
    }

    #[test]
    fn an_index_that_points_at_nothing_is_named() {
        let mut person = person();
        person.parts[0].material = 3;
        assert!(matches!(
            person.check(),
            Err(CookedError::Index {
                what: "material",
                index: 3,
                len: 1
            })
        ));
        let mut person = self::person();
        person.materials[0].base.base_color_texture = Some(7);
        assert!(matches!(
            person.check(),
            Err(CookedError::Index { what: "image", .. })
        ));
    }
}
