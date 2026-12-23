//! A cooked person: the files a content step writes and a game loads.
//!
//! Making a person takes the body pack, the skin bake, the tailor and a take retargeted
//! onto their skeleton. A game should need none of that. What is left when the making is
//! done is plain data in unified Ashlar containers (12-byte identifier, `u32` LE version,
//! human-readable RON manifest, and `meshopt`-encoded binary table), plus plain UTF-8 RON
//! `.person` recipes:
//!
//! - [`CookedBody`] (`.body`): a skeleton, the skin below the neck cut into pieces by
//!   region, its maps, and the clips retargeted onto it;
//! - [`CookedHead`] (`.head`): one person's head and neck on that body, with sparse
//!   quantized facial morphs, eyes, teeth, beard, and hair cuts;
//! - [`CookedGarment`] (`.garment`): what one slot of a wardrobe puts on one body, its
//!   `layer_order`, covered skin regions, and hair clip mode;
//! - [`PersonRecipe`] (`.person`): plain UTF-8 RON naming which body, head and garments
//!   compose one character.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{BodyRegionMask, BoneRole, HairClipMode, SocketId, TwistDriver};

mod body;
pub(crate) mod container;
mod garment;
mod head;
mod map;
mod person;
mod quat48;

pub use body::{BODY_EXTENSION, BODY_MAGIC, BODY_VERSION, CookedBody};
pub use garment::{CookedGarment, GARMENT_EXTENSION, GARMENT_MAGIC, GARMENT_VERSION};
pub use head::{CookedHead, HEAD_EXTENSION, HEAD_MAGIC, HEAD_VERSION};
pub use map::{MAP_EXTENSION, MAP_MAGIC, MAP_VERSION};
pub use person::{PERSON_EXTENSION, PERSON_VERSION, PersonRecipe};
pub use quat48::PackedQuat;

/// Why a cooked file was not read or written.
#[derive(Debug, Error)]
pub enum CookedError {
    /// The file is shorter than its header or does not start with the magic of its kind.
    #[error("not a cooked {what}")]
    Magic {
        /// The kind of file that was expected: `body`, `head`, `garment`, or `motion`.
        what: &'static str,
    },
    /// The file was written by another version of this crate.
    #[error("cooked {what} version {found}, and this reader takes {expected}")]
    Version {
        /// The kind of file.
        what: &'static str,
        /// The version the file names.
        found: u32,
        /// The version this reader takes.
        expected: u32,
    },
    /// A Zstandard blob did not decompress or exceeded safety limits.
    #[error("the cooked {what} did not decompress: {why}")]
    Decompress {
        /// The kind of file.
        what: &'static str,
        /// What the decoder said.
        why: String,
    },
    /// The manifest or binary table inside the file is malformed.
    #[error("the cooked {what} did not decode: {why}")]
    Decode {
        /// The kind of file.
        what: &'static str,
        /// What the decoder said.
        why: String,
    },
    /// The struct did not encode.
    #[error("the cooked file did not encode: {0}")]
    Encode(String),
    /// An index in the file points past the end of the list it indexes, or attribute lengths disagree.
    #[error("the cooked file names {what} {index} of {len}")]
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
        "map {image} of the cooked file holds {found} bytes, and its levels come to {expected}"
    )]
    Map {
        /// Which image.
        image: usize,
        /// The bytes it holds.
        found: usize,
        /// The bytes its levels come to.
        expected: usize,
    },
    /// A recipe names an empty path or a path that leaves its directory.
    #[error("the recipe names `{0}`, which is not a file beside it")]
    Name(String),
}

/// What is drawn, and what it is drawn with: the part of a body, head, or garment that is
/// meshes, materials, and maps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CookedDrawn {
    /// The parts.
    pub parts: Vec<CookedPart>,
    /// The meshes the parts name.
    pub meshes: Vec<CookedMesh>,
    /// The materials the parts name.
    pub materials: Vec<CookedMaterial>,
    /// The maps the materials name.
    pub images: Vec<CookedImage>,
    /// What of the parts hangs loose and swings behind a bone. Empty where nothing does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sways: Vec<CookedSway>,
}

/// Something that hangs loose from a bone and lags behind it: a head of hair, the hem of
/// a skirt, soft flesh.
///
/// The parts it moves each carry its shapes, named by [`sway_shape`]. Each moves the part
/// along one axis of the character as it rests: a metre where the part is loosest, less
/// where it is less loose, and not at all where it is held. A runtime keeps a weight on a
/// spring at [`Self::rest`], finds how far the bone's movement leaves it behind, and
/// gives each shape as much of that distance as lies its [`Way`], in metres.
///
/// Soft flesh has three shapes, one an axis, that take the distance either way. What
/// hangs has four, forth and back along the two level axes: it hangs round a body, so
/// each of its points goes out from the bone it hangs from and round it, never in toward
/// it, and the two ways along an axis move it differently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedSway {
    /// Its name, which its shapes' names hold.
    pub name: String,
    /// The bone it hangs from.
    pub bone: u16,
    /// Where its weight rests, in that bone's own frame: the middle of what is loose.
    pub rest: [f32; 3],
    /// How many times a second it swings to and fro when let go.
    pub rate: f32,
    /// How fast the swing dies: at 1 it comes to rest without swinging past.
    pub damping: f32,
    /// The furthest it is moved from where it rests, in metres.
    pub reach: f32,
}

/// Which way along its axis one of a sway's shapes moves what it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Either way: its weight is how far the sway is left along the axis, and below
    /// nought when that is toward the axis's other end.
    Both,
    /// Toward the positive end of the axis only.
    Forth,
    /// Toward its negative end only.
    Back,
}

impl Way {
    /// The weight of a shape that moves this way, for a sway left `along` metres along
    /// the shape's axis.
    #[must_use]
    pub const fn weight(self, along: f32) -> f32 {
        match self {
            Self::Both => along,
            Self::Forth => along.max(0.0),
            Self::Back => (-along).max(0.0),
        }
    }

    /// What stands before the axis's letter in the name of a shape that moves this way.
    const fn mark(self) -> &'static str {
        match self {
            Self::Both => "",
            Self::Forth => "+",
            Self::Back => "-",
        }
    }
}

/// The letters that end the names of a sway's shapes, in the order of the axes.
const SWAY_AXES: [&str; 3] = ["x", "y", "z"];

/// The name of the shape that moves what the sway `name` moves along `axis`, 0 to 2 for
/// the character's `x`, `y` and `z`, and `way` along it: `sway:hem:-x`, `sway:chest:y`.
///
/// # Panics
///
/// If `axis` is not one of the three.
#[must_use]
pub fn sway_shape(name: &str, axis: usize, way: Way) -> String {
    format!("sway:{name}:{}{}", way.mark(), SWAY_AXES[axis])
}

/// The sway a shape called `shape` belongs to, the axis it moves along and which way,
/// `None` for a shape that is no sway's.
#[must_use]
pub fn sway_of_shape(shape: &str) -> Option<(&str, usize, Way)> {
    let (name, end) = shape.strip_prefix("sway:")?.rsplit_once(':')?;
    let (way, letter) = if let Some(letter) = end.strip_prefix('+') {
        (Way::Forth, letter)
    } else if let Some(letter) = end.strip_prefix('-') {
        (Way::Back, letter)
    } else {
        (Way::Both, end)
    };
    let axis = SWAY_AXES.iter().position(|held| *held == letter)?;
    Some((name, axis, way))
}

impl CookedDrawn {
    /// Takes every map of `at_least` bytes or more out, to be written as a file of its
    /// own beside this one, and leaves its name in its place
    /// ([`CookedImage::shared`]). Returns each with the name it goes under.
    ///
    /// A name is the map's content, so two files that draw with the same map name one
    /// file, on disk and once loaded: the people of one body share its normal map, and
    /// two of them dyed alike share the colour map too.
    pub fn share_maps(&mut self, at_least: usize) -> Vec<(String, CookedImage)> {
        let mut out = Vec::new();
        for image in &mut self.images {
            if image.shared.is_some() || image.data.len() < at_least {
                continue;
            }
            let name = image.map_name();
            let reference = CookedImage {
                data: Vec::new(),
                shared: Some(name.clone()),
                ..image.clone()
            };
            out.push((name, std::mem::replace(image, reference)));
        }
        out
    }

