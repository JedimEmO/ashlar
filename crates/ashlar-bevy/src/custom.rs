//! A game's own material on cooked pieces.
//!
//! ashlar draws a cooked piece in its own PBR material by default. A game that
//! wants another look gives each binding a Bevy [`Material`] of its own:
//!
//! 1. Insert [`AshlarPieceMaterials`] before the first building spawns. Its
//!    provider is asked once per library and [`ashlar::Binding`], and the
//!    answer is cached and worn by every piece and shard of that binding.
//!    Returning `None` keeps ashlar's own material for the binding, which is
//!    what a provider does when
//!    [`needs_ashlar_shader`](PieceMaterialRequest::needs_ashlar_shader) is
//!    true.
//! 2. Set [`AshlarPlugin::vertex`](crate::baked::AshlarPlugin::vertex) to
//!    [`CookedVertex::Standard`], so cooked meshes carry Bevy's own `NORMAL`
//!    and `TANGENT` and any material with the default vertex stage can draw
//!    them. The compact layout ashlar draws by default packs the normal and
//!    tangent into one attribute that only ashlar's shader reads.
//!
//! ```no_run
//! use ashlar_bevy::prelude::*;
//! use bevy::prelude::*;
//!
//! fn provider(request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle> {
//!     // Glass, water, terrain and the like are left to ashlar.
//!     if request.needs_ashlar_shader() {
//!         return None;
//!     }
//!     // A flat, unlit look from the definition's constants and its colour
//!     // map alone: no other map is loaded.
//!     Some(request.add(StandardMaterial {
//!         base_color: request.base_color(),
//!         base_color_texture: request.base_color_map(),
//!         uv_transform: request.uv_transform(),
//!         alpha_mode: request.alpha_mode(),
//!         double_sided: request.double_sided(),
//!         cull_mode: request.cull_mode(),
//!         unlit: true,
//!         ..default()
//!     }))
//! }
//!
//! App::new()
//!     .add_plugins((
//!         DefaultPlugins,
//!         AshlarPlugin {
//!             vertex: CookedVertex::Standard { color: Some(VertexColor::Occlusion) },
//!             ..default()
//!         },
//!     ))
//!     .insert_resource(AshlarPieceMaterials::from_fn(provider))
//!     .run();
//! ```
//!
//! [`AshlarPieceMaterials`] is read each time a building spawns, so a game
//! may insert it at any time before its first building spawns, while the
//! people's `AshlarPersonMaterials` in `ashlar-people-bevy` is read once, when
//! that crate's plugin is built, so a game inserts it before adding the
//! people's plugin.
//!
//! [`AshlarReady`](crate::baked::AshlarReady) on a building's root says that
//! every material its pieces wear, ashlar's or the game's, and every map they
//! read are in their stores.
//!
//! The handle that carries a game's material is [`CustomMaterial`]: one type
//! for any material type, so the crates that put materials on entities need no
//! generic parameter. Every entity drawn in a game's material also carries
//! [`AshlarCustomSurface`].
//!
//! # What a game's material gives up
//!
//! ashlar's own material does more than shade a surface, and none of it
//! reaches a game's material:
//!
//! - [`AshlarWind`](crate::anti_tiling::AshlarWind),
//!   [`AshlarWetness`](crate::anti_tiling::AshlarWetness) and
//!   [`AshlarInteriorLight`](crate::anti_tiling::AshlarInteriorLight) set
//!   uniforms of ashlar's material only;
//! - a swinging joint's sway ([`AshlarSway`](crate::anti_tiling::AshlarSway))
//!   is done in ashlar's vertex stage;
//! - a definition's smart profile, anti-tiling, window lights, interior
//!   mapping, glazing, stained glass, water and terrain splat are all in
//!   ashlar's shader. The last five are the look of the surface, and
//!   [`needs_ashlar_shader`](PieceMaterialRequest::needs_ashlar_shader) is
//!   true for them;
//! - impostor far levels, strands and cards keep their own materials.
//!
//! Each piece still carries a [`MeshTag`](bevy::mesh::MeshTag) packed by
//! [`pack_instance_tag`](crate::anti_tiling::pack_instance_tag), which a
//! game's shader may read. A piece fades between levels with Bevy's dithered
//! crossfade: a game's fragment shader calls Bevy's `visibility_range_dither`
//! as Bevy's own does, or the game sets
//! [`Bands::Abrupt`](crate::baked::Bands::Abrupt).

use std::sync::Arc;

