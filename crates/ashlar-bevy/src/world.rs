//! Distance-streamed multi-chunk world runtime for cooked `*.world.ron` manifests.
//!
//! `ashlar-content::Content::write_world` cooks per-chunk `.ashlar` terrain props,
//! deduplicated structure/organic `.ashlar` assets, and a `manifest.world.ron`
//! ([`ashlar::world::WorldManifest`]). At runtime, [`WorldStreamingPlugin`]
//! (registered automatically by [`crate::baked::AshlarPlugin`]) loads
//! [`WorldManifestAsset`]s and streams [`AshlarWorldChunk`] children in and out
//! around [`WorldStreamOrigin`] (or the primary `Camera3d`) with hysteresis so
//! camera motion near a threshold never thrashes chunk entities. Distances are
//! measured to the nearest point of a chunk's square, and chunks come in a few
//! per frame, nearest first, as [`WorldStreamingBudget`] allows.
//!
//! A streamed chunk is spawned hidden and shown on the frame its terrain root
//! has spawned ([`AshlarChunkReady`]), so nothing on it is drawn floating
//! before its ground. A world with a [`WorldFarRing`] also spawns the chunks
//! past its load distance and within the ring, each root with only the pieces
//! drawn that far away ([`AshlarSpawnBeyond`]), so the world is drawn to the
//! ring and not cut off at the unload distance. A chunk handing over between
//! its near and far selves keeps the one it leaves until the one it takes is
//! ready.
//!
//! A world also keeps structure and prop files loaded beyond the chunks that
//! place them, as its [`WorldAssetRetention`] says ([`AshlarWorldAssets`]). By
//! default every prop stays loaded for the world's life and a structure from
//! when a chunk placing it comes within one and a half times the unload
//! distance, so a chunk that streams in reads no structure or prop file, and
//! one that streams out and back in does not rebuild their meshes and spawn
//! templates. Terrain is one file per chunk and loads and unloads with it.
//!
//! Works with `--no-default-features`: no terrain or organic generator code is
//! linked into a shipped game.

use std::collections::HashMap;

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.
// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.
use anyhow::{Context as ContextExt, Result};
use ashlar::world::{PlacedWorldAsset, WORLD_MANIFEST_EXTENSION, WorldManifest};
use bevy::{
    asset::{AssetLoader, LoadContext, io::AssetSourceId, io::Reader},
    prelude::*,
};

use crate::baked::{
    AshlarBuilding, AshlarFailed, AshlarSpawnBeyond, AshlarSpawned, BakedBuildingAsset,
    MaterialLibraryAsset, boxed, in_source,
};

/// Two-part file extension matched by [`WorldManifestLoader`] (`"world.ron"`).
pub const WORLD_EXTENSION: &str = WORLD_MANIFEST_EXTENSION;

/// Loaded multi-chunk [`WorldManifest`] asset (`*.world.ron`).
#[derive(Asset, TypePath, Clone, Debug)]
pub struct WorldManifestAsset(pub WorldManifest);

/// Asset loader for `*.world.ron` manifests.
#[derive(Default, TypePath)]
pub struct WorldManifestLoader;

impl AssetLoader for WorldManifestLoader {
    type Asset = WorldManifestAsset;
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
        let mut manifest = parse_world_manifest(&bytes)
            .with_context(|| format!("reading world manifest {path}"))
            .map_err(boxed)?;
        qualify_manifest(&mut manifest, &source);
        Ok(WorldManifestAsset(manifest))
    }

    fn extensions(&self) -> &[&str] {
        &[WORLD_EXTENSION]
    }
}

fn parse_world_manifest(bytes: &[u8]) -> Result<WorldManifest> {
    let text = std::str::from_utf8(bytes).context("the world manifest is not UTF-8")?;
    let manifest: WorldManifest = ron::from_str(text)?;
    manifest.validate()?;
    Ok(manifest)
}

fn qualify_manifest(manifest: &mut WorldManifest, source: &AssetSourceId<'static>) {
    if matches!(source, AssetSourceId::Default) {
        return;
    }
    for chunk in &mut manifest.chunks {
        if !chunk.terrain_asset.contains("://") {
            chunk.terrain_asset = in_source(&chunk.terrain_asset, source).to_string();
        }
        for s in &mut chunk.structures {
            if !s.asset.contains("://") {
                s.asset = in_source(&s.asset, source).to_string();
            }
        }
        for p in &mut chunk.props {
            if !p.asset.contains("://") {
                p.asset = in_source(&p.asset, source).to_string();
            }
        }
    }
}

/// Marker placed on the player avatar or streaming anchor entity.
///
/// When no entity carries [`WorldStreamOrigin`], [`WorldStreamingPlugin`] falls back
/// to the first [`Camera3d`] entity's position (or `Vec3::ZERO` before any camera spawns).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct WorldStreamOrigin;

/// Root component spawning and streaming a multi-chunk [`WorldManifestAsset`].
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility, AshlarLoadedChunks, AshlarWorldAssets)]
pub struct AshlarWorld {
    /// Handle to a `*.world.ron` [`WorldManifestAsset`].
    pub manifest: Handle<WorldManifestAsset>,
    /// Handle to the [`MaterialLibraryAsset`] (`*.materials.ron`) dressing all chunks & props.
    pub materials: Handle<MaterialLibraryAsset>,
    /// Optional override for the load distance in metres: a chunk loads once the
    /// horizontal distance from the origin to the nearest point of its square is
    /// within it.
    pub load_distance_override: Option<f32>,
    /// Optional override for the unload distance in metres, measured the same way
    /// (`>= load * 1.12`).
    pub unload_distance_override: Option<f32>,
    /// Which structure and prop files the world keeps loaded beyond the chunks
    /// that place them.
    pub retention: WorldAssetRetention,
    /// The far ring, or `None` to draw nothing past the unload distance.
    pub far: Option<WorldFarRing>,
}

/// How far a far chunk's ring reaches past its own distance, as a multiple: a
/// far chunk loads within [`WorldFarRing::distance`] and unloads past this
/// many times it.
pub const FAR_UNLOAD_FACTOR: f32 = 1.12;

/// What an [`AshlarWorld`] draws past its load distance.
///
/// A chunk that is not near and whose square comes within `distance` is
/// spawned *far*: its terrain, structures and props as usual, but each root
/// carries [`AshlarSpawnBeyond`] at `load − overhang`, so it spawns only the
/// pieces drawn that far away: coarse terrain, a structure's far levels, a
/// tree's coarse levels and impostor, or with
/// [`FarLevels::LastMeshLevel`](crate::baked::FarLevels::LastMeshLevel) its
/// last mesh level in the impostor's place.
///
/// When the chunk comes within the load distance its near self spawns, and the
/// far self is despawned on the frame after the near self is ready
/// ([`AshlarChunkReady`]). Going out past the unload distance is the same the
/// other way round, so the chunk is never missing for a frame. A far chunk's
/// roots hold their files as any root does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldFarRing {
    /// Metres from the origin to the nearest point of a chunk's square.
    pub distance: f32,
    /// How much nearer than its chunk's square a piece of the chunk may stand,
    /// in metres: a structure overhanging its chunk, or a pivot at a group's
    /// centre.
    pub overhang: f32,
    /// Far chunks started per frame, across every world. Below one it is taken
    /// as one.
    pub chunks_per_frame: usize,
}

impl WorldFarRing {
    /// A ring to `distance` with a 20 m overhang and one far chunk a frame.
    #[must_use]
    pub const fn new(distance: f32) -> Self {
        Self {
            distance,
            overhang: 20.0,
            chunks_per_frame: 1,
        }
    }
}