    /// Thoroughly validates every part, mesh attribute stream, triangle index, joint index,
    /// morph target, material texture index, and image payload.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`], [`CookedError::Map`] or [`CookedError::Decode`] naming the
    /// first failure.
    pub fn check(&self, bones: usize) -> Result<(), CookedError> {
        for part in &self.parts {
            index("mesh", part.mesh as usize, self.meshes.len())?;
            index("material", part.material as usize, self.materials.len())?;
            if let CookedAttach::Bone { bone, .. } = part.attach {
                index("bone", usize::from(bone), bones)?;
            }
            let mesh = &self.meshes[part.mesh as usize];
            container::check_part_morphs(part, mesh)?;
        }
        for mesh in &self.meshes {
            mesh.check(bones, false)?;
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
            map.check(image)?;
        }
        for sway in &self.sways {
            index("bone", usize::from(sway.bone), bones)?;
            let sound = sway.rest.iter().all(|at| at.is_finite())
                && sway.rate.is_finite()
                && sway.rate > 0.0
                && sway.damping.is_finite()
                && sway.damping >= 0.0
                && sway.reach.is_finite()
                && sway.reach >= 0.0;
            if !sound {
                return Err(CookedError::Decode {
                    what: "sway",
                    why: format!("`{}` does not swing: {sway:?}", sway.name),
                });
            }
        }
        Ok(())
    }

    /// Takes in the parts of `other`, with what they are drawn with, and returns the
    /// index of the first of them. A map or a material equal to one already here is
    /// not held twice.
    pub fn append(&mut self, other: Self) -> usize {
        let first = self.parts.len();
        let images: Vec<u32> = other
            .images
            .into_iter()
            .map(|image| place(&mut self.images, image))
            .collect();
        let materials: Vec<u32> = other
            .materials
            .into_iter()
            .map(|mut material| {
                let base = &mut material.base;
                for texture in [
                    &mut base.base_color_texture,
                    &mut base.emissive_texture,
                    &mut base.metallic_roughness_texture,
                    &mut base.normal_map_texture,
                    &mut base.occlusion_texture,
                ]
                .into_iter()
                .flatten()
                {
                    *texture = images[*texture as usize];
                }
                place(&mut self.materials, material)
            })
            .collect();
        let meshes = count(self.meshes.len());
        self.meshes.extend(other.meshes);
        for mut part in other.parts {
            part.mesh += meshes;
            part.material = materials[part.material as usize];
            self.parts.push(part);
        }
        for sway in other.sways {
            if !self.sways.iter().any(|held| held.name == sway.name) {
                self.sways.push(sway);
            }
        }
        first
    }

    /// The parts `keep` chooses, with only the meshes, materials and maps they use.
    #[must_use]
    pub fn only(&self, keep: impl Fn(&CookedPart) -> bool) -> Self {
        let mut out = gather(
            &self.parts,
            &self.materials,
            keep,
            |mesh| self.meshes[mesh].clone(),
            |image| self.images[image].clone(),
        );
        out.sways.clone_from(&self.sways);
        out
    }

    /// The parts `keep` chooses and the others, each with only the meshes, materials and
    /// maps they use. Only what both use is copied.
    #[must_use]
    pub fn split(self, keep: impl Fn(&CookedPart) -> bool) -> (Self, Self) {
        let mut meshes: Vec<Option<CookedMesh>> = self.meshes.into_iter().map(Some).collect();
        let mut images: Vec<Option<CookedImage>> = self.images.into_iter().map(Some).collect();
        let mut shared_meshes = vec![false; meshes.len()];
        let mut shared_images = vec![false; images.len()];
        for part in self.parts.iter().filter(|part| !keep(part)) {
            shared_meshes[part.mesh as usize] = true;
            for image in textures(&mut self.materials[part.material as usize].base.clone()) {
                shared_images[*image as usize] = true;
            }
        }
        let mut kept = gather(
            &self.parts,
            &self.materials,
            &keep,
            |mesh| hand_over(&mut meshes[mesh], shared_meshes[mesh]),
            |image| hand_over(&mut images[image], shared_images[image]),
        );
        let mut rest = gather(
            &self.parts,
            &self.materials,
            |part| !keep(part),
            |mesh| hand_over(&mut meshes[mesh], false),
            |image| hand_over(&mut images[image], false),
        );
        kept.sways.clone_from(&self.sways);
        rest.sways = self.sways;
        (kept, rest)
    }
}

/// What `held` holds: a copy if it is asked for `again`, or the thing itself.
fn hand_over<T: Clone>(held: &mut Option<T>, again: bool) -> T {
    if again { held.clone() } else { held.take() }.expect("a mesh or a map is handed over once")
}

/// The maps a standard material names.
fn textures(base: &mut CookedStandard) -> impl Iterator<Item = &mut u32> {
    [
        &mut base.base_color_texture,
        &mut base.emissive_texture,
        &mut base.metallic_roughness_texture,
        &mut base.normal_map_texture,
        &mut base.occlusion_texture,
    ]
    .into_iter()
    .flatten()
}

/// The parts `keep` chooses, with the materials they use. `mesh` and `image` are asked once
/// for each of the meshes and the maps they use.
fn gather(
    parts: &[CookedPart],
    materials: &[CookedMaterial],
    keep: impl Fn(&CookedPart) -> bool,
    mut mesh: impl FnMut(usize) -> CookedMesh,
    mut image: impl FnMut(usize) -> CookedImage,
) -> CookedDrawn {
    let mut out = CookedDrawn::default();
    let (mut meshes, mut worn, mut images) = (Vec::new(), Vec::new(), Vec::new());
    let at = |seen: &mut Vec<(u32, u32)>, old: u32, len: usize| {
        if let Some((_, new)) = seen.iter().find(|(was, _)| *was == old) {
            (*new, false)
        } else {
            let new = count(len);
            seen.push((old, new));
            (new, true)
        }
    };
    for part in parts.iter().filter(|part| keep(part)) {
        let mut part = part.clone();
        let (to, new) = at(&mut meshes, part.mesh, out.meshes.len());
        if new {
            out.meshes.push(mesh(part.mesh as usize));
        }
        part.mesh = to;
        let (to, new) = at(&mut worn, part.material, out.materials.len());
        if new {
            let mut cooked = materials[part.material as usize].clone();
            for texture in textures(&mut cooked.base) {
                let (to, new) = at(&mut images, *texture, out.images.len());
                if new {
                    out.images.push(image(*texture as usize));
                }
                *texture = to;
            }
            out.materials.push(cooked);
        }
        part.material = to;
        out.parts.push(part);
    }
    out
}

