//! Cooked content as Bevy assets: the path a game ships.
//!
//! A content step cooks buildings and props to `.ashlar` files
//! (`ashlar::CookedBuilding`, version 5) and materials to KTX2 maps beside a
//! file-backed material library. [`AshlarPlugin`] teaches an app to load both
//! through its [`AssetServer`] and to spawn what they describe:
//!
//! - [`BakedBuildingAsset`], loaded from `*.ashlar`, is a cooked building or
//!   prop at every level of detail with its uploaded render-world sub-meshes,
//!   collision proxies, root colliders, impostors, portals and rooms;
//! - [`MaterialLibraryAsset`], loaded from `*.materials.ron`, is the material
//!   library that names the maps;
//! - [`AshlarBuilding`] on an entity asks for one cooked `.ashlar` asset
//!   dressed in one library. When both have loaded, the plugin spawns its
//!   pieces as children of that entity — every level, each with a
//!   [`VisibilityRange`] band — along with any [`AshlarImpostor`] and
//!   [`AshlarGltfMount`] children, puts its collision shapes on the entity as
//!   [`AshlarColliders`] and its rooms and portals as [`AshlarSpaces`], marks it
//!   [`AshlarSpawned`] and sends [`AshlarBuildingSpawned`]. A building that
//!   places loose things by reference spawns each as a child root of its own;
//!   see [`things`](crate::things).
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
//! Every level of a cooked asset is spawned at once, each piece with a
//! [`VisibilityRange`], and Bevy draws the band the camera is in. Level `n`
//! draws from level `n - 1`'s `until` to its own; the last level draws to any
//! distance, unless it too has an `until`, past which the asset is culled.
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
//! its cell's bounds, with the level's band measured to that centre.
//!
//! Handing placed pieces over to cells is not two views of one thing in one
//! place: each piece's band is measured to its instance and the cell's to the
//! cell's centre, so a piece on the far side of its cell would leave its band
//! before the cell entered its own. A piece whose band ends at a boundary is
//! therefore drawn on by its distance to the farthest origin of whatever draws
//! the same elements at the next level, and by one more margin, so it starts
//! to fade only once what takes over has faded in: two pieces at two points
//! cannot dither into each other, and the camera never sees either half
//! drawn.
//!
//! A stand-in placement (`ashlar::StandIn`) is handed over to the same way. A
//! tower's shell stands at one point and the storeys it replaces at others, a
//! hundred metres apart up a tall tower, so each storey's pieces are drawn on
//! past the boundary by their distance to the farthest piece of the shell
//! and one margin (`CookedInstance::replaces` says which placements a
//! stand-in replaces). Across that stretch both are
//! drawn, so a stand-in should sit inside what it replaces, as a shell inside
//! a facade does. A stand-in element replaces elements of its own placement,
//! which stand at its own origin, and crossfades with them exactly. Inside a
//! group or a cell either stand-in is drawn about the batch's pivot, and the
//! pieces it replaces are drawn on by their distance to that pivot instead.
//!
//! A piece a coarser level left unchanged is one entity whose band runs on
//! through that level. Two identical pieces crossfading into each other would
//! draw the same triangles twice across the margin for nothing.
//!
//! ## In the browser
//!
//! Bevy's dithered crossfade reads the visibility ranges from a storage
//! buffer, and needs six of them per shader stage. WebGPU guarantees eight, so
//! a browser crossfades as a desktop does. [`Bands::Abrupt`] is there for a
//! game that wants its levels cut at the middle of each margin instead.
//!
//! # Joints and breakables
//!
//! A jointed element's pieces are not children of the root. Each joint of
//! each placement gets an entity of its own under the root, carrying
//! [`AshlarJoint`](crate::joints::AshlarJoint), and the joint's pieces at
//! every level are that entity's children; see [`joints`](crate::joints). A
//! fracturable element is spawned whole, and its shards are resolved beside it
//! for an [`AshlarBreak`](crate::fracture::AshlarBreak) to swap in; see
//! [`fracture`](crate::fracture).
//!
//! # Sharing
//!
//! Every cooked mesh is uploaded once as a render-world-only sub-asset of its
//! [`BakedBuildingAsset`], materials are cached by library asset and the whole
//! [`ashlar::Binding`], and impostor quads and materials are cached per cooked
//! asset and level. What an asset resolves to is kept too, so its thousandth
//! copy clones handles and reads nothing. [`AshlarCache`] is that cache; a
//! change to either asset, or an asset nothing holds any more, purges its
//! entries.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.
// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.
use anyhow::{Context as ContextExt, Result};
use ashlar::{CookedBuilding, CookedLevel, MaterialLibrary, prop::ImpostorRef};
use bevy::{
    asset::{
        AssetLoader, AssetPath, LoadContext, LoadState, UntypedAssetId, io::AssetSourceId,
        io::Reader,
    },
    camera::{primitives::Aabb, visibility::VisibilityRange},
    light::NotShadowCaster,
    mesh::Indices,
    prelude::*,
};

use crate::impostor::{ImpostorMaterial, impostor_material, impostor_quad, load_impostor_images};

/// The file extension a cooked building or prop is loaded from.
pub const BUILDING_EXTENSION: &str = "ashlar";

/// The file extension a file-backed material library is loaded from. Two dots,
/// because a plain `.ron` belongs to whatever else a game reads as RON.
pub const LIBRARY_EXTENSION: &str = "materials.ron";

/// A cooked building or prop, as loaded from a version 5 `.ashlar` file.
///
/// Its meshes have already been turned into render-world-only [`Mesh`]
/// sub-assets (`building.ashlar#mesh3`) on the IO pool, so nothing but the
/// handles, bounding boxes and a small table of structure is kept in RAM, and
/// spawning is a walk over handles.
#[derive(Asset, TypePath, Debug)]
pub struct BakedBuildingAsset {
    cooked: CookedBuilding,
    /// One handle per cooked mesh, in the file's order.
    #[dependency]
    meshes: Vec<Handle<Mesh>>,
    /// The box around each cooked mesh, which the spawned pieces carry because
    /// a mesh held by the render world alone has no CPU copy to measure.
    bounds: Vec<Aabb>,
    /// The cooked file of each loose thing, in the order of the file's
    /// `things`. Dependencies, so a building is loaded with its things, and a
    /// file six houses name is one asset.
    #[dependency]
    things: Vec<Handle<BakedBuildingAsset>>,
}

impl BakedBuildingAsset {
    /// Decode a cooked `.ashlar` byte slice into a [`BakedBuildingAsset`],
    /// registering each mesh as a labelled sub-asset on `load_context` in the
    /// compact vertex layout.
    ///
    /// # Errors
    ///
    /// Returns an error if `bytes` is not a valid version 5 cooked `.ashlar`
    /// container or if a mesh attribute cannot be uploaded.
    pub fn from_cooked_bytes(
        bytes: &[u8],
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self, BevyError> {
        Self::from_cooked_bytes_with(bytes, load_context, crate::CookedVertex::Compact)
    }

    /// [`from_cooked_bytes`](Self::from_cooked_bytes), uploading each mesh in
    /// the vertex layout `vertex` names.
    ///
    /// # Errors
    ///
    /// As [`from_cooked_bytes`](Self::from_cooked_bytes).
    pub fn from_cooked_bytes_with(
        bytes: &[u8],
        load_context: &mut LoadContext<'_>,
        vertex: crate::CookedVertex,
    ) -> Result<Self, BevyError> {
        let path = load_context.path().to_string();
        let source = load_context.path().source().clone_owned();
        let mut cooked = CookedBuilding::read(bytes)
            .with_context(|| format!("reading cooked building {path}"))
            .map_err(boxed)?;
        qualify_impostors(&mut cooked, &source);
        qualify_mounts(&mut cooked, &source);
        let decoded = std::mem::take(&mut cooked.meshes);
        let mut meshes = Vec::with_capacity(decoded.len());
        let mut bounds = Vec::with_capacity(decoded.len());
        for (index, mesh) in decoded.into_iter().enumerate() {
            let [low, high] = mesh.bounds();
            bounds.push(Aabb::from_min_max(Vec3::from(low), Vec3::from(high)));
            let built = cooked_mesh(mesh, vertex)
                .with_context(|| format!("uploading mesh {index} of {path}"))
                .map_err(boxed)?;
            meshes.push(load_context.add_labeled_asset(mesh_label(index), built));
        }
        // A thing file is named by a path relative to the asset root, as a
        // structure is, and resolved in the source the building came from.
        let mut loaded: BTreeMap<String, Handle<Self>> = BTreeMap::new();
        let things = cooked
            .things
            .iter()
            .map(|thing| {
                loaded
                    .entry(thing.asset.clone())
                    .or_insert_with(|| {
                        let path = if thing.asset.contains("://") {
                            AssetPath::from(thing.asset.clone())
                        } else {
                            in_source(&thing.asset, &source)
                        };
                        load_context.load(path)
                    })
                    .clone()
            })
            .collect();
        Ok(Self {
            cooked,
            meshes,
            bounds,
            things,
        })
    }

    /// The cooked structure of the building or prop. Its `meshes` Vec is empty
    /// because they have been moved into [`mesh_handles`](Self::mesh_handles).
    #[must_use]
    pub fn cooked(&self) -> &CookedBuilding {
        &self.cooked
    }

    /// Mutable access to the cooked structure. Mutating the asset triggers an
    /// `AssetEvent::Modified`, causing [`AshlarPlugin`] to respawn entities
    /// wearing it.
    pub fn cooked_mut(&mut self) -> &mut CookedBuilding {
        &mut self.cooked
    }

    /// The uploaded meshes of the cooked file, in the order its pieces index
    /// them.
    #[must_use]
    pub fn mesh_handles(&self) -> &[Handle<Mesh>] {
        &self.meshes
    }

    /// The local-space axis-aligned bounding box of each uploaded mesh, in the
    /// same order as [`mesh_handles`](Self::mesh_handles).
    #[must_use]
    pub fn mesh_bounds(&self) -> &[Aabb] {
        &self.bounds
    }

    /// The cooked file of each loose thing, in the order of
    /// [`CookedBuilding::things`]. Two references to one file hold one handle.
    #[must_use]
    pub fn thing_handles(&self) -> &[Handle<BakedBuildingAsset>] {
        &self.things
    }

    /// The box around the asset in its own frame, as the cook recorded it.
    /// See [`AshlarBounds`].
    #[must_use]
    pub fn bounds(&self) -> AshlarBounds {
        AshlarBounds::of(&self.cooked)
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

/// Loads [`BakedBuildingAsset`]s from version 5 cooked `.ashlar` files.
///
/// Every mesh is decoded on the IO pool into a labelled sub-asset that only the
/// render world keeps.
#[derive(Default, TypePath)]
pub struct BakedBuildingLoader {
    /// The vertex layout every mesh of every file is uploaded in. A field of
    /// the loader rather than a per-load setting, because a building's things
    /// and a world's structures are loaded by path alone.
    pub vertex: crate::CookedVertex,
}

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
        BakedBuildingAsset::from_cooked_bytes_with(&bytes, load_context, self.vertex)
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

/// A cooked mesh as a Bevy [`Mesh`] that lives in the render world alone.
///
/// In [`CookedVertex::Compact`](crate::CookedVertex::Compact) it uses Ashlar
/// v2's invariant 32-byte GPU vertex layout:
/// `POSITION` (`Float32x3`, 12 B) + `UV_0` (`Float32x2`, 8 B) +
/// [`ATTRIBUTE_ASHLAR_FRAME`](crate::ATTRIBUTE_ASHLAR_FRAME) (`Snorm16x4`, 8 B) +
/// [`ATTRIBUTE_ASHLAR_SURFACE`](crate::ATTRIBUTE_ASHLAR_SURFACE) (`Unorm8x4`, 4 B).
///
/// Because every cooked piece carries the exact same 32-byte vertex layout,
/// 100% of cooked architecture, prop, rock, tree and terrain meshes allocate
/// into one shared Bevy `MeshAllocator` slab for `multi_draw_indexed_indirect`.
///
/// In [`CookedVertex::Standard`](crate::CookedVertex::Standard) the frame is
/// written out as Bevy's `NORMAL` and `TANGENT` instead, decoded on the IO
/// pool, and `COLOR` is added if asked for.
#[allow(
    clippy::unnecessary_wraps,
    reason = "keeps caller error context symmetric"
)]
fn cooked_mesh(mesh: ashlar::CookedMesh, vertex: crate::CookedVertex) -> Result<Mesh> {
    use bevy::mesh::VertexAttributeValues;
    let splat = crate::splat_unorm8x4(&mesh.attributes);
    let mut built = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs);
    match vertex {
        crate::CookedVertex::Standard { color } => {
            if let Some(color) = color {
                built.insert_attribute(
                    Mesh::ATTRIBUTE_COLOR,
                    vertex_colors(&mesh.surface_data, color),
                );
            }
            built.insert_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals);
            built.insert_attribute(Mesh::ATTRIBUTE_TANGENT, mesh.tangents);
        }
        crate::CookedVertex::Compact => {
            built.insert_attribute(
                crate::ATTRIBUTE_ASHLAR_FRAME,
                VertexAttributeValues::Snorm16x4(mesh.oct_frames),
            );
        }
    }
    built.insert_attribute(
        crate::ATTRIBUTE_ASHLAR_SURFACE,
        VertexAttributeValues::Unorm8x4(mesh.surface_data),
    );
    built.insert_indices(match mesh.indices {
        ashlar::CookedIndices::U16(indices) => Indices::U16(indices),
        ashlar::CookedIndices::U32(indices) => Indices::U32(indices),
    });
    if let Some(splat) = splat {
        built.insert_attribute(
            crate::ATTRIBUTE_ASHLAR_SPLAT,
            VertexAttributeValues::Unorm8x4(splat),
        );
    }
    Ok(built)
}

