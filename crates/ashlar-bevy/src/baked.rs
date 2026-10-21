//! Baked content as Bevy assets: the path a game ships.
//!
//! A content step bakes buildings to `.ashlar` files (`ashlar::BakedBuilding`,
//! ADR 0006) and materials to KTX2 maps beside a file-backed material library.
//! [`AshlarPlugin`] teaches an app to load both through its [`AssetServer`] and
//! to spawn what they describe:
//!
//! - [`BakedBuildingAsset`], loaded from `*.ashlar`, is a building at every
//!   level of detail with its collision proxies, portals and rooms;
//! - [`MaterialLibraryAsset`], loaded from `*.materials.ron`, is the material
//!   library that names the maps, preflighted as it loads so a missing or
//!   miscoloured map is a load error naming the key rather than a black wall;
//! - [`AshlarBuilding`] on an entity asks for one building dressed in one
//!   library. When both have loaded, the plugin spawns the building's pieces as
//!   children of that entity — every level, each with a [`VisibilityRange`]
//!   band — and its collision proxies as children carrying [`AshlarCollider`],
//!   puts its rooms and portals on the entity as [`AshlarSpaces`], marks it
//!   [`AshlarSpawned`] and sends [`AshlarBuildingSpawned`].
//!
//! No feature is needed for any of it. The featureless crate draws `Plain` and
//! `Files` surfaces, which is what a content step writes; a library naming
//! a material graph is refused with a message naming the feature that would
//! bake it, because a bake in front of a frame is a tool's cost and not a
//! game's.
//!
//! ```no_run
//! use ashlar_bevy::prelude::{AshlarBuilding, AshlarPlugin};
//! use bevy::prelude::*;
//!
//! fn setup(mut commands: Commands, server: Res<AssetServer>) {
//!     commands.spawn((
//!         AshlarBuilding {
//!             building: server.load("buildings/outpost.ashlar"),
//!             materials: server.load("materials/library.materials.ron"),
//!         },
//!         Transform::from_xyz(0.0, 0.0, 0.0),
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, AshlarPlugin::default()))
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! # Levels of detail
//!
//! Every level of a baked building is spawned at once, each piece with a
//! [`VisibilityRange`], and Bevy draws the band the camera is in. Level `n`
//! draws from level `n - 1`'s `until` to its own; the last level draws to any
//! distance, unless it too has an `until`, past which the building is culled.
//! Across each boundary the two levels crossfade over a margin of
//! [`AshlarPlugin::crossfade`] times the boundary distance — a tenth by
//! default, so a level ending at 60 m fades out between 60 and 66 m while the
//! next fades in over the same metres.
//!
//! The distance is Bevy's: from the camera to the piece's origin. An element
//! piece's origin is its instance's placement, which is the same point at
//! every level, so the crossfade is between two views of one thing standing in
//! one place. A group's mesh is in building space, so it is drawn about the
//! centre of its bounds at the first level it appears in, the same point at
//! every level after: a large merged building switches level group by group,
//! by each group's own distance, and not by how far the camera is from the
//! building's origin.
//!
//! A concatenated level (`ashlar::LodPolicy::cell`) is stored as groups, one
//! per cell, and drawn the same way: one entity per batch, about the centre of
//! its cell's bounds, with the level's band measured to that centre. It is
//! the level that costs the fewest entities, and the one whose meshes are not
//! shared with anything: every copy of a part in it is its own triangles, so
//! its unique triangles are its drawn triangles. Two levels concatenated at
//! the same cell size share each cell's id and so its pivot, and a batch the
//! coarser of them left unchanged is one entity across both.
//!
//! Handing placed pieces over to cells is not two views of one thing in one
//! place: each piece's band is measured to its instance and the cell's to the
//! cell's centre, so a piece on the far side of its cell would leave its band
//! before the cell entered its own. A piece whose band ends at a boundary is
//! therefore drawn on by its distance to the farthest origin of whatever draws
//! the same elements at the next level, so the camera is never outside both
//! bands. Across that extra stretch both are drawn, the same surface twice,
//! which is the price of never drawing nothing; a small cell keeps it short.
//! Where the two origins are one point, as between placed levels, nothing
//! moves.
//!
//! A piece a coarser level left unchanged is one entity whose band runs on
//! through that level. Two identical pieces crossfading into each other would
//! draw the same triangles twice across the margin for nothing.
//!
//! ## In the browser
//!
//! Bevy 0.19.1 cannot crossfade a [`VisibilityRange`] on WebGL2. A device with
//! fewer than six storage buffers per shader stage gets a uniform buffer for
//! the visibility ranges instead, and the two halves of that fallback disagree:
//! `mesh_view_bindings.wgsl` declares binding 14 as
//! `array<vec4<f32>, 64>`, 1024 bytes, while the bind group layout in
//! `mesh_view_bindings.rs` gives it a `min_binding_size` of
//! `Vec4::min_size()`, 16 bytes. (Between four and five storage buffers the
//! layout picks a storage buffer while the shader still declares the uniform,
//! which fails the same way.) The shader reads binding 14 only to dither a
//! crossfade, so the first mesh with a crossfading range fails pipeline
//! validation and the app quits; an *abrupt* range, one with empty margins,
//! never compiles that code.
//!
//! So on such a device every piece gets an abrupt range, cut at the middle of
//! each crossfade margin: [`Bands::Auto`], the default, decides from the
//! [`RenderDevice`]'s limits when a building spawns. Bevy still culls each
//! piece to its band on the CPU; what a visitor loses is the dithered fade,
//! not the levels, and a game's own [`Visibility`] is untouched. Every
//! browser today runs Bevy on WebGL2, which is where this bites; a native
//! device reports enough storage buffers and keeps the crossfade exactly as
//! before.
//!
//! # Sharing
//!
//! A part is evaluated once however many times a building places it, and the
//! plugin uploads it once: meshes are cached by building asset and contents,
//! and materials by library asset and the whole [`ashlar::Binding`], so every
//! instance of a part, at every level that draws it unchanged and in every
//! building spawned from one file, is one mesh and one material and batches.
//! What a building resolves to is kept too, so its thousandth copy clones
//! handles and reads nothing. [`AshlarCache`] is that cache; a change to either
//! asset, or an asset nothing holds any more, purges its entries.
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result};
use ashlar::{BakedBuilding, CookedBuilding, MaterialLibrary};
use bevy::{
    asset::{
        AssetLoader, AssetPath, LoadContext, LoadState, UntypedAssetId, io::AssetSourceId,
        io::Reader,
    },
    camera::{primitives::Aabb, visibility::VisibilityRange},
    mesh::Indices,
    prelude::*,
    render::renderer::RenderDevice,
};

/// The file extension a baked building is loaded from.
pub const BUILDING_EXTENSION: &str = "ashlar";

/// The file extension a file-backed material library is loaded from. Two dots,
/// because a plain `.ron` belongs to whatever else a game reads as RON.
pub const LIBRARY_EXTENSION: &str = "materials.ron";