/// The index of `item` in `list`, pushed there if it is not there yet.
fn place<T: PartialEq>(list: &mut Vec<T>, item: T) -> u32 {
    if let Some(at) = list.iter().position(|held| *held == item) {
        count(at)
    } else {
        list.push(item);
        count(list.len() - 1)
    }
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

pub(crate) fn index(what: &'static str, index: usize, len: usize) -> Result<(), CookedError> {
    if index < len {
        Ok(())
    } else {
        Err(CookedError::Index { what, index, len })
    }
}

/// Validate topological bone parent ordering (parents must precede children, preventing cycles).
pub(crate) fn check_skeleton(bones: &[CookedBone]) -> Result<(), CookedError> {
    let total = bones.len();
    for (i, bone) in bones.iter().enumerate() {
        if let Some(parent) = bone.parent {
            let p = usize::from(parent);
            index("bone", p, total)?;
            if p >= i {
                return Err(CookedError::Decode {
                    what: "skeleton",
                    why: format!(
                        "bone {i} (`{}`) references non-ancestor parent {p}",
                        bone.name
                    ),
                });
            }
        }
    }
    Ok(())
}

/// Validate clip frame/bone/duration consistency.
pub(crate) fn check_clips(clips: &[CookedClip], bones: usize) -> Result<(), CookedError> {
    for clip in clips {
        if bones > 0 && usize::from(clip.bones) != bones {
            return Err(CookedError::Index {
                what: "clip bones",
                index: usize::from(clip.bones),
                len: bones,
            });
        }
        if !clip.duration.is_finite() || clip.duration < 0.0 || !clip.speed.is_finite() {
            return Err(CookedError::Decode {
                what: "clip",
                why: format!("clip `{}` has invalid duration or speed", clip.name),
            });
        }
        let expected_rots = clip
            .pelvis_offsets
            .len()
            .checked_mul(usize::from(clip.bones))
            .ok_or_else(|| CookedError::Decode {
                what: "clip",
                why: "clip rotation count overflow".into(),
            })?;
        if clip.rotations.len() != expected_rots {
            return Err(CookedError::Index {
                what: "clip rotation",
                index: clip.rotations.len(),
                len: expected_rots,
            });
        }
        if !clip.travel.is_empty() && clip.travel.len() != clip.pelvis_offsets.len() {
            return Err(CookedError::Index {
                what: "clip travel",
                index: clip.travel.len(),
                len: clip.pelvis_offsets.len(),
            });
        }
        if !clip.contacts.is_empty() && clip.contacts.len() != clip.pelvis_offsets.len() {
            return Err(CookedError::Index {
                what: "clip contacts",
                index: clip.contacts.len(),
                len: clip.pelvis_offsets.len(),
            });
        }
        for track in &clip.shapes {
            if track.weights.len() != clip.pelvis_offsets.len() {
                return Err(CookedError::Index {
                    what: "clip shape weights",
                    index: track.weights.len(),
                    len: clip.pelvis_offsets.len(),
                });
            }
            if track.name.is_empty() || track.weights.iter().any(|weight| !weight.is_finite()) {
                return Err(CookedError::Decode {
                    what: "clip",
                    why: format!(
                        "clip `{}` has a shape with no name or a weight that is not a number",
                        clip.name
                    ),
                });
            }
        }
    }
    Ok(())
}

/// A piece of a person drawn past street detail: what one or more parts of a body, a
/// head or a garment come to further off, fewer triangles coloured at their vertices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedDistant {
    /// When it is drawn, by what the person wears, as the parts it stands for are.
    pub shown: Shown,
    /// Whether it is the body's skin, coloured from the body's maps.
    pub skin: bool,
    /// The piece at each level, nearest first. Each mesh has positions, normals, linear
    /// colours and the joints and their weights, and no texture coordinates.
    pub levels: Vec<CookedMesh>,
}

impl CookedDistant {
    /// Checks that every level's indices point at its vertices and its joints at the
    /// body's `bones`, and that every vertex has what the others have.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Decode`] naming the first mismatch.
    pub fn check(&self, bones: usize) -> Result<(), CookedError> {
        for mesh in &self.levels {
            mesh.check(bones, true)?;
        }
        Ok(())
    }
}

/// Checks every piece of `distant` against `bones`.
pub(crate) fn check_distant(distant: &[CookedDistant], bones: usize) -> Result<(), CookedError> {
    distant.iter().try_for_each(|piece| piece.check(bones))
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
    /// What the bone is, as its pack declares. `None` for a bone the pack gives no role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<BoneRole>,
    /// The roll a twist bone takes of another bone's, as its pack declares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<TwistDriver>,
}

/// The bone a cooked clip's pelvis offset moves: the bone whose role is
/// [`BoneRole::Pelvis`], or one whose name says it is the pelvis, or failing both the
/// first bone with no parent.
#[must_use]
pub fn motion_bone(bones: &[CookedBone]) -> Option<usize> {
    let pelvis = |role: Option<&BoneRole>| role == Some(&BoneRole::Pelvis);
    bones
        .iter()
        .position(|bone| pelvis(bone.role.as_ref()))
        .or_else(|| {
            bones
                .iter()
                .position(|bone| pelvis(crate::infer_bone_role(&bone.name).as_ref()))
        })
        .or_else(|| bones.iter().position(|bone| bone.parent.is_none()))
}

/// A place on the skeleton where a game can attach something.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedSocket {
    /// The socket's name, as its pack names it, such as `socket_hand_grip_r` or
    /// `socket_tail_tip`.
    pub name: String,
    /// Which of the standard sockets it is, if it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<SocketId>,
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
    /// When it is drawn, by what the person wears.
    pub shown: Shown,
}

/// When a part is drawn, by what the person wears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shown {
    /// Always: a garment, the face, the eyes.
    #[default]
    Always,
    /// A piece of the body's skin, drawn unless what is worn covers every region in it.
    Uncovered(BodyRegionMask),
    /// Hair cut for headgear that clips it this way, drawn when what is worn clips the
    /// hair this way, or when it is the nearest cut there is.
    Hair(HairClipMode),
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

/// What a part of a person's face and head is, for a game that draws one of them in its
/// own way. [`CookedPart::head_feature`] tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HeadFeature {
    /// Skin: the head's and the neck's, and the body's pieces.
    Skin,
    /// The eyeballs, with their irises, drawn in [`MaterialKind::Eye`].
    Eyes,
    /// The thin wet line along the lower lids, blended over the eyes.
    TearLine,
    /// The lashes.
    Lashes,
    /// The eyebrows.
    Brows,
    /// The hair's shell, in every cut of it.
    Hair,
    /// The hair's cards over the shell, cut out by their alpha.
    HairCards,
    /// A beard's shell.
    Beard,
    /// A beard's cards.
    BeardCards,
    /// The inside of the mouth: teeth and tongue, darkened the further in they are.
    Mouth,
}

/// The names the cook gives the parts of a person it makes, and the words in part names
/// that the cook and the runtime read.
///
/// The cook names its parts from these and [`CookedPart::head_feature`] reads them, so a
/// part the cook names is always told apart. The mouth's names are the canonical pack's
/// own, which the cook keeps.
pub mod part_names {
    /// The whole skin of a body before it is cut into pieces.
    pub const BODY: &str = "human_body";
    /// The skin of the head and the neck, the piece a head file carries.
    pub const HEAD: &str = "human_head";
    /// The eyeballs.
    pub const EYES: &str = "human_eyes";
    /// The lashes.
    pub const EYELASHES: &str = "human_eyelashes";
    /// The wet line along the lower lids.
    pub const TEAR_LINE: &str = "human_tear_meniscus";
    /// The eyebrows.
    pub const EYEBROWS: &str = "human_eyebrows";
    /// The hair's shell, in every cut of it.
    pub const HAIR: &str = "human_hair";
    /// The hair's cards.
    pub const HAIR_CARDS: &str = "human_hair_cards";
    /// A beard's shell.
    pub const BEARD: &str = "human_beard";
    /// A beard's cards.
    pub const BEARD_CARDS: &str = "human_beard_cards";
    /// The teeth, as the canonical pack names them.
    pub const TEETH: &str = "teeth";
    /// The tongue, as the canonical pack names it.
    pub const TONGUE: &str = "tongue";