/// `COLOR` for an unpacked mesh, from each vertex's surface word
/// `[local_ao, sky_visibility, curvature, flags]`.
fn vertex_colors(surface: &[[u8; 4]], color: crate::VertexColor) -> Vec<[f32; 4]> {
    let unit = |byte: u8| f32::from(byte) / 255.0;
    surface
        .iter()
        .map(|&[ao, sky, curvature, flags]| match color {
            crate::VertexColor::Occlusion => [unit(ao), unit(ao), unit(ao), 1.0],
            crate::VertexColor::Surface => {
                [unit(ao), unit(sky), unit(curvature), f32::from(flags & 1)]
            }
        })
        .collect()
}

/// Qualify impostor atlas paths on `cooked` when loaded from a named asset
/// source.
fn qualify_impostors(cooked: &mut CookedBuilding, source: &AssetSourceId<'static>) {
    if matches!(source, AssetSourceId::Default) {
        return;
    }
    for level in &mut cooked.levels {
        if let Some(impostor) = &mut level.impostor {
            impostor.albedo = in_source(&impostor.albedo, source).to_string();
            impostor.normal_depth = in_source(&impostor.normal_depth, source).to_string();
        }
    }
}

/// Qualify external glTF mount paths on `cooked` when loaded from a named asset
/// source and the mount path has no explicit asset source prefix.
fn qualify_mounts(cooked: &mut CookedBuilding, source: &AssetSourceId<'static>) {
    if matches!(source, AssetSourceId::Default) {
        return;
    }
    for mount in &mut cooked.mounts {
        if !mount.asset.contains("://") {
            mount.asset = in_source(&mount.asset, source).to_string();
        }
    }
}

/// Loads [`MaterialLibraryAsset`]s, and optionally preflights every map and
/// strand set the library names through the same asset reader.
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

/// Loads cooked buildings and material libraries, and spawns every
/// [`AshlarBuilding`] once both of its assets have loaded.
///
/// Needs an app with [`AssetPlugin`], and `Assets<Mesh>`, `Assets<Image>` and
/// `Assets<StandardMaterial>` initialised, which `DefaultPlugins` is. It adds
/// [`ImpostorPlugin`](crate::impostor::ImpostorPlugin) and
/// [`AntiTilingPlugin`](crate::anti_tiling::AntiTilingPlugin) itself.
#[derive(Clone, Debug)]
pub struct AshlarPlugin {
    /// Preflight every map and strand set a material library names while the
    /// library loads. Off by default so shipping games do not read every KTX2
    /// map twice on startup; turn it on in tests or content verification tools
    /// to fail library loading eagerly on missing or miscoloured maps.
    pub preflight: bool,
    /// The crossfade across a level boundary, as a fraction of the boundary's
    /// distance. See the module documentation.
    pub crossfade: f32,
    /// How one level gives way to the next: crossfading, or cut at the middle
    /// of each margin. See [`Bands`].
    pub bands: Bands,
    /// The render layer stand-ins cast their shadows on, or `None` to cast
    /// what is drawn. See [`AshlarShadowCaster`].
    pub stand_in_shadows: Option<usize>,
    /// Multiplies every loose thing's level bands: 1.0 draws them as cooked,
    /// 0.6 brings a book's 20 m in to 12 m on a phone. See
    /// [`things`](crate::things).
    pub thing_reach: f32,
    /// The vertex layout cooked meshes are uploaded in. The compact default
    /// is read by ashlar's own material alone; a game drawing cooked pieces
    /// in its own material sets [`CookedVertex::Standard`](crate::CookedVertex::Standard).
    /// See [`custom`](crate::custom).
    pub vertex: crate::CookedVertex,
    /// What draws past a cooked asset's last mesh level: its impostor, as
    /// cooked, or that mesh level on to every distance. See [`FarLevels`].
    pub far_levels: FarLevels,
}

/// What draws a cooked asset at the distances its impostor level covers.
///
/// Set once for every building, prop, loose thing and world structure an app
/// spawns, through [`AshlarPlugin::far_levels`]. A world's far ring spawns
/// whatever this leaves past the ring's distance, so it follows too.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum FarLevels {
    /// The impostor, a camera-facing quad wearing baked pictures of the asset
    /// in ashlar's impostor material, as the cook wrote it.
    #[default]
    Impostor,
    /// No impostor. The last level that has mesh pieces draws on to where the
    /// impostor level would have ended, which is every distance unless the
    /// cook gave that level an end too. No impostor quad, material or atlas
    /// is made or loaded.
    ///
    /// It is for a game that draws cooked pieces in its own material
    /// ([`AshlarPieceMaterials`](crate::AshlarPieceMaterials)): an impostor is
    /// drawn in ashlar's material from an atlas baked in ashlar's, so a far
    /// building would otherwise change look where its impostor takes over.
    ///
    /// The cost is triangles far away: every asset with an impostor draws its
    /// coarsest mesh level out to the horizon, one draw per piece of that
    /// level, where the impostor was one quad. A game sets shorter level
    /// distances, a far cull of its own, or a smaller far ring to pay for it.
    /// An asset with no impostor level is drawn as it always was.
    LastMeshLevel,
}

impl Default for AshlarPlugin {
    fn default() -> Self {
        Self {
            preflight: false,
            crossfade: 0.1,
            bands: Bands::Crossfade,
            stand_in_shadows: None,
            thing_reach: 1.0,
            vertex: crate::CookedVertex::Compact,
            far_levels: FarLevels::Impostor,
        }
    }
}

/// How one level of detail gives way to the next across a boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bands {
    /// Bevy's dithered crossfade over each margin.
    #[default]
    Crossfade,
    /// A cut at the middle of each margin: an abrupt [`VisibilityRange`],
    /// which Bevy culls on the CPU and never dithers.
    Abrupt,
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

/// A copy of a content step's maps, as `ashlar-content` writes them with
/// `MaterialOutput` and `TextureEncoding`: each its own directory and library,
/// and each sampled by a different set of GPUs.
///
/// A game that ships more than one loads the library of
/// [`MapCopy::best`] for the adapter it runs on, and the raw one when that
/// library will not load:
///
/// ```no_run
/// use ashlar_bevy::prelude::MapCopy;
/// use bevy::image::CompressedImageFormatSupport;
/// use bevy::prelude::*;
///
/// fn library(support: Option<Res<CompressedImageFormatSupport>>) -> &'static str {
///     let shipped = [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc];
///     match MapCopy::best(support.as_deref(), &shipped) {
///         MapCopy::BlockCompressed => "materials-bc/library.materials.ron",
///         MapCopy::Astc => "materials-astc/library.materials.ron",
///         _ => "materials/library.materials.ron",
///     }
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MapCopy {
    /// RGBA8 and half-float as baked: four bytes a texel, and every adapter
    /// samples it.
    Raw,
    /// BC7, BC5 and BC6H, one byte a texel: adapters with
    /// `TEXTURE_COMPRESSION_BC`, which is desktop GPUs and the browsers on them
    /// that report `texture-compression-bc`.
    BlockCompressed,
    /// ASTC 4x4 LDR, one byte a texel, emissive raw: adapters with
    /// `TEXTURE_COMPRESSION_ASTC`, which is phones, tablets and Apple GPUs,
    /// and browsers that report `texture-compression-astc`. The normal map stores x in red and y in alpha, which the
    /// surface shader reads from the image's format.
    Astc,
}

impl MapCopy {
    /// Whether an adapter with `support` samples this copy. `None`, an app
    /// with no renderer yet, samples only the raw copy.
    #[must_use]
    pub fn samplable(self, support: Option<&bevy::image::CompressedImageFormatSupport>) -> bool {
        use bevy::image::CompressedImageFormats;
        let has = |formats| support.is_some_and(|support| support.0.contains(formats));
        match self {
            Self::Raw => true,
            Self::BlockCompressed => has(CompressedImageFormats::BC),
            Self::Astc => has(CompressedImageFormats::ASTC_LDR),
        }
    }

    /// The copy of `shipped` to load on an adapter with `support`: BC where
    /// it samples BC, ASTC where it samples ASTC and not BC, and raw
    /// otherwise. BC goes first where both are sampled (an Apple GPU): the two
    /// are the same bytes on the GPU, and BC keeps the emissive map
    /// compressed. Raw whether or not `shipped` names it, because a raw copy is
    /// what every adapter can draw and what a content step always writes.
    #[must_use]
    pub fn best(
        support: Option<&bevy::image::CompressedImageFormatSupport>,
        shipped: &[Self],
    ) -> Self {
        [Self::BlockCompressed, Self::Astc]
            .into_iter()
            .find(|copy| shipped.contains(copy) && copy.samplable(support))
            .unwrap_or(Self::Raw)
    }
}