/// A baked building, as loaded from a `.ashlar` file.
///
/// Two kinds of file load as this. A version 1 file is the full
/// [`BakedBuilding`], recipe and meshes in full precision, which the plugin
/// narrows, tangent-generates and uploads when the building first spawns; a
/// version 2 file is a [`CookedBuilding`], whose meshes the loader has already
/// turned into render-world-only [`Mesh`] sub-assets (`building.ashlar#mesh3`)
/// on the IO pool, so nothing but the handles and a small table of structure is
/// kept and the first spawn is a walk over handles. [`full`](Self::full) and
/// [`cooked`](Self::cooked) say which one a value is.
#[derive(Asset, TypePath, Debug)]
pub struct BakedBuildingAsset {
    source: BuildingSource,
    /// One handle per cooked mesh, in the file's order; empty for a full file.
    #[dependency]
    meshes: Vec<Handle<Mesh>>,
    /// The box around each cooked mesh, which the spawned pieces carry because
    /// a mesh held by the render world alone has no CPU copy to measure.
    bounds: Vec<Aabb>,
}

#[derive(Debug)]
enum BuildingSource {
    Full(BakedBuilding),
    Cooked(CookedBuilding),
}

impl From<BakedBuilding> for BakedBuildingAsset {
    fn from(building: BakedBuilding) -> Self {
        Self {
            source: BuildingSource::Full(building),
            meshes: Vec::new(),
            bounds: Vec::new(),
        }
    }
}

impl BakedBuildingAsset {
    /// The building, if this was a version 1 file.
    #[must_use]
    pub fn full(&self) -> Option<&BakedBuilding> {
        match &self.source {
            BuildingSource::Full(building) => Some(building),
            BuildingSource::Cooked(_) => None,
        }
    }

    /// The building, mutable, if this was a version 1 file. A change to it is
    /// a modification the plugin respawns what wears it for.
    pub fn full_mut(&mut self) -> Option<&mut BakedBuilding> {
        match &mut self.source {
            BuildingSource::Full(building) => Some(building),
            BuildingSource::Cooked(_) => None,
        }
    }

    /// The structure of the building, if this was a version 2 file. Its
    /// `meshes` are empty: they are [`mesh_handles`](Self::mesh_handles).
    #[must_use]
    pub fn cooked(&self) -> Option<&CookedBuilding> {
        match &self.source {
            BuildingSource::Full(_) => None,
            BuildingSource::Cooked(building) => Some(building),
        }
    }

    /// The uploaded meshes of a version 2 file, in the order its pieces index
    /// them.
    #[must_use]
    pub fn mesh_handles(&self) -> &[Handle<Mesh>] {
        &self.meshes
    }
}

/// A material library, as loaded from a `.materials.ron` file.
///
/// A library's keys are written relative to the root it was baked under, and a
/// game may mount that root as a named asset source (`generated://`) rather than
/// as its default one. The loader therefore resolves every map and strand set
/// key in the source the library itself came from, and a library loaded from a
/// named source holds its keys qualified with it (`generated://materials/..`),
/// so whatever loads a map from the asset loads it from beside the library.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct MaterialLibraryAsset(pub MaterialLibrary);

/// Loads [`BakedBuildingAsset`]s, either version of the file.
///
/// A version 1 file is read whole, and the reader revalidates the recipe
/// inside, so a file written by one version of the rules and read by another
/// says so. A version 2 file is decoded here, on the IO pool: every mesh
/// becomes a labelled sub-asset that only the render world keeps.
#[derive(Default, TypePath)]
pub struct BakedBuildingLoader;

impl AssetLoader for BakedBuildingLoader {
    type Asset = BakedBuildingAsset;
    type Settings = ();
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        (): &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        if CookedBuilding::is_cooked(&bytes) {
            let mut cooked = CookedBuilding::read(&bytes)
                .with_context(|| format!("reading cooked building {}", load_context.path()))
                .map_err(boxed)?;
            let decoded = std::mem::take(&mut cooked.meshes);
            let mut meshes = Vec::with_capacity(decoded.len());
            let mut bounds = Vec::with_capacity(decoded.len());
            for (index, mesh) in decoded.into_iter().enumerate() {
                let [low, high] = mesh.bounds();
                bounds.push(Aabb::from_min_max(Vec3::from(low), Vec3::from(high)));
                meshes.push(load_context.add_labeled_asset(mesh_label(index), cooked_mesh(mesh)));
            }
            return Ok(BakedBuildingAsset {
                source: BuildingSource::Cooked(cooked),
                meshes,
                bounds,
            });
        }
        let building = BakedBuilding::read(&bytes)
            .with_context(|| format!("reading baked building {}", load_context.path()))
            .map_err(boxed)?;
        Ok(BakedBuildingAsset::from(building))
    }

    fn extensions(&self) -> &[&str] {
        &[BUILDING_EXTENSION]
    }
}

/// The label of mesh `index` of a cooked file, as in `terrace.ashlar#mesh3`.
#[must_use]
pub fn mesh_label(index: usize) -> String {
    format!("mesh{index}")
}

/// A cooked mesh as a Bevy [`Mesh`] that lives in the render world alone: the
/// arrays move in without a copy, and once the renderer has uploaded them
/// nothing on the CPU holds them. Tangents and the cut flag are the file's.
fn cooked_mesh(mesh: ashlar::CookedMesh) -> Mesh {
    let mut built = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, mesh.tangents)
    .with_inserted_indices(match mesh.indices {
        ashlar::CookedIndices::U16(indices) => Indices::U16(indices),
        ashlar::CookedIndices::U32(indices) => Indices::U32(indices),
    });
    if let Some(cut) = mesh.cut {
        built.insert_attribute(crate::ATTRIBUTE_ASHLAR_CUT, cut);
    }
    built
}

/// Loads [`MaterialLibraryAsset`]s, and preflights every map and strand set the
/// library names through the same asset reader unless told not to.
#[derive(TypePath)]
pub struct MaterialLibraryLoader {
    /// Open every texture and strand set the library names while it loads.
    pub preflight: bool,
}

impl AssetLoader for MaterialLibraryLoader {
    type Asset = MaterialLibraryAsset;
    type Settings = ();
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        (): &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let path = load_context.path().to_string();
        let source = load_context.path().source().clone_owned();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let mut library = parse_library(&bytes)
            .with_context(|| format!("reading material library {path}"))
            .map_err(boxed)?;
        if self.preflight {
            let textures = crate::texture_keys(&library)
                .with_context(|| format!("preflighting {path}"))
                .map_err(boxed)?;
            for (key, _) in textures {
                let bytes = load_context
                    .read_asset_bytes(in_source(&key, &source))
                    .await
                    .with_context(|| format!("opening texture {key}"))
                    .with_context(|| format!("preflighting {path}"))
                    .map_err(boxed)?;
                crate::check_texture(&bytes, &key)
                    .with_context(|| format!("preflighting {path}"))
                    .map_err(boxed)?;
            }
            let sets = crate::strand_set_keys(&library)
                .with_context(|| format!("preflighting {path}"))
                .map_err(boxed)?;
            for (material, key) in sets {
                let bytes = load_context
                    .read_asset_bytes(in_source(&key, &source))
                    .await
                    .with_context(|| format!("opening strand set {key}"))
                    .with_context(|| format!("material {material}"))
                    .map_err(boxed)?;
                crate::open_strand_set(&bytes, &key, &library.materials[&material])
                    .with_context(|| format!("material {material}"))
                    .map_err(boxed)?;
            }
        }
        qualify(&mut library, &source);
        Ok(MaterialLibraryAsset(library))
    }

    fn extensions(&self) -> &[&str] {
        &[LIBRARY_EXTENSION]
    }
}