    /// The word in the name of every part made of cards.
    pub const CARDS: &str = "cards";
    /// Words in the names of the small parts of a face, a few pixels at ten metres.
    pub const FACE_DETAIL: [&str; 5] = ["eyelashes", "tear", "eyebrows", "teeth", "tongue"];
    /// Words in the names of a garment's small trims: buttons, buckles, laces.
    pub const TRIM: [&str; 6] = ["fasteners", "buckle", "laces", "binding", "stud", "band"];
    /// Words in the names of the parts whose shadows a thin-shadow detail drops: the eyes,
    /// the small parts of a face, the cards, and the trims.
    pub const THIN_SHADOW: [&str; 13] = [
        "eyes",
        FACE_DETAIL[0],
        FACE_DETAIL[1],
        FACE_DETAIL[2],
        FACE_DETAIL[3],
        FACE_DETAIL[4],
        CARDS,
        TRIM[0],
        TRIM[1],
        TRIM[2],
        TRIM[3],
        TRIM[4],
        TRIM[5],
    ];
}

/// Each name in [`part_names`] the cook gives a part of a head or a body, and its feature.
const HEAD_PART_NAMES: [(&str, HeadFeature); 12] = [
    (part_names::BODY, HeadFeature::Skin),
    (part_names::HEAD, HeadFeature::Skin),
    (part_names::EYES, HeadFeature::Eyes),
    (part_names::EYELASHES, HeadFeature::Lashes),
    (part_names::TEAR_LINE, HeadFeature::TearLine),
    (part_names::EYEBROWS, HeadFeature::Brows),
    (part_names::HAIR, HeadFeature::Hair),
    (part_names::HAIR_CARDS, HeadFeature::HairCards),
    (part_names::BEARD, HeadFeature::Beard),
    (part_names::BEARD_CARDS, HeadFeature::BeardCards),
    (part_names::TEETH, HeadFeature::Mouth),
    (part_names::TONGUE, HeadFeature::Mouth),
];

impl HeadFeature {
    /// The feature of the part the cook names `name`, one of [`part_names`]; `None` for any
    /// other name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        HEAD_PART_NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, feature)| *feature)
    }
}

impl CookedPart {
    /// Which feature of a person's head this part is, or `None` for one that is none of
    /// them: a garment's part, a part a species grows such as a tusk, or a part of a
    /// character cooked whole.
    ///
    /// A part the cook names, one of [`part_names`], is told by its name
    /// ([`HeadFeature::named`]). Any other is told by its [`role`](Self::role) and by
    /// [`Shown`]: the lashes, a cut of hair, a piece of skin. A garment's parts are named
    /// for their garment and are not asked.
    #[must_use]
    pub fn head_feature(&self) -> Option<HeadFeature> {
        if let Some(feature) = HeadFeature::named(&self.name) {
            return Some(feature);
        }
        if self.role == PartRole::Lashes {
            return Some(HeadFeature::Lashes);
        }
        match self.shown {
            Shown::Hair(_) => Some(HeadFeature::Hair),
            Shown::Uncovered(_) => Some(HeadFeature::Skin),
            Shown::Always if self.role == PartRole::Body => Some(HeadFeature::Skin),
            Shown::Always => None,
        }
    }
}

/// The parts the animation drives by more than the skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartRole {
    /// The skin that carries the face's shapes, whose morph weights are its expression:
    /// the head's.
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

impl CookedMesh {
    /// Validate vertex attribute lengths, triangle index bounds, joint bounds, and morphs.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Decode`] naming the first failure.
    pub fn check(&self, bones: usize, distant: bool) -> Result<(), CookedError> {
        let vertices = self.positions.len();
        let what = if distant { "distant vertex" } else { "vertex" };
        if self.normals.len() != vertices {
            return Err(CookedError::Index {
                what,
                index: self.normals.len(),
                len: vertices,
            });
        }
        if distant {
            for len in [
                self.colors.len(),
                self.joint_indices.len(),
                self.joint_weights.len(),
            ] {
                if len != vertices {
                    return Err(CookedError::Index {
                        what: "distant vertex",
                        index: len,
                        len: vertices,
                    });
                }
            }
        } else {
            for len in [
                self.tangents.len(),
                self.uvs.len(),
                self.colors.len(),
                self.joint_indices.len(),
                self.joint_weights.len(),
            ] {
                if len != 0 && len != vertices {
                    return Err(CookedError::Index {
                        what,
                        index: len,
                        len: vertices,
                    });
                }
            }
            if self.joint_indices.is_empty() != self.joint_weights.is_empty() {
                return Err(CookedError::Index {
                    what: "skin weights",
                    index: self.joint_weights.len(),
                    len: self.joint_indices.len(),
                });
            }
        }
        if !self.indices.len().is_multiple_of(3) {
            return Err(CookedError::Decode {
                what: "mesh",
                why: format!("index count {} is not a multiple of 3", self.indices.len()),
            });
        }
        if let Some(&vertex) = self.indices.iter().max() {
            index(what, vertex as usize, vertices)?;
        }
        if bones > 0
            && let Some(&joint) = self.joint_indices.iter().flatten().max()
        {
            index("bone", usize::from(joint), bones)?;
        }
        for morph in &self.morphs {
            if morph.positions.len() != vertices || morph.normals.len() != vertices {
                return Err(CookedError::Index {
                    what: "morph vertex",
                    index: morph.positions.len().max(morph.normals.len()),
                    len: vertices,
                });
            }
        }
        Ok(())
    }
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
    /// BC7, sixteen bytes a block of four by four texels (sRGB or linear RGBA).
    Bc7,
    /// BC5, sixteen bytes a block of four by four texels (two-channel tangent-space normals).
    Bc5,
}

impl MapEncoding {
    /// The bytes of one level `width` by `height` texels.
    #[must_use]
    pub const fn level_bytes(self, width: u32, height: u32) -> usize {
        match self {
            Self::Rgba8 => width as usize * height as usize * 4,
            Self::Bc7 | Self::Bc5 => width.div_ceil(4) as usize * height.div_ceil(4) as usize * 16,
        }
    }
}

impl CookedImage {
    /// A map of `data`, its levels one after another in `encoding`.
    #[must_use]
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    pub fn inline(
        width: u32,
        height: u32,
        srgb: bool,
        mip_levels: u32,
        encoding: MapEncoding,
        data: Vec<u8>,
        repeat_u: bool,
        repeat_v: bool,
        filtered: bool,
        anisotropy: u16,
    ) -> Self {
        Self {
            width,
            height,
            srgb,
            mip_levels,
            encoding,
            data,
            repeat_u,
            repeat_v,
            filtered,
            anisotropy,
            shared: None,
        }
    }

    /// Maximum valid mip count for `(self.width, self.height)`.
    #[must_use]
    pub const fn max_mip_levels(&self) -> u32 {
        let side = if self.width >= self.height {
            self.width
        } else {
            self.height
        };
        if side == 0 { 0 } else { side.ilog2() + 1 }
    }

    /// The size of level `level` in texels; a side stops halving at one.
    #[must_use]
    pub fn level_size(&self, level: u32) -> (u32, u32) {
        let side = |side: u32| side.checked_shr(level).unwrap_or(0).max(1);
        (side(self.width), side(self.height))
    }

    /// The bytes `data` holds when every level is present (capped to valid mip count to
    /// prevent `u32::MAX` loop `DoS`).
    #[must_use]
    pub fn expected_bytes(&self) -> usize {
        if self.width == 0 || self.height == 0 {
            return 0;
        }
        let max_levels = self.max_mip_levels();
        let levels = self.mip_levels.clamp(1, max_levels);
        (0..levels)
            .map(|level| {
                let (width, height) = self.level_size(level);
                self.encoding.level_bytes(width, height)
            })
            .sum()
    }