impl AshlarWorld {
    /// Construct an [`AshlarWorld`] using the streaming distances authored in `manifest`.
    #[must_use]
    pub const fn new(
        manifest: Handle<WorldManifestAsset>,
        materials: Handle<MaterialLibraryAsset>,
    ) -> Self {
        Self {
            manifest,
            materials,
            load_distance_override: None,
            unload_distance_override: None,
            retention: WorldAssetRetention::Props,
            far: None,
        }
    }

    /// The same world, keeping `retention`'s files loaded.
    #[must_use]
    pub const fn with_retention(mut self, retention: WorldAssetRetention) -> Self {
        self.retention = retention;
        self
    }

    /// The same world, drawing `far` past its load distance.
    #[must_use]
    pub const fn with_far_ring(mut self, far: WorldFarRing) -> Self {
        self.far = Some(far);
        self
    }
}

/// Which structure and prop files an [`AshlarWorld`] keeps loaded beyond the
/// chunks that place them.
///
/// A file only the chunks place is freed with the last chunk that placed it,
/// its meshes and spawn template with it, and the next chunk to place it reads,
/// decodes and uploads it again on the frames it arrives. A file the world
/// holds was read before any chunk needed it and stays. Props repeat across a
/// world and are few; structures are mostly one per place and can be many,
/// which is why the default holds them only near the origin.
///
/// Held files start loading a few per frame, nearest first
/// ([`WorldStreamingBudget::held_loads_per_frame`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldAssetRetention {
    /// Hold nothing: each file loads with the first chunk that places it and is
    /// freed with the last.
    Nothing,
    /// Hold every prop file for the world's life, and a structure file from
    /// when a chunk placing it comes within [`RETAIN_FACTOR`] times the unload
    /// distance until no chunk placing it is within [`RELEASE_FACTOR`] times
    /// it.
    #[default]
    Props,
    /// Hold every structure and prop file the manifest places for the world's
    /// life.
    Everything,
}

/// Multiple of the unload distance within which a chunk's structures are held
/// under [`WorldAssetRetention::Props`].
pub const RETAIN_FACTOR: f32 = 1.5;

/// Multiple of the unload distance past which a held structure no chunk nearer
/// places is let go under [`WorldAssetRetention::Props`]. Larger than
/// [`RETAIN_FACTOR`], so an origin on the line does not load and free a file
/// frame after frame.
pub const RELEASE_FACTOR: f32 = 2.0;

/// Runtime tracking map of currently active `[cx, cz] -> chunk Entity` children on an [`AshlarWorld`].
#[derive(Component, Debug, Default)]
pub struct AshlarLoadedChunks {
    /// Near chunks: map from integer chunk coordinates `[cx, cz]` to the
    /// spawned [`AshlarWorldChunk`] child entity.
    pub active: HashMap<[i32; 2], Entity>,
    /// Far chunks, spawned by the world's [`WorldFarRing`]. A chunk handing
    /// over between the two is in both for a frame or a few.
    pub far: HashMap<[i32; 2], Entity>,
}

/// On a chunk entity spawned by the far ring, beside its [`AshlarWorldChunk`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarFarChunk;

/// On the terrain root of a streamed chunk, near or far.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarChunkTerrain;

/// On a chunk entity once its terrain root has spawned, or failed to.
///
/// A chunk is spawned with `Visibility::Hidden` and turned
/// `Visibility::Inherited` in the same frame this arrives, so nothing on it is
/// drawn before its ground is. A failed terrain reveals the chunk too, with a
/// warning, so a broken file does not hide a chunk's buildings for good.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarChunkReady;

/// The structure and prop files an [`AshlarWorld`] holds as its
/// [`WorldAssetRetention`] says, one strong handle per distinct file.
///
/// Streaming a chunk out drops its entities, and with them the last handle to
/// any file no other loaded chunk places; Bevy then frees the cooked asset,
/// its meshes and its spawn template, and streaming the chunk back in reads,
/// decodes and uploads them again on the frames it arrives. A held file
/// survives that, and is loaded before any chunk needs it. Materials and their
/// maps are kept by `AshlarCache` either way. Terrain is never held.
#[derive(Component, Debug, Default)]
pub struct AshlarWorldAssets {
    /// The manifest `catalog` was read from; `None` makes the next frame read
    /// it again, as a reloaded manifest needs.
    manifest: Option<AssetId<WorldManifestAsset>>,
    catalog: Catalog,
}

impl AshlarWorldAssets {
    /// The handles held now, structures first, each in manifest order.
    pub fn held(&self) -> impl Iterator<Item = &Handle<BakedBuildingAsset>> {
        self.catalog
            .structures
            .iter()
            .chain(&self.catalog.props)
            .filter_map(|file| file.held.as_ref())
    }

    /// How many files are held now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held().count()
    }

    /// Whether no file is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held().next().is_none()
    }
}

/// The distinct structure and prop files of one manifest, and which chunks
/// place each.
#[derive(Debug, Default)]
struct Catalog {
    structures: Vec<HeldFile>,
    props: Vec<HeldFile>,
    /// Per chunk, in manifest order: indices into `structures`, then `props`.
    placed: Vec<(Vec<usize>, Vec<usize>)>,
}

#[derive(Debug)]
struct HeldFile {
    path: String,
    held: Option<Handle<BakedBuildingAsset>>,
}

impl Catalog {
    /// Index `manifest`'s files, keeping any handle `previous` holds to a file
    /// the new manifest still places.
    fn of(manifest: &WorldManifest, previous: Catalog) -> Self {
        let mut kept: HashMap<String, Handle<BakedBuildingAsset>> = previous
            .structures
            .into_iter()
            .chain(previous.props)
            .filter_map(|file| Some((file.path, file.held?)))
            .collect();
        let mut index = |files: &mut Vec<HeldFile>,
                         seen: &mut HashMap<String, usize>,
                         placed: &[PlacedWorldAsset]| {
            placed
                .iter()
                .map(|p| {
                    *seen.entry(p.asset.clone()).or_insert_with(|| {
                        files.push(HeldFile {
                            path: p.asset.clone(),
                            held: kept.remove(&p.asset),
                        });
                        files.len() - 1
                    })
                })
                .collect::<Vec<_>>()
        };
        let (mut structures, mut props) = (Vec::new(), Vec::new());
        let (mut seen_structures, mut seen_props) = (HashMap::new(), HashMap::new());
        let placed = manifest
            .chunks
            .iter()
            .map(|chunk| {
                let s = index(&mut structures, &mut seen_structures, &chunk.structures);
                let p = index(&mut props, &mut seen_props, &chunk.props);
                (s, p)
            })
            .collect();
        Self {
            structures,
            props,
            placed,
        }
    }