/// Say once, when the renderer is up, which compressed copies of a content
/// step's maps the adapter can sample.
fn report_texture_compression(
    support: Res<bevy::image::CompressedImageFormatSupport>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
) {
    let name = adapter.map_or_else(|| "unknown adapter".to_owned(), |info| info.name.clone());
    let support = Some(&*support);
    let bc = MapCopy::BlockCompressed.samplable(support);
    let astc = MapCopy::Astc.samplable(support);
    match (bc, astc) {
        (true, true) => tracing::info!(
            "texture compression: BC7, BC5 and BC6H, and ASTC 4x4, available on {name}"
        ),
        (true, false) => tracing::info!(
            "texture compression: BC7, BC5 and BC6H available on {name}; no ASTC \
             (TEXTURE_COMPRESSION_ASTC), so an ASTC copy of the maps will not load on it"
        ),
        (false, true) => tracing::info!(
            "texture compression: ASTC 4x4 available on {name}; no BC \
             (TEXTURE_COMPRESSION_BC), so block-compressed maps and impostors will not load \
             on it: load an ASTC or a raw copy"
        ),
        (false, false) => tracing::warn!(
            "texture compression: {name} reports neither BC (TEXTURE_COMPRESSION_BC) nor ASTC \
             (TEXTURE_COMPRESSION_ASTC); block-compressed and ASTC maps and block-compressed \
             impostors will not load on it, so load a raw copy instead"
        ),
    }
}

impl Plugin for AshlarPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<BakedBuildingAsset>()
            .init_asset::<MaterialLibraryAsset>()
            .register_asset_loader(BakedBuildingLoader {
                vertex: self.vertex,
            })
            .register_asset_loader(MaterialLibraryLoader {
                preflight: self.preflight,
            })
            .init_resource::<AshlarCache>()
            .insert_resource(AshlarCrossfade {
                crossfade: self.crossfade,
                bands: self.bands,
            })
            .insert_resource(self.far_levels)
            .insert_resource(AshlarShadows {
                stand_in_layer: self.stand_in_shadows,
            })
            .insert_resource(crate::things::AshlarThingReach(self.thing_reach))
            .add_message::<AshlarBuildingSpawned>()
            .add_message::<crate::things::AshlarThingSpawned>()
            .add_message::<crate::joints::AshlarJointChanged>()
            .add_message::<crate::fracture::AshlarBreak>()
            .add_message::<crate::fracture::AshlarBroken>()
            .add_systems(
                Update,
                (
                    reload_buildings,
                    spawn_buildings.in_set(crate::things::AshlarSystems::Spawn),
                    crate::levels::hold_levels,
                    mark_ready,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                crate::fracture::break_elements.after(spawn_buildings),
            )
            // Before propagation, so a joint moved this frame is drawn where
            // it stands, and so the portal culler, which runs after it, sees
            // this frame's shut portals.
            .add_systems(
                PostUpdate,
                (crate::joints::drive_joints, crate::joints::shut_portals)
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                Update,
                report_texture_compression
                    .run_if(resource_added::<bevy::image::CompressedImageFormatSupport>),
            );
        // A cooked asset's last level may be an impostor, drawn through its own
        // material; see `ImpostorPlugin` for why adding it here is safe when a
        // game adds it too.
        app.add_plugins(crate::impostor::ImpostorPlugin);
        // Every cooked surface draws through `AshlarSurfaceMaterial` (`AntiTilingPlugin`).
        app.add_plugins(crate::anti_tiling::AntiTilingPlugin);
        app.add_plugins(crate::environment::AtmospherePlugin);
        // Nothing draws until a game spawns `space_dome_bundle`.
        app.add_plugins(crate::space::AshlarSpacePlugin);
        // Nothing runs until a camera carries an `AshlarFilm`.
        app.add_plugins(crate::film::AshlarFilmPlugin);
        // The clock the particles, the grain and a game's flicker step by;
        // haze on a camera that asks for it; particles from any emitter.
        app.add_plugins(crate::clock::AshlarClockPlugin);
        app.add_plugins(crate::haze::AshlarHazePlugin);
        app.add_plugins(crate::particles::AshlarParticlesPlugin);
        app.add_plugins(crate::portals::PortalCullingPlugin);
        app.add_plugins(crate::world::WorldStreamingPlugin);
    }
}

/// Ask for a cooked building or prop dressed in a material library. The
/// entity's own [`Transform`] places the asset; its pieces, impostor and
/// colliders are spawned as children.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct AshlarBuilding {
    /// The cooked `.ashlar` file.
    pub building: Handle<BakedBuildingAsset>,
    /// The `.materials.ron` library its material keys resolve in.
    pub materials: Handle<MaterialLibraryAsset>,
}

/// On an [`AshlarBuilding`] root: spawn only the pieces that can be drawn at
/// least `.0` metres from the camera, for a building known to stand at least
/// that far away. A far chunk's roots carry it ([`crate::world::WorldFarRing`]).
///
/// A piece is left out when its band ends there: its [`VisibilityRange`]'s
/// `end_margin.end` is at most `.0`. A piece with no band (a one-level
/// asset), an impostor quad whose band reaches past it and a stand-in's
/// shadow copy are spawned as usual. Joints, colliders, spaces and breakables
/// are given as usual too, so a far root still answers `AshlarJoints` and
/// [`AshlarColliders`]; a game that builds physics from them skips roots
/// carrying this.
///
/// It is read once, when the root spawns. Adding or changing it afterwards
/// changes nothing until the root spawns again.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarSpawnBeyond(pub f32);

impl AshlarSpawnBeyond {
    /// Whether a piece with band `range` is drawn somewhere past this distance.
    fn keeps(self, range: Option<&VisibilityRange>) -> bool {
        range.is_none_or(|range| range.end_margin.end > self.0)
    }
}

/// On an [`AshlarBuilding`] entity once its children have been spawned.
///
/// Its pieces may not draw yet: a map can still be loading, and a material a
/// game added through the asset server reaches its store a frame or more
/// later. [`AshlarReady`] follows when they have.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarSpawned;

/// On an [`AshlarBuilding`] entity once it is spawned and everything its
/// pieces, shards and impostors are drawn with is in its store.
///
/// That is every material, ashlar's own or a game's
/// ([`AshlarPieceMaterials`](crate::AshlarPieceMaterials)), and every map they
/// read: what ashlar loads, what a provider loads through
/// [`PieceMaterialRequest`](crate::PieceMaterialRequest), and the fields a
/// game's material marks `#[dependency]` when it was added with
/// [`PieceMaterialRequest::add`](crate::PieceMaterialRequest::add). A
/// terrain's layers are stacked too. A map that failed to load counts as
/// done, so a missing file does not hold a loading screen forever; Bevy logs
/// the failure.
///
/// It says nothing of the render world: a pipeline still compiles on the
/// first frames that draw a new material, so a still taken on the frame this
/// appears may miss pieces. A loose thing is a root of its own and is ready
/// on its own, and a glTF mount's scene is not waited for. A respawn takes it
/// off again.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarReady;

/// The box around a spawned building or prop, in its root's frame: on the
/// [`AshlarBuilding`] entity once it is spawned.
///
/// It is the box the cook fitted around every level's pieces, so it holds
/// the asset however far it is drawn from. Loose things and glTF mounts are
/// not in it. A file that records no bounds gives a box of zero size at the
/// origin.
///
/// [`in_world`](Self::in_world) and [`world_center`](Self::world_center) place
/// it with the root's [`GlobalTransform`], for a camera or a spawn point.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarBounds {
    /// The lowest corner, metres.
    pub min: Vec3,
    /// The highest corner, metres.
    pub max: Vec3,
}

impl AshlarBounds {
    pub(crate) fn of(cooked: &CookedBuilding) -> Self {
        let [min, max] = cooked.bounds;
        Self {
            min: min.as_vec3(),
            max: max.as_vec3(),
        }
    }

    /// The middle of the box.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// The size of the box along each axis.
    #[must_use]
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// The box as Bevy's [`Aabb`], still in the root's frame.
    #[must_use]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_min_max(self.min, self.max)
    }

    /// The eight corners of the box, in the root's frame.
    #[must_use]
    pub fn corners(&self) -> [Vec3; 8] {
        let (min, max) = (self.min, self.max);
        [0, 1, 2, 3, 4, 5, 6, 7].map(|bits: u8| {
            Vec3::new(
                if bits & 1 == 0 { min.x } else { max.x },
                if bits & 2 == 0 { min.y } else { max.y },
                if bits & 4 == 0 { min.z } else { max.z },
            )
        })
    }

    /// The middle of the box in the world, for the root's `transform`.
    #[must_use]
    pub fn world_center(&self, transform: &GlobalTransform) -> Vec3 {
        transform.transform_point(self.center())
    }

    /// The axis-aligned box around this one in the world, for the root's
    /// `transform`: the box around its eight corners once they are placed,
    /// so a turned root gives a larger box than its own.
    #[must_use]
    pub fn in_world(&self, transform: &GlobalTransform) -> bevy::shape::Aabb3d {
        let affine = transform.affine();
        let centre = affine.transform_point3a(self.center().into());
        let half = bevy::math::Vec3A::from(self.size() * 0.5);
        let m = affine.matrix3;
        // How far each world axis reaches across the turned, scaled box.
        let reach = m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z;
        bevy::shape::Aabb3d {
            min: centre - reach,
            max: centre + reach,
        }
    }
}

/// On an [`AshlarBuilding`] entity whose assets failed to load or whose
/// materials could not be drawn, with the reason. Removing it retries.
#[derive(Component, Clone, Debug)]
pub struct AshlarFailed(pub String);

/// One drawable piece of a spawned building or prop.
#[derive(Component, Clone, Debug)]
pub struct AshlarPiece {
    /// The first level of detail that draws it; zero is the asset as authored.
    /// A piece coarser levels left unchanged draws on through them, and its
    /// [`VisibilityRange`] says to what distance.
    pub level: usize,
    /// What it is a piece of, as [`ashlar::Piece::label`] names it.
    pub label: String,
    /// The storey of the group it belongs to, if it has one: what a game hides
    /// to show the storey below. `None` for a cell of a concatenated level or a
    /// prop, which spans no storey.
    pub storey: Option<i32>,
    /// Which side of the envelope its faces are seen from.
    pub side: ashlar::Side,
    /// Spatial visibility zone (`Exterior` or `Room(id)`) for portal culling.
    pub zone: ashlar::ZoneId,
    /// The material binding it is drawn in, as the cooked file names it.
    pub binding: ashlar::Binding,
}

/// The camera-facing impostor quad spawned for a cooked level that carries an
/// [`ImpostorRef`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarImpostor {
    /// Index of the level in [`CookedBuilding::levels`] that draws this
    /// impostor.
    pub level: usize,
}

/// One convex collision proxy of a spawned building's placed part, in the
/// building's frame: the points a physics crate builds a convex hull collider
/// from.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct AshlarCollider {
    /// The instance that placed it.
    pub instance: String,
    /// The element that declared it.
    pub element: String,
    /// The proxy's vertices, building-local metres.
    pub vertices: Vec<Vec3>,
}

/// One root-frame collider of a cooked prop, rock, tree or terrain chunk.
#[derive(Component, Clone, Debug)]
pub struct AshlarRootCollider(pub ashlar::prop::PropCollider);