    /// Checks the size, the count of levels and that `data` holds the bytes they come to.
    ///
    /// # Errors
    ///
    /// [`CookedError::Map`].
    pub fn check(&self, image: usize) -> Result<(), CookedError> {
        if let Some(name) = &self.shared {
            // A file beside this one and nowhere else, and no texels here.
            let plain = name.strip_suffix(".map").is_some_and(|stem| {
                !stem.is_empty() && stem.bytes().all(|byte| byte.is_ascii_alphanumeric())
            });
            if !plain || !self.data.is_empty() {
                return Err(CookedError::Decode {
                    what: "map",
                    why: format!("map {image} is not held in a map file beside this one: `{name}`"),
                });
            }
            return Ok(());
        }
        let max_levels = self.max_mip_levels();
        if self.width == 0 || self.height == 0 || self.mip_levels > max_levels {
            return Err(CookedError::Map {
                image,
                found: self.data.len(),
                expected: self.expected_bytes(),
            });
        }
        let expected = self.expected_bytes();
        if self.data.len() != expected {
            return Err(CookedError::Map {
                image,
                found: self.data.len(),
                expected,
            });
        }
        Ok(())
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
    /// How texels are encoded.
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
    /// The map file beside this one that holds the texels, such as
    /// `3f9c2a7be01d4c55.map`, when the map is shared between files
    /// ([`CookedDrawn::share_maps`]). `data` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
}

/// A material: Bevy's standard one, and which of the people's shaders extends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedMaterial {
    /// The shader over the standard material.
    pub kind: MaterialKind,
    /// The standard material's values.
    pub base: CookedStandard,
}

impl CookedMaterial {
    /// Whether it is hair whose cards end in soft edges: a [`MaterialKind::Hair`] with
    /// `tint[3]` above 0.5, on a part cut out by [`CookedAlpha::Mask`]. The people's hair
    /// shader then compares the alpha with a hashed threshold and thins each card towards
    /// its tip; see [`MaterialKind::Hair`]. A hair material that is not masked is never
    /// cut, so it has no edges to soften.
    #[must_use]
    pub fn soft_hair_edges(&self) -> bool {
        matches!(self.kind, MaterialKind::Hair { tint, .. } if tint[3] > 0.5)
            && matches!(self.base.alpha, CookedAlpha::Mask(_))
    }

    /// Whether it is hair made elsewhere: a [`MaterialKind::Hair`] with `tint[3]` at
    /// [`HAIR_MADE_ELSEWHERE`]. Its cards lie wherever their maker put them in the map, so
    /// the people's hair shader reads nothing from where `v` stands, and it lights each
    /// card by the normals it was cooked with whichever way the card faces.
    #[must_use]
    pub fn hair_made_elsewhere(&self) -> bool {
        matches!(self.kind, MaterialKind::Hair { tint, .. } if tint[3] > 1.5)
    }

    /// The cut-off a masked part is cut at, `None` for a part that is not masked.
    #[must_use]
    pub const fn alpha_cutoff(&self) -> Option<f32> {
        match self.base.alpha {
            CookedAlpha::Mask(cutoff) => Some(cutoff),
            _ => None,
        }
    }
}

/// Which shader a material is drawn with, and that shader's own values.
///
/// Every kind is drawn over the standard material in [`CookedMaterial::base`]: its base
/// colour and maps are the surface's colour, and the values here only shade it. Each
/// array is four numbers, mostly in `0..=1`; a slot not named below is unused.
///
/// More kinds may come, so a match on it outside this crate has a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MaterialKind {
    /// Bevy's standard material alone: a buckle, a boot, a character cooked whole.
    Standard,
    /// Skin.
    Skin {
        /// `[melanin, scatter, vellus_sheen, pore_relief]`. Melanin and scatter say how
        /// much red light spreads under the surface, sheen is the fine hair's glow at
        /// grazing angles, and pore relief the close-up pores on the specular. The skin
        /// under hair is baked with a roughness near 1 and is drawn matte.
        params: [f32; 4],
    },
    /// Hair: a scalp's hair, its cards, a beard.
    ///
    /// The strands run along the `V` coordinate, from the root at `v = 0` to the tip at
    /// `v = 1`, and the tangent lies across them. [`CookedStandard::alpha`] says how the
    /// base colour's alpha is used: cards are cut out by it, with [`CookedAlpha::Mask`],
    /// and a beard is blended. Only a masked part is cut.
    Hair {
        /// `[anisotropy, strand_jitter, root_darkening, back_light]`: the strength of the
        /// highlight stretched across the strands, how much each strand's angle varies,
        /// how much darker the roots are towards `v = 0`, and how much light from behind
        /// passes through the outer strands.
        params: [f32; 4],
        /// `rgb` is the hair's linear pigment, the colour light behind it comes through
        /// in; the colour seen is the base colour. `w` above 0.5 asks for soft edges on a
        /// masked part: the alpha is compared with a hashed threshold that changes each
        /// frame, not with the mask's cutoff, and it falls by up to 0.9 over the last half of the card,
        /// `1 - 0.9 * smoothstep(0.45, 1.0, v)`, so a lock ends in wisps. A prepass or
        /// shadow pass has to cut the same texels. `w` at 0 is a hard cut at the cutoff.
        /// [`CookedMaterial::soft_hair_edges`] is this rule.
        ///
        /// `w` at [`HAIR_MADE_ELSEWHERE`] is hair that was not made here, and it breaks
        /// what is said above of `v`. Its edges are soft too, but by the map's own alpha
        /// alone: the cards are not thinned towards `v = 1` and the roots are not
        /// darkened towards `v = 0`, whatever `params` asks. The edge is where the mask's
        /// cutoff has it: the alpha is taken from nothing at six tenths of the cutoff to
        /// whole at fourteen tenths of it, `smoothstep(0.6 * cutoff, 1.4 * cutoff, alpha)`,
        /// before it is compared with the hashed threshold. A wider band breaks a strand
        /// a pixel or two across into specks.
        /// [`CookedMaterial::hair_made_elsewhere`] is this rule.
        tint: [f32; 4],
    },
    /// An eye: the eyeball, its iris and its white, drawn with a wet coat.
    Eye {
        /// `[refraction_depth, iris_radius, _, _]`. The iris is a disc of `iris_radius`
        /// round `uv = (0.5, 0.5)`, in the map's UV, and it is drawn recessed behind the
        /// cornea by `refraction_depth`, also in UV.
        params: [f32; 4],
    },
    /// Cloth.
    Cloth {
        /// `[sheen, _, _, _]`: how bright the fibres glow at grazing angles, scaled by the
        /// light on the cloth.
        params: [f32; 4],
    },
}

/// [`MaterialKind::Hair`]'s `tint[3]` for a head of hair that was made elsewhere and cooked
/// from a pack's own cards.
///
/// Such cards lie in an atlas, each in a tile of its own, so `v` does not run from a root
/// at 0 to a tip at 1, and the map's alpha already thins each card to its tip. The cook
/// gives the cards the normals of the mass of hair they make up, so a card is lit by them
/// from either side.
pub const HAIR_MADE_ELSEWHERE: f32 = 2.0;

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
    /// For a clip played once that travels, how far along the ground its body has gone at
    /// each pose, metres straight ahead from the first; empty for any other.
    pub travel: Vec<f32>,
    /// Which feet the take that made it has down at each pose, left then right, as the
    /// motion model reported them; empty when it reported none.
    pub contacts: Vec<[bool; 2]>,
    /// The shapes the clip moves, a face's smile or blink, each with a weight a pose.
    /// Empty for a clip that moves bones alone.
    #[serde(default)]
    pub shapes: Vec<CookedShapeTrack>,
}