    /// Let go of what `retention` no longer holds at these chunk distances,
    /// then start loading up to `budget` files it does, nearest chunk first.
    fn retain(
        &mut self,
        retention: WorldAssetRetention,
        distances: &[f32],
        unload_distance: f32,
        server: &AssetServer,
        budget: &mut usize,
    ) {
        let retain = unload_distance * RETAIN_FACTOR;
        let release = unload_distance * RELEASE_FACTOR;
        let holds_props = retention != WorldAssetRetention::Nothing;
        let structure_held_at = |distance: f32, within: f32| match retention {
            WorldAssetRetention::Nothing => false,
            WorldAssetRetention::Props => distance <= within,
            WorldAssetRetention::Everything => true,
        };

        let mut keep = vec![false; self.structures.len()];
        for ((structures, _), &distance) in self.placed.iter().zip(distances) {
            if structure_held_at(distance, release) {
                for &s in structures {
                    keep[s] = true;
                }
            }
        }
        for (file, keep) in self.structures.iter_mut().zip(keep) {
            if !keep {
                file.held = None;
            }
        }
        if !holds_props {
            for file in &mut self.props {
                file.held = None;
            }
        }
        if *budget == 0 {
            return;
        }

        // (distance, is a prop, index) of every file to hold that is not held yet.
        let mut wanted: Vec<(f32, bool, usize)> = Vec::new();
        for ((structures, props), &distance) in self.placed.iter().zip(distances) {
            if structure_held_at(distance, retain) {
                wanted.extend(
                    structures
                        .iter()
                        .filter(|&&s| self.structures[s].held.is_none())
                        .map(|&s| (distance, false, s)),
                );
            }
            if holds_props {
                wanted.extend(
                    props
                        .iter()
                        .filter(|&&p| self.props[p].held.is_none())
                        .map(|&p| (distance, true, p)),
                );
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, is_prop, index) in wanted {
            if *budget == 0 {
                break;
            }
            let file = if is_prop {
                &mut self.props[index]
            } else {
                &mut self.structures[index]
            };
            if file.held.is_none() {
                file.held = Some(server.load(file.path.clone()));
                *budget -= 1;
            }
        }
    }
}

/// Child entity representing one currently streamed chunk of an [`AshlarWorld`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Transform, Visibility)]
pub struct AshlarWorldChunk {
    /// Chunk grid coordinates `[cx, cz]`.
    pub coords: [i32; 2],
}

/// How many chunks [`WorldStreamingPlugin`] starts per frame, across every
/// [`AshlarWorld`].
///
/// A chunk is its terrain and every structure and prop root standing on it, and
/// starting all the chunks that came into range on one frame is a hitch; the
/// budget spreads them over the frames after, nearest first, so the ground under
/// the origin comes in before the horizon. Unloading is not budgeted.
#[derive(Resource, Clone, Copy, Debug)]
pub struct WorldStreamingBudget {
    /// Chunks spawned per frame at most. Below one it is taken as one, so a world
    /// never stalls.
    pub chunks_per_frame: usize,
    /// Held structure and prop files ([`WorldAssetRetention`]) started loading
    /// per frame at most, across every world. Zero holds no new file. A chunk
    /// that streams in still loads what it places, held or not.
    pub held_loads_per_frame: usize,
}

impl Default for WorldStreamingBudget {
    fn default() -> Self {
        Self {
            chunks_per_frame: 1,
            held_loads_per_frame: 4,
        }
    }
}

/// Plugin registering [`WorldManifestAsset`], [`WorldManifestLoader`], and distance-hysteresis
/// chunk streaming. Added automatically by [`crate::baked::AshlarPlugin`].
#[derive(Clone, Copy, Debug, Default)]
pub struct WorldStreamingPlugin;

impl Plugin for WorldStreamingPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<Assets<WorldManifestAsset>>()
        {
            return;
        }
        app.init_asset::<WorldManifestAsset>()
            .init_resource::<WorldStreamingBudget>()
            .register_asset_loader(WorldManifestLoader)
            .add_systems(
                Update,
                (reload_modified_worlds, stream_world_chunks).chain(),
            )
            // After the spawn, so a terrain root spawned this frame shows its
            // chunk this frame. Without `AshlarPlugin` the ordering names a
            // system that is not there, which Bevy allows.
            .add_systems(
                Update,
                reveal_chunks
                    .after(crate::baked::spawn_buildings)
                    .after(stream_world_chunks),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn reload_modified_worlds(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<WorldManifestAsset>>,
    mut worlds: Query<(
        &AshlarWorld,
        &mut AshlarLoadedChunks,
        &mut AshlarWorldAssets,
    )>,
) {
    for event in events.read() {
        let (AssetEvent::Modified { id } | AssetEvent::Removed { id }) = event else {
            continue;
        };
        for (world, mut loaded, mut assets) in &mut worlds {
            if world.manifest.id() == *id {
                let AshlarLoadedChunks { active, far } = &mut *loaded;
                for (_, chunk_entity) in active.drain().chain(far.drain()) {
                    commands.entity(chunk_entity).despawn();
                }
                assets.manifest = None;
            }
        }
    }
}

/// Unloads every chunk past its world's unload distance, updates the files each
/// world holds ([`WorldAssetRetention`]), then spawns the nearest chunks within
/// load distance that are not yet in, up to the [`WorldStreamingBudget`] for
/// the frame.
///
/// With a [`WorldFarRing`], a chunk past the load distance and within the ring
/// is spawned far instead, nearest first within the ring's own budget, and a
/// chunk wanted near or far keeps the self it no longer wants until the one it
/// wants has [`AshlarChunkReady`].
///
/// Distance is to the nearest point of the chunk's square, not to its centre: a
/// chunk wider than the load distance is in range for as long as the origin
/// stands on it.
#[expect(
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "disjoint ECS queries keep borrows conflict-free; one pass decides every chunk's near and far self"
)]
fn stream_world_chunks(
    mut commands: Commands,
    server: Res<AssetServer>,
    manifests: Res<Assets<WorldManifestAsset>>,
    budget: Res<WorldStreamingBudget>,
    ready: Query<(), With<AshlarChunkReady>>,
    origins: Query<(&Transform, Option<&GlobalTransform>), With<WorldStreamOrigin>>,
    cameras: Query<
        (&Transform, Option<&GlobalTransform>),
        (With<Camera3d>, Without<WorldStreamOrigin>),
    >,
    mut worlds: Query<(
        Entity,
        &AshlarWorld,
        &Transform,
        Option<&GlobalTransform>,
        &mut AshlarLoadedChunks,
        &mut AshlarWorldAssets,
    )>,
) {
    let origin_pos = origins
        .iter()
        .next()
        .or_else(|| cameras.iter().next())
        .map_or(Vec3::ZERO, |(t, gt)| effective_translation(t, gt));
    let origin_xz = Vec2::new(origin_pos.x, origin_pos.z);

    // (distance, world, chunk index in its manifest) for every chunk waiting to load.
    let mut waiting: Vec<(f32, Entity, usize)> = Vec::new();
    // The same for far chunks, with the world's far budget and `load − overhang`.
    let mut waiting_far: Vec<(f32, Entity, usize, usize, f32)> = Vec::new();
    let mut held_loads = budget.held_loads_per_frame;
    let mut distances = Vec::new();
    for (world_entity, world, world_tf, world_gtf, mut loaded, mut assets) in &mut worlds {
        let id = world.manifest.id();
        let Some(WorldManifestAsset(manifest)) = manifests.get(id) else {
            continue;
        };
        if assets.manifest != Some(id) {
            let previous = std::mem::take(&mut assets.catalog);
            assets.catalog = Catalog::of(manifest, previous);
            assets.manifest = Some(id);
        }
        let (load_dist, unload_dist) = manifest
            .effective_distances(world.load_distance_override, world.unload_distance_override);
        let root_matrix =
            world_gtf.map_or_else(|| world_tf.to_matrix(), GlobalTransform::to_matrix);

        distances.clear();
        for (index, chunk) in manifest.chunks.iter().enumerate() {
            let dist = distance_to_chunk(origin_xz, root_matrix, chunk, manifest.chunk_size);
            distances.push(dist);
            let near = loaded.active.get(&chunk.coords).copied();
            let far = loaded.far.get(&chunk.coords).copied();
            let near_wanted = dist <= load_dist || (near.is_some() && dist <= unload_dist);
            // A chunk already in, near or far, stays far out to the ring's
            // unload distance; one not in comes in within the ring itself.
            let far_ring = world.far.filter(|ring| {
                let reach = if near.is_some() || far.is_some() {
                    ring.distance * FAR_UNLOAD_FACTOR
                } else {
                    ring.distance
                };
                !near_wanted && dist <= reach
            });
            if near_wanted {
                match (near, far) {
                    (None, _) => waiting.push((dist, world_entity, index)),
                    (Some(near), Some(far)) if ready.contains(near) => {
                        commands.entity(far).despawn();
                        loaded.far.remove(&chunk.coords);
                    }
                    (Some(_), _) => {}
                }
            } else if let Some(ring) = far_ring {
                match (far, near) {
                    (None, _) => waiting_far.push((
                        dist,
                        world_entity,
                        index,
                        ring.chunks_per_frame.max(1),
                        load_dist - ring.overhang,
                    )),
                    (Some(far), Some(near)) if ready.contains(far) => {
                        commands.entity(near).despawn();
                        loaded.active.remove(&chunk.coords);
                    }
                    (Some(_), _) => {}
                }
            } else {
                for entity in near.into_iter().chain(far) {
                    commands.entity(entity).despawn();
                }
                loaded.active.remove(&chunk.coords);
                loaded.far.remove(&chunk.coords);
            }
        }
        assets.catalog.retain(
            world.retention,
            &distances,
            unload_dist,
            &server,
            &mut held_loads,
        );
    }

    waiting.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for &(_, world_entity, index) in waiting.iter().take(budget.chunks_per_frame.max(1)) {
        let Ok((_, world, _, _, mut loaded, _)) = worlds.get_mut(world_entity) else {
            continue;
        };
        let Some(chunk) = manifests
            .get(&world.manifest)
            .and_then(|WorldManifestAsset(manifest)| manifest.chunks.get(index))
        else {
            continue;
        };
        let chunk_entity = spawn_chunk_hierarchy(
            &mut commands,
            &server,
            world_entity,
            &world.materials,
            chunk,
            None,
        );
        loaded.active.insert(chunk.coords, chunk_entity);
    }

    // Far chunks have their own budget, spent nearest first across every world;
    // a world's own `chunks_per_frame` caps how many of the frame's it takes.
    waiting_far.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut started = 0;
    for &(_, world_entity, index, world_budget, beyond) in &waiting_far {
        if started >= world_budget {
            continue;
        }
        let Ok((_, world, _, _, mut loaded, _)) = worlds.get_mut(world_entity) else {
            continue;
        };
        let Some(chunk) = manifests
            .get(&world.manifest)
            .and_then(|WorldManifestAsset(manifest)| manifest.chunks.get(index))
        else {
            continue;
        };
        let chunk_entity = spawn_chunk_hierarchy(
            &mut commands,
            &server,
            world_entity,
            &world.materials,
            chunk,
            Some(beyond),
        );
        loaded.far.insert(chunk.coords, chunk_entity);
        started += 1;
    }
}