/// `key`, relative to the root of `source`, as a path in that source.
pub(crate) fn in_source(key: &str, source: &AssetSourceId<'static>) -> AssetPath<'static> {
    AssetPath::from(key.to_owned()).with_source(source.clone())
}

/// Qualify every key `library` names with `source`, unless it is the default
/// source, where a bare key already resolves and a library stays byte for byte
/// the one on disk.
fn qualify(library: &mut MaterialLibrary, source: &AssetSourceId<'static>) {
    if matches!(source, AssetSourceId::Default) {
        return;
    }
    let qualify = |key: &mut Option<String>| {
        if let Some(key) = key {
            *key = in_source(key, source).to_string();
        }
    };
    for definition in library.materials.values_mut() {
        if let ashlar::Surface::Files {
            base_color,
            normal,
            orm,
            height,
            emissive,
            baked_from: _,
        } = &mut definition.surface
        {
            for key in [base_color, normal, orm, height, emissive] {
                qualify(key);
            }
        }
        if let Some(strands) = &mut definition.strands {
            qualify(&mut strands.baked_set);
        }
    }
}

/// Parse a library and check each definition on its own; the building-bound
/// half of the check happens when a building wears it.
fn parse_library(bytes: &[u8]) -> Result<MaterialLibrary> {
    let text = std::str::from_utf8(bytes).context("the library is not UTF-8")?;
    let library: MaterialLibrary = ron::from_str(text)?;
    for (key, definition) in &library.materials {
        definition.check(&format!("materials[{key}]"))?;
    }
    Ok(library)
}

/// An `anyhow` error as the error an asset loader reports, chain and all.
pub(crate) fn boxed(error: anyhow::Error) -> BevyError {
    let boxed: Box<dyn std::error::Error + Send + Sync> = format!("{error:#}").into();
    BevyError::from(boxed)
}

/// Loads baked buildings and material libraries, and spawns every
/// [`AshlarBuilding`] once both of its assets have loaded.
///
/// Needs an app with [`AssetPlugin`], and `Assets<Mesh>`, `Assets<Image>` and
/// `Assets<StandardMaterial>` initialised, which `DefaultPlugins` is. It adds
/// [`AntiTilingPlugin`](crate::anti_tiling::AntiTilingPlugin) itself, because a
/// library's definitions may ask for anti-tiling.
#[derive(Clone, Debug)]
pub struct AshlarPlugin {
    /// Preflight every map and strand set a material library names while the
    /// library loads. On by default; a game that trusts its content step and
    /// wants the library to load without reading every map twice turns it off.
    pub preflight: bool,
    /// The crossfade across a level boundary, as a fraction of the boundary's
    /// distance. See the module documentation.
    pub crossfade: f32,
    /// How one level gives way to the next: crossfading where the device can
    /// draw it, cut where it cannot. See [`Bands`].
    pub bands: Bands,
}

impl Default for AshlarPlugin {
    fn default() -> Self {
        Self {
            preflight: true,
            crossfade: 0.1,
            bands: Bands::Auto,
        }
    }
}

/// How one level of detail gives way to the next across a boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bands {
    /// [`Crossfade`](Self::Crossfade) where the render device can draw one and
    /// [`Abrupt`](Self::Abrupt) where it cannot, decided from the
    /// [`RenderDevice`] when a building spawns. An app with no render device
    /// yet crossfades natively and cuts on `wasm32`, where a browser's device is
    /// WebGL2 and arrives a few frames after startup. See the module
    /// documentation.
    #[default]
    Auto,
    /// Bevy's dithered crossfade over each margin.
    Crossfade,
    /// A cut at the middle of each margin: an abrupt [`VisibilityRange`],
    /// which Bevy culls on the CPU and never dithers.
    Abrupt,
}

/// The fewest storage buffers per shader stage at which Bevy 0.19.1's shader
/// and bind group layout agree on the visibility-range binding, which a
/// crossfade reads. See the module documentation.
const CROSSFADE_STORAGE_BUFFERS: u32 = 6;

impl Bands {
    /// Whether levels are cut rather than crossfaded on `device`.
    #[must_use]
    pub fn abrupt_on(self, device: Option<&RenderDevice>) -> bool {
        match self {
            Self::Crossfade => false,
            Self::Abrupt => true,
            Self::Auto => device.map_or(cfg!(target_arch = "wasm32"), |device| {
                device.limits().max_storage_buffers_per_shader_stage < CROSSFADE_STORAGE_BUFFERS
            }),
        }
    }
}

/// `range` cut at the middle of each margin: the band a crossfade would
/// switch at, with nothing to dither.
#[must_use]
pub fn abrupt(range: &VisibilityRange) -> VisibilityRange {
    VisibilityRange::abrupt(
        f32::midpoint(range.start_margin.start, range.start_margin.end),
        // The last level's band ends at `f32::MAX`; a midpoint of two of those
        // stays there.
        f32::midpoint(range.end_margin.start, range.end_margin.end),
    )
}

/// Say once, when the renderer is up, whether the adapter can sample the
/// block-compressed maps a content step writes.
///
/// A device without BC is outside what the baked set supports and no fallback
/// set is shipped, so the failure to name is the first one a person would
/// otherwise meet: every map failing to load with the loader's own message,
/// one line a texture. One clear line up front says why.
fn report_texture_compression(
    support: Res<bevy::image::CompressedImageFormatSupport>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
) {
    let name = adapter.map_or_else(|| "unknown adapter".to_owned(), |info| info.name.clone());
    if support.0.contains(bevy::image::CompressedImageFormats::BC) {
        tracing::info!("texture compression: BC7, BC5 and BC6H available on {name}");
    } else {
        tracing::error!(
            "texture compression: {name} reports no BC support (TEXTURE_COMPRESSION_BC); \
             baked materials and impostors are block-compressed and will fail to load on it"
        );
    }
}

impl Plugin for AshlarPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<BakedBuildingAsset>()
            .init_asset::<MaterialLibraryAsset>()
            .register_asset_loader(BakedBuildingLoader)
            .register_asset_loader(MaterialLibraryLoader {
                preflight: self.preflight,
            })
            .init_resource::<AshlarCache>()
            .insert_resource(AshlarCrossfade {
                crossfade: self.crossfade,
                bands: self.bands,
            })
            .add_message::<AshlarBuildingSpawned>()
            .add_systems(
                Update,
                (
                    reload_buildings,
                    spawn_buildings,
                    crate::levels::hold_levels,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                report_texture_compression
                    .run_if(resource_added::<bevy::image::CompressedImageFormatSupport>),
            );
        // A prop's last level may be an impostor, drawn through its own
        // material; see `ImpostorPlugin` for why adding it here is safe when a
        // game adds it too.
        app.add_plugins(crate::impostor::ImpostorPlugin);
        // A definition may ask for anti-tiling, which draws through a material
        // type of its own; added the same way, for the same reason.
        app.add_plugins(crate::anti_tiling::AntiTilingPlugin);
        crate::prop::build(app);
    }
}