/// One shape's weights over a clip: how far a morph target of that name is in at each
/// pose. A part that has a shape of the name is given the weight; one that has none is
/// left as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CookedShapeTrack {
    /// The shape's name, as the meshes name it: `mouthSmileLeft`.
    pub name: String,
    /// Its weight at each pose of the clip.
    pub weights: Vec<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sways_shapes_are_named_by_their_axis_and_their_way() {
        assert_eq!(sway_shape("chest", 1, Way::Both), "sway:chest:y");
        assert_eq!(sway_shape("hem", 0, Way::Back), "sway:hem:-x");
        assert_eq!(sway_of_shape("sway:hem:+z"), Some(("hem", 2, Way::Forth)));
        assert_eq!(sway_of_shape("sway:hem:-x"), Some(("hem", 0, Way::Back)));
        assert_eq!(sway_of_shape("sway:chest:y"), Some(("chest", 1, Way::Both)));
        assert_eq!(sway_of_shape("sway:hem:+w"), None);
        assert_eq!(sway_of_shape("eyeBlinkLeft"), None);
        // A shape takes as much of the distance as lies its way, and none the other.
        assert!((Way::Both.weight(-0.02) + 0.02).abs() < 1e-9);
        assert!((Way::Back.weight(-0.02) - 0.02).abs() < 1e-9);
        assert!(Way::Forth.weight(-0.02).abs() < 1e-9);
        assert!(Way::Back.weight(0.02).abs() < 1e-9);
    }

    #[test]
    fn soft_hair_edges_are_hair_asking_for_them_on_a_masked_part() {
        let hair = |w: f32, alpha| CookedMaterial {
            kind: MaterialKind::Hair {
                params: [0.5; 4],
                tint: [0.1, 0.1, 0.1, w],
            },
            base: CookedStandard {
                alpha,
                ..standard()
            },
        };
        assert!(hair(1.0, CookedAlpha::Mask(0.5)).soft_hair_edges());
        assert!(!hair(0.0, CookedAlpha::Mask(0.5)).soft_hair_edges());
        assert!(
            !hair(1.0, CookedAlpha::Blend).soft_hair_edges(),
            "a blended beard is never cut"
        );
        let skin = CookedMaterial {
            kind: MaterialKind::Skin { params: [1.0; 4] },
            base: standard(),
        };
        assert!(!skin.soft_hair_edges());
        let elsewhere = hair(HAIR_MADE_ELSEWHERE, CookedAlpha::Mask(0.27));
        assert!(elsewhere.soft_hair_edges() && elsewhere.hair_made_elsewhere());
        assert!(!hair(1.0, CookedAlpha::Mask(0.5)).hair_made_elsewhere());
        assert!(!skin.hair_made_elsewhere());
        assert_eq!(skin.alpha_cutoff(), Some(0.5));
        assert_eq!(hair(1.0, CookedAlpha::Blend).alpha_cutoff(), None);
    }

    #[test]
    fn the_parts_the_cook_makes_are_told_apart_by_feature() {
        let part = |name: &str, role, shown| CookedPart {
            name: name.to_owned(),
            mesh: 0,
            material: 0,
            attach: CookedAttach::Skin,
            casts_shadows: true,
            visible_to: None,
            morph_weights: 0,
            role,
            shown,
        };
        let other = |name: &str| part(name, PartRole::Other, Shown::Always);
        let head = Shown::Uncovered(BodyRegionMask::HEAD_AND_NECK);
        for (found, wanted) in [
            (
                part("human_head", PartRole::Body, head),
                Some(HeadFeature::Skin),
            ),
            (
                part("human_body", PartRole::Body, Shown::Always),
                Some(HeadFeature::Skin),
            ),
            (other("human_eyes"), Some(HeadFeature::Eyes)),
            (
                part("human_eyelashes", PartRole::Lashes, Shown::Always),
                Some(HeadFeature::Lashes),
            ),
            (other("human_tear_meniscus"), Some(HeadFeature::TearLine)),
            (other("human_eyebrows"), Some(HeadFeature::Brows)),
            (other("human_hair"), Some(HeadFeature::Hair)),
            (
                part(
                    "human_hair",
                    PartRole::Other,
                    Shown::Hair(HairClipMode::UnderBrim),
                ),
                Some(HeadFeature::Hair),
            ),
            (other("human_hair_cards"), Some(HeadFeature::HairCards)),
            (other("human_beard"), Some(HeadFeature::Beard)),
            (other("human_beard_cards"), Some(HeadFeature::BeardCards)),
            (other("teeth"), Some(HeadFeature::Mouth)),
            (other("tongue"), Some(HeadFeature::Mouth)),
            (other("tusk"), None),
            (other("linen_tunic_upper"), None),
            (
                part("human_body_hips", PartRole::Other, head),
                Some(HeadFeature::Skin),
            ),
        ] {
            assert_eq!(found.head_feature(), wanted, "{}", found.name);
        }
        assert_eq!(
            HeadFeature::named("human_body_hips"),
            None,
            "a skin piece is told by being skin, not by a name of its own"
        );
    }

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

    fn drawn() -> CookedDrawn {
        CookedDrawn {
            parts: vec![CookedPart {
                name: "human_body".into(),
                mesh: 0,
                material: 0,
                attach: CookedAttach::Skin,
                casts_shadows: true,
                visible_to: None,
                morph_weights: 1,
                role: PartRole::Body,
                shown: Shown::Always,
            }],
            meshes: vec![CookedMesh {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                tangents: vec![
                    [1.0, 0.0, 0.0, 1.0],
                    [0.6, 0.8, 0.0, -1.0],
                    [0.0, 1.0, 0.0, 1.0],
                ],
                uvs: vec![[0.0, 0.0], [0.25, 0.5], [0.75, 1.0]],
                joint_indices: vec![[0, 1, 0, 0], [1, 0, 0, 0], [0, 0, 0, 0]],
                joint_weights: vec![[0.75, 0.25, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [1.0; 4]],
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
            images: vec![CookedImage::inline(
                2,
                2,
                true,
                2,
                MapEncoding::Rgba8,
                vec![128; 20],
                true,
                false,
                true,
                8,
            )],
            sways: Vec::new(),
        }
    }

    fn distant() -> CookedDistant {
        CookedDistant {
            shown: Shown::Uncovered(BodyRegionMask::UPPER_LEGS),
            skin: true,
            levels: vec![CookedMesh {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                colors: vec![[0.5, 0.4, 0.3, 1.0]; 3],
                joint_indices: vec![[1, 0, 0, 0]; 3],
                joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
                indices: vec![0, 1, 2],
                ..CookedMesh::default()
            }],
        }
    }

    fn body() -> CookedBody {
        CookedBody {
            bones: vec![
                CookedBone {
                    name: "pelvis".into(),
                    parent: None,
                    translation: [0.0, 1.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                },
                CookedBone {
                    name: "head".into(),
                    parent: Some(0),
                    translation: [0.0, 0.6, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                },
            ],
            inverse_bindposes: vec![[0.0; 16]; 2],
            sockets: Vec::new(),
            envelope_hash: 0,
            drawn: drawn(),
            clips: vec![CookedClip {
                name: "idle".into(),
                duration: 1.0,
                speed: 0.0,
                looped: true,
                bones: 2,
                // The pelvis turns and the head holds still, on the codec's own lattice so
                // the clip reads back equal.
                rotations: [0.0_f32, 0.2, 0.0]
                    .iter()
                    .flat_map(|&turn| {
                        [
                            glam::Quat::from_rotation_y(turn),
                            glam::Quat::from_rotation_x(0.1),
                        ]
                        .map(|q| PackedQuat::encode(q).decode().to_array())
                    })
                    .collect(),
                pelvis_offsets: vec![[0.0; 3], [0.0, -0.01, 0.02], [0.0; 3]],
                travel: Vec::new(),
                contacts: vec![[true, true], [true, false], [false, true]],
                shapes: Vec::new(),
            }],
            distant: vec![distant()],
        }
    }

    fn garment() -> CookedGarment {
        let mut drawn = drawn();
        drawn.parts[0].name = "wool_trousers".into();
        drawn.parts[0].attach = CookedAttach::Bone {
            bone: 1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        };
        CookedGarment {
            slot: "legs".into(),
            layer_order: 0,
            fits: body().fit(),
            bones: 2,
            covers: BodyRegionMask::UPPER_LEGS,
            hair: HairClipMode::Full,
            drawn,
            distant: vec![distant()],
        }
    }

    fn head() -> CookedHead {
        CookedHead {
            fits: body().fit(),
            bones: 2,
            morph_names: vec!["eyeBlinkLeft".into()],
            drawn: drawn(),
            distant: vec![distant()],
        }
    }

    #[test]
    fn each_kind_of_file_written_is_the_one_read() {
        let body = body();
        let bytes = body.to_bytes().expect("it encodes");
        assert_eq!(bytes[..12], BODY_MAGIC);
        assert_eq!(CookedBody::from_bytes(&bytes).expect("it decodes"), body);

        let head = head();
        let bytes = head.to_bytes().expect("it encodes");
        assert_eq!(bytes[..12], HEAD_MAGIC);
        assert_eq!(CookedHead::from_bytes(&bytes).expect("it decodes"), head);

        let garment = garment();
        let bytes = garment.to_bytes().expect("it encodes");
        assert_eq!(bytes[..12], GARMENT_MAGIC);
        assert_eq!(
            CookedGarment::from_bytes(&bytes).expect("it decodes"),
            garment
        );

        let recipe = PersonRecipe {
            body: "watch.body".into(),
            head: Some("night-watch.head".into()),
            garments: vec!["watch.legs.0a1b.garment".into()],
        };
        let bytes = recipe.to_bytes().expect("it encodes");
        let text = std::str::from_utf8(&bytes).expect("plain RON UTF-8");
        assert!(text.contains("watch.body"), "RON must be readable: {text}");
        assert_eq!(
            PersonRecipe::from_bytes(&bytes).expect("it decodes"),
            recipe
        );
    }

    #[test]
    fn a_clips_shapes_are_kept_and_a_clip_with_none_is_written_as_it_was() {
        let mut body = body();
        let plain = body.to_bytes().expect("it encodes");
        assert!(
            !plain.windows(7).any(|bytes| bytes == b"shapes:"),
            "a clip that moves bones alone says nothing of shapes"
        );
        let frames = body.clips[0].pelvis_offsets.len();
        body.clips[0].shapes = vec![
            CookedShapeTrack {
                name: "mouthSmileLeft".into(),
                weights: (0..frames).map(|f| 0.125 * f as f32).collect(),
            },
            CookedShapeTrack {
                name: "eyeBlinkLeft".into(),
                weights: vec![1.0; frames],
            },
        ];
        let bytes = body.to_bytes().expect("it encodes");
        let read = CookedBody::from_bytes(&bytes).expect("it decodes");
        assert_eq!(read.clips[0].shapes, body.clips[0].shapes);

        // A weight a pose, or the file is refused when written and when read.
        body.clips[0].shapes[0].weights.pop();
        assert!(matches!(
            body.to_bytes(),
            Err(CookedError::Index {
                what: "clip shape weights",
                ..
            })
        ));
    }

    #[test]
    fn a_clip_that_animates_reads_back_within_the_codecs_step_and_packs_once() {
        // Two bones, sixty frames: a slow sway of a hundredth of a degree on one, a walk's
        // swing on the other, and a third held still.
        let frames = 60;
        let mut rotations = Vec::new();
        for f in 0..frames {
            let t = f as f32 / frames as f32 * std::f32::consts::TAU;
            rotations.push(glam::Quat::from_rotation_x(0.000_17 * t.sin()).to_array());
            rotations.push(
                glam::Quat::from_euler(glam::EulerRot::YXZ, 0.4 * t.sin(), 0.3, -0.2 * t.cos())
                    .to_array(),
            );
            rotations.push(glam::Quat::from_rotation_z(0.5).to_array());
        }
        let clip = CookedClip {
            name: "sway".into(),
            duration: 2.0,
            speed: 0.0,
            looped: true,
            bones: 3,
            rotations,
            pelvis_offsets: (0..frames).map(|f| [0.0, 0.001 * f as f32, 0.0]).collect(),
            travel: Vec::new(),
            contacts: (0..frames).map(|f| [f % 2 == 0, f % 3 == 0]).collect(),
            shapes: Vec::new(),
        };
        // A body of three bones, the clip its only one.
        let mut body = body();
        body.bones.push(CookedBone {
            name: "spine_01".into(),
            parent: Some(0),
            translation: [0.0, 0.2, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        });
        body.inverse_bindposes.push([0.0; 16]);
        body.clips = vec![clip.clone()];
        let bytes = body.to_bytes().expect("it encodes");
        let read = CookedBody::from_bytes(&bytes).expect("it decodes");
        let again = &read.clips[0];
        assert_eq!(again.pelvis_offsets, clip.pelvis_offsets);
        assert_eq!(again.contacts, clip.contacts);
        // The angle between two rotations without the loss `acos` has near nought.
        let angle = |a: [f32; 4], b: [f32; 4]| {
            let d = glam::Quat::from_array(a).inverse() * glam::Quat::from_array(b);
            2.0 * glam::Vec3::new(d.x, d.y, d.z).length().atan2(d.w.abs())
        };
        let mut worst = 0.0_f32;
        for (a, b) in again.rotations.iter().zip(&clip.rotations) {
            worst = worst.max(angle(*a, *b));
        }
        assert!(worst < 1.2e-4, "worst error {worst} rad");
        // The sway is kept: its frames differ as the take's do.
        let sway: Vec<f32> = (0..frames)
            .map(|f| angle(again.rotations[f * 3], [0.0, 0.0, 0.0, 1.0]))
            .collect();
        assert!(
            sway.iter().copied().fold(0.0, f32::max) > 0.000_15,
            "the sway was flattened"
        );
        // Written again, the decoded clip gives the same bytes: it is quantised once.
        assert_eq!(read.to_bytes().expect("it encodes again"), bytes);
    }

    #[test]
    fn a_mesh_with_every_stream_reads_back_its_values() {
        let mut body = body();
        let mesh = &mut body.drawn.meshes[0];
        mesh.colors = vec![[0.1, 0.2, 0.3, 1.0]; 3];
        mesh.morphs[0].positions = vec![[0.013, -0.002, 0.0], [0.0; 3], [-0.004, 0.0071, 0.002]];
        mesh.morphs[0].normals = vec![[0.0, 0.1, -0.05], [0.0; 3], [0.02, 0.0, 0.0]];
        let read =
            CookedBody::from_bytes(&body.to_bytes().expect("it encodes")).expect("it decodes");
        let (want, got) = (&body.drawn.meshes[0], &read.drawn.meshes[0]);
        assert_eq!(got.positions, want.positions);
        assert_eq!(got.normals, want.normals);
        assert_eq!(got.tangents, want.tangents);
        assert_eq!(got.uvs, want.uvs);
        assert_eq!(got.colors, want.colors);
        assert_eq!(got.joint_indices, want.joint_indices);
        assert_eq!(got.joint_weights, want.joint_weights);
        assert_eq!(got.indices, want.indices);
        // Morph deltas are kept to a 32767th of the largest of each.
        let (wm, gm) = (&want.morphs[0], &got.morphs[0]);
        for (a, b) in wm
            .positions
            .iter()
            .flatten()
            .zip(gm.positions.iter().flatten())
        {
            assert!((a - b).abs() <= 0.013 / 32_767.0, "{a} {b}");
        }
        for (a, b) in wm.normals.iter().flatten().zip(gm.normals.iter().flatten()) {
            assert!((a - b).abs() <= 0.1 / 32_767.0, "{a} {b}");
        }
    }

    #[test]
    fn a_body_that_does_not_check_is_not_written() {
        let mut odd = body();
        odd.drawn.meshes[0].indices.push(0);
        assert!(matches!(
            odd.to_bytes(),
            Err(CookedError::Decode { what: "mesh", .. })
        ));
        let mut no_normals = body();
        no_normals.drawn.meshes[0].morphs[0].normals.clear();
        assert!(matches!(
            no_normals.to_bytes(),
            Err(CookedError::Index {
                what: "morph vertex",
                ..
            })
        ));
        let mut few_contacts = body();
        few_contacts.clips[0].contacts.pop();
        assert!(matches!(
            few_contacts.to_bytes(),
            Err(CookedError::Index {
                what: "clip contacts",
                ..
            })
        ));
    }

    #[test]
    fn a_corrupt_or_cut_short_file_is_an_error_and_never_a_panic() {
        let bytes = body().to_bytes().expect("it encodes");
        for len in 0..bytes.len() {
            assert!(
                CookedBody::from_bytes(&bytes[..len]).is_err(),
                "cut at {len}"
            );
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(CookedBody::from_bytes(&longer).is_err(), "a trailing byte");
        // Every byte of the table changed in turn, to a few values: each read ends in a
        // value or an error.
        let mut manifest = [0u8; 8];
        manifest.copy_from_slice(&bytes[16..24]);
        let table = 40 + usize::try_from(u64::from_le_bytes(manifest)).expect("a small file");
        for at in table..bytes.len() {
            for value in [0x00, 0x01, 0x03, 0x04, 0x7F, 0x80, 0xFF] {
                let mut bent = bytes.clone();
                bent[at] = value;
                let _ = CookedBody::from_bytes(&bent);
            }
        }
    }

    #[test]
    fn another_version_or_another_kind_is_refused_by_name() {
        let mut bytes = body().to_bytes().expect("it encodes");
        assert!(matches!(
            CookedGarment::from_bytes(&bytes),
            Err(CookedError::Magic { what: "garment" })
        ));
        bytes[12] = 99;
        assert!(matches!(
            CookedBody::from_bytes(&bytes),
            Err(CookedError::Version {
                what: "body",
                found: 99,
                expected: BODY_VERSION
            })
        ));
        assert!(matches!(
            CookedHead::from_bytes(&bytes),
            Err(CookedError::Magic { what: "head" })
        ));
    }

    #[test]
    fn bytes_that_are_not_a_cooked_file_are_refused() {
        assert!(matches!(
            PersonRecipe::from_bytes(b"\xff\xfe"),
            Err(CookedError::Decode { what: "person", .. })
        ));
        assert!(matches!(
            CookedBody::from_bytes(b"nope, not at all"),
            Err(CookedError::Magic { what: "body" })
        ));
    }

    #[test]
    fn a_recipe_names_only_files_beside_it_and_rejects_dot() {
        for name in [
            "",
            ".",
            "./a.body",
            "a/./b.body",
            "/etc/passwd",
            "../people/a.body",
            "a//b.body",
            "a\\b.body",
        ] {
            let recipe = PersonRecipe {
                body: "watch.body".into(),
                head: Some(name.into()),
                garments: Vec::new(),
            };
            assert!(
                matches!(recipe.check(), Err(CookedError::Name(_))),
                "{name:?}"
            );
        }
        let recipe = PersonRecipe {
            body: "watch.body".into(),
            head: Some("night-watch.head".into()),
            garments: vec!["watch/cloak.garment".into()],
        };
        recipe.check().expect("files beside it, and one under it");
    }

    #[test]
    fn a_map_short_of_its_levels_or_huge_mip_count_is_refused() {
        let mut body = body();
        body.drawn.images[0].data.pop();
        assert!(matches!(
            body.check(),
            Err(CookedError::Map {
                image: 0,
                found: 19,
                expected: 20
            })
        ));

        // Guard against u32::MAX mip_levels DoS hang!
        let mut bad_mips = self::body();
        bad_mips.drawn.images[0].mip_levels = u32::MAX;
        assert!(matches!(bad_mips.check(), Err(CookedError::Map { .. })));
    }

    #[test]
    fn a_block_compressed_level_is_a_byte_a_texel_and_never_under_a_block() {
        assert_eq!(MapEncoding::Bc7.level_bytes(256, 256), 256 * 256);
        assert_eq!(MapEncoding::Bc5.level_bytes(256, 256), 256 * 256);
        assert_eq!(MapEncoding::Bc7.level_bytes(2, 1), 16);
        assert_eq!(MapEncoding::Rgba8.level_bytes(2, 1), 8);
    }

    #[test]
    fn an_index_or_corrupt_mesh_is_refused_by_check() {
        let mut body = body();
        body.drawn.parts[0].material = 3;
        assert!(matches!(
            body.check(),
            Err(CookedError::Index {
                what: "material",
                index: 3,
                len: 1
            })
        ));
        let mut body = self::body();
        body.drawn.materials[0].base.base_color_texture = Some(7);
        assert!(matches!(
            body.check(),
            Err(CookedError::Index { what: "image", .. })
        ));
        let mut body = self::body();
        body.drawn.meshes[0].indices[0] = 99;
        assert!(matches!(
            body.check(),
            Err(CookedError::Index { what: "vertex", .. })
        ));
        let mut body = self::body();
        body.bones[0].parent = Some(1);
        assert!(matches!(
            body.check(),
            Err(CookedError::Decode {
                what: "skeleton",
                ..
            })
        ));
        let mut garment = garment();
        garment.bones = 1;
        assert!(matches!(
            garment.check(),
            Err(CookedError::Index { what: "bone", .. })
        ));
        let mut head = head();
        head.drawn.parts[0].mesh = 2;
        assert!(matches!(
            head.check(),
            Err(CookedError::Index { what: "mesh", .. })
        ));
        let mut body = self::body();
        body.distant[0].levels[0].joint_indices[2] = [7, 0, 0, 0];
        assert!(matches!(
            body.check(),
            Err(CookedError::Index { what: "bone", .. })
        ));
        let mut garment = self::garment();
        garment.distant[0].levels[0].colors.pop();
        assert!(matches!(
            garment.check(),
            Err(CookedError::Index {
                what: "distant vertex",
                ..
            })
        ));
    }

    #[test]
    fn a_body_fits_what_was_cut_for_its_skeleton_and_envelope() {
        let body = body();
        assert_eq!(garment().fits, body.fit());
        let mut taller = body.clone();
        taller.bones[1].translation[1] += 0.01;
        assert_ne!(taller.fit(), body.fit());

        let mut wider_chest = body.clone();
        wider_chest.envelope_hash = 0xdead_beef;
        assert_ne!(wider_chest.fit(), body.fit());

        let mut neg_zero = body.clone();
        neg_zero.bones[0].translation[0] = -0.0;
        assert_eq!(neg_zero.fit(), body.fit(), "-0.0 canonicalizes to +0.0");

        let mut other_clips = body.clone();
        other_clips.clips.clear();
        other_clips.drawn.parts.clear();
        assert_eq!(other_clips.fit(), body.fit(), "clips do not change fit");
    }

    #[test]
    fn appended_parts_share_the_maps_and_materials_already_held() {
        let mut held = drawn();
        let first = held.append(drawn());
        assert_eq!(first, 1);
        assert_eq!(held.parts.len(), 2);
        assert_eq!(held.meshes.len(), 2);
        assert_eq!(held.materials.len(), 1, "an equal material is held once");
        assert_eq!(held.images.len(), 1, "and an equal map");
        assert_eq!(held.parts[1].mesh, 1);
        assert_eq!(held.parts[1].material, 0);
        held.check(0).expect("every index points at something");
        let only = held.only(|part| part.mesh == 1);
        assert_eq!(only.parts.len(), 1);
        assert_eq!(only.parts[0].mesh, 0);
        assert_eq!(
            (only.meshes.len(), only.materials.len(), only.images.len()),
            (1, 1, 1)
        );
        only.check(0).expect("every index points at something");
        // Both halves hold the map they share and what swings, and each only its own mesh.
        held.sways.push(CookedSway {
            name: "plait".into(),
            bone: 0,
            rest: [0.; 3],
            rate: 1.,
            damping: 0.5,
            reach: 0.1,
        });
        let (kept, rest) = held.clone().split(|part| part.mesh == 1);
        assert_eq!(kept, held.only(|part| part.mesh == 1));
        assert_eq!(rest, held.only(|part| part.mesh != 1));
        assert_eq!((kept.sways.len(), rest.sways.len()), (1, 1));
    }
}
