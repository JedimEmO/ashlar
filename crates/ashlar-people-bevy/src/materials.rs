//! A game's own material on a person's parts.
//!
//! By default a person is drawn in the people's own shaders: [`crate::SkinMaterial`],
//! [`crate::HairMaterial`], [`crate::EyeMaterial`], [`crate::ClothMaterial`] and Bevy's
//! [`StandardMaterial`]. A game that wants another look inserts an
//! [`AshlarPersonMaterials`] resource before it adds [`crate::AshlarPeoplePlugin`] (or
//! [`crate::DressPlugin`]). Its provider, a [`PersonMaterials`], is asked for a Bevy
//! [`Material`] of the game's own for each material a cooked file holds.
//!
//! - It is asked once per material of a `.body`, `.head` or `.garment` file, when the file
//!   loads, on a loader thread. Everybody who loads the file wears what it gave, so an outfit
//!   change or a head swap asks it nothing new for a file already loaded.
//! - It is asked again, while people are spawned, for the variants of a body's skin: a
//!   person's colouring ([`SkinVariant::Toned`]) and a close-up head's own colour map
//!   ([`SkinVariant::HeadMap`]). Each variant is asked once and shared by everybody who has
//!   it, for as long as somebody wears it.
//! - [`PersonMaterials::distant_material`] is asked once, for the one material everybody
//!   past street detail is drawn in, with a [`DistantMaterialRequest`].
//!
//! A provider returns `None` to keep the people's own shader for that material.
//!
//! The resource is read once, when [`crate::DressPlugin`] is built, where
//! `ashlar_bevy::AshlarPieceMaterials` for buildings is read each time a building spawns:
//! insert this one before adding the people's plugin, or it is not used and the game is
//! warned.
//!
//! The cooked types a request holds are re-exported here, so a provider names them as
//! `ashlar_people_bevy::materials::MaterialKind` and needs no dependency on
//! `ashlar-people`. [`MaterialKind`] says what each shader's values mean.
//!
//! ```no_run
//! use ashlar_people_bevy::materials::{AshlarPersonMaterials, MaterialKind};
//! use bevy::prelude::*;
//!
//! let materials = AshlarPersonMaterials::from_fn(|request| {
//!     // Eyes keep the people's own wet shader.
//!     if matches!(request.cooked.kind, MaterialKind::Eye { .. }) {
//!         return None;
//!     }
//!     let mut standard = request.standard_material();
//!     standard.perceptual_roughness = 1.0;
//!     Some(request.add(standard))
//! });
//! App::new()
//!     .insert_resource(materials)
//!     .add_plugins(ashlar_people_bevy::AshlarPeoplePlugin);
//! ```
//!
//! A closure provider gives the distant levels a material with
//! [`with_distant`](AshlarPersonMaterials::with_distant):
//!
//! ```no_run
//! use ashlar_people_bevy::materials::AshlarPersonMaterials;
//!
//! let materials = AshlarPersonMaterials::from_fn(|request| {
//!     let standard = request.standard_material();
//!     Some(request.add(standard))
//! })
//! .with_distant(|request| {
//!     // The people's own far material, a little rougher.
//!     let mut standard = request.standard_material();
//!     standard.perceptual_roughness = 0.95;
//!     Some(request.add(standard))
//! });
//! ```
//!
//! Which feature of a head a material is drawn on, the eyes, the lashes, the tear line,
//! the teeth, is [`PersonMaterialRequest::feature`].
//!
//! [`crate::PersonReady`] on a person's root says that everything they draw, in the
//! people's materials or the game's, is in its store.
//!
//! Every entity drawn in a game's material carries [`ashlar_bevy::AshlarCustomSurface`].
//!
//! # What a game's material must keep
//!
//! - The default vertex stage. A person's mesh is plain Bevy: `POSITION`, `NORMAL`,
//!   `TANGENT` where the mesh has one, `UV_0`, `COLOR` on the merged meshes past street
//!   detail, joints, weights and morph targets. Bevy's own vertex stage skins it, applies
//!   its shapes and writes its motion vectors. A material that replaces the vertex stage
//!   must do all three.
//! - Uniforms and textures only, no storage buffers. A skinned and morphed person already
//!   uses as many storage buffers in the vertex stage as a browser allows.
//! - Levels of detail cross over a band in which both are drawn and dithered, as
//!   [`crate::LevelDistances::margin`] says. A fragment stage of the game's own calls Bevy's
//!   `visibility_range_dither`, or the game sets the margin to zero.
//! - Hair cards are cut out by their alpha. Bevy's default prepass and shadow pass have no
//!   fragment stage for a material that does not supply a prepass fragment shader, so a
//!   plain [`Material`] with [`AlphaMode::Mask`] casts the whole card as a shadow and writes
//!   its whole quad to the depth prepass. A game's hair material either extends
//!   [`StandardMaterial`] with an [`ExtendedMaterial`](bevy::pbr::ExtendedMaterial), whose
//!   prepass discards by the base colour's alpha, or supplies a
//!   `prepass_fragment_shader` that discards as its own fragment stage does. Otherwise the
//!   provider returns `None` for [`MaterialKind::Hair`].
//! - The people's room bounce ([`crate::PeopleInteriorLightShare`]) is not written into a
//!   game's material, and a game's plain parts are not twinned for it.