/// Consolidated collision shapes of a spawned [`AshlarBuilding`] in its root
/// local frame, avoiding dozens of per-collider ECS child entities.
///
/// Both lists are shared, not copied: every entity spawned from one cooked
/// asset and library holds the same two allocations as the cached template it
/// was spawned from. A terrain chunk's height grid or a cliff's trimesh is the
/// large part of an asset that is not on the GPU, and a forest of one tree
/// would otherwise hold it once per tree.
#[derive(Component, Clone, Debug, Default)]
pub struct AshlarColliders {
    /// Convex hull proxies emitted by placed building parts.
    pub parts: std::sync::Arc<[AshlarCollider]>,
    /// Root-frame analytical, hull, trimesh or heightfield colliders (props,
    /// rocks, trees and terrain chunks).
    pub root: std::sync::Arc<[ashlar::prop::PropCollider]>,
}

/// Child entity spawned for an external glTF scene mount (`GltfMount` /
/// `PlacedGltfMount`) attached to a building or prop.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AshlarGltfMount {
    /// Qualified mount identifier.
    pub id: String,
    /// Asset path loaded via [`WorldAssetRoot`].
    pub asset: String,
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

/// Where stand-ins cast for what they replace; set from
/// [`AshlarPlugin::stand_in_shadows`].
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct AshlarShadows {
    /// The render layer of the shadow-only copies, or `None` to cast what is
    /// drawn.
    pub stand_in_layer: Option<usize>,
}

/// A shadow-only copy of a stand-in's piece: drawn into the shadow maps of a
/// light that renders its layer, at every distance, and by no camera.
///
/// The sun's shadow maps draw every caster within reach of the camera, so a
/// city's towers cast storey by storey far past where their storeys are
/// drawn, and a street view casts tens of thousands of pieces. A stand-in
/// whose recipe says it casts for what it replaces
/// (`ashlar::StandIn::casting_shadow`) is a closed shell that casts nearly the
/// same shadow in a few pieces. With [`AshlarPlugin::stand_in_shadows`] set,
/// each such stand-in's pieces at the first level that draws it are spawned
/// once more, with this marker, no band and only that render layer, and no
/// piece of a placement it replaces casts at any level.
///
/// The copies cast only for a light that renders their layer, so the app's
/// sun takes the layer as well as its own:
/// `RenderLayers::from_layers(&[0, layer])` on the `DirectionalLight`. No
/// camera may render it, or the copies are seen. What changes in the
/// picture is what the shell leaves out: fins, cornices and reveals no
/// longer shade their own facade, and a recessed window or a room behind one
/// is inside the shell and in its shadow.
#[derive(Component, Clone, Copy, Debug)]
pub struct AshlarShadowCaster;

/// What a material or an impostor waits for before it can be drawn: the maps
/// it reads and, for a game's material added through the asset server, the
/// material itself. See [`AshlarReady`].
type Waits = Arc<[UntypedAssetId]>;

/// One binding's material, and what it waits for.
#[derive(Clone)]
pub(crate) struct CachedMaterial {
    handle: crate::MaterialHandle,
    waits: Waits,
    /// An anti-tiled terrain material whose layers are stacked into arrays
    /// once their files load; it is not ready until they are.
    splat: Option<AssetId<crate::anti_tiling::AntiTilingMaterial>>,
}

#[cfg(feature = "scatter")]
impl CachedMaterial {
    /// The material itself.
    pub(crate) fn handle(&self) -> &crate::MaterialHandle {
        &self.handle
    }
}

/// The materials, impostors and resolved spawn templates shared across spawned
/// [`AshlarBuilding`] entities.
#[derive(Resource, Default)]
pub struct AshlarCache {
    materials: BTreeMap<(AssetId<MaterialLibraryAsset>, ashlar::Binding), CachedMaterial>,
    /// The quad and material an impostor level draws, once per cooked asset and
    /// level index: they depend on the asset's file alone and not on the
    /// library its mesh pieces wear, so every library shares them.
    impostors: HashMap<
        (AssetId<BakedBuildingAsset>, usize),
        (Handle<Mesh>, Handle<ImpostorMaterial>, Waits),
    >,
    /// Everything a cooked asset resolves to, once per asset and library pair,
    /// so the thousandth instance clones handles and nothing else.
    templates: HashMap<
        (AssetId<BakedBuildingAsset>, AssetId<MaterialLibraryAsset>),
        std::sync::Arc<Spawn>,
    >,
}

impl AshlarCache {
    /// Distinct materials created so far.
    #[must_use]
    pub fn materials(&self) -> usize {
        self.materials.len()
    }

    /// Distinct impostor quad + material pairs created so far.
    #[must_use]
    pub fn impostors(&self) -> usize {
        self.impostors.len()
    }

    /// Distinct `(building, library)` spawn templates cached so far.
    #[must_use]
    pub fn templates(&self) -> usize {
        self.templates.len()
    }

    /// The resolved shards of breakable element `element`
    /// (`"<instance>/<element>"`) of a building spawned from this pair of
    /// assets.
    pub(crate) fn shards(
        &self,
        building: AssetId<BakedBuildingAsset>,
        materials: AssetId<MaterialLibraryAsset>,
        element: &str,
    ) -> Option<&[crate::fracture::ShardSpawn]> {
        self.templates
            .get(&(building, materials))?
            .breakables
            .get(element)
            .map(Vec::as_slice)
    }
}

/// The [`VisibilityRange`] of level `index`, or `None` for an asset with one
/// level that draws at every distance.
#[must_use]
pub fn level_range(
    levels: &[CookedLevel],
    index: usize,
    crossfade: f32,
) -> Option<VisibilityRange> {
    let untils: Vec<Option<f32>> = levels.iter().map(|level| level.until).collect();
    band(&untils, index, crossfade)
}

/// The band of level `index` of a ladder whose levels end at `untils`.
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

/// Everything one piece spawns, resolved before anything is spawned, so a
/// failure leaves the entity untouched.
///
/// The last field is the index of the joint in [`Spawn::joints`] a jointed
/// piece moves with. Such a piece is spawned under its joint's entity with an
/// identity transform, and the transform here, where it stands at the joint's
/// initial position, serves only to hand levels over and to tell two pieces
/// apart.
type PieceSpawn = (
    Handle<Mesh>,
    crate::MaterialHandle,
    Transform,
    AshlarPiece,
    Option<VisibilityRange>,
    Option<Aabb>,
    bool,
    Option<usize>,
);

/// One joint entity, resolved when the building first spawns.
type JointSpawn = (
    crate::joints::AshlarJoint,
    crate::joints::AshlarJointColliders,
);

/// One shadow-only copy of a stand-in's piece: see [`AshlarShadowCaster`].
type ShadowSpawn = (
    Handle<Mesh>,
    crate::MaterialHandle,
    Transform,
    AshlarPiece,
    Option<Aabb>,
);

/// Everything one impostor level spawns.
type ImpostorSpawn = (
    Handle<Mesh>,
    Handle<ImpostorMaterial>,
    AshlarImpostor,
    Option<VisibilityRange>,
);

#[derive(Clone)]
pub(crate) struct Spawn {
    pieces: Vec<PieceSpawn>,
    shadow_casters: Vec<ShadowSpawn>,
    impostors: Vec<ImpostorSpawn>,
    colliders: AshlarColliders,
    mounts: Vec<(
        Handle<bevy::world_serialization::WorldAsset>,
        Transform,
        AshlarGltfMount,
    )>,
    spaces: AshlarSpaces,
    /// One per cooked joint, in the file's order.
    joints: Vec<JointSpawn>,
    /// The shards of every breakable element, by `"<instance>/<element>"`.
    breakables: crate::fracture::Breakables,
    /// One per loose thing, in the file's order.
    things: Vec<crate::things::ThingSpawn>,
    /// The sockets of a thing's file, which its root carries.
    sockets: Option<crate::things::AshlarThingSockets>,
    /// What the root waits for before it is [`AshlarReady`].
    waits: SpawnWaits,
    /// The asset's bounds, which the root carries.
    bounds: AshlarBounds,
}

/// Everything a spawned root waits for before it is [`AshlarReady`].
#[derive(Clone, Default)]
pub(crate) struct SpawnWaits {
    /// Maps, impostor atlases and a game's server-added materials.
    assets: Box<[UntypedAssetId]>,
    /// Terrain materials whose layers are still to be stacked.
    splats: Box<[AssetId<crate::anti_tiling::AntiTilingMaterial>]>,
}

/// [`SpawnWaits`] as a template is resolved, each material entered once.
#[derive(Default)]
struct Waiting {
    seen: HashSet<UntypedAssetId>,
    assets: HashSet<UntypedAssetId>,
    splats: HashSet<AssetId<crate::anti_tiling::AntiTilingMaterial>>,
}

impl Waiting {
    fn material(&mut self, cached: &CachedMaterial) {
        if self.seen.insert(cached.handle.id()) {
            self.assets.extend(cached.waits.iter().copied());
            self.splats.extend(cached.splat);
        }
    }