/// Ask for a baked building dressed in a material library. The entity's own
/// [`Transform`] places the building; its pieces are spawned as children.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct AshlarBuilding {
    /// The `.ashlar` file.
    pub building: Handle<BakedBuildingAsset>,
    /// The `.materials.ron` library its material keys resolve in.
    pub materials: Handle<MaterialLibraryAsset>,
}

/// On an [`AshlarBuilding`] or [`AshlarProp`](crate::prop::AshlarProp)
/// entity once its children have been spawned.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarSpawned;

/// On an [`AshlarBuilding`] or [`AshlarProp`](crate::prop::AshlarProp) entity
/// whose assets failed to load or whose materials could not be drawn, with the
/// reason. Removing it retries.
#[derive(Component, Clone, Debug)]
pub struct AshlarFailed(pub String);

/// One drawable piece of a spawned building.
#[derive(Component, Clone, Debug)]
pub struct AshlarPiece {
    /// The first level of detail that draws it; zero is the building as
    /// authored. A piece coarser levels left unchanged draws on through them,
    /// and its [`VisibilityRange`] says to what distance.
    pub level: usize,
    /// What it is a piece of, as [`ashlar::Piece::label`] names it.
    pub label: String,
    /// The storey of the group it belongs to, if it has one: what a game hides
    /// to show the storey below. `None` for a cell of a concatenated level,
    /// which spans storeys, so hiding by storey leaves that level drawn.
    pub storey: Option<i32>,
    /// Which side of the envelope its faces are seen from.
    pub side: ashlar::Side,
}

/// One convex collision proxy of a spawned building, in the building's frame:
/// the points a physics crate builds a convex hull collider from.
#[derive(Component, Clone, Debug)]
pub struct AshlarCollider {
    /// The instance that placed it.
    pub instance: String,
    /// The element that declared it.
    pub element: String,
    /// The proxy's vertices, building-local metres.
    pub vertices: Vec<Vec3>,
}

/// The rooms and portals of a spawned building, in the building's frame, on
/// its [`AshlarBuilding`] entity.
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarSpaces {
    /// Every declared room.
    pub rooms: Vec<ashlar::Room>,
    /// Every portal, placed once per instance of the part that marks it.
    pub portals: Vec<ashlar::Portal>,
}

/// Sent once per [`AshlarBuilding`] entity when its children have been spawned.
#[derive(Message, Clone, Copy, Debug)]
pub struct AshlarBuildingSpawned {
    /// The [`AshlarBuilding`] entity.
    pub entity: Entity,
}

/// How levels crossfade; set from [`AshlarPlugin::crossfade`] and
/// [`AshlarPlugin::bands`].
#[derive(Resource, Clone, Copy, Debug)]
pub struct AshlarCrossfade {
    /// Fraction of a boundary's distance the two levels crossfade over.
    pub crossfade: f32,
    /// How one level gives way to the next.
    pub bands: Bands,
}

/// The meshes and materials spawned buildings share.
#[derive(Resource, Default)]
pub struct AshlarCache {
    /// Meshes by building and by content, so a part a coarser level did not
    /// change is one upload however many levels draw it.
    meshes: HashMap<(AssetId<BakedBuildingAsset>, u64), Handle<Mesh>>,
    materials: BTreeMap<(AssetId<MaterialLibraryAsset>, ashlar::Binding), crate::MaterialHandle>,
    /// Everything a building resolves to, once per building and library pair,
    /// so the thousandth instance of a building clones handles and nothing else.
    templates: HashMap<
        (AssetId<BakedBuildingAsset>, AssetId<MaterialLibraryAsset>),
        std::sync::Arc<Spawn>,
    >,
    /// The same for props. A prop's meshes are its asset's own sub-assets, so
    /// only its materials and bands are resolved here.
    pub(crate) prop_templates: HashMap<
        (
            AssetId<crate::prop::PropAsset>,
            AssetId<MaterialLibraryAsset>,
        ),
        std::sync::Arc<crate::prop::PropSpawn>,
    >,
    /// The quad and the material a prop's impostor level draws, once per prop:
    /// they depend on the prop's file alone and not on the library its pieces
    /// wear, so every library shares them.
    pub(crate) prop_impostors:
        HashMap<AssetId<crate::prop::PropAsset>, crate::prop::ImpostorDrawing>,
}

impl AshlarCache {
    /// Distinct meshes uploaded so far.
    #[must_use]
    pub fn meshes(&self) -> usize {
        self.meshes.len()
    }

    /// Distinct materials created so far.
    #[must_use]
    pub fn materials(&self) -> usize {
        self.materials.len()
    }
}

/// The [`VisibilityRange`] of level `index`, or `None` for a building with one
/// level that draws at every distance.
#[must_use]
pub fn level_range(
    levels: &[ashlar::BakedLevel],
    index: usize,
    crossfade: f32,
) -> Option<VisibilityRange> {
    let untils: Vec<Option<f32>> = levels.iter().map(|level| level.until).collect();
    band(&untils, index, crossfade)
}

/// The band of level `index` of a ladder whose levels end at `untils`: the
/// one rule buildings and props are drawn by.
pub(crate) fn band(
    untils: &[Option<f32>],
    index: usize,
    crossfade: f32,
) -> Option<VisibilityRange> {
    let margin = |distance: f32| distance * crossfade.max(0.0);
    let start = index
        .checked_sub(1)
        .and_then(|previous| *untils.get(previous)?)
        .map_or(0.0..0.0, |distance| distance..distance + margin(distance));
    let end = match *untils.get(index)? {
        Some(distance) => distance..distance + margin(distance),
        None if index == 0 => return None,
        None => f32::MAX..f32::MAX,
    };
    // Bevy asks that the fade in ends before the fade out starts.
    let start = start.start..start.end.min(end.start);
    Some(VisibilityRange {
        start_margin: start,
        end_margin: end,
        use_aabb: false,
    })
}

/// Everything one building spawns, resolved before anything is spawned, so a
/// failure leaves the entity untouched.
type PieceSpawn = (
    Handle<Mesh>,
    crate::MaterialHandle,
    Transform,
    AshlarPiece,
    Option<VisibilityRange>,
    // The mesh's box, for a mesh the render world alone holds.
    Option<Aabb>,
);