use std::sync::Arc;

pub use ashlar_bevy::{AshlarCustomSurface, CustomMaterial};
/// The cooked material and parts a [`PersonMaterialRequest`] holds.
pub use ashlar_people::cooked::{
    CookedAlpha, CookedAttach, CookedMaterial, CookedPart, CookedStandard, HeadFeature,
    MaterialKind, PartRole, Shown,
};
/// What [`Shown`] names: the body's regions a skin piece is of, and the cut of hair.
pub use ashlar_people::{BodyRegionMask, HairClipMode};
use bevy::{
    asset::{AssetPath, LoadContext},
    prelude::*,
};

/// What a game draws a person's parts in, in place of the people's own shaders.
///
/// A closure `Fn(&mut PersonMaterialRequest) -> Option<CustomMaterial>` is one, with no
/// material for the distant levels; wrap it with [`AshlarPersonMaterials::from_fn`]. A
/// provider is called from loader threads.
pub trait PersonMaterials: Send + Sync + 'static {
    /// The game's material for the one `request` describes, or `None` to keep the people's
    /// own shader for it.
    fn material(&self, request: &mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial>;

    /// The one material everybody past street detail is drawn in, or `None` for the people's
    /// own, [`crate::DistantMaterial`]. The request says what those meshes carry and holds
    /// the people's own material to start from.
    ///
    /// By default it asks [`distant`](Self::distant), so a provider written against that
    /// still works.
    fn distant_material(&self, request: &DistantMaterialRequest<'_>) -> Option<CustomMaterial> {
        self.distant(request.server())
    }

    /// The material for the distant levels, told only the asset server. A provider
    /// implements [`distant_material`](Self::distant_material) instead, which this crate
    /// asks; this one is what it falls back on.
    fn distant(&self, server: &AssetServer) -> Option<CustomMaterial> {
        let _ = server;
        None
    }
}

/// What a provider is told for the material everybody past street detail is drawn in.
///
/// A person past street detail is one mesh merged from the pieces their outfit shows,
/// with [`DISTANT_ATTRIBUTES`]: positions, normals, linear vertex colours in `COLOR`,
/// joints and weights. It has no UVs and no tangents, so a material reads no map by UV;
/// the colour of each piece is in its vertex colours. Cloaks and skirts are thin and seen
/// from inside, so the material is double sided.
pub struct DistantMaterialRequest<'a> {
    server: &'a AssetServer,
}

/// The vertex attributes of every merged mesh past street detail.
pub const DISTANT_ATTRIBUTES: [bevy::mesh::MeshVertexAttribute; 5] = [
    Mesh::ATTRIBUTE_POSITION,
    Mesh::ATTRIBUTE_NORMAL,
    Mesh::ATTRIBUTE_COLOR,
    Mesh::ATTRIBUTE_JOINT_INDEX,
    Mesh::ATTRIBUTE_JOINT_WEIGHT,
];