    fn done(self) -> SpawnWaits {
        SpawnWaits {
            assets: self.assets.into_iter().collect(),
            splats: self.splats.into_iter().collect(),
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one spawn of a resolved template: joints, pieces, impostors, mounts and the root's components"
)]
pub(crate) fn spawn_buildings(
    mut commands: Commands,
    roots: Query<
        (
            Entity,
            &AshlarBuilding,
            Option<&AshlarSpawnBeyond>,
            Has<crate::things::AshlarThing>,
        ),
        (Without<AshlarSpawned>, Without<AshlarFailed>),
    >,
    buildings: Res<Assets<BakedBuildingAsset>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut anti_tiled: ResMut<Assets<crate::anti_tiling::AntiTilingMaterial>>,
    mut impostor_materials: ResMut<Assets<ImpostorMaterial>>,
    mut cache: ResMut<AshlarCache>,
    lod: Res<AshlarCrossfade>,
    far_levels: Res<FarLevels>,
    shadows: Res<AshlarShadows>,
    thing_reach: Res<crate::things::AshlarThingReach>,
    provider: Option<Res<crate::AshlarPieceMaterials>>,
    (mut spawned, mut things_spawned): (
        MessageWriter<AshlarBuildingSpawned>,
        MessageWriter<crate::things::AshlarThingSpawned>,
    ),
) {
    let cut = lod.bands == Bands::Abrupt;
    if provider.as_ref().is_some_and(DetectChanges::is_added) && cache.materials() > 0 {
        tracing::warn!(
            "AshlarPieceMaterials was inserted after {} materials were made; bindings already \
             asked for keep the material they have",
            cache.materials()
        );
    }
    let provider = provider.as_deref();
    for (entity, request, beyond, is_thing) in &roots {
        // A loose thing's own pieces draw over its file's bands times the
        // reach; anything else as cooked.
        let reach = if is_thing { thing_reach.0 } else { 1.0 };
        let band = |range: &VisibilityRange| {
            let range = if is_thing {
                crate::things::scaled(range, reach)
            } else {
                range.clone()
            };
            if cut { abrupt(&range) } else { range }
        };
        let drawn = |range: Option<&VisibilityRange>| {
            beyond.is_none_or(|beyond| {
                beyond.keeps(
                    range
                        .map(|range| crate::things::scaled(range, reach))
                        .as_ref(),
                )
            })
        };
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
                (lod.crossfade, shadows.stand_in_layer.is_some(), *far_levels),
                &mut cache,
                (&mut cx, provider),
                &mut impostor_materials,
            )
            .map(|spawn| {
                let template = std::sync::Arc::new(spawn);
                cache.templates.insert(template_key, template.clone());
                template
            }),
        };
        match resolved {
            Ok(template) => {
                // Read by reference: a far root skips most of the pieces, and
                // nothing it skips is cloned.
                let spawn: &Spawn = &template;
                let mut joints = BTreeMap::new();
                let mut nodes = Vec::with_capacity(spawn.joints.len());
                let mut placed: Vec<(String, Entity)> = Vec::with_capacity(spawn.things.len());
                let shut = crate::joints::shut_by(
                    spawn.spaces.portals.len(),
                    spawn.joints.iter().map(|(joint, _)| joint),
                );
                let swings: Vec<bool> = spawn
                    .joints
                    .iter()
                    .map(|(joint, _)| matches!(joint.kind, ashlar::JointKind::Swing { .. }))
                    .collect();
                commands.entity(entity).with_children(|parent| {
                    for (joint, colliders) in &spawn.joints {
                        let at = joint.transform_at(joint.position);
                        let was = crate::joints::WasShut(joint.is_shut());
                        let id = joint.id.clone();
                        let node = parent
                            .spawn((joint.clone(), colliders.clone(), at, was))
                            .id();
                        joints.insert(id, node);
                        nodes.push(node);
                    }
                    // The band is the template's, filtered before `abrupt` cuts it.
                    for (mesh, material, transform, piece, range, aabb, cast_shadows, joint) in
                        spawn.pieces.iter().filter(|spawn| drawn(spawn.4.as_ref()))
                    {
                        let node = joint.and_then(|at| Some((*nodes.get(at)?, swings[at])));
                        let mut child = match node {
                            Some((node, _)) => parent.commands_mut().spawn((
                                Mesh3d(mesh.clone()),
                                Transform::IDENTITY,
                                piece.clone(),
                                ChildOf(node),
                            )),
                            None => parent.spawn((Mesh3d(mesh.clone()), *transform, piece.clone())),
                        };
                        if node.is_some_and(|(_, swings)| swings) {
                            child.insert(crate::anti_tiling::AshlarSway);
                        }
                        material.insert(&mut child);
                        if let Some(aabb) = aabb {
                            child.insert(*aabb);
                        }
                        if !cast_shadows {
                            child.insert(NotShadowCaster);
                        }
                        if let Some(range) = range {
                            child.insert(band(range));
                        }
                    }
                    if let Some(layer) = shadows.stand_in_layer {
                        spawn_shadow_casters(parent, &spawn.shadow_casters, layer);
                    }
                    for (mesh, material, impostor, range) in spawn
                        .impostors
                        .iter()
                        .filter(|spawn| drawn(spawn.3.as_ref()))
                    {
                        let mut child = parent.spawn((
                            Mesh3d(mesh.clone()),
                            MeshMaterial3d(material.clone()),
                            Transform::IDENTITY,
                            *impostor,
                            NotShadowCaster,
                        ));
                        if let Some(range) = range {
                            child.insert(band(range));
                        }
                    }
                    for (scene, transform, mount) in &spawn.mounts {
                        parent.spawn((
                            bevy::world_serialization::WorldAssetRoot(scene.clone()),
                            *transform,
                            mount.clone(),
                        ));
                    }
                    // Each loose thing is a root of its own on its own file,
                    // which spawns its pieces the next time this runs.
                    for thing in &spawn.things {
                        if beyond.is_some_and(|beyond| thing.reach * thing_reach.0 <= beyond.0) {
                            continue;
                        }
                        let mut child = parent.spawn((
                            AshlarBuilding {
                                building: thing.building.clone(),
                                materials: request.materials.clone(),
                            },
                            thing.transform,
                            thing.thing.clone(),
                            thing.look,
                            Name::new(thing.thing.id.clone()),
                        ));
                        if let Some(beyond) = beyond {
                            child.insert(*beyond);
                        }
                        placed.push((thing.thing.id.clone(), child.id()));
                    }
                });
                let breakables = crate::fracture::AshlarBreakables {
                    intact: spawn.breakables.keys().cloned().collect(),
                    broken: std::collections::BTreeSet::new(),
                };
                commands.entity(entity).insert((
                    spawn.bounds,
                    spawn.spaces.clone(),
                    spawn.colliders.clone(),
                    crate::joints::AshlarJoints::new(joints),
                    shut,
                    breakables,
                    AshlarSpawned,
                ));
                if let Some(sockets) = &spawn.sockets {
                    commands.entity(entity).insert(sockets.clone());
                }
                if !spawn.things.is_empty() {
                    commands.entity(entity).insert(crate::things::AshlarThings(
                        placed.iter().cloned().collect(),
                    ));
                }
                spawned.write(AshlarBuildingSpawned { entity });
                for (_, thing) in placed {
                    things_spawned.write(crate::things::AshlarThingSpawned {
                        building: entity,
                        thing,
                    });
                }
            }
            Err(error) => {
                let reason = format!("{error:#}");
                tracing::error!("spawning a cooked building: {reason}");
                commands.entity(entity).insert(AshlarFailed(reason));
            }
        }
    }
}

/// Put [`AshlarReady`] on each spawned root whose template waits for nothing
/// more.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn mark_ready(
    mut commands: Commands,
    roots: Query<(Entity, &AshlarBuilding), (With<AshlarSpawned>, Without<AshlarReady>)>,
    cache: Res<AshlarCache>,
    server: Res<AssetServer>,
    anti_tiled: Option<Res<Assets<crate::anti_tiling::AntiTilingMaterial>>>,
    mut settled: Local<HashMap<(AssetId<BakedBuildingAsset>, AssetId<MaterialLibraryAsset>), bool>>,
) {
    // A thousand roots of one asset ask once a frame.
    settled.clear();
    for (entity, request) in &roots {
        let key = (request.building.id(), request.materials.id());
        let Some(template) = cache.templates.get(&key) else {
            continue;
        };
        let ready = *settled.entry(key).or_insert_with(|| {
            let waits = &template.waits;
            waits.assets.iter().all(|&id| loaded_or_failed(&server, id))
                && waits.splats.iter().all(|&id| {
                    anti_tiled
                        .as_ref()
                        .and_then(|store| store.get(id))
                        .is_none_or(|material| material.extension.pending_splat.is_none())
                })
        });
        if ready {
            commands.entity(entity).insert(AshlarReady);
        }
    }
}

/// Whether the server is done with `id` and everything it depends on, either
/// way. An asset the server does not know (one added to its store directly)
/// is in its store already.
fn loaded_or_failed(server: &AssetServer, id: UntypedAssetId) -> bool {
    use bevy::asset::RecursiveDependencyLoadState;
    !matches!(
        server.get_load_states(id),
        Some(
            (LoadState::Loading, _, _)
                | (LoadState::Loaded, _, RecursiveDependencyLoadState::Loading)
        )
    )
}

/// Spawn each stand-in's shadow-only copies on `layer`: see
/// [`AshlarShadowCaster`].
fn spawn_shadow_casters(
    parent: &mut bevy::ecs::hierarchy::ChildSpawnerCommands<'_>,
    casters: &[ShadowSpawn],
    layer: usize,
) {
    for (mesh, material, transform, piece, aabb) in casters {
        let mut child = parent.spawn((
            Mesh3d(mesh.clone()),
            *transform,
            piece.clone(),
            AshlarShadowCaster,
            bevy::camera::visibility::RenderLayers::layer(layer),
        ));
        material.insert(&mut child);
        if let Some(aabb) = aabb {
            child.insert(*aabb);
        }
    }
}

impl AshlarCache {
    /// A binding's material, created once per library.
    ///
    /// A game's [`AshlarPieceMaterials`](crate::AshlarPieceMaterials) is asked
    /// first, and its answer is cached under the same key. Otherwise cooked
    /// `.ashlar` v2 surfaces draw through
    /// [`AshlarSurfaceMaterial`](crate::anti_tiling::AshlarSurfaceMaterial)
    /// when its asset store is present, so 100% of cooked pieces share one
    /// 32-byte vertex layout and one unified PBR pipeline.
    pub(crate) fn material(
        &mut self,
        (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibrary),
        binding: &ashlar::Binding,
        definition: &ashlar::MaterialDefinition,
        provider: Option<&crate::AshlarPieceMaterials>,
        cx: &mut crate::UploadContext<'_>,
    ) -> Result<CachedMaterial> {
        use bevy::asset::VisitAssetDependencies;
        let key = (library_id, binding.clone());
        if let Some(cached) = self.materials.get(&key) {
            return Ok(cached.clone());
        }
        let mut waits: Vec<UntypedAssetId> = Vec::new();
        let custom = provider.and_then(|provider| {
            let request = crate::PieceMaterialRequest::new(
                (library_id, library),
                binding,
                definition,
                cx.server,
            );
            let answer = provider.0.material(&request);
            waits = request.into_loaded();
            answer
        });
        let mut splat = None;
        let handle = if let Some(handle) = custom {
            // A material added through the server is in its store, with its
            // own dependencies, once the server says so. One added to its
            // store directly is there already, and the server does not know it.
            waits.push(handle.id());
            handle
        } else if let Some(store) = cx.anti_tiled.as_deref_mut() {
            let base = crate::create_material(definition, cx.server);
            let height = crate::load_height_map(definition, cx.server);
            let mut surf = crate::anti_tiling::ashlar_surface_with_height(base, definition, height);
            if definition.terrain_splat.is_some() {
                crate::anti_tiling::configure_terrain_splat_files(
                    &mut surf, definition, library, cx.server,
                )?;
            }
            surf.base.visit_dependencies(&mut |id| waits.push(id));
            let extension = &surf.extension;
            waits.extend(
                [
                    &extension.base_color,
                    &extension.normal,
                    &extension.orm,
                    &extension.height,
                ]
                .into_iter()
                .flatten()
                .map(|map| map.id().untyped()),
            );
            let handle = store.add(surf);
            if definition.terrain_splat.is_some() {
                splat = Some(handle.id());
            }
            crate::MaterialHandle::AntiTiled(handle)
        } else {
            let base = crate::create_material(definition, cx.server);
            base.visit_dependencies(&mut |id| waits.push(id));
            crate::MaterialHandle::Standard(cx.materials.add(base))
        };
        waits.sort_unstable();
        waits.dedup();
        let cached = CachedMaterial {
            handle,
            waits: waits.into(),
            splat,
        };
        self.materials.insert(key, cached.clone());
        Ok(cached)
    }

    /// An impostor level's quad and material, created once per cooked asset and
    /// level index.
    pub(crate) fn impostor(
        &mut self,
        building: AssetId<BakedBuildingAsset>,
        level: usize,
        impostor: &ImpostorRef,
        server: &AssetServer,
        meshes: &mut Assets<Mesh>,
        impostor_materials: &mut Assets<ImpostorMaterial>,
    ) -> (Handle<Mesh>, Handle<ImpostorMaterial>, Waits) {
        let key = (building, level);
        if let Some(entry) = self.impostors.get(&key) {
            return entry.clone();
        }
        let quad = meshes.add(impostor_quad(&impostor.layout));
        let (albedo, normal_depth) =
            load_impostor_images(server, &impostor.albedo, &impostor.normal_depth);
        let waits: Waits = [albedo.id().untyped(), normal_depth.id().untyped()].into();
        let material =
            impostor_materials.add(impostor_material(&impostor.layout, albedo, normal_depth));
        let entry = (quad, material, waits);
        self.impostors.insert(key, entry.clone());
        entry
    }