use bevy::{
    asset::{UntypedAssetId, UntypedHandle},
    prelude::*,
};

use crate::{MaterialHandle, baked::MaterialLibraryAsset};

/// A handle to a game's own [`Material`], of any material type.
///
/// It keeps the untyped handle and a function that knows the type, so
/// [`insert`](Self::insert) can put the right [`MeshMaterial3d`] on an entity.
/// Two values are equal when they name the same asset.
#[derive(Clone, Debug)]
pub struct CustomMaterial {
    handle: UntypedHandle,
    insert: fn(&UntypedHandle, &mut EntityCommands<'_>),
    remove: fn(&mut EntityCommands<'_>),
}

impl CustomMaterial {
    /// Wrap a handle to a material of type `M`.
    pub fn new<M: Material>(handle: Handle<M>) -> Self {
        Self {
            handle: handle.untyped(),
            insert: insert_typed::<M>,
            remove: remove_typed::<M>,
        }
    }

    /// The asset's id: what two entities compare to know they wear one material.
    pub fn id(&self) -> UntypedAssetId {
        self.handle.id()
    }

    /// The untyped handle.
    pub fn untyped(&self) -> &UntypedHandle {
        &self.handle
    }

    /// The typed handle, when the material is of type `M`.
    pub fn typed<M: Material>(&self) -> Option<Handle<M>> {
        self.handle.clone().try_typed::<M>().ok()
    }

    /// Put `MeshMaterial3d<M>` and [`AshlarCustomSurface`] on `entity`.
    pub fn insert(&self, entity: &mut EntityCommands<'_>) {
        (self.insert)(&self.handle, entity);
    }

    /// Take `MeshMaterial3d<M>` and [`AshlarCustomSurface`] off `entity`.
    ///
    /// This is what a system calls before it puts another material on the
    /// entity, because Bevy keeps one component per material type and a
    /// second type would not replace the first.
    pub fn remove(&self, entity: &mut EntityCommands<'_>) {
        (self.remove)(entity);
    }
}

impl PartialEq for CustomMaterial {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for CustomMaterial {}

impl std::hash::Hash for CustomMaterial {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

impl<M: Material> From<Handle<M>> for CustomMaterial {
    fn from(handle: Handle<M>) -> Self {
        Self::new(handle)
    }
}

fn insert_typed<M: Material>(handle: &UntypedHandle, entity: &mut EntityCommands<'_>) {
    let typed = handle.clone().typed_debug_checked::<M>();
    entity.insert((MeshMaterial3d(typed), AshlarCustomSurface));
}

fn remove_typed<M: Material>(entity: &mut EntityCommands<'_>) {
    entity.remove::<(MeshMaterial3d<M>, AshlarCustomSurface)>();
}

/// Marker on every entity drawn in a game's own material.
///
/// [`CustomMaterial::insert`] puts it on. A system that edits ashlar's own
/// materials can skip these entities, and a game can query them to edit its
/// own.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarCustomSurface;

/// Gives cooked pieces a game's own material, one binding at a time.
///
/// A closure of the same signature is a provider too; see
/// [`AshlarPieceMaterials::from_fn`].
pub trait PieceMaterials: Send + Sync + 'static {
    /// The material every piece of `request.binding` wears, or `None` to keep
    /// ashlar's own material for this binding.
    ///
    /// Called once per library and binding. It is not told the level of
    /// detail, because one piece may draw across several levels as one entity,
    /// nor per-instance overrides, which are per entity in its [`MeshTag`](bevy::mesh::MeshTag).
    fn material(&self, request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle>;
}

impl<F> PieceMaterials for F
where
    F: Fn(&PieceMaterialRequest<'_>) -> Option<MaterialHandle> + Send + Sync + 'static,
{
    fn material(&self, request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle> {
        self(request)
    }
}

/// The provider [`AshlarPlugin`](crate::baked::AshlarPlugin) asks for each
/// binding's material.
///
/// Insert it before the first building spawns. Answers are cached per library
/// and binding until the library changes or is dropped, so replacing the
/// resource later changes the material of no binding already asked for.
#[derive(Resource, Clone)]
pub struct AshlarPieceMaterials(pub Arc<dyn PieceMaterials>);

impl AshlarPieceMaterials {
    /// Wrap a provider.
    pub fn new(provider: impl PieceMaterials) -> Self {
        Self(Arc::new(provider))
    }

    /// Wrap a closure or function. The bound is written out here so that a
    /// closure's argument type need not be.
    pub fn from_fn<F>(provider: F) -> Self
    where
        F: Fn(&PieceMaterialRequest<'_>) -> Option<MaterialHandle> + Send + Sync + 'static,
    {
        Self(Arc::new(provider))
    }
}

impl std::fmt::Debug for AshlarPieceMaterials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AshlarPieceMaterials(..)")
    }
}

/// What a [`PieceMaterials`] provider is told about one binding.
///
/// No map is loaded until a method asks for it, so a provider that draws a
/// flat colour loads no texture at all. The constants (`base_color`,
/// `alpha_mode` and the rest) touch no asset. Every map loaded through a
/// method here is one the building's
/// [`AshlarReady`](crate::baked::AshlarReady) waits for; a map the provider
/// loads through [`server`](Self::server) itself is not.
#[non_exhaustive]
pub struct PieceMaterialRequest<'a> {
    /// The material library asset the binding resolved in.
    pub library: AssetId<MaterialLibraryAsset>,
    /// That library's definitions.
    pub materials: &'a ashlar::MaterialLibrary,
    /// The binding: a material key and any per-instance graph parameters.
    pub binding: &'a ashlar::Binding,
    /// The definition the binding names, with the binding's parameter
    /// overrides already applied.
    pub definition: &'a ashlar::MaterialDefinition,
    /// The asset server, to load anything else the material needs.
    pub server: &'a AssetServer,
    /// Every map loaded through this request, which the building's
    /// [`AshlarReady`](crate::baked::AshlarReady) waits for.
    loaded: std::cell::RefCell<Vec<UntypedAssetId>>,
}

impl<'a> PieceMaterialRequest<'a> {
    pub(crate) fn new(
        (library, materials): (AssetId<MaterialLibraryAsset>, &'a ashlar::MaterialLibrary),
        binding: &'a ashlar::Binding,
        definition: &'a ashlar::MaterialDefinition,
        server: &'a AssetServer,
    ) -> Self {
        Self {
            library,
            materials,
            binding,
            definition,
            server,
            loaded: std::cell::RefCell::default(),
        }
    }

    /// The maps loaded through this request so far.
    pub(crate) fn into_loaded(self) -> Vec<UntypedAssetId> {
        self.loaded.into_inner()
    }
}

impl PieceMaterialRequest<'_> {
    /// Whether the definition asks for something only ashlar's own material
    /// draws, so that a provider should return `None` for it.
    ///
    /// True when the definition sets any of:
    ///
    /// - [`glazing`](ashlar::MaterialDefinition::glazing): a pane drawn
    ///   blended, with its reflection added on top;
    /// - [`stained_glass`](ashlar::MaterialDefinition::stained_glass): a pane
    ///   that refracts and tints what is behind it, through Bevy's
    ///   transmission;
    /// - [`water`](ashlar::MaterialDefinition::water): ripples, absorption,
    ///   caustics and foam;
    /// - [`terrain_splat`](ashlar::MaterialDefinition::terrain_splat): four
    ///   material layers blended per pixel by the mesh's splat weights, where
    ///   the definition's own maps are only its first layer;
    /// - [`interior_mapping`](ashlar::MaterialDefinition::interior_mapping):
    ///   rooms traced behind a window that has no geometry behind it.
    ///
    /// In each of these the surface is what the shader computes, and a
    /// material made from the definition's maps draws something else: an
    /// opaque sheet for a pane, a flat plane for water, one layer of the
    /// ground. Everything else a definition can ask of ashlar's shader
    /// (anti-tiling, smart weathering, window lights, subsurface, clearcoat,
    /// anisotropy, sheen, horizon occlusion, parallax) refines a surface the
    /// maps already describe, and a game's material can stand in for it. A
    /// facade with window lights, drawn in a game's material, shows its
    /// emissive map in every window, all of them lit.
    #[must_use]
    pub fn needs_ashlar_shader(&self) -> bool {
        let definition = self.definition;
        definition.glazing.is_some()
            || definition.stained_glass.is_some()
            || definition.water.is_some()
            || definition.terrain_splat.is_some()
            || definition.interior_mapping.is_some()
    }

    /// The definition's base colour, which a library writes in sRGB. Its maps
    /// multiply into it.
    #[must_use]
    pub fn base_color(&self) -> Color {
        crate::base_color(self.definition)
    }

    /// The definition's perceptual roughness, before the packed map
    /// multiplies into it.
    #[must_use]
    pub fn roughness(&self) -> f32 {
        self.definition.roughness
    }

    /// The definition's metallic factor, before the packed map multiplies
    /// into it.
    #[must_use]
    pub fn metallic(&self) -> f32 {
        self.definition.metallic
    }

    /// The definition's emissive colour, linear. Its emissive map multiplies
    /// into it, so a map with a black constant emits nothing.
    #[must_use]
    pub fn emissive(&self) -> LinearRgba {
        crate::emissive(self.definition)
    }

    /// The alpha mode ashlar's materials draw this definition with: a mask at
    /// the definition's cutoff, or opaque. ashlar never blends a definition
    /// outside glazing, which [`needs_ashlar_shader`](Self::needs_ashlar_shader)
    /// covers.
    #[must_use]
    pub fn alpha_mode(&self) -> AlphaMode {
        crate::alpha_mode(self.definition.alpha)
    }

    /// Whether the definition is a sheet seen from both sides: lit on its back
    /// face as on its front.
    #[must_use]
    pub fn double_sided(&self) -> bool {
        self.definition.double_sided
    }

    /// The faces to cull: none for a double-sided definition, back faces
    /// otherwise.
    #[must_use]
    pub fn cull_mode(&self) -> Option<bevy::render::render_resource::Face> {
        crate::cull_mode(self.definition)
    }

    /// The definition's base colour map, loaded as sRGB with ashlar's
    /// repeating anisotropic sampler, if its surface names one.
    #[must_use]
    pub fn base_color_map(&self) -> Option<Handle<Image>> {
        self.map(Slot::BaseColor, true)
    }

    /// The definition's tangent-space normal map, loaded as linear. See
    /// [`flips_normal_y`](Self::flips_normal_y) for its green channel.
    #[must_use]
    pub fn normal_map(&self) -> Option<Handle<Image>> {
        self.map(Slot::Normal, false)
    }

    /// The definition's packed map, loaded as linear: occlusion in red,
    /// roughness in green and metallic in blue, as Bevy reads it.
    #[must_use]
    pub fn orm_map(&self) -> Option<Handle<Image>> {
        self.map(Slot::Orm, false)
    }

    /// The definition's height map, loaded as linear, white at the top.
    #[must_use]
    pub fn height_map(&self) -> Option<Handle<Image>> {
        self.map(Slot::Height, false)
    }

    /// The definition's emissive map, loaded as linear.
    #[must_use]
    pub fn emissive_map(&self) -> Option<Handle<Image>> {
        self.map(Slot::Emissive, false)
    }

    /// Whether the normal map's green channel is to be flipped to read it in
    /// Bevy's OpenGL convention, as
    /// [`StandardMaterial::flip_normal_map_y`] does.
    #[must_use]
    pub fn flips_normal_y(&self) -> bool {
        crate::flips_normal_y(self.definition)
    }

    /// The transform from a cooked vertex's UV, in metres, to the maps' own
    /// coordinates: the definition's `tile_metres` and `uv_offset`.
    #[must_use]
    pub fn uv_transform(&self) -> bevy::math::Affine2 {
        crate::uv_transform(self.definition)
    }

    /// The [`StandardMaterial`] ashlar makes for this definition before its
    /// own shader takes over.
    ///
    /// It loads every map the definition names. A provider that wants some of
    /// them reads the constants above and calls the map methods it needs.
    #[must_use]
    pub fn standard(&self) -> StandardMaterial {
        use bevy::asset::VisitAssetDependencies;
        let material = crate::create_material(self.definition, self.server);
        let mut loaded = self.loaded.borrow_mut();
        material.visit_dependencies(&mut |id| loaded.push(id));
        material
    }

    /// Add `material` to its store through the asset server and wrap the
    /// handle. Bevy puts the asset in `Assets<M>` on a following frame, so a
    /// piece may draw a frame late;
    /// [`AshlarReady`](crate::baked::AshlarReady) waits for it, and for the
    /// fields `M` marks `#[dependency]`.
    pub fn add<M: Material>(&self, material: M) -> MaterialHandle {
        MaterialHandle::custom(self.server.add(material))
    }

    fn map(&self, slot: Slot, srgb: bool) -> Option<Handle<Image>> {
        let ashlar::Surface::Files {
            base_color,
            normal,
            orm,
            height,
            emissive,
            ..
        } = &self.definition.surface
        else {
            return None;
        };
        let key = match slot {
            Slot::BaseColor => base_color,
            Slot::Normal => normal,
            Slot::Orm => orm,
            Slot::Height => height,
            Slot::Emissive => emissive,
        };
        let handle = crate::load_map(self.server, key.as_ref()?, srgb);
        self.loaded.borrow_mut().push(handle.id().untyped());
        Some(handle)
    }
}

/// One map of a `Files` surface.
#[derive(Clone, Copy)]
enum Slot {
    BaseColor,
    Normal,
    Orm,
    Height,
    Emissive,
}

/// The vertex layout cooked meshes are uploaded in.
///
/// Set once for every cooked file an app loads, through
/// [`AshlarPlugin::vertex`](crate::baked::AshlarPlugin::vertex).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CookedVertex {
    /// ashlar's 32-byte layout: `POSITION`, `UV_0`,
    /// [`ATTRIBUTE_ASHLAR_FRAME`](crate::ATTRIBUTE_ASHLAR_FRAME) and
    /// [`ATTRIBUTE_ASHLAR_SURFACE`](crate::ATTRIBUTE_ASHLAR_SURFACE). Only
    /// ashlar's own material reads the frame.
    #[default]
    Compact,
    /// `POSITION`, `NORMAL`, `UV_0` and `TANGENT` as Bevy names them, the
    /// surface word kept as
    /// [`ATTRIBUTE_ASHLAR_SURFACE`](crate::ATTRIBUTE_ASHLAR_SURFACE), and
    /// terrain splat weights as
    /// [`ATTRIBUTE_ASHLAR_SPLAT`](crate::ATTRIBUTE_ASHLAR_SPLAT). Any
    /// material with Bevy's default vertex stage draws it.
    ///
    /// ashlar's own material still draws these meshes, without the baked
    /// occlusion and without sway, and a terrain splat material draws its
    /// first layer alone.
    Standard {
        /// Also write `COLOR`, or `None` to leave it out.
        color: Option<VertexColor>,
    },
}

/// What [`CookedVertex::Standard`] writes into `COLOR`.
///
/// ashlar's own material ignores this colour; it is for a game's shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VertexColor {
    /// The baked local occlusion in red, green and blue, and 1 in alpha. Bevy's
    /// standard shader multiplies its base colour by `COLOR`, so this darkens
    /// creases in any material that does the same.
    Occlusion,
    /// The surface word as ashlar's own vertex stage passes it: local
    /// occlusion, sky visibility, curvature mapped to 0..=1 (0.5 is flat), and
    /// 1 on a cut face or 0 elsewhere.
    Surface,
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;

    use super::*;

    #[test]
    fn only_a_surface_the_shader_computes_needs_ashlar() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        let server = app.world().resource::<AssetServer>().clone();
        let library = ashlar::MaterialLibrary::default();
        let binding = ashlar::Binding::new("test:any");
        let needs = |definition: ashlar::MaterialDefinition| {
            PieceMaterialRequest::new(
                (AssetId::default(), &library),
                &binding,
                &definition,
                &server,
            )
            .needs_ashlar_shader()
        };
        let plain = ashlar::MaterialDefinition::default;
        for (what, definition) in [
            (
                "glazing",
                ashlar::MaterialDefinition {
                    glazing: Some(ashlar::GlazingProfile::default()),
                    ..plain()
                },
            ),
            (
                "stained glass",
                ashlar::MaterialDefinition {
                    stained_glass: Some(ashlar::StainedGlassProfile::default()),
                    ..plain()
                },
            ),
            (
                "water",
                ashlar::MaterialDefinition {
                    water: Some(ashlar::WaterProfile::default()),
                    ..plain()
                },
            ),
            (
                "terrain splat",
                ashlar::MaterialDefinition {
                    terrain_splat: Some(ashlar::TerrainSplat::default()),
                    ..plain()
                },
            ),
            (
                "interior mapping",
                ashlar::MaterialDefinition {
                    interior_mapping: Some(ashlar::InteriorMapping::default()),
                    ..plain()
                },
            ),
        ] {
            assert!(needs(definition), "{what}");
        }
        for (what, definition) in [
            ("a plain definition", plain()),
            (
                "window lights",
                ashlar::MaterialDefinition {
                    window_lights: Some(ashlar::WindowLights::default()),
                    ..plain()
                },
            ),
            (
                "anti-tiling",
                ashlar::MaterialDefinition {
                    anti_tiling: Some(ashlar::AntiTiling::default()),
                    ..plain()
                },
            ),
            (
                "a cut-out",
                ashlar::MaterialDefinition {
                    alpha: ashlar::Alpha::Mask { cutoff: 0.5 },
                    ..plain()
                },
            ),
        ] {
            assert!(!needs(definition), "{what}");
        }
    }
}