impl<'a> DistantMaterialRequest<'a> {
    pub(crate) const fn new(server: &'a AssetServer) -> Self {
        Self { server }
    }

    /// The people's own material for the distant levels, [`crate::DistantMaterial::material`]:
    /// white, so the vertex colours are the colour, a little rough, double sided.
    #[must_use]
    pub fn standard_material(&self) -> StandardMaterial {
        crate::DistantMaterial::material()
    }

    /// Adds `material` to the asset server and returns it as the handle the provider gives
    /// back. It reaches its store a frame or more later, and [`crate::PersonReady`] waits
    /// for it.
    pub fn add<M: Material>(&self, material: M) -> CustomMaterial {
        CustomMaterial::new(self.server.add(material))
    }

    /// Loads the asset at `path`, from the root of the game's assets.
    pub fn load<'p, A: Asset>(&self, path: impl Into<AssetPath<'p>>) -> Handle<A> {
        self.server.load(path)
    }

    /// The asset server.
    #[must_use]
    pub const fn server(&self) -> &'a AssetServer {
        self.server
    }
}

impl<F> PersonMaterials for F
where
    F: Fn(&mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> + Send + Sync + 'static,
{
    fn material(&self, request: &mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> {
        self(request)
    }
}

/// The game's provider of materials for people. Insert it before the people's plugin is
/// built; see the [module](self) for when it is asked.
#[derive(Resource, Clone)]
pub struct AshlarPersonMaterials(pub Arc<dyn PersonMaterials>);

impl AshlarPersonMaterials {
    /// The resource for `provider`.
    pub fn new(provider: impl PersonMaterials) -> Self {
        Self(Arc::new(provider))
    }

    /// The resource for a closure or a function. The bound is written out here so a
    /// closure's argument type need not be.
    pub fn from_fn<F>(provider: F) -> Self
    where
        F: Fn(&mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> + Send + Sync + 'static,
    {
        Self(Arc::new(provider))
    }
}

impl AshlarPersonMaterials {
    /// This provider, with `distant` as its material for the distant levels in place of the
    /// one it gives. For a provider made with [`from_fn`](Self::from_fn), which gives none.
    #[must_use]
    pub fn with_distant<F>(self, distant: F) -> Self
    where
        F: Fn(&DistantMaterialRequest<'_>) -> Option<CustomMaterial> + Send + Sync + 'static,
    {
        Self(Arc::new(WithDistant {
            materials: self.0,
            distant,
        }))
    }
}

/// A provider with a distant material of its own.
struct WithDistant<F> {
    materials: Arc<dyn PersonMaterials>,
    distant: F,
}

impl<F> PersonMaterials for WithDistant<F>
where
    F: Fn(&DistantMaterialRequest<'_>) -> Option<CustomMaterial> + Send + Sync + 'static,
{
    fn material(&self, request: &mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> {
        self.materials.material(request)
    }

    fn distant_material(&self, request: &DistantMaterialRequest<'_>) -> Option<CustomMaterial> {
        (self.distant)(request)
    }
}

impl std::fmt::Debug for AshlarPersonMaterials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AshlarPersonMaterials(..)")
    }
}

/// Which kind of cooked file a material is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaterialOf<'a> {
    /// A `.body`: its skin, and the whole of a character cooked whole.
    Body,
    /// A `.head`: the face's parts, the eyes, the teeth and the hair.
    Head,
    /// A `.garment`.
    Garment {
        /// The slot it was cut for, such as `cloak`.
        slot: &'a str,
    },
}

/// Which form of a cooked material a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkinVariant {
    /// The material as the file holds it, asked when the file loads.
    Cooked,
    /// A body's skin in a person's colouring. The request's base colour and skin values are
    /// the person's; its maps are the body's.
    Toned,
    /// A body's skin under a close-up head that has a colour map of its own. The request's
    /// base colour map is the head's and its base colour is white, since the map is in the
    /// person's colouring already. Its skin values are the person's.
    HeadMap,
}

/// The maps of a cooked material, loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersonMaps {
    /// Base colour, in sRGB.
    pub base_color: Option<Handle<Image>>,
    /// Tangent-space normal map.
    pub normal: Option<Handle<Image>>,
    /// Metallic in blue and roughness in green, as Bevy's standard material reads it.
    pub metallic_roughness: Option<Handle<Image>>,
    /// Ambient occlusion in red.
    pub occlusion: Option<Handle<Image>>,
    /// Emissive colour.
    pub emissive: Option<Handle<Image>>,
}

impl PersonMaps {
    /// The maps `cooked` names, looked up in `images`.
    pub(crate) fn of(
        cooked: &ashlar_people::cooked::CookedStandard,
        images: &[Handle<Image>],
    ) -> Self {
        let image =
            |index: Option<u32>| index.and_then(|index| images.get(index as usize).cloned());
        Self {
            base_color: image(cooked.base_color_texture),
            normal: image(cooked.normal_map_texture),
            metallic_roughness: image(cooked.metallic_roughness_texture),
            occlusion: image(cooked.occlusion_texture),
            emissive: image(cooked.emissive_texture),
        }
    }
}

/// Where a request adds what the provider makes.
enum Adder<'a, 'c> {
    /// Into a file's load, as labelled assets.
    Load {
        context: &'a mut LoadContext<'c>,
        label: String,
        added: u32,
    },
    /// Into the asset server, at spawn.
    Server(&'a AssetServer),
}

/// One material of a person's for a [`PersonMaterials`] provider to replace.
pub struct PersonMaterialRequest<'a, 'c> {
    /// The cooked material: which of the people's shaders it is drawn in and that shader's
    /// values, in [`CookedMaterial::kind`], and the standard material's values. Its map
    /// indices are into the file's maps; [`maps`](Self::maps) holds them loaded. For a
    /// [`SkinVariant`] other than [`SkinVariant::Cooked`] its colours are the variant's.
    pub cooked: &'a CookedMaterial,
    /// The maps it names, loaded.
    pub maps: &'a PersonMaps,
    /// Which kind of file it is in.
    pub of: MaterialOf<'a>,
    /// Every part of the file drawn in it.
    pub parts: &'a [CookedPart],
    /// Which form of it this is.
    pub variant: SkinVariant,
    adder: Adder<'a, 'c>,
}

impl<'a, 'c> PersonMaterialRequest<'a, 'c> {
    /// A request for `cooked` in a file's load, whose material is added as `label`.
    pub(crate) fn loading(
        asked: &'a Asked,
        context: &'a mut LoadContext<'c>,
        label: String,
    ) -> Self {
        Self::of(
            asked,
            Adder::Load {
                context,
                label,
                added: 0,
            },
        )
    }

    /// A request for `asked` at spawn, whose material is added to `server`.
    pub(crate) fn spawning(asked: &'a Asked, server: &'a AssetServer) -> Self {
        Self::of(asked, Adder::Server(server))
    }

    fn of(asked: &'a Asked, adder: Adder<'a, 'c>) -> Self {
        Self {
            cooked: &asked.cooked,
            maps: &asked.maps,
            of: match &asked.of {
                Of::Body => MaterialOf::Body,
                Of::Head => MaterialOf::Head,
                Of::Garment(slot) => MaterialOf::Garment { slot },
            },
            parts: &asked.parts,
            variant: asked.variant,
            adder,
        }
    }

    /// Which feature of a person's head the material is drawn on: the eyes, the lashes, the
    /// tear line, the teeth. It is the [`CookedPart::head_feature`] its parts share, and
    /// `None` for a garment's material, for parts of no feature (a tusk, a buckle) and for
    /// a material whose parts are of more than one.
    #[must_use]
    pub fn feature(&self) -> Option<HeadFeature> {
        if matches!(self.of, MaterialOf::Garment { .. }) {
            return None;
        }
        let mut features = self.parts.iter().map(CookedPart::head_feature);
        let first = features.next()??;
        features
            .all(|feature| feature == Some(first))
            .then_some(first)
    }

    /// The standard material the people's own shader extends for this material, with its
    /// maps: what a game's material can start from.
    #[must_use]
    pub fn standard_material(&self) -> StandardMaterial {
        crate::cooked::standard_with(&self.cooked.base, self.maps)
    }

    /// Adds `material` where the person's other assets are, and returns it as the handle
    /// the provider gives back. In a file's load it is a labelled asset of the file:
    /// `material3` for the file's fourth material, and `material3-1` and on for any more
    /// added for it.
    pub fn add<M: Material>(&mut self, material: M) -> CustomMaterial {
        let handle = match &mut self.adder {
            Adder::Load {
                context,
                label,
                added,
            } => {
                let name = if *added == 0 {
                    label.clone()
                } else {
                    format!("{label}-{added}")
                };
                *added += 1;
                context.add_labeled_asset(name, material)
            }
            Adder::Server(server) => server.add(material),
        };
        CustomMaterial::new(handle)
    }

    /// Loads the asset at `path`, from the root of the game's assets, such as a texture of
    /// the game's own. In a file's load the file waits for it.
    pub fn load<'p, A: Asset>(&mut self, path: impl Into<AssetPath<'p>>) -> Handle<A> {
        match &mut self.adder {
            Adder::Load { context, .. } => context.load(path),
            Adder::Server(server) => server.load(path),
        }
    }
}

/// Which kind of file a material was in, held.
#[derive(Clone, Debug)]
pub(crate) enum Of {
    Body,
    Head,
    Garment(String),
}

/// What a provider was asked for a material it replaced, kept so the variants of a body's
/// skin can be asked of it again.
pub(crate) struct Asked {
    pub(crate) provider: Arc<dyn PersonMaterials>,
    pub(crate) cooked: CookedMaterial,
    pub(crate) maps: PersonMaps,
    pub(crate) of: Of,
    pub(crate) parts: Vec<CookedPart>,
    pub(crate) variant: SkinVariant,
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("cooked", &self.cooked)
            .field("maps", &self.maps)
            .field("of", &self.of)
            .field("variant", &self.variant)
            .finish_non_exhaustive()
    }
}

