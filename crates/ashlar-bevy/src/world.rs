//! Distance-streamed multi-chunk world runtime for cooked `*.world.ron` manifests.
//!
//! `ashlar-content::Content::write_world` cooks per-chunk `.ashlar` terrain props,
//! deduplicated structure/organic `.ashlar` assets, and a `manifest.world.ron`
//! ([`ashlar::world::WorldManifest`]). At runtime, [`WorldStreamingPlugin`]
//! (registered automatically by [`crate::baked::AshlarPlugin`]) loads
//! [`WorldManifestAsset`]s and streams [`AshlarWorldChunk`] children in and out
//! around [`WorldStreamOrigin`] (or the primary `Camera3d`) with hysteresis so
//! camera motion near a threshold never thrashes chunk entities.
//!
//! Works with `--no-default-features`: no terrain or organic generator code is
//! linked into a shipped game.

use std::collections::HashMap;

use anyhow::{Context, Result};
use ashlar::world::{PlacedWorldAsset, WORLD_MANIFEST_EXTENSION, WorldManifest};
use bevy::{
    asset::{AssetLoader, LoadContext, io::AssetSourceId, io::Reader},
    prelude::*,
};

use crate::baked::{AshlarBuilding, MaterialLibraryAsset, boxed, in_source};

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
#[require(Transform, Visibility, AshlarLoadedChunks)]
pub struct AshlarWorld {
    /// Handle to a `*.world.ron` [`WorldManifestAsset`].
    pub manifest: Handle<WorldManifestAsset>,
    /// Handle to the [`MaterialLibraryAsset`] (`*.materials.ron`) dressing all chunks & props.
    pub materials: Handle<MaterialLibraryAsset>,
    /// Optional override for horizontal chunk load distance in metres.
    pub load_distance_override: Option<f32>,
    /// Optional override for horizontal chunk unload distance in metres (`>= load * 1.12`).
    pub unload_distance_override: Option<f32>,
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
        }
    }
}

/// Runtime tracking map of currently active `[cx, cz] -> chunk Entity` children on an [`AshlarWorld`].
#[derive(Component, Debug, Default)]
pub struct AshlarLoadedChunks {
    /// Map from integer chunk coordinates `[cx, cz]` to the spawned [`AshlarWorldChunk`] child entity.
    pub active: HashMap<[i32; 2], Entity>,
}

/// Child entity representing one currently streamed chunk of an [`AshlarWorld`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Transform, Visibility)]
pub struct AshlarWorldChunk {
    /// Chunk grid coordinates `[cx, cz]`.
    pub coords: [i32; 2],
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
            .register_asset_loader(WorldManifestLoader)
            .add_systems(
                Update,
                (reload_modified_worlds, stream_world_chunks).chain(),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn reload_modified_worlds(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<WorldManifestAsset>>,
    mut worlds: Query<(&AshlarWorld, &mut AshlarLoadedChunks)>,
) {
    for event in events.read() {
        let (AssetEvent::Modified { id } | AssetEvent::Removed { id }) = event else {
            continue;
        };
        for (world, mut loaded) in &mut worlds {
            if world.manifest.id() == *id {
                for (_, chunk_entity) in loaded.active.drain() {
                    commands.entity(chunk_entity).despawn();
                }
            }
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::type_complexity,
    reason = "f64 world coordinates narrow to Bevy f32 transforms; disjoint ECS queries keep borrows conflict-free"
)]
fn stream_world_chunks(
    mut commands: Commands,
    server: Res<AssetServer>,
    manifests: Res<Assets<WorldManifestAsset>>,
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
    )>,
) {
    let origin_pos = origins
        .iter()
        .next()
        .or_else(|| cameras.iter().next())
        .map_or(Vec3::ZERO, |(t, gt)| effective_translation(t, gt));
    let origin_xz = Vec2::new(origin_pos.x, origin_pos.z);

    for (world_entity, world, world_tf, world_gtf, mut loaded) in &mut worlds {
        let Some(WorldManifestAsset(manifest)) = manifests.get(&world.manifest) else {
            continue;
        };
        let (load_dist, unload_dist) = manifest
            .effective_distances(world.load_distance_override, world.unload_distance_override);
        let load_sq = load_dist * load_dist;
        let unload_sq = unload_dist * unload_dist;
        let root_matrix =
            world_gtf.map_or_else(|| world_tf.to_matrix(), GlobalTransform::to_matrix);

        for chunk in &manifest.chunks {
            let chunk_world = root_matrix.transform_point3(Vec3::new(
                chunk.center_xz[0] as f32,
                0.0,
                chunk.center_xz[1] as f32,
            ));
            let dist_sq = origin_xz.distance_squared(Vec2::new(chunk_world.x, chunk_world.z));

            if let Some(&chunk_entity) = loaded.active.get(&chunk.coords) {
                if dist_sq > unload_sq {
                    commands.entity(chunk_entity).despawn();
                    loaded.active.remove(&chunk.coords);
                }
            } else if dist_sq <= load_sq {
                let chunk_entity = spawn_chunk_hierarchy(
                    &mut commands,
                    &server,
                    world_entity,
                    &world.materials,
                    chunk,
                );
                loaded.active.insert(chunk.coords, chunk_entity);
            }
        }
    }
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
) -> Entity {
    let chunk_entity = commands
        .spawn((
            AshlarWorldChunk {
                coords: chunk.coords,
            },
            Transform::IDENTITY,
            Visibility::default(),
            ChildOf(world_entity),
        ))
        .id();

    commands.spawn((
        AshlarBuilding {
            building: server.load(chunk.terrain_asset.clone()),
            materials: materials.clone(),
        },
        Transform::from_xyz(
            chunk.terrain_translation[0] as f32,
            chunk.terrain_translation[1] as f32,
            chunk.terrain_translation[2] as f32,
        ),
        Visibility::default(),
        ChildOf(chunk_entity),
    ));

    for s in &chunk.structures {
        commands.spawn((
            AshlarBuilding {
                building: server.load(s.asset.clone()),
                materials: materials.clone(),
            },
            placement_transform(s),
            Visibility::default(),
            ChildOf(chunk_entity),
        ));
    }

    for p in &chunk.props {
        commands.spawn((
            AshlarBuilding {
                building: server.load(p.asset.clone()),
                materials: materials.clone(),
            },
            placement_transform(p),
            Visibility::default(),
            ChildOf(chunk_entity),
        ));
    }

    chunk_entity
}