#[derive(Clone)]
struct Spawn {
    pieces: Vec<PieceSpawn>,
    colliders: Vec<AshlarCollider>,
    spaces: AshlarSpaces,
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn spawn_buildings(
    mut commands: Commands,
    roots: Query<(Entity, &AshlarBuilding), (Without<AshlarSpawned>, Without<AshlarFailed>)>,
    buildings: Res<Assets<BakedBuildingAsset>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut anti_tiled: ResMut<Assets<crate::anti_tiling::AntiTilingMaterial>>,
    mut cache: ResMut<AshlarCache>,
    lod: Res<AshlarCrossfade>,
    device: Option<Res<RenderDevice>>,
    mut spawned: MessageWriter<AshlarBuildingSpawned>,
) {
    // Decided per spawn rather than once, because a browser's render device
    // arrives after startup; see `Bands::Auto`.
    let cut = lod.bands.abrupt_on(device.as_deref());
    for (entity, request) in &roots {
        for (id, what) in [
            (request.building.id().untyped(), "building"),
            (request.materials.id().untyped(), "material library"),
        ] {
            if let Some(LoadState::Failed(error)) = server.get_load_state(id) {
                let reason = format!("the {what} failed to load: {error}");
                tracing::error!("{reason}");
                commands.entity(entity).insert(AshlarFailed(reason));
            }
        }
        let (Some(building), Some(library)) = (
            buildings.get(&request.building),
            libraries.get(&request.materials),
        ) else {
            continue;
        };
        let mut cx = crate::UploadContext {
            server: &server,
            meshes: &mut meshes,
            materials: &mut materials,
            anti_tiled: Some(&mut anti_tiled),
        };
        let template_key = (request.building.id(), request.materials.id());
        let resolved = match cache.templates.get(&template_key) {
            Some(template) => Ok(template.clone()),
            None => resolve(
                (request.building.id(), building),
                (request.materials.id(), &library.0),
                lod.crossfade,
                &mut cache,
                &mut cx,
            )
            .map(|spawn| {
                let template = std::sync::Arc::new(spawn);
                cache.templates.insert(template_key, template.clone());
                template
            }),
        };
        match resolved {
            Ok(spawn) => {
                let spawn = Spawn::clone(&spawn);
                commands.entity(entity).with_children(|parent| {
                    for (mesh, material, transform, piece, range, aabb) in spawn.pieces {
                        let mut child = parent.spawn((Mesh3d(mesh), transform, piece));
                        material.insert(&mut child);
                        if let Some(aabb) = aabb {
                            child.insert(aabb);
                        }
                        if let Some(range) = range {
                            child.insert(if cut { abrupt(&range) } else { range });
                        }
                    }
                    for collider in spawn.colliders {
                        parent.spawn((collider, Transform::IDENTITY));
                    }
                });
                commands
                    .entity(entity)
                    .insert((spawn.spaces, AshlarSpawned));
                spawned.write(AshlarBuildingSpawned { entity });
            }
            Err(error) => {
                let reason = format!("{error:#}");
                tracing::error!("spawning a baked building: {reason}");
                commands.entity(entity).insert(AshlarFailed(reason));
            }
        }
    }
}

impl AshlarCache {
    /// A piece's mesh, drawn about `pivot`, uploaded once per building.
    fn mesh(
        &mut self,
        building: AssetId<BakedBuildingAsset>,
        mesh: &ashlar::TriangleMesh,
        pivot: Vec3,
        meshes: &mut Assets<Mesh>,
    ) -> Result<Handle<Mesh>> {
        let key = (building, content_hash(mesh, pivot));
        if let Some(handle) = self.meshes.get(&key) {
            return Ok(handle.clone());
        }
        let mut built = crate::mesh(mesh)?;
        if pivot != Vec3::ZERO {
            built.translate_by(-pivot);
        }
        let handle = meshes.add(built);
        self.meshes.insert(key, handle.clone());
        Ok(handle)
    }

    /// A binding's material, created once per library. A prop's material key
    /// is a binding with no parameters, so a building and a prop wearing one
    /// key from one library share the material. Which store it goes in is the
    /// definition's to say; see [`crate::add_material`].
    pub(crate) fn material(
        &mut self,
        library: AssetId<MaterialLibraryAsset>,
        binding: &ashlar::Binding,
        definition: &ashlar::MaterialDefinition,
        server: &AssetServer,
        materials: &mut Assets<StandardMaterial>,
        anti_tiled: Option<&mut Assets<crate::anti_tiling::AntiTilingMaterial>>,
    ) -> crate::MaterialHandle {
        let key = (library, binding.clone());
        if let Some(handle) = self.materials.get(&key) {
            return handle.clone();
        }
        let handle = crate::add_material(
            definition,
            crate::create_material(definition, server),
            materials,
            anti_tiled,
        );
        self.materials.insert(key, handle.clone());
        handle
    }

    /// Forget every material of a library that changed or that nothing holds.
    pub(crate) fn purge_libraries(&mut self, stale: &[AssetId<MaterialLibraryAsset>]) {
        self.materials.retain(|(id, _), _| !stale.contains(id));
        self.templates
            .retain(|(_, library), _| !stale.contains(library));
        self.prop_templates
            .retain(|(_, library), _| !stale.contains(library));
    }
}

/// A hash of a mesh's contents and the pivot it is drawn about: two pieces
/// with the same hash are the same upload.
pub(crate) fn content_hash(mesh: &ashlar::TriangleMesh, pivot: Vec3) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for value in mesh
        .positions
        .iter()
        .chain(&mesh.normals)
        .flat_map(ashlar::glam::DVec3::to_array)
        .chain(mesh.uvs.iter().flatten().copied())
    {
        value.to_bits().hash(&mut hasher);
    }
    mesh.indices.hash(&mut hasher);
    for value in mesh.colors.iter().flatten().flatten() {
        value.to_bits().hash(&mut hasher);
    }
    for (name, data) in &mesh.attributes {
        name.hash(&mut hasher);
        hash_vertex_data(data, &mut hasher);
    }
    pivot.to_array().map(f32::to_bits).hash(&mut hasher);
    hasher.finish()
}

/// One named stream into `hasher`, variant and bits.
fn hash_vertex_data(data: &ashlar::VertexData, hasher: &mut impl std::hash::Hasher) {
    use ashlar::VertexData;
    use std::hash::Hash;
    let bits = |values: &mut dyn Iterator<Item = f32>, hasher: &mut dyn std::hash::Hasher| {
        for value in values {
            hasher.write_u32(value.to_bits());
        }
    };
    std::mem::discriminant(data).hash(hasher);
    match data {
        VertexData::F32(values) => bits(&mut values.iter().copied(), hasher),
        VertexData::F32x2(values) => bits(&mut values.iter().flatten().copied(), hasher),
        VertexData::F32x3(values) => bits(&mut values.iter().flatten().copied(), hasher),
        VertexData::F32x4(values) => bits(&mut values.iter().flatten().copied(), hasher),
        VertexData::U32(values) => values.hash(hasher),
        // A stream this crate cannot upload fails in `mesh` anyway.
        other => format!("{other:?}").hash(hasher),
    }
}