impl Asked {
    /// Whether this is a skin, of which a person's colouring makes variants.
    pub(crate) const fn is_skin(&self) -> bool {
        matches!(self.cooked.kind, MaterialKind::Skin { .. })
    }

    /// The same material in another colouring: `base_color` and the skin's values, with
    /// the base colour map `map` in place of its own when one is given.
    pub(crate) fn variant(
        &self,
        variant: SkinVariant,
        base_color: [f32; 4],
        params: Option<[f32; 4]>,
        map: Option<Handle<Image>>,
    ) -> Self {
        let mut cooked = self.cooked.clone();
        cooked.base.base_color = base_color;
        if let (MaterialKind::Skin { params: own }, Some(params)) = (&mut cooked.kind, params) {
            *own = params;
        }
        let mut maps = self.maps.clone();
        if map.is_some() {
            maps.base_color = map;
        }
        Self {
            provider: Arc::clone(&self.provider),
            cooked,
            maps,
            of: self.of.clone(),
            parts: self.parts.clone(),
            variant,
        }
    }

    /// The skin's values, `None` for a material that is not skin.
    pub(crate) const fn skin_params(&self) -> Option<[f32; 4]> {
        match self.cooked.kind {
            MaterialKind::Skin { params } => Some(params),
            _ => None,
        }
    }
}

/// The provider the people's loaders were built with, which spawning asks too.
#[derive(Resource, Default, Clone)]
pub(crate) struct MaterialsInUse(pub(crate) Option<Arc<dyn PersonMaterials>>);

/// Warns once when an [`AshlarPersonMaterials`] is inserted that the loaders were not
/// built with.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
pub(crate) fn warn_late_materials(
    given: Res<AshlarPersonMaterials>,
    used: Res<MaterialsInUse>,
    mut warned: Local<bool>,
) {
    if *warned
        || used
            .0
            .as_ref()
            .is_some_and(|used| Arc::ptr_eq(used, &given.0))
    {
        return;
    }
    warn!(
        "an AshlarPersonMaterials was inserted after the people's plugin was built, so \
         people are drawn in their own materials. Insert AshlarPersonMaterials before \
         adding AshlarPeoplePlugin (or DressPlugin)."
    );
    *warned = true;
}
