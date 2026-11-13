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
    /// Optional override for the load distance in metres: a chunk loads once the
    /// horizontal distance from the origin to the nearest point of its square is
    /// within it.
    pub load_distance_override: Option<f32>,
    /// Optional override for the unload distance in metres, measured the same way
    /// (`>= load * 1.12`).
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
}

impl Default for WorldStreamingBudget {
    fn default() -> Self {
        Self {
            chunks_per_frame: 1,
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

/// Unloads every chunk past its world's unload distance, then spawns the nearest
/// chunks within load distance that are not yet in, up to the
/// [`WorldStreamingBudget`] for the frame.
///
/// Distance is to the nearest point of the chunk's square, not to its centre: a
/// chunk wider than the load distance is in range for as long as the origin
/// stands on it.
#[expect(
    clippy::type_complexity,
    reason = "disjoint ECS queries keep borrows conflict-free"
)]
fn stream_world_chunks(
    mut commands: Commands,
    server: Res<AssetServer>,
    manifests: Res<Assets<WorldManifestAsset>>,
    budget: Res<WorldStreamingBudget>,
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

    // (distance, world, chunk index in its manifest) for every chunk waiting to load.
    let mut waiting: Vec<(f32, Entity, usize)> = Vec::new();
    for (world_entity, world, world_tf, world_gtf, mut loaded) in &mut worlds {
        let Some(WorldManifestAsset(manifest)) = manifests.get(&world.manifest) else {
            continue;
        };
        let (load_dist, unload_dist) = manifest
            .effective_distances(world.load_distance_override, world.unload_distance_override);
        let root_matrix =
            world_gtf.map_or_else(|| world_tf.to_matrix(), GlobalTransform::to_matrix);

        for (index, chunk) in manifest.chunks.iter().enumerate() {
            let dist = distance_to_chunk(origin_xz, root_matrix, chunk, manifest.chunk_size);
            if let Some(&chunk_entity) = loaded.active.get(&chunk.coords) {
                if dist > unload_dist {
                    commands.entity(chunk_entity).despawn();
                    loaded.active.remove(&chunk.coords);
                }
            } else if dist <= load_dist {
                waiting.push((dist, world_entity, index));
            }
        }
    }

    waiting.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for &(_, world_entity, index) in waiting.iter().take(budget.chunks_per_frame.max(1)) {
        let Ok((_, world, _, _, mut loaded)) = worlds.get_mut(world_entity) else {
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
        );
        loaded.active.insert(chunk.coords, chunk_entity);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::world::{ChunkManifest, WORLD_MANIFEST_VERSION};

    use crate::baked::BakedBuildingAsset;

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
}