    /// Forget every material of a library that changed or that nothing holds.
    pub(crate) fn purge_libraries(&mut self, stale: &[AssetId<MaterialLibraryAsset>]) {
        self.materials.retain(|(id, _), _| !stale.contains(id));
        self.templates
            .retain(|(_, library), _| !stale.contains(library));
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

/// What a spawned piece draws: elements of one placement (one, or each member
/// of a collated element), or a batch of a group or of a concatenated level's
/// cell, which draws every operand of it.
enum Draws {
    Element(String, Vec<String>),
    Group(String),
    Unknown,
}

impl Draws {
    fn of(origin: &ashlar::PieceOrigin<'_>) -> Self {
        match *origin {
            ashlar::PieceOrigin::Element {
                instance,
                element,
                members,
                ..
            } => Self::Element(
                instance.to_owned(),
                if members.is_empty() {
                    vec![element.to_owned()]
                } else {
                    members.to_vec()
                },
            ),
            ashlar::PieceOrigin::Group { group, .. } => Self::Group(group.to_owned()),
            // An origin this crate does not know hands nothing over.
            _ => Self::Unknown,
        }
    }
}

/// The pieces of one level by what makes two pieces the same drawing, to
/// their index in the building's pieces.
type Drawn = HashMap<(AssetId<Mesh>, UntypedAssetId, [u32; 7], String, bool), usize>;

/// Where each placed element is drawn from at one level: the origin of every
/// piece that draws some of it, which is the point Bevy measures that piece's
/// band to.
#[derive(Default)]
struct Origins {
    of: HashMap<(String, String), Vec<Vec3>>,
    /// Placements drawn whole by a stand-in at this level, to the origins of
    /// the stand-in's pieces.
    whole: HashMap<String, Vec<Vec3>>,
    /// The elements of each placement this level draws.
    elements: HashMap<String, HashSet<String>>,
    /// Groups whose operands are already entered: a group's batches share
    /// one pivot, and a cell names thousands of operands.
    groups: HashSet<String>,
}

impl Origins {
    fn enter(
        &mut self,
        what: &Draws,
        operands: &HashMap<&str, &[ashlar::Operand]>,
        stand_ins: &HashMap<&str, Vec<&str>>,
        at: Vec3,
    ) {
        let (of, whole, elements) = (&mut self.of, &mut self.whole, &mut self.elements);
        let mut add = |instance: &str, element: &str| {
            elements
                .entry(instance.to_owned())
                .or_default()
                .insert(element.to_owned());
            let origins = of
                .entry((instance.to_owned(), element.to_owned()))
                .or_default();
            if !origins.contains(&at) {
                origins.push(at);
            }
            // A stand-in's piece, alone or inside a group or cell batch,
            // draws every placement it replaces whole.
            for replaced in stand_ins.get(instance).into_iter().flatten() {
                let origins = whole.entry((*replaced).to_owned()).or_default();
                if !origins.contains(&at) {
                    origins.push(at);
                }
            }
        };
        match what {
            Draws::Element(instance, elements) => {
                for element in elements {
                    add(instance, element);
                }
            }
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
    /// level stands from `from`, its own or a stand-in's for the whole
    /// placement; zero where nothing draws it.
    fn reach(&self, from: Vec3, instance: &str, element: &str) -> f32 {
        self.of
            .get(&(instance.to_owned(), element.to_owned()))
            .into_iter()
            .flatten()
            .chain(self.whole.get(instance).into_iter().flatten())
            .fold(0.0, |far, at| far.max(from.distance(*at)))
    }

    /// How far the farthest piece that draws an element of `instance` this
    /// level draws and `before` did not stands from `from`: the element
    /// stand-ins that start here. Inside a group or a cell they stand at its
    /// pivot rather than at the placement's origin.
    fn reach_started(&self, before: &Self, from: Vec3, instance: &str) -> f32 {
        let earlier = before.elements.get(instance);
        self.elements
            .get(instance)
            .into_iter()
            .flatten()
            .filter(|element| earlier.is_none_or(|earlier| !earlier.contains(*element)))
            .fold(0.0, |far, element| {
                far.max(self.reach(from, instance, element))
            })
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
    (before, origins): (&Origins, &Origins),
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
            Draws::Element(instance, elements) => {
                let own = elements.iter().fold(0.0_f32, |far, element| {
                    far.max(origins.reach(from, instance, element))
                });
                // An element this level no longer draws may have a stand-in
                // of its own placement that starts here.
                if own > 0.0 {
                    own
                } else {
                    origins.reach_started(before, from, instance)
                }
            }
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
        // Two pieces at different points cannot dither into each other the
        // way one level's piece and the next's at one point do, so this one
        // starts fading only once whatever takes over is whole: one margin,
        // the next level's fade-in, past its reach.
        if reach > 0.0
            && let Some(band) = &mut pieces[at].4
        {
            let push = reach + (band.end_margin.end - band.end_margin.start);
            band.end_margin = band.end_margin.start + push..band.end_margin.end + push;
        }
    }
}

/// Resolve every piece, impostor, collider and space of one cooked asset,
/// referencing its sub-asset meshes and creating materials through the cache.
#[expect(
    clippy::too_many_lines,
    reason = "one walk over the levels of a cooked asset, whose steps share the running state"
)]
fn resolve(
    (building_id, asset): (AssetId<BakedBuildingAsset>, &BakedBuildingAsset),
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibrary),
    (crossfade, stand_in_shadows, far_levels): (f32, bool, FarLevels),
    cache: &mut AshlarCache,
    (cx, provider): (
        &mut crate::UploadContext<'_>,
        Option<&crate::AshlarPieceMaterials>,
    ),
    impostor_materials: &mut Assets<ImpostorMaterial>,
) -> Result<Spawn> {
    let cooked = &asset.cooked;
    library
        .check_for(cooked)
        .context("the material library does not dress this building")?;
    let pivots: HashMap<&str, Vec3> = cooked
        .group_pivots()
        .into_iter()
        .map(|(id, pivot)| (id, Vec3::from(pivot)))
        .collect();
    let mut untils: Vec<Option<f32>> = cooked.levels.iter().map(|level| level.until).collect();
    let impostors_drawn = far_levels == FarLevels::Impostor;
    if !impostors_drawn {
        last_mesh_level_draws_on(cooked, &mut untils);
    }
    let stand_ins: HashMap<&str, Vec<&str>> = cooked
        .instances
        .iter()
        .filter(|instance| !instance.replaces.is_empty())
        .map(|instance| {
            let replaced = instance
                .replaces
                .iter()
                .filter_map(|&at| cooked.instances.get(at as usize))
                .map(|replaced| replaced.id.as_str())
                .collect();
            (instance.id.as_str(), replaced)
        })
        .collect();
    // Stand-ins that cast for what they replace, and the placements that
    // then cast nothing; a casting stand-in another one replaces is quiet
    // too, and the outer one casts for both.
    let quiet: HashSet<&str> = if stand_in_shadows {
        cooked
            .instances
            .iter()
            .filter(|instance| instance.shadow)
            .flat_map(|instance| stand_ins[instance.id.as_str()].iter().copied())
            .collect()
    } else {
        HashSet::new()
    };
    let casters: HashSet<&str> = cooked
        .instances
        .iter()
        .filter(|instance| {
            stand_in_shadows && instance.shadow && !quiet.contains(instance.id.as_str())
        })
        .map(|instance| instance.id.as_str())
        .collect();
    // The level each caster was first drawn at, once its pieces are seen.
    let mut cast_from: HashMap<&str, usize> = HashMap::new();
    let mut shadow_casters: Vec<ShadowSpawn> = Vec::new();
    // Pieces that would cast and are quiet for a caster, by placement.
    let mut quieted: Vec<(usize, &str)> = Vec::new();
    let mut pieces: Vec<PieceSpawn> = Vec::new();
    let mut impostors: Vec<ImpostorSpawn> = Vec::new();
    let mut waiting = Waiting::default();
    let mut draws: Vec<Draws> = Vec::new();
    let mut previous = Drawn::new();
    let mut previous_operands = operands_by_group(cooked, 0);
    let mut previous_origins = Origins::default();
    for (index, level) in cooked.levels.iter().enumerate() {
        let range = band(&untils, index, crossfade);
        let cast_shadows = level.cast_shadows;
        if let Some(impostor) = level.impostor.as_ref().filter(|_| impostors_drawn) {
            let (quad, material, impostor_waits) = cache.impostor(
                building_id,
                index,
                impostor,
                cx.server,
                cx.meshes,
                impostor_materials,
            );
            waiting.assets.extend(impostor_waits.iter().copied());
            impostors.push((
                quad,
                material,
                AshlarImpostor { level: index },
                range.clone(),
            ));
        }
        let mut current = Drawn::new();
        let operands = operands_by_group(cooked, index);
        let mut origins = Origins::default();
        for piece in cooked.pieces(index) {
            let definition = crate::definition(library, piece.binding)
                .with_context(|| format!("material {}", piece.binding))?;
            let label = piece_label(&piece.origin, piece.binding);
            crate::files_only(&definition, piece.binding, &label)?;
            crate::files_only_splat(library, &definition, piece.binding, &label)?;
            // A pane the view sees through lets the sun through too: water,
            // stained glass and glazing cast nothing, and the bars and frame
            // round a pane cast their own shadow on the floor.
            let casts = cast_shadows
                && definition.water.is_none()
                && definition.stained_glass.is_none()
                && definition.glazing.is_none();
            let placement = match piece.origin {
                ashlar::PieceOrigin::Element { instance, .. } => Some(instance),
                _ => None,
            };
            let piece_shadows = casts && placement.is_none_or(|at| !quiet.contains(at));
            let pivot = match piece.origin {
                ashlar::PieceOrigin::Group { group, .. } => {
                    pivots.get(group).copied().unwrap_or(Vec3::ZERO)
                }
                _ => Vec3::ZERO,
            };
            let at = piece.mesh as usize;
            let mesh = asset
                .meshes
                .get(at)
                .with_context(|| format!("{label} names mesh {at}"))?
                .clone();
            let swings = piece.joint.is_some_and(|joint| {
                matches!(
                    cooked.joints.get(joint).map(|joint| joint.kind),
                    Some(ashlar::JointKind::Swing { .. })
                )
            });
            let aabb = asset
                .bounds
                .get(at)
                .copied()
                .map(|aabb| if swings { swaying(aabb) } else { aabb });
            let cached = cache.material(
                (library_id, library),
                piece.binding,
                &definition,
                provider,
                cx,
            )?;
            waiting.material(&cached);
            let material = cached.handle;
            let rotation = piece.pose.rotation.as_quat();
            let transform = Transform {
                translation: piece.pose.translation.as_vec3() + rotation * pivot,
                rotation,
                ..default()
            };
            if casts
                && let Some(at) = placement.filter(|at| casters.contains(at))
                && *cast_from.entry(at).or_insert(index) == index
            {
                shadow_casters.push((
                    mesh.clone(),
                    material.clone(),
                    transform,
                    AshlarPiece {
                        level: index,
                        label: label.clone(),
                        storey: piece.storey,
                        side: piece.side,
                        zone: piece.zone.clone(),
                        binding: piece.binding.clone(),
                    },
                    aabb,
                ));
            }
            let what = Draws::of(&piece.origin);
            origins.enter(&what, &operands, &stand_ins, transform.translation);
            let same = (
                mesh.id(),
                material.id(),
                transform_bits(&transform),
                label.clone(),
                piece_shadows,
            );
            if let Some(&existing) = previous.get(&same) {
                // Drawn unchanged at this level too: the entity's band runs on.
                pieces[existing].4 = extend_band(pieces[existing].4.as_ref(), range.as_ref());
                current.insert(same, existing);
                continue;
            }
            if casts && placement.is_some_and(|at| quiet.contains(at)) {
                quieted.push((pieces.len(), placement.unwrap_or_default()));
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
                    zone: piece.zone.clone(),
                    binding: piece.binding.clone(),
                },
                range.clone(),
                aabb,
                piece_shadows,
                piece.joint,
            ));
        }
        hand_over(
            &mut pieces,
            &draws,
            (&previous, &current),
            &previous_operands,
            (&previous_origins, &origins),
        );
        previous = current;
        previous_operands = operands;
        previous_origins = origins;
    }
    let part_colliders = cooked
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
    let colliders = AshlarColliders {
        parts: part_colliders,
        root: cooked.root_colliders.as_slice().into(),
    };
    let mounts = cooked
        .mounts
        .iter()
        .map(|mount| {
            let scene = cx
                .server
                .load::<bevy::world_serialization::WorldAsset>(mount.asset.clone());
            #[expect(clippy::cast_possible_truncation, reason = "GPU transform uses f32")]
            let scale = Vec3::splat(mount.scale as f32);
            let transform = Transform {
                translation: mount.pose.translation.as_vec3(),
                rotation: mount.pose.rotation.as_quat(),
                scale,
            };
            (
                scene,
                transform,
                AshlarGltfMount {
                    id: mount.id.clone(),
                    asset: mount.asset.clone(),
                },
            )
        })
        .collect();
    let portals = cooked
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
    let spaces = AshlarSpaces {
        rooms: cooked.rooms.clone(),
        portals,
    };
    // A caster drawn only inside a group or a cell batch has no piece of its
    // own to copy, so what it replaces casts as drawn after all.
    let mut silent: Vec<&str> = casters
        .iter()
        .filter(|caster| !cast_from.contains_key(*caster))
        .flat_map(|caster| stand_ins[caster].iter().copied())
        .collect();
    // And so does what a quiet stand-in among those replaces.
    let mut next = 0;
    while let Some(&placement) = silent.get(next) {
        if let Some(replaced) = stand_ins.get(placement) {
            silent.extend(replaced.iter().copied().filter(|at| quiet.contains(at)));
        }
        next += 1;
    }
    let silent: HashSet<&str> = silent.into_iter().collect();
    for (at, placement) in quieted {
        if silent.contains(placement) {
            pieces[at].6 = true;
        }
    }
    let joints = (0..cooked.joints.len())
        .map(|at| joint_spawn(cooked, at))
        .collect();
    let breakables = breakables(
        asset,
        (library_id, library),
        cache,
        (cx, provider),
        &mut waiting,
    )?;
    let things = cooked
        .things
        .iter()
        .zip(&asset.things)
        .map(|(reference, file)| crate::things::ThingSpawn::new(reference, file.clone()))
        .collect();
    Ok(Spawn {
        pieces,
        shadow_casters,
        impostors,
        colliders,
        mounts,
        spaces,
        joints,
        breakables,
        things,
        sockets: crate::things::sockets(cooked),
        waits: waiting.done(),
        bounds: AshlarBounds::of(cooked),
    })
}