/// Shows each streamed chunk on the frame its terrain root has spawned or
/// failed: see [`AshlarChunkReady`].
fn reveal_chunks(
    mut commands: Commands,
    terrains: Query<
        (&ChildOf, Option<&AshlarFailed>),
        (
            With<AshlarChunkTerrain>,
            Or<(With<AshlarSpawned>, With<AshlarFailed>)>,
        ),
    >,
    chunks: Query<&AshlarWorldChunk, Without<AshlarChunkReady>>,
) {
    for (child_of, failed) in &terrains {
        let chunk = child_of.parent();
        let Ok(AshlarWorldChunk { coords }) = chunks.get(chunk) else {
            continue;
        };
        if let Some(AshlarFailed(reason)) = failed {
            tracing::warn!("chunk {coords:?} is shown without its terrain, which failed: {reason}");
        }
        commands
            .entity(chunk)
            .insert((AshlarChunkReady, Visibility::Inherited));
    }
}

/// Horizontal distance from `origin_xz` to the nearest point of `chunk`'s square,
/// `0.0` inside it. The square's corners go through the world root's transform,
/// so a moved, turned or scaled world measures the chunk where it is drawn.
#[expect(
    clippy::cast_possible_truncation,
    reason = "f64 manifest coordinates narrow to Bevy's f32 transforms"
)]
fn distance_to_chunk(
    origin_xz: Vec2,
    root_matrix: Mat4,
    chunk: &ashlar::world::ChunkManifest,
    chunk_size: f64,
) -> f32 {
    let half = chunk_size * 0.5;
    let [cx, cz] = chunk.center_xz;
    // Counter-clockwise seen from above, in the root's frame.
    let corners = [
        [cx - half, cz - half],
        [cx - half, cz + half],
        [cx + half, cz + half],
        [cx + half, cz - half],
    ]
    .map(|[x, z]| {
        let p = root_matrix.transform_point3(Vec3::new(x as f32, 0.0, z as f32));
        Vec2::new(p.x, p.z)
    });

    let (mut any_left, mut any_right) = (false, false);
    let mut nearest = f32::INFINITY;
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let ab = b - a;
        let side = ab.perp_dot(origin_xz - a);
        any_left |= side > 0.0;
        any_right |= side < 0.0;
        let len_sq = ab.length_squared();
        let t = if len_sq > 0.0 {
            ((origin_xz - a).dot(ab) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        nearest = nearest.min(origin_xz.distance(a + ab * t));
    }
    // Inside a convex outline the origin is on one side of every edge.
    if any_left && any_right { nearest } else { 0.0 }
}

fn effective_translation(tf: &Transform, gtf: Option<&GlobalTransform>) -> Vec3 {
    match gtf {
        Some(g) if g.translation() != Vec3::ZERO || tf.translation == Vec3::ZERO => g.translation(),
        _ => tf.translation,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "world placements narrow cleanly from f64 to Bevy f32"
)]
fn placement_transform(p: &PlacedWorldAsset) -> Transform {
    Transform {
        translation: Vec3::new(
            p.translation[0] as f32,
            p.translation[1] as f32,
            p.translation[2] as f32,
        ),
        rotation: Quat::from_xyzw(
            p.rotation[0] as f32,
            p.rotation[1] as f32,
            p.rotation[2] as f32,
            p.rotation[3] as f32,
        )
        .normalize(),
        scale: Vec3::splat(p.scale as f32),
    }
}

/// Spawn one chunk hidden, its terrain root marked [`AshlarChunkTerrain`], and
/// for a far chunk ([`AshlarFarChunk`]) every root spawning only what is drawn
/// past `beyond` metres.
#[expect(
    clippy::cast_possible_truncation,
    reason = "chunk translation narrows from f64 to Bevy f32"
)]
fn spawn_chunk_hierarchy(
    commands: &mut Commands,
    server: &AssetServer,
    world_entity: Entity,
    materials: &Handle<MaterialLibraryAsset>,
    chunk: &ashlar::world::ChunkManifest,
    beyond: Option<f32>,
) -> Entity {
    let chunk_entity = commands
        .spawn((
            AshlarWorldChunk {
                coords: chunk.coords,
            },
            Transform::IDENTITY,
            Visibility::Hidden,
            ChildOf(world_entity),
        ))
        .id();
    if beyond.is_some() {
        commands.entity(chunk_entity).insert(AshlarFarChunk);
    }
    let mut root =
        |asset: &str, transform: Transform, look: Option<&PlacedWorldAsset>, parent: Entity| {
            let mut root = commands.spawn((
                AshlarBuilding {
                    building: server.load(asset.to_owned()),
                    materials: materials.clone(),
                },
                transform,
                Visibility::default(),
                ChildOf(parent),
            ));
            if let Some(beyond) = beyond {
                root.insert(AshlarSpawnBeyond(beyond));
            }
            // What the cook says is kept wet is drawn wet, a rock in spray,
            // and each in the tint and wear it was given.
            if let Some(placed) = look
                && (placed.wet > 0.0
                    || placed.wear != 0.0
                    || placed
                        .tint
                        .iter()
                        .any(|channel| (channel - 1.0).abs() > 1e-3))
            {
                root.insert(crate::anti_tiling::AshlarInstanceOverrides {
                    wetness: placed.wet as f32,
                    tint: placed.tint.map(|channel| channel as f32),
                    wear: placed.wear as f32,
                    ..Default::default()
                });
            }
            root.id()
        };

    let terrain = root(
        &chunk.terrain_asset,
        Transform::from_xyz(
            chunk.terrain_translation[0] as f32,
            chunk.terrain_translation[1] as f32,
            chunk.terrain_translation[2] as f32,
        ),
        None,
        chunk_entity,
    );
    let mut structures = std::collections::HashMap::new();
    for placed in &chunk.structures {
        let transform = placement_transform(placed);
        let entity = root(&placed.asset, transform, Some(placed), chunk_entity);
        structures.insert(placed.id.as_str(), (entity, transform));
    }
    let mut roomed = Vec::new();
    for placed in &chunk.props {
        let transform = placement_transform(placed);
        // A prop in a structure's room hangs under that structure, in its
        // frame, and is culled with the room.
        let Some((holder, inside, frame)) = placed.room_of().and_then(|(structure, inside)| {
            let (entity, frame) = structures.get(structure)?;
            Some((*entity, inside, *frame))
        }) else {
            root(&placed.asset, transform, Some(placed), chunk_entity);
            continue;
        };
        let local = Transform::from_matrix(frame.to_matrix().inverse() * transform.to_matrix());
        let entity = root(&placed.asset, local, Some(placed), holder);
        roomed.push((entity, inside.to_owned()));
    }
    for (entity, inside) in roomed {
        commands
            .entity(entity)
            .insert(crate::portals::AshlarRoomOf(inside));
    }
    commands.entity(terrain).insert(AshlarChunkTerrain);

    chunk_entity
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::world::{ChunkManifest, WORLD_MANIFEST_VERSION};

    fn manifest(chunk_size: f64, coords: &[[i32; 2]], load: f32, unload: f32) -> WorldManifest {
        let chunks = coords
            .iter()
            .map(|&[cx, cz]| {
                let center_xz = [f64::from(cx) * chunk_size, f64::from(cz) * chunk_size];
                ChunkManifest {
                    coords: [cx, cz],
                    center_xz,
                    terrain_asset: format!("terrain_{cx}_{cz}.ashlar"),
                    terrain_translation: [center_xz[0], 0.0, center_xz[1]],
                    structures: Vec::new(),
                    props: Vec::new(),
                    scatter_asset: None,
                    water_asset: None,
                }
            })
            .collect();
        WorldManifest {
            version: WORLD_MANIFEST_VERSION,
            id: "test:world".into(),
            chunk_size,
            stream_load_distance: load,
            stream_unload_distance: unload,
            chunks,
            scatter_species: std::collections::BTreeMap::new(),
        }
    }

    /// A headless app streaming `manifest` around a [`WorldStreamOrigin`] at
    /// `origin`; the chunks' files do not exist, which streaming never reads.
    fn app(manifest: WorldManifest, origin: Vec3) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<BakedBuildingAsset>()
            .init_asset::<MaterialLibraryAsset>()
            .add_plugins(WorldStreamingPlugin);
        let handle = app
            .world_mut()
            .resource_mut::<Assets<WorldManifestAsset>>()
            .add(WorldManifestAsset(manifest));
        app.world_mut()
            .spawn((WorldStreamOrigin, Transform::from_translation(origin)));
        let world = app
            .world_mut()
            .spawn(AshlarWorld::new(handle, Handle::default()))
            .id();
        (app, world)
    }

    fn active(app: &App, world: Entity) -> Vec<[i32; 2]> {
        let mut coords: Vec<[i32; 2]> = app
            .world()
            .get::<AshlarLoadedChunks>(world)
            .map(|loaded| loaded.active.keys().copied().collect())
            .unwrap_or_default();
        coords.sort_unstable();
        coords
    }

    fn placed(id: &str, asset: &str) -> PlacedWorldAsset {
        PlacedWorldAsset {
            id: id.into(),
            asset: asset.into(),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            wet: 0.0,
            tint: [1.0; 3],
            wear: 0.0,
            room: None,
        }
    }

    fn held_paths(app: &App, world: Entity) -> Vec<String> {
        let mut paths: Vec<String> = app
            .world()
            .get::<AshlarWorldAssets>(world)
            .expect("the world requires its assets")
            .held()
            .filter_map(|handle| handle.path().map(ToString::to_string))
            .collect();
        paths.sort();
        paths
    }

    fn walk_to(app: &mut App, x: f32) {
        app.world_mut()
            .query_filtered::<&mut Transform, With<WorldStreamOrigin>>()
            .single_mut(app.world_mut())
            .expect("one origin")
            .translation
            .x = x;
        app.update();
    }

    /// 60 m chunks, 20 m load and 25 m unload, so structures are held within
    /// 37.5 m and let go past 50 m. `[0, 0]` places a keep and two oaks, `[1, 0]`
    /// an oak and a pine, `[3, 0]` (150 m off) a tower.
    fn placing_world() -> WorldManifest {
        let mut world = manifest(60.0, &[[0, 0], [1, 0], [3, 0]], 20.0, 25.0);
        world.chunks[0].props = vec![
            placed("oak-a", "props/oak.ashlar"),
            placed("oak-b", "props/oak.ashlar"),
        ];
        world.chunks[0].structures = vec![placed("keep", "structures/keep.ashlar")];
        world.chunks[1].props = vec![
            placed("oak-c", "props/oak.ashlar"),
            placed("pine", "props/pine.ashlar"),
        ];
        world.chunks[2].structures = vec![placed("tower", "structures/tower.ashlar")];
        world
    }

    #[test]
    fn a_world_holds_its_props_for_life_and_a_structure_while_it_is_near() {
        let (mut app, root) = app(placing_world(), Vec3::ZERO);
        app.update();
        app.update();
        assert_eq!(active(&app, root), vec![[0, 0]]);
        assert_eq!(
            held_paths(&app, root),
            [
                "props/oak.ashlar",
                "props/pine.ashlar",
                "structures/keep.ashlar"
            ],
            "the pine is held before its chunk streams in, the far tower is not, \
             and terrain never is"
        );

        // At x = 120 the keep's chunk is 90 m off and the tower's 30 m.
        walk_to(&mut app, 120.0);
        assert_eq!(
            held_paths(&app, root),
            [
                "props/oak.ashlar",
                "props/pine.ashlar",
                "structures/tower.ashlar"
            ]
        );

        // The tower's chunk 40 m off: past holding (37.5 m), short of letting go (50 m).
        walk_to(&mut app, 110.0);
        assert!(held_paths(&app, root).contains(&"structures/tower.ashlar".to_owned()));

        // Walking off the world unloads every chunk and every structure; the props stay.
        walk_to(&mut app, 500.0);
        assert_eq!(active(&app, root).len(), 0);
        assert_eq!(
            held_paths(&app, root),
            ["props/oak.ashlar", "props/pine.ashlar"]
        );
    }

    #[test]
    fn retention_says_what_a_world_holds() {
        let held = |retention: WorldAssetRetention| {
            let (mut app, root) = app(placing_world(), Vec3::ZERO);
            app.world_mut()
                .get_mut::<AshlarWorld>(root)
                .expect("the world")
                .retention = retention;
            app.update();
            app.update();
            assert_eq!(active(&app, root), vec![[0, 0]], "{retention:?} streams");
            let paths = held_paths(&app, root);
            let assets = app.world().get::<AshlarWorldAssets>(root).expect("assets");
            assert_eq!(assets.len(), paths.len());
            assert_eq!(assets.is_empty(), paths.is_empty());
            paths
        };
        assert_eq!(held(WorldAssetRetention::Nothing).len(), 0);
        assert_eq!(
            held(WorldAssetRetention::Everything),
            [
                "props/oak.ashlar",
                "props/pine.ashlar",
                "structures/keep.ashlar",
                "structures/tower.ashlar"
            ]
        );
        assert_eq!(
            AshlarWorld::new(Handle::default(), Handle::default()).retention,
            WorldAssetRetention::Props
        );
    }

    #[test]
    fn held_files_start_loading_within_the_frame_budget_nearest_first() {
        let (mut app, root) = app(placing_world(), Vec3::ZERO);
        app.world_mut()
            .get_mut::<AshlarWorld>(root)
            .expect("the world")
            .retention = WorldAssetRetention::Everything;
        app.world_mut()
            .resource_mut::<WorldStreamingBudget>()
            .held_loads_per_frame = 1;
        let mut order = Vec::new();
        for _ in 0..5 {
            let before = held_paths(&app, root);
            app.update();
            let after = held_paths(&app, root);
            assert!(after.len() <= before.len() + 1, "{before:?} -> {after:?}");
            order.extend(after.into_iter().filter(|path| !before.contains(path)));
        }
        assert_eq!(order.len(), 4);
        assert_eq!(
            order.last().map(String::as_str),
            Some("structures/tower.ashlar"),
            "the far chunk's file comes last: {order:?}"
        );
    }

    #[test]
    fn a_reloaded_manifest_is_held_again_and_keeps_what_it_still_places() {
        let (mut app, root) = app(placing_world(), Vec3::ZERO);
        app.update();
        app.update();
        let pine = |app: &App| {
            app.world()
                .get::<AshlarWorldAssets>(root)
                .expect("assets")
                .held()
                .find(|handle| {
                    handle
                        .path()
                        .is_some_and(|path| path.to_string().contains("pine"))
                })
                .map(Handle::id)
        };
        let pine_before = pine(&app).expect("the pine is held");

        let mut changed = placing_world();
        changed.chunks[1].props = vec![placed("birch", "props/birch.ashlar")];
        changed.chunks[0]
            .props
            .push(placed("pine-b", "props/pine.ashlar"));
        let id = app
            .world()
            .get::<AshlarWorld>(root)
            .expect("the world")
            .manifest
            .id();
        app.world_mut()
            .resource_mut::<Assets<WorldManifestAsset>>()
            .insert(id, WorldManifestAsset(changed))
            .expect("the manifest's slot");
        app.update();
        app.update();
        assert_eq!(
            held_paths(&app, root),
            [
                "props/birch.ashlar",
                "props/oak.ashlar",
                "props/pine.ashlar",
                "structures/keep.ashlar"
            ]
        );
        assert_eq!(
            pine(&app),
            Some(pine_before),
            "a file the new manifest still places is not loaded again"
        );
        assert_eq!(
            active(&app, root),
            vec![[0, 0]],
            "and the chunks stream again"
        );
    }

    #[test]
    fn a_chunk_larger_than_the_load_distance_streams_in_under_the_origin() {
        // 256 m chunks, 40 m load: (60, 100) is well inside [0, 0] but 117 m
        // from its centre, and 68 m from the square of [1, 0].
        let (mut app, world) = app(
            manifest(256.0, &[[0, 0], [1, 0]], 40.0, 55.0),
            Vec3::new(60.0, 2.0, 100.0),
        );
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(active(&app, world), vec![[0, 0]]);
    }

    #[test]
    fn a_chunk_unloads_only_past_the_unload_distance_from_its_square() {
        // 60 m chunks: squares span -30..30 and 30..90 on each axis.
        let (mut app, world) = app(
            manifest(60.0, &[[0, 0], [1, 0], [0, 1], [1, 1]], 20.0, 25.0),
            Vec3::ZERO,
        );
        let mut walk_to = |x: f32| {
            let mut origin = app
                .world_mut()
                .query_filtered::<&mut Transform, With<WorldStreamOrigin>>();
            origin
                .single_mut(app.world_mut())
                .expect("one origin")
                .translation
                .x = x;
            app.update();
            app.update();
            active(&app, world)
        };
        assert_eq!(walk_to(0.0), vec![[0, 0]], "the others are 30 m away");
        assert_eq!(walk_to(30.0), vec![[0, 0], [1, 0]], "on their shared edge");
        assert_eq!(walk_to(48.0), vec![[0, 0], [1, 0]], "18 m: inside unload");
        assert_eq!(walk_to(65.0), vec![[1, 0]], "35 m: past unload");
    }

    #[test]
    fn chunk_distance_is_to_the_square_where_the_world_root_draws_it() {
        let mut world = manifest(10.0, &[[0, 0]], 1.0, 2.0);
        let chunk = world.chunks.remove(0);
        let identity = Mat4::IDENTITY;
        assert!(distance_to_chunk(Vec2::new(3.0, -4.0), identity, &chunk, 10.0).abs() < 1e-6);
        assert!(
            (distance_to_chunk(Vec2::new(8.0, 0.0), identity, &chunk, 10.0) - 3.0).abs() < 1e-5
        );

        // Turned 45 degrees about +Y and moved 100 m along +X: a corner now points along +X.
        let root = Mat4::from_rotation_translation(
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_4),
            Vec3::new(100.0, 0.0, 0.0),
        );
        let corner = 5.0 * std::f32::consts::SQRT_2;
        let inside = Vec2::new(100.0 + corner - 0.1, 0.0);
        let outside = Vec2::new(100.0 + corner + 2.0, 0.0);
        assert!(distance_to_chunk(inside, root, &chunk, 10.0).abs() < 1e-6);
        assert!((distance_to_chunk(outside, root, &chunk, 10.0) - 2.0).abs() < 1e-4);
    }

    #[test]
    #[expect(clippy::cast_precision_loss, reason = "chunk indices of -1..=1")]
    fn chunks_stream_in_within_the_frame_budget_nearest_first() {
        let coords: Vec<[i32; 2]> = (-1..=1)
            .flat_map(|cz| (-1..=1).map(move |cx| [cx, cz]))
            .collect();
        // Inside chunk [1, 0], whose square spans x 5..15.
        let origin = Vec3::new(10.0, 0.0, 1.0);
        let (mut app, world) = app(manifest(10.0, &coords, 100.0, 120.0), origin);
        assert_eq!(
            app.world()
                .resource::<WorldStreamingBudget>()
                .chunks_per_frame,
            1
        );

        let square_distance = |[cx, cz]: [i32; 2]| {
            let (x, z) = (cx as f32 * 10.0, cz as f32 * 10.0);
            let dx = ((origin.x - x).abs() - 5.0).max(0.0);
            let dz = ((origin.z - z).abs() - 5.0).max(0.0);
            dx.hypot(dz)
        };
        let mut order = Vec::new();
        for frame in 1..=4 {
            let before = active(&app, world);
            app.update();
            let after = active(&app, world);
            assert_eq!(after.len(), frame, "frame {frame} spawned {after:?}");
            order.extend(after.into_iter().filter(|c| !before.contains(c)));
        }
        assert_eq!(order[0], [1, 0]);
        for pair in order.windows(2) {
            assert!(
                square_distance(pair[0]) <= square_distance(pair[1]),
                "streamed {:?} before the nearer {:?}",
                pair[0],
                pair[1]
            );
        }

        app.world_mut()
            .resource_mut::<WorldStreamingBudget>()
            .chunks_per_frame = 3;
        app.update();
        assert_eq!(active(&app, world).len(), 7);
        app.update();
        assert_eq!(active(&app, world).len(), 9);
    }

    // ------------------------------------------------------------ far ring

    /// A strip of five 60 m chunks, `[0, 0]` to `[4, 0]`, loading at 20 m and
    /// unloading at 25 m; from x = 0 their squares are 0, 30, 90, 150 and
    /// 210 m off.
    fn strip() -> WorldManifest {
        manifest(60.0, &[[0, 0], [1, 0], [2, 0], [3, 0], [4, 0]], 20.0, 25.0)
    }

    /// [`app`] with `ring` on the world.
    fn ringed(manifest: WorldManifest, origin: Vec3, ring: Option<WorldFarRing>) -> (App, Entity) {
        let (mut app, world) = app(manifest, origin);
        app.world_mut()
            .get_mut::<AshlarWorld>(world)
            .expect("the world")
            .far = ring;
        (app, world)
    }

    fn far(app: &App, world: Entity) -> Vec<[i32; 2]> {
        let mut coords: Vec<[i32; 2]> = app
            .world()
            .get::<AshlarLoadedChunks>(world)
            .map(|loaded| loaded.far.keys().copied().collect())
            .unwrap_or_default();
        coords.sort_unstable();
        coords
    }

    /// The near or the far self of chunk `coords`, if it is in.
    fn chunk(app: &App, world: Entity, coords: [i32; 2], far: bool) -> Option<Entity> {
        let loaded = app.world().get::<AshlarLoadedChunks>(world)?;
        let map = if far { &loaded.far } else { &loaded.active };
        map.get(&coords).copied()
    }

    /// The roots under a chunk entity, terrain first.
    fn roots(app: &App, chunk: Entity) -> Vec<Entity> {
        app.world()
            .get::<Children>(chunk)
            .map(|children| children.iter().collect())
            .unwrap_or_default()
    }

    fn terrain(app: &App, chunk: Entity) -> Entity {
        roots(app, chunk)
            .into_iter()
            .find(|&root| app.world().entity(root).contains::<AshlarChunkTerrain>())
            .expect("every chunk has a terrain root")
    }

    /// What the plugin's spawn would do for every terrain root not yet spawned,
    /// as this app has no `AshlarPlugin`.
    fn spawn_every_terrain(app: &mut App) {
        let terrains: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, (With<AshlarChunkTerrain>, Without<AshlarSpawned>)>()
            .iter(app.world())
            .collect();
        for terrain in terrains {
            app.world_mut().entity_mut(terrain).insert(AshlarSpawned);
        }
    }

    /// Update `frames` times, every terrain spawning as soon as it is asked for.
    fn settle(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
            spawn_every_terrain(app);
        }
    }

    fn move_origin(app: &mut App, x: f32) {
        app.world_mut()
            .query_filtered::<&mut Transform, With<WorldStreamOrigin>>()
            .single_mut(app.world_mut())
            .expect("one origin")
            .translation
            .x = x;
    }

    fn visibility(app: &App, entity: Entity) -> Visibility {
        *app.world()
            .get::<Visibility>(entity)
            .expect("a chunk has a visibility")
    }

    #[test]
    fn a_far_ring_holds_the_chunks_past_the_load_distance_and_within_its_own() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(WorldFarRing::new(200.0)));
        settle(&mut app, 6);
        assert_eq!(active(&app, world), vec![[0, 0]]);
        assert_eq!(
            far(&app, world),
            vec![[1, 0], [2, 0], [3, 0]],
            "30, 90 and 150 m are within the ring, 210 m is not"
        );
        for coords in far(&app, world) {
            let entity = chunk(&app, world, coords, true).expect("in the far map");
            assert!(app.world().entity(entity).contains::<AshlarFarChunk>());
        }
        let near = chunk(&app, world, [0, 0], false).expect("the near chunk");
        assert!(!app.world().entity(near).contains::<AshlarFarChunk>());
    }

    #[test]
    fn far_chunks_stream_within_their_own_budget_nearest_first() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(WorldFarRing::new(200.0)));
        app.update();
        assert_eq!(
            active(&app, world),
            vec![[0, 0]],
            "the near budget is its own"
        );
        assert_eq!(
            far(&app, world),
            vec![[1, 0]],
            "and the far one starts beside it"
        );
        app.update();
        assert_eq!(far(&app, world), vec![[1, 0], [2, 0]]);
        app.update();
        assert_eq!(far(&app, world), vec![[1, 0], [2, 0], [3, 0]]);
        app.update();
        assert_eq!(far(&app, world).len(), 3, "and no more");

        let mut ring = WorldFarRing::new(200.0);
        ring.chunks_per_frame = 2;
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(ring));
        app.update();
        assert_eq!(far(&app, world), vec![[1, 0], [2, 0]]);
    }

    #[test]
    fn a_chunk_coming_near_keeps_its_far_self_until_its_near_self_is_ready() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(WorldFarRing::new(200.0)));
        settle(&mut app, 6);
        let far_self = chunk(&app, world, [1, 0], true).expect("[1, 0] is far");
        assert_eq!(visibility(&app, far_self), Visibility::Inherited);

        // At x = 40 the square of [1, 0] is 10 m off: within the load distance.
        move_origin(&mut app, 40.0);
        app.update();
        let near_self = chunk(&app, world, [1, 0], false).expect("its near self spawns");
        for frame in 0..5 {
            assert!(
                app.world().get_entity(far_self).is_ok(),
                "frame {frame}: the far self is gone before the near self is ready"
            );
            assert_eq!(visibility(&app, far_self), Visibility::Inherited);
            assert_eq!(visibility(&app, near_self), Visibility::Hidden);
            app.update();
        }
        assert_eq!(far(&app, world), vec![[1, 0], [2, 0], [3, 0], [4, 0]]);

        let ground = terrain(&app, near_self);
        app.world_mut().entity_mut(ground).insert(AshlarSpawned);
        app.update();
        assert!(app.world().entity(near_self).contains::<AshlarChunkReady>());
        assert_eq!(visibility(&app, near_self), Visibility::Inherited);
        assert!(
            app.world().get_entity(far_self).is_ok(),
            "on the frame the near self is shown, the far self still is"
        );
        app.update();
        assert!(
            app.world().get_entity(far_self).is_err(),
            "and it is gone the frame after"
        );
        assert!(!far(&app, world).contains(&[1, 0]));
        assert_eq!(chunk(&app, world, [1, 0], false), Some(near_self));
    }

    #[test]
    fn a_chunk_going_far_keeps_its_near_self_until_its_far_self_is_ready() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(WorldFarRing::new(200.0)));
        settle(&mut app, 6);
        let near_self = chunk(&app, world, [0, 0], false).expect("[0, 0] is near");

        // At x = 60 the square of [0, 0] is 30 m off: past the unload distance.
        move_origin(&mut app, 60.0);
        app.update();
        let far_self = chunk(&app, world, [0, 0], true).expect("its far self spawns");
        assert!(app.world().entity(far_self).contains::<AshlarFarChunk>());
        for frame in 0..5 {
            assert!(
                app.world().get_entity(near_self).is_ok(),
                "frame {frame}: the near self is gone before the far self is ready"
            );
            assert_eq!(visibility(&app, near_self), Visibility::Inherited);
            assert_eq!(visibility(&app, far_self), Visibility::Hidden);
            app.update();
        }

        let ground = terrain(&app, far_self);
        app.world_mut().entity_mut(ground).insert(AshlarSpawned);
        app.update();
        assert_eq!(visibility(&app, far_self), Visibility::Inherited);
        assert!(app.world().get_entity(near_self).is_ok());
        app.update();
        assert!(app.world().get_entity(near_self).is_err());
        assert!(!active(&app, world).contains(&[0, 0]));
        assert_eq!(chunk(&app, world, [0, 0], true), Some(far_self));
    }

    #[test]
    fn a_far_chunk_unloads_past_its_ring() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, Some(WorldFarRing::new(200.0)));
        settle(&mut app, 6);
        assert!(far(&app, world).contains(&[3, 0]));

        // The square of [3, 0] spans x 150..210.
        move_origin(&mut app, -60.0);
        settle(&mut app, 3);
        assert!(
            far(&app, world).contains(&[3, 0]),
            "210 m: past the ring but inside its unload distance (224 m)"
        );
        move_origin(&mut app, -75.0);
        app.update();
        assert!(!far(&app, world).contains(&[3, 0]), "225 m: gone");
    }

    #[test]
    fn without_a_far_ring_nothing_is_kept_past_the_unload_distance() {
        let (mut app, world) = ringed(strip(), Vec3::ZERO, None);
        settle(&mut app, 6);
        assert_eq!(active(&app, world), vec![[0, 0]]);
        assert_eq!(far(&app, world), Vec::<[i32; 2]>::new());

        move_origin(&mut app, 40.0);
        settle(&mut app, 3);
        assert_eq!(active(&app, world), vec![[0, 0], [1, 0]]);
        assert_eq!(far(&app, world), Vec::<[i32; 2]>::new());

        let leaving = chunk(&app, world, [0, 0], false).expect("[0, 0] is near");
        move_origin(&mut app, 60.0);
        app.update();
        assert_eq!(
            active(&app, world),
            vec![[1, 0]],
            "despawned on the frame it went"
        );
        assert!(app.world().get_entity(leaving).is_err());
        assert_eq!(far(&app, world), Vec::<[i32; 2]>::new());
    }

    #[test]
    fn a_chunk_is_hidden_until_its_terrain_has_spawned_or_failed() {
        let mut world = manifest(60.0, &[[0, 0], [1, 0]], 100.0, 120.0);
        for chunk in &mut world.chunks {
            chunk.structures = vec![placed("keep", "structures/keep.ashlar")];
            chunk.props = vec![placed("oak", "props/oak.ashlar")];
        }
        let (mut app, root) = app(world, Vec3::ZERO);
        app.update();
        app.update();
        let first = chunk(&app, root, [0, 0], false).expect("[0, 0] is in");
        let second = chunk(&app, root, [1, 0], false).expect("[1, 0] is in");

        for chunk in [first, second] {
            let ground = terrain(&app, chunk);
            let others: Vec<Entity> = roots(&app, chunk)
                .into_iter()
                .filter(|&r| r != ground)
                .collect();
            assert_eq!(others.len(), 2, "a structure and a prop beside the terrain");
            for other in others {
                app.world_mut().entity_mut(other).insert(AshlarSpawned);
            }
        }
        for _ in 0..3 {
            app.update();
            for chunk in [first, second] {
                assert_eq!(visibility(&app, chunk), Visibility::Hidden);
                assert!(!app.world().entity(chunk).contains::<AshlarChunkReady>());
            }
        }

        let ground = terrain(&app, first);
        app.world_mut().entity_mut(ground).insert(AshlarSpawned);
        app.update();
        assert_eq!(visibility(&app, first), Visibility::Inherited);
        assert!(app.world().entity(first).contains::<AshlarChunkReady>());
        assert_eq!(visibility(&app, second), Visibility::Hidden);

        let ground = terrain(&app, second);
        app.world_mut()
            .entity_mut(ground)
            .insert(crate::baked::AshlarFailed("no such file".into()));
        app.update();
        assert_eq!(visibility(&app, second), Visibility::Inherited);
        assert!(app.world().entity(second).contains::<AshlarChunkReady>());
    }

    #[test]
    fn far_roots_spawn_only_what_is_drawn_beyond_the_load_distance() {
        let mut world = strip();
        for chunk in &mut world.chunks {
            chunk.structures = vec![placed("keep", "structures/keep.ashlar")];
            chunk.props = vec![
                placed("oak", "props/oak.ashlar"),
                placed("pine", "props/pine.ashlar"),
            ];
        }
        let mut ring = WorldFarRing::new(200.0);
        ring.overhang = 5.0;
        let (mut app, root) = ringed(world, Vec3::ZERO, Some(ring));
        settle(&mut app, 6);
        assert_eq!(far(&app, root).len(), 3);

        for coords in far(&app, root) {
            let entity = chunk(&app, root, coords, true).expect("in the far map");
            let roots = roots(&app, entity);
            assert_eq!(roots.len(), 4, "terrain, keep and two trees");
            for r in roots {
                assert_eq!(
                    app.world().get::<AshlarSpawnBeyond>(r),
                    Some(&AshlarSpawnBeyond(15.0)),
                    "load 20 less overhang 5"
                );
            }
        }
        let near = chunk(&app, root, [0, 0], false).expect("[0, 0] is near");
        for r in roots(&app, near) {
            assert!(app.world().get::<AshlarSpawnBeyond>(r).is_none());
        }
    }

    #[test]
    fn a_prop_in_a_structures_room_hangs_under_it_marked_with_the_room() {
        let mut world = strip();
        for chunk in &mut world.chunks {
            let mut keep = placed("keep", "structures/keep.ashlar");
            keep.translation = [4.0, 0.0, 0.0];
            chunk.structures = vec![keep];
            let mut fern = placed("fern", "props/fern.ashlar").in_room("keep", "hall");
            fern.translation = [5.0, 0.0, 1.0];
            chunk.props = vec![fern, placed("oak", "props/oak.ashlar")];
        }
        let (mut app, root) = ringed(world, Vec3::ZERO, None);
        settle(&mut app, 6);
        let near = chunk(&app, root, [0, 0], false).expect("[0, 0] is near");
        // The terrain, the keep and the oak hang under the chunk; the fern
        // under the keep, in its frame, and culled with its hall.
        assert_eq!(roots(&app, near).len(), 3);
        let roomed: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, With<crate::portals::AshlarRoomOf>>()
            .iter(app.world())
            .collect();
        assert_eq!(roomed.len(), 1);
        let fern = roomed[0];
        assert_eq!(
            app.world().get::<crate::portals::AshlarRoomOf>(fern),
            Some(&crate::portals::AshlarRoomOf("hall".into()))
        );
        let parent = app.world().get::<ChildOf>(fern).expect("a parent").parent();
        assert!(roots(&app, near).contains(&parent), "under the keep");
        let local = app.world().get::<Transform>(fern).expect("placed");
        assert!((local.translation - Vec3::new(1.0, 0.0, 1.0)).length() < 1e-5);
    }
}