/// A transform's translation and rotation as bits, for comparing two exactly.
fn transform_bits(transform: &Transform) -> [u32; 7] {
    let mut bits = [0; 7];
    for (bit, value) in bits.iter_mut().zip(
        transform
            .translation
            .to_array()
            .into_iter()
            .chain(transform.rotation.to_array()),
    ) {
        *bit = value.to_bits();
    }
    bits
}

/// Where each group is drawn from: the centre of its bounds at the first level
/// it appears in with any. A level switches on its distance from the camera to
/// the piece's origin, and a group's mesh is in building space, so drawn from
/// the building's own origin a large group would switch level by its distance
/// to one end, and a concatenated cell at the far side of a city block by the
/// distance to the block's corner.
///
/// The first level, and not each level's own bounds, because a group that
/// several levels draw is one thing in one place: a merge group re-meshed at a
/// coarser level, or a cell two levels concatenate at the same size, crossfades
/// between two views of itself about one point, and a batch the coarser level
/// left unchanged stays one entity.
fn group_pivots(baked: &BakedBuilding) -> HashMap<String, Vec3> {
    let mut pivots = HashMap::new();
    for group in baked.levels.iter().flat_map(|level| &level.groups) {
        if let Some([low, high]) = group.bounds {
            pivots
                .entry(group.id.clone())
                .or_insert_with(|| ((low + high) * 0.5).as_vec3());
        }
    }
    pivots
}

/// The band of a piece drawn at one level and, unchanged, at the next.
pub(crate) fn extend_band(
    earlier: Option<&VisibilityRange>,
    later: Option<&VisibilityRange>,
) -> Option<VisibilityRange> {
    let (earlier, later) = (earlier?, later?);
    Some(VisibilityRange {
        start_margin: earlier.start_margin.clone(),
        end_margin: later.end_margin.clone(),
        use_aabb: false,
    })
}

/// What a spawned piece draws: one placed element, or a batch of a group or
/// of a concatenated level's cell, which draws every operand of it.
enum Draws {
    Element(String, String),
    Group(String),
    Unknown,
}

impl Draws {
    fn of(origin: &ashlar::PieceOrigin<'_>) -> Self {
        match *origin {
            ashlar::PieceOrigin::Element {
                instance, element, ..
            } => Self::Element(instance.to_owned(), element.to_owned()),
            ashlar::PieceOrigin::Group { group, .. } => Self::Group(group.to_owned()),
            // An origin this crate does not know hands nothing over.
            _ => Self::Unknown,
        }
    }
}

/// The pieces of one level by what makes two pieces the same drawing, to
/// their index in the building's pieces.
type Drawn = HashMap<(AssetId<Mesh>, UntypedAssetId, [u32; 7], String), usize>;

/// Each group's operands at one level, by group id.
fn operands_by_group(baked: &BakedBuilding, level: usize) -> HashMap<&str, &[ashlar::Operand]> {
    baked
        .levels
        .get(level)
        .into_iter()
        .flat_map(|level| &level.groups)
        .map(|group| (group.id.as_str(), group.operands.as_slice()))
        .collect()
}

/// Where each placed element is drawn from at one level: the origin of every
/// piece that draws some of it, which is the point Bevy measures that piece's
/// band to.
#[derive(Default)]
struct Origins {
    of: HashMap<(String, String), Vec<Vec3>>,
    /// Groups whose operands are already entered: a group's batches share
    /// one pivot, and a cell names thousands of operands.
    groups: HashSet<String>,
}

impl Origins {
    fn enter(&mut self, what: &Draws, operands: &HashMap<&str, &[ashlar::Operand]>, at: Vec3) {
        let mut add = |instance: &str, element: &str| {
            let origins = self
                .of
                .entry((instance.to_owned(), element.to_owned()))
                .or_default();
            if !origins.contains(&at) {
                origins.push(at);
            }
        };
        match what {
            Draws::Element(instance, element) => add(instance, element),
            Draws::Group(group) => {
                if self.groups.insert(group.clone()) {
                    for member in operands.get(group.as_str()).copied().unwrap_or_default() {
                        add(&member.instance, &member.element);
                    }
                }
            }
            Draws::Unknown => {}
        }
    }

    /// How far the farthest piece that draws `(instance, element)` at this
    /// level stands from `from`; zero where nothing draws it.
    fn reach(&self, from: Vec3, instance: &str, element: &str) -> f32 {
        self.of
            .get(&(instance.to_owned(), element.to_owned()))
            .into_iter()
            .flatten()
            .fold(0.0, |far, at| far.max(from.distance(*at)))
    }
}

/// Push out the end of the band of every piece of the level before that this
/// level does not carry on, by its distance to the farthest origin that draws
/// the same elements here, as `origins` lists them; `operands` are the groups
/// of the level before. See [`resolve`].
fn hand_over(
    pieces: &mut [PieceSpawn],
    draws: &[Draws],
    (previous, current): (&Drawn, &Drawn),
    operands: &HashMap<&str, &[ashlar::Operand]>,
    origins: &Origins,
) {
    let carried: HashSet<usize> = current.values().copied().collect();
    let mut ended: Vec<usize> = previous
        .values()
        .copied()
        .filter(|at| !carried.contains(at))
        .collect();
    ended.sort_unstable();
    ended.dedup();
    let mut reach_of_group: HashMap<&str, f32> = HashMap::new();
    for at in ended {
        let from = pieces[at].2.translation;
        let reach = match &draws[at] {
            Draws::Element(instance, element) => origins.reach(from, instance, element),
            // Every batch of a group is drawn about one pivot, so its reach is
            // the group's, worked out once.
            Draws::Group(group) => match operands.get_key_value(group.as_str()) {
                Some((&key, members)) => *reach_of_group.entry(key).or_insert_with(|| {
                    members.iter().fold(0.0, |far, member| {
                        far.max(origins.reach(from, &member.instance, &member.element))
                    })
                }),
                None => 0.0,
            },
            Draws::Unknown => 0.0,
        };
        if reach > 0.0
            && let Some(band) = &mut pieces[at].4
        {
            band.end_margin = band.end_margin.start + reach..band.end_margin.end + reach;
        }
    }
}

/// One drawable piece of a level, whichever kind of file it came from.
struct PieceInput<'a> {
    origin: ashlar::PieceOrigin<'a>,
    storey: Option<i32>,
    side: ashlar::Side,
    pose: ashlar::Pose,
    binding: &'a ashlar::Binding,
    mesh: MeshInput<'a>,
}

/// Where a piece's triangles are: in full precision, to be narrowed and
/// uploaded here, or already a mesh asset.
#[derive(Clone, Copy)]
enum MeshInput<'a> {
    Source(&'a ashlar::TriangleMesh),
    Cooked(usize),
}

/// One level, holding what its pieces borrow.
enum LevelInput<'a> {
    Full(Box<ashlar::MeshedBuilding>),
    Cooked(&'a CookedBuilding, usize),
}