/// The level ends of an asset drawn without its impostor
/// ([`FarLevels::LastMeshLevel`]): the last level with mesh pieces ends where
/// the ladder ends, and the levels after it, which hold only impostors, have
/// no band. An asset with no impostor is left as it is.
fn last_mesh_level_draws_on(cooked: &CookedBuilding, untils: &mut Vec<Option<f32>>) {
    if cooked.levels.iter().all(|level| level.impostor.is_none()) {
        return;
    }
    let Some(last) = (0..cooked.levels.len())
        .rev()
        .find(|&index| cooked.pieces(index).next().is_some())
    else {
        return;
    };
    let end = untils.last().copied().flatten();
    untils.truncate(last + 1);
    untils[last] = end;
}

/// A swaying piece's box, grown by 0.7 of its largest extent across X and Z,
/// so the frustum culler keeps it while the shader swings it out of the box
/// its mesh was measured in.
fn swaying(aabb: Aabb) -> Aabb {
    let grow = 0.7 * 2.0 * aabb.half_extents.max_element();
    Aabb {
        center: aabb.center,
        half_extents: aabb.half_extents + bevy::math::Vec3A::new(grow, 0.0, grow),
    }
}

/// Cooked joint `at` as the entity that moves it, standing at its initial
/// position.
fn joint_spawn(cooked: &CookedBuilding, at: usize) -> JointSpawn {
    use crate::joints::{AshlarJoint, AshlarJointColliders, HINGE_SPEED, SLIDER_SPEED, single};
    let joint = &cooked.joints[at];
    let instance = cooked.instances.get(joint.instance as usize);
    let rest = cooked.joint_pose(at, 0.0);
    let speed = match joint.kind {
        ashlar::JointKind::Hinge { .. } => HINGE_SPEED,
        ashlar::JointKind::Slider { .. } => SLIDER_SPEED,
        ashlar::JointKind::Rotor { speed, .. } => single(speed),
        _ => 0.0,
    };
    let initial = single(joint.initial);
    let colliders = cooked
        .joint_colliders(at)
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
    (
        AshlarJoint {
            id: format!(
                "{}/{}",
                instance.map_or("", |instance| instance.id.as_str()),
                joint.id
            ),
            kind: joint.kind,
            rest: Transform {
                translation: rest.translation.as_vec3(),
                rotation: rest.rotation.as_quat(),
                ..default()
            },
            position: initial,
            target: initial,
            speed,
            driven: true,
            closes: joint.closes.iter().map(|&portal| portal as usize).collect(),
        },
        AshlarJointColliders(colliders),
    )
}

/// The shards of every fracturable element of every placement, their meshes
/// and materials resolved, by `"<instance>/<element>"`.
fn breakables(
    asset: &BakedBuildingAsset,
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibrary),
    cache: &mut AshlarCache,
    (cx, provider): (
        &mut crate::UploadContext<'_>,
        Option<&crate::AshlarPieceMaterials>,
    ),
    waiting: &mut Waiting,
) -> Result<crate::fracture::Breakables> {
    use crate::fracture::{AshlarShard, ShardSpawn};
    let cooked = &asset.cooked;
    let mut breakables = crate::fracture::Breakables::new();
    for fracture in &cooked.fractures {
        // The element's zone, from the level that draws it whole.
        let zone = cooked
            .levels
            .first()
            .and_then(|level| level.parts.get(&fracture.part))
            .and_then(|elements| elements.iter().find(|e| e.id == fracture.element))
            .map(|element| element.zone.clone())
            .unwrap_or_default();
        // Every placement shares the element's shards and their hulls.
        let shards: Vec<(Vec3, Arc<[Vec3]>)> = fracture
            .shards
            .iter()
            .map(|shard| {
                let centroid = ashlar::glam::DVec3::from_array(shard.centroid);
                let hull = cooked
                    .hulls
                    .get(shard.hull as usize)
                    .into_iter()
                    .flatten()
                    .map(|point| (*point - centroid).as_vec3())
                    .collect();
                (centroid.as_vec3(), hull)
            })
            .collect();
        for instance in cooked
            .instances
            .iter()
            .filter(|instance| instance.part == fracture.part)
        {
            let element = format!("{}/{}", instance.id, fracture.element);
            let rotation = instance.pose.rotation.as_quat();
            let mut spawns = Vec::with_capacity(fracture.shards.len());
            for (index, (shard, (centroid, hull))) in
                fracture.shards.iter().zip(&shards).enumerate()
            {
                let label = format!("{element}#{index}");
                let mut batches = Vec::with_capacity(shard.batches.len());
                for batch in &shard.batches {
                    let binding = cooked
                        .binding_of(instance, &batch.material_slot)
                        .with_context(|| {
                            format!("{label}: slot {} has no binding", batch.material_slot)
                        })?;
                    let definition = crate::definition(library, binding)
                        .with_context(|| format!("material {binding}"))?;
                    crate::files_only(&definition, binding, &label)?;
                    let at = batch.mesh as usize;
                    let mesh = asset
                        .meshes
                        .get(at)
                        .with_context(|| format!("{label} names mesh {at}"))?
                        .clone();
                    let cached = cache.material(
                        (library_id, library),
                        binding,
                        &definition,
                        provider,
                        cx,
                    )?;
                    waiting.material(&cached);
                    let material = cached.handle;
                    batches.push((
                        mesh,
                        material,
                        AshlarPiece {
                            level: 0,
                            label: label.clone(),
                            storey: instance.storey,
                            side: batch.side,
                            zone: zone.clone(),
                            binding: binding.clone(),
                        },
                        asset.bounds.get(at).copied(),
                    ));
                }
                spawns.push(ShardSpawn {
                    transform: Transform {
                        translation: instance.pose.translation.as_vec3() + rotation * *centroid,
                        rotation,
                        ..default()
                    },
                    shard: AshlarShard {
                        element: element.clone(),
                        index: u32::try_from(index).unwrap_or(u32::MAX),
                        volume: crate::joints::single(shard.volume),
                        hull: hull.clone(),
                    },
                    batches,
                });
            }
            breakables.insert(element, spawns);
        }
    }
    Ok(breakables)
}

fn operands_by_group(cooked: &CookedBuilding, level: usize) -> HashMap<&str, &[ashlar::Operand]> {
    cooked
        .levels
        .get(level)
        .into_iter()
        .flat_map(|level| &level.groups)
        .map(|group| (group.id.as_str(), group.operands.as_slice()))
        .collect()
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
    spawned_children: Query<
        (),
        (
            Or<(
                With<AshlarPiece>,
                With<AshlarCollider>,
                With<AshlarImpostor>,
                With<AshlarRootCollider>,
                With<AshlarGltfMount>,
                // Joint and shard entities, which take their pieces with them.
                With<crate::joints::AshlarNode>,
                // Loose things, which take their own pieces with them.
                With<crate::things::AshlarThing>,
            )>,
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
        .impostors
        .retain(|(building, _), _| !buildings.stale.contains(building));
    cache
        .templates
        .retain(|(building, _), _| !buildings.stale.contains(building));
    cache.purge_libraries(&libraries.stale);
    for (entity, request, children, failed) in &roots {
        let building = request.building.id();
        let materials = request.materials.id();
        if buildings.modified.contains(&building) || libraries.modified.contains(&materials) {
            for child in children.into_iter().flatten() {
                if spawned_children.contains(*child) {
                    commands.entity(*child).despawn();
                }
            }
            commands.entity(entity).remove::<(
                AshlarSpawned,
                AshlarReady,
                AshlarBounds,
                AshlarSpaces,
                AshlarColliders,
                AshlarFailed,
                crate::levels::LevelHolds,
                crate::joints::AshlarJoints,
                crate::joints::AshlarShutPortals,
                crate::fracture::AshlarBreakables,
                crate::things::AshlarThings,
                crate::things::AshlarThingSockets,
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

#[cfg(test)]
mod tests {
    use ashlar::{glam::DVec3, prop::PropCollider};

    use super::*;

    /// A cooked asset with nothing to draw and one root collider: the whole of
    /// what the collider path reads, built in memory so no file is involved.
    fn collider_only() -> BakedBuildingAsset {
        BakedBuildingAsset {
            cooked: CookedBuilding {
                id: "test:post".to_owned(),
                bounds: [DVec3::ZERO, DVec3::ONE],
                instances: Vec::new(),
                bindings: Vec::new(),
                palettes: Vec::new(),
                levels: Vec::new(),
                rooms: Vec::new(),
                portals: Vec::new(),
                part_hulls: BTreeMap::new(),
                root_colliders: vec![PropCollider::Cylinder {
                    base: DVec3::ZERO,
                    height: 2.0,
                    radius: 0.25,
                }],
                mounts: Vec::new(),
                tables: BTreeMap::new(),
                meshes: Vec::new(),
                hulls: Vec::new(),
                ..Default::default()
            },
            meshes: Vec::new(),
            bounds: Vec::new(),
            things: Vec::new(),
        }
    }

    /// BC where the adapter samples it, ASTC where it samples only ASTC, and
    /// raw where it samples neither or the copy it samples is not shipped.
    #[test]
    fn the_best_copy_is_the_smallest_one_the_adapter_samples() {
        use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
        let all = [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc];
        let adapter = |formats| CompressedImageFormatSupport(formats);
        let desktop = adapter(CompressedImageFormats::BC);
        let phone = adapter(CompressedImageFormats::ASTC_LDR | CompressedImageFormats::ETC2);
        let apple = adapter(CompressedImageFormats::BC | CompressedImageFormats::ASTC_LDR);
        let neither = adapter(CompressedImageFormats::ETC2);
        assert_eq!(
            MapCopy::best(Some(&desktop), &all),
            MapCopy::BlockCompressed
        );
        assert_eq!(MapCopy::best(Some(&phone), &all), MapCopy::Astc);
        assert_eq!(MapCopy::best(Some(&apple), &all), MapCopy::BlockCompressed);
        assert_eq!(MapCopy::best(Some(&neither), &all), MapCopy::Raw);
        assert_eq!(MapCopy::best(None, &all), MapCopy::Raw);
        let no_astc = [MapCopy::Raw, MapCopy::BlockCompressed];
        assert_eq!(MapCopy::best(Some(&phone), &no_astc), MapCopy::Raw);
        assert_eq!(MapCopy::best(Some(&apple), &[MapCopy::Astc]), MapCopy::Astc);
        assert!(!MapCopy::Astc.samplable(Some(&desktop)));
        assert!(MapCopy::Raw.samplable(None));
    }

    #[test]
    fn every_root_spawned_from_one_asset_shares_its_colliders() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<StandardMaterial>()
            .add_plugins(AshlarPlugin::default());
        let building = app
            .world_mut()
            .resource_mut::<Assets<BakedBuildingAsset>>()
            .add(collider_only());
        let materials = app
            .world_mut()
            .resource_mut::<Assets<MaterialLibraryAsset>>()
            .add(MaterialLibraryAsset(MaterialLibrary::default()));
        let roots = [(); 2].map(|()| {
            app.world_mut()
                .spawn(AshlarBuilding {
                    building: building.clone(),
                    materials: materials.clone(),
                })
                .id()
        });
        for _ in 0..3 {
            app.update();
        }

        let world = app.world();
        let [one, two] = roots.map(|root| {
            world
                .get::<AshlarColliders>(root)
                .unwrap_or_else(|| panic!("{:?}", world.get::<AshlarFailed>(root)))
        });
        assert_eq!(one.root.len(), 1);
        assert_eq!(two.root.len(), 1);
        // The same allocation, not an equal copy: a thousand trees of one
        // asset hold one trimesh between them, the one the template holds.
        assert!(std::ptr::eq(one.root.as_ptr(), two.root.as_ptr()));
    }

    /// A cooked quad with a surface word on every vertex, through the real
    /// encoder and decoder.
    fn cooked_quad() -> ashlar::CookedMesh {
        let mut mesh = ashlar::TriangleMesh::default();
        let corners = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 1.0, 0.2),
            DVec3::new(0.0, 1.0, 0.2),
        ];
        let normal = DVec3::new(0.0, -0.2, 1.0).normalize();
        for face in [[0, 1, 2], [0, 2, 3]] {
            let points = face.map(|k| corners[k]);
            mesh.push_triangle(
                points,
                [normal; 3],
                points.map(|p| [p.x, p.y]),
                ashlar::FaceSource::BODY,
            );
        }
        mesh.weld(ashlar::WELD_TOLERANCE);
        let tangents =
            |input: &ashlar::TangentInput<'_>| Ok(vec![[1.0, 0.0, 0.0, -1.0]; input.normals.len()]);
        let surface: Vec<[u8; 4]> = (0..mesh.positions.len())
            .map(|at| {
                let at = u8::try_from(at).unwrap_or(0);
                [40 + at, 200 - at, 128 + at, if at % 2 == 0 { 1 } else { 2 }]
            })
            .collect();
        let bytes = ashlar::encode_mesh_with_surface(&mesh, [0.0; 3], &tangents, Some(&surface))
            .expect("the quad cooks");
        ashlar::decode_mesh(&bytes).expect("the quad decodes")
    }

    /// The compact upload as it was before the vertex option existed.
    fn compact_before(mesh: ashlar::CookedMesh) -> Mesh {
        Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs)
        .with_inserted_attribute(
            crate::ATTRIBUTE_ASHLAR_FRAME,
            bevy::mesh::VertexAttributeValues::Snorm16x4(mesh.oct_frames),
        )
        .with_inserted_attribute(
            crate::ATTRIBUTE_ASHLAR_SURFACE,
            bevy::mesh::VertexAttributeValues::Unorm8x4(mesh.surface_data),
        )
        .with_inserted_indices(match mesh.indices {
            ashlar::CookedIndices::U16(indices) => Indices::U16(indices),
            ashlar::CookedIndices::U32(indices) => Indices::U32(indices),
        })
    }

    fn layout_of(mesh: &Mesh) -> Vec<String> {
        mesh.attributes()
            .map(|(attribute, values)| {
                format!(
                    "{}:{:?}",
                    attribute.name,
                    bevy::render::render_resource::VertexFormat::from(values)
                )
            })
            .collect()
    }

    #[test]
    fn the_compact_layout_is_byte_for_byte_what_it_was() {
        let now = cooked_mesh(cooked_quad(), crate::CookedVertex::Compact)
            .expect("a cooked mesh uploads");
        let before = compact_before(cooked_quad());
        assert_eq!(layout_of(&now), layout_of(&before));
        assert_eq!(now.get_vertex_buffer_size(), 32 * now.count_vertices());
        assert_eq!(
            now.create_packed_vertex_buffer_data(),
            before.create_packed_vertex_buffer_data()
        );
        assert_eq!(
            now.indices()
                .map(|indices| indices.iter().collect::<Vec<_>>()),
            before
                .indices()
                .map(|indices| indices.iter().collect::<Vec<_>>())
        );
    }

    #[test]
    fn the_standard_layout_unpacks_the_frame_into_bevys_attributes() {
        let cooked = cooked_quad();
        let mesh = cooked_mesh(
            cooked.clone(),
            crate::CookedVertex::Standard { color: None },
        )
        .expect("a cooked mesh uploads");
        assert!(!mesh.contains_attribute(crate::ATTRIBUTE_ASHLAR_FRAME));
        assert!(!mesh.contains_attribute(Mesh::ATTRIBUTE_COLOR));
        assert!(mesh.contains_attribute(crate::ATTRIBUTE_ASHLAR_SURFACE));
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("no NORMAL");
        };
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(tangents)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!("no TANGENT");
        };
        assert_eq!(normals.len(), cooked.oct_frames.len());
        for (normal, frame) in normals.iter().zip(&cooked.oct_frames) {
            assert_eq!(*normal, ashlar::oct_decode([frame[0], frame[1]]));
        }
        assert_eq!(*tangents, cooked.tangents);
        // The handedness the surface word carried survives the unpacking.
        assert!(tangents.iter().all(|tangent| tangent[3] < 0.0));
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no POSITION");
        };
        assert_eq!(*positions, cooked.positions);
    }

    #[test]
    fn the_standard_layout_writes_the_colour_it_is_asked_for() {
        let cooked = cooked_quad();
        let colors = |color| {
            let mesh = cooked_mesh(
                cooked.clone(),
                crate::CookedVertex::Standard { color: Some(color) },
            )
            .expect("a cooked mesh uploads");
            match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
                Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) => colors.clone(),
                other => panic!("COLOR is {other:?}"),
            }
        };
        let unit = |byte: u8| f32::from(byte) / 255.0;
        let occlusion = colors(crate::VertexColor::Occlusion);
        let surface = colors(crate::VertexColor::Surface);
        for ((word, occlusion), surface) in cooked.surface_data.iter().zip(&occlusion).zip(&surface)
        {
            assert_eq!(
                *occlusion,
                [unit(word[0]), unit(word[0]), unit(word[0]), 1.0]
            );
            assert_eq!(
                *surface,
                [
                    unit(word[0]),
                    unit(word[1]),
                    unit(word[2]),
                    f32::from(word[3] & 1)
                ]
            );
        }
    }

    #[test]
    fn a_turned_root_bounds_every_placed_corner() {
        let bounds = AshlarBounds {
            min: Vec3::new(-1.0, 0.0, -2.0),
            max: Vec3::new(3.0, 5.0, 4.0),
        };
        let transform = GlobalTransform::from(
            Transform::from_xyz(10.0, -1.0, 7.0)
                .with_rotation(Quat::from_euler(EulerRot::YXZ, 0.7, 0.2, -0.1))
                .with_scale(Vec3::new(1.0, 2.0, 0.5)),
        );
        let placed = bounds
            .corners()
            .map(|corner| transform.transform_point(corner));
        let low = placed.iter().copied().fold(Vec3::INFINITY, Vec3::min);
        let high = placed.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
        let world = bounds.in_world(&transform);
        assert!(
            Vec3::from(world.min).abs_diff_eq(low, 1e-4),
            "{world:?} {low}"
        );
        assert!(
            Vec3::from(world.max).abs_diff_eq(high, 1e-4),
            "{world:?} {high}"
        );
        assert!(
            bounds
                .world_center(&transform)
                .abs_diff_eq(transform.transform_point(Vec3::new(1.0, 2.5, 1.0)), 1e-4)
        );
        // Unmoved, the box is its own.
        let still = bounds.in_world(&GlobalTransform::IDENTITY);
        assert_eq!(
            (Vec3::from(still.min), Vec3::from(still.max)),
            (bounds.min, bounds.max)
        );
        let corners = bounds.corners();
        assert!(corners.contains(&bounds.min) && corners.contains(&bounds.max));
    }
}