impl LevelInput<'_> {
    fn pieces(&self) -> Vec<PieceInput<'_>> {
        match self {
            Self::Full(meshed) => meshed
                .pieces()
                .map(|piece| PieceInput {
                    origin: piece.origin,
                    storey: piece.storey,
                    side: piece.side,
                    pose: piece.pose,
                    binding: piece.binding,
                    mesh: MeshInput::Source(piece.mesh),
                })
                .collect(),
            Self::Cooked(building, level) => building
                .pieces(*level)
                .map(|piece| PieceInput {
                    origin: piece.origin,
                    storey: piece.storey,
                    side: piece.side,
                    pose: piece.pose,
                    binding: piece.binding,
                    mesh: MeshInput::Cooked(piece.mesh as usize),
                })
                .collect(),
        }
    }
}

/// What [`resolve`] needs of a building, the same for both kinds of file.
trait BuildingView {
    fn check_library(&self, library: &MaterialLibrary) -> Result<(), ashlar::ValidationError>;
    fn untils(&self) -> Vec<Option<f32>>;
    fn pivots(&self) -> HashMap<String, Vec3>;
    fn operands(&self, level: usize) -> HashMap<&str, &[ashlar::Operand]>;
    fn level(&self, index: usize) -> Result<LevelInput<'_>>;
    fn colliders_and_spaces(&self) -> Result<(Vec<AshlarCollider>, AshlarSpaces)>;
}

impl BuildingView for BakedBuilding {
    fn check_library(&self, library: &MaterialLibrary) -> Result<(), ashlar::ValidationError> {
        library.check_for(self.building())
    }

    fn untils(&self) -> Vec<Option<f32>> {
        self.levels.iter().map(|level| level.until).collect()
    }

    fn pivots(&self) -> HashMap<String, Vec3> {
        group_pivots(self)
    }

    fn operands(&self, level: usize) -> HashMap<&str, &[ashlar::Operand]> {
        operands_by_group(self, level)
    }

    fn level(&self, index: usize) -> Result<LevelInput<'_>> {
        Ok(LevelInput::Full(Box::new(
            BakedBuilding::level(self, index).context("a level in range")?,
        )))
    }

    fn colliders_and_spaces(&self) -> Result<(Vec<AshlarCollider>, AshlarSpaces)> {
        colliders_and_spaces(self)
    }
}

impl BuildingView for CookedBuilding {
    fn check_library(&self, library: &MaterialLibrary) -> Result<(), ashlar::ValidationError> {
        library.check_for(self)
    }

    fn untils(&self) -> Vec<Option<f32>> {
        self.levels.iter().map(|level| level.until).collect()
    }

    fn pivots(&self) -> HashMap<String, Vec3> {
        self.group_pivots()
            .into_iter()
            .map(|(id, pivot)| (id.to_owned(), Vec3::from(pivot)))
            .collect()
    }

    fn operands(&self, level: usize) -> HashMap<&str, &[ashlar::Operand]> {
        self.levels
            .get(level)
            .into_iter()
            .flat_map(|level| &level.groups)
            .map(|group| (group.id.as_str(), group.operands.as_slice()))
            .collect()
    }

    fn level(&self, index: usize) -> Result<LevelInput<'_>> {
        anyhow::ensure!(index < self.levels.len(), "a level in range");
        Ok(LevelInput::Cooked(self, index))
    }

    fn colliders_and_spaces(&self) -> Result<(Vec<AshlarCollider>, AshlarSpaces)> {
        let colliders = self
            .colliders()
            .into_iter()
            .map(|collider| AshlarCollider {
                instance: collider.instance,
                element: collider.element,
                vertices: collider
                    .solid
                    .vertices
                    .iter()
                    .map(|v| v.as_vec3())
                    .collect(),
            })
            .collect();
        let portals = self
            .portals
            .iter()
            .map(|portal| ashlar::Portal {
                id: portal.id.clone(),
                instance: portal.instance.clone(),
                element: portal.element.clone(),
                corners: portal.corners.map(ashlar::glam::DVec3::from_array),
                normal: ashlar::glam::DVec3::from_array(portal.normal),
                storey: portal.storey,
            })
            .collect();
        Ok((
            colliders,
            AshlarSpaces {
                rooms: self.rooms.clone(),
                portals,
            },
        ))
    }
}

/// Resolve every piece, collider and space of one building, uploading meshes
/// and creating materials through the cache.
///
/// A piece whose band ends at a boundary hands over to the pieces of the next
/// level that draw the same placed elements, and Bevy measures each band to
/// its own entity's origin. Where those are one point, as an element's
/// instance or a merge group's pivot is at every level, the two bands meet.
/// Where they are not, as when placed pieces give way to a concatenated
/// level's cells, a piece at the far side of its cell would be out of its band
/// before the cell was in its own, and a hole would open. So the ending
/// piece's band is pushed out by its distance to the farthest origin it hands
/// over to: by the triangle inequality the camera is then never past the one
/// band and short of the other, and across a crossfade the next level's
/// dither is always at least as far in as this one's is out. The price is a
/// band in which both are drawn, the same surface twice for the pieces
/// nearest the camera, never nothing.
fn resolve(
    (building_id, asset): (AssetId<BakedBuildingAsset>, &BakedBuildingAsset),
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibrary),
    crossfade: f32,
    cache: &mut AshlarCache,
    cx: &mut crate::UploadContext<'_>,
) -> Result<Spawn> {
    match &asset.source {
        BuildingSource::Full(baked) => assemble(
            baked,
            asset,
            building_id,
            (library_id, library),
            crossfade,
            cache,
            cx,
        ),
        BuildingSource::Cooked(cooked) => assemble(
            cooked,
            asset,
            building_id,
            (library_id, library),
            crossfade,
            cache,
            cx,
        ),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one walk over the levels of a building, whose steps share the running state"
)]
fn assemble(
    view: &impl BuildingView,
    asset: &BakedBuildingAsset,
    building_id: AssetId<BakedBuildingAsset>,
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibrary),
    crossfade: f32,
    cache: &mut AshlarCache,
    cx: &mut crate::UploadContext<'_>,
) -> Result<Spawn> {
    view.check_library(library)
        .context("the material library does not dress this building")?;
    let pivots = view.pivots();
    let untils = view.untils();
    let mut pieces: Vec<PieceSpawn> = Vec::new();
    // What each of `pieces` draws, so a boundary can find where it is drawn
    // next.
    let mut draws: Vec<Draws> = Vec::new();
    // The pieces of the level before, by what makes two pieces the same
    // drawing: one that did not change at this level extends that entity's
    // band rather than spawning a twin.
    let mut previous = Drawn::new();
    let mut previous_operands = view.operands(0);
    for index in 0..untils.len() {
        let range = band(&untils, index, crossfade);
        let level = view.level(index)?;
        let mut current = Drawn::new();
        let operands = view.operands(index);
        let mut origins = Origins::default();
        for piece in level.pieces() {
            let definition = crate::definition(library, piece.binding)
                .with_context(|| format!("material {}", piece.binding))?;
            let label = piece_label(&piece.origin, piece.binding);
            crate::files_only(&definition, piece.binding, &label)?;
            if let MeshInput::Source(mesh) = piece.mesh
                && mesh.positions.is_empty()
            {
                continue;
            }
            let pivot = match piece.origin {
                ashlar::PieceOrigin::Group { group, .. } => {
                    pivots.get(group).copied().unwrap_or(Vec3::ZERO)
                }
                _ => Vec3::ZERO,
            };
            let (mesh, aabb) = match piece.mesh {
                MeshInput::Source(mesh) => (
                    cache
                        .mesh(building_id, mesh, pivot, cx.meshes)
                        .with_context(|| format!("uploading {label}"))?,
                    None,
                ),
                // Already about its pivot, in the file.
                MeshInput::Cooked(at) => (
                    asset
                        .meshes
                        .get(at)
                        .with_context(|| format!("{label} names mesh {at}"))?
                        .clone(),
                    asset.bounds.get(at).copied(),
                ),
            };
            let material = cache.material(
                library_id,
                piece.binding,
                &definition,
                cx.server,
                cx.materials,
                cx.anti_tiled.as_deref_mut(),
            );
            let rotation = piece.pose.rotation.as_quat();
            let transform = Transform {
                translation: piece.pose.translation.as_vec3() + rotation * pivot,
                rotation,
                ..default()
            };
            let what = Draws::of(&piece.origin);
            origins.enter(&what, &operands, transform.translation);
            let same = (
                mesh.id(),
                material.id(),
                transform_bits(&transform),
                label.clone(),
            );
            if let Some(&at) = previous.get(&same) {
                // Drawn unchanged at this level too: the entity's band runs on.
                pieces[at].4 = extend_band(pieces[at].4.as_ref(), range.as_ref());
                current.insert(same, at);
                continue;
            }
            current.insert(same, pieces.len());
            draws.push(what);
            pieces.push((
                mesh,
                material,
                transform,
                AshlarPiece {
                    level: index,
                    label,
                    storey: piece.storey,
                    side: piece.side,
                },
                range.clone(),
                aabb,
            ));
        }
        // Every piece of the level before that this level does not carry on
        // hands what it drew over to pieces measured from their own origins.
        hand_over(
            &mut pieces,
            &draws,
            (&previous, &current),
            &previous_operands,
            &origins,
        );
        previous = current;
        previous_operands = operands;
    }
    let (colliders, spaces) = view.colliders_and_spaces()?;
    Ok(Spawn {
        pieces,
        colliders,
        spaces,
    })
}

/// A piece's readable name, as [`ashlar::Piece::label`] spells it.
fn piece_label(origin: &ashlar::PieceOrigin<'_>, binding: &ashlar::Binding) -> String {
    match *origin {
        ashlar::PieceOrigin::Element {
            instance, element, ..
        } => format!("{instance}/{element}"),
        ashlar::PieceOrigin::Group { group, .. } => format!("{group}/{}", binding.material),
        // An origin this crate does not know is named by what it is.
        _ => format!("piece/{}", binding.material),
    }
}

/// Level zero's collision proxies and portals, and the recipe's rooms: the
/// same at every level, because physics and portals run at every distance.
fn colliders_and_spaces(baked: &BakedBuilding) -> Result<(Vec<AshlarCollider>, AshlarSpaces)> {
    let level_zero = baked.level(0).context("a baked building has level zero")?;
    let colliders = level_zero
        .colliders()
        .into_iter()
        .map(|collider| AshlarCollider {
            instance: collider.instance,
            element: collider.element,
            vertices: collider
                .solid
                .vertices
                .iter()
                .map(|v| v.as_vec3())
                .collect(),
        })
        .collect();
    let spaces = AshlarSpaces {
        rooms: baked.building().recipe().rooms.clone(),
        portals: level_zero.portals(),
    };
    Ok((colliders, spaces))
}

/// Keep spawned buildings in step with their files.
///
/// A file that changed on disk respawns what wears it: its children go, its
/// cache entries go, and the spawn system builds it again next frame. A file
/// that finished loading clears an earlier failure on what asks for it, so a
/// game started before its content step ran recovers when the files arrive.
/// An asset nothing holds any more takes its cache entries with it.
fn reload_buildings(
    mut commands: Commands,
    mut building_events: MessageReader<AssetEvent<BakedBuildingAsset>>,
    mut library_events: MessageReader<AssetEvent<MaterialLibraryAsset>>,
    roots: Query<(
        Entity,
        &AshlarBuilding,
        Option<&Children>,
        Has<AshlarFailed>,
    )>,
    // Disabled children too: a game that takes pieces out of play with
    // `Disabled` (a city past its draw distance) would otherwise keep them
    // under the root beside the fresh set, and draw the building twice when
    // it brought them back.
    colliders: Query<
        (),
        (
            Or<(With<AshlarPiece>, With<AshlarCollider>)>,
            Allow<bevy::ecs::entity_disabling::Disabled>,
        ),
    >,
    mut cache: ResMut<AshlarCache>,
) {
    let buildings = AssetChanges::read(&mut building_events);
    let libraries = AssetChanges::read(&mut library_events);
    if buildings.is_empty() && libraries.is_empty() {
        return;
    }
    cache
        .meshes
        .retain(|(id, _), _| !buildings.stale.contains(id));
    cache
        .templates
        .retain(|(building, _), _| !buildings.stale.contains(building));
    cache.purge_libraries(&libraries.stale);
    for (entity, request, children, failed) in &roots {
        let building = request.building.id();
        let materials = request.materials.id();
        if buildings.modified.contains(&building) || libraries.modified.contains(&materials) {
            for child in children.into_iter().flatten() {
                if colliders.contains(*child) {
                    commands.entity(*child).despawn();
                }
            }
            commands.entity(entity).remove::<(
                AshlarSpawned,
                AshlarSpaces,
                AshlarFailed,
                crate::levels::LevelHolds,
            )>();
        } else if failed
            && (buildings.loaded.contains(&building) || libraries.loaded.contains(&materials))
        {
            commands.entity(entity).remove::<AshlarFailed>();
        }
    }
}

/// What one frame's asset events say about one asset type.
pub(crate) struct AssetChanges<A: Asset> {
    /// Changed on disk: respawn what wears it.
    pub(crate) modified: Vec<AssetId<A>>,
    /// Finished loading: retry what failed on it.
    pub(crate) loaded: Vec<AssetId<A>>,
    /// Changed or no longer held: its cache entries are stale.
    pub(crate) stale: Vec<AssetId<A>>,
}

impl<A: Asset> AssetChanges<A> {
    pub(crate) fn read(events: &mut MessageReader<AssetEvent<A>>) -> Self {
        let mut changes = Self {
            modified: Vec::new(),
            loaded: Vec::new(),
            stale: Vec::new(),
        };
        for event in events.read() {
            match *event {
                AssetEvent::Modified { id } => {
                    changes.modified.push(id);
                    changes.stale.push(id);
                }
                AssetEvent::LoadedWithDependencies { id } => changes.loaded.push(id),
                AssetEvent::Unused { id } | AssetEvent::Removed { id } => changes.stale.push(id),
                AssetEvent::Added { .. } => {}
            }
        }
        changes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.modified.is_empty() && self.loaded.is_empty() && self.stale.is_empty()
    }
}
