//! What one chunk of one of the template's places costs to spawn, near and
//! far, counted headless so the same files give the same numbers on every
//! machine.
//!
//! `slice-stats [--place settlement|station|metropolis] <dir>`
//!
//! The run cooks the place into `<dir>/assets` with no material copies, its
//! bakes and meshings cached under `target/budgets/slice-cache`: the
//! settlement, the default, with `integration_content::cook` and its
//! impostors on, and the station with `integration_content::station::cook`.
//! The settlement's figures go under `integration-settlement` and the
//! station's, one chunk whose ground is its hull, under
//! `integration-station`. Then it opens an `App`
//! with `MinimalPlugins`, the asset server at `<dir>/assets` and
//! `AshlarPlugin`, over a library in which every bound key is a plain colour,
//! so no map is read.
//!
//! Each distinct file the manifest names is spawned twice: once as a near
//! root, and once carrying `AshlarSpawnBeyond` at the load distance less the
//! far ring's overhang, as a far chunk's roots carry it. Once both have
//! spawned, and every loose thing a house places has spawned under it, the
//! run counts the pieces (impostor quads and the things' pieces included),
//! joints and loose thing roots under each. A chunk's near work is the sum of
//! its roots' near counts, the distinct materials its files bind, and the
//! bytes of its terrain file, of its structure and prop files and of the
//! distinct thing files those name; its far work is the same with the far
//! counts. A far root skips its things, but the loader reads their files as
//! the building's dependencies all the same, so the thing bytes are the same
//! near and far.
//!
//! A chunk of a world with strata has a scatter file as well. Its points are
//! counted from the file and its bytes are the file's, the same near and
//! far, since both selves of a chunk draw the one file. The prop of each
//! species the file places counts among the chunk's files, and its materials
//! among the chunk's, though it is spawned as no root.
//!
//! `<dir>/chunks.ron` holds the worst of each figure over the chunks, which
//! `budgets check --chunks` holds to `chunk_spawns` in `budgets.ron`. Every
//! figure counts what the files say and the plugin spawns, so a ceiling over
//! it is tight: passing it means a chunk grew. The per-chunk table goes to
//! stderr.

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.
// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.
use anyhow::{Context as ContextExt, Result, bail, ensure};
use ashlar::{CookedBuilding, MaterialDefinition, MaterialLibrary, Surface};
use ashlar_bevy::{
    baked::{
        AshlarBuilding, AshlarFailed, AshlarImpostor, AshlarPiece, AshlarPlugin, AshlarSpawnBeyond,
        AshlarSpawned, MaterialLibraryAsset,
    },
    joints::AshlarJoint,
    prelude::AshlarThing,
    world::WorldFarRing,
};
use ashlar_content::Content;
use ashlar_web_probe::chunk_work::{ChunkWork, ChunksFile};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    asset::AssetPlugin,
    prelude::*,
};
use integration_content::{
    CookOptions, cook, manifest_files,
    settlement::{FAR_DISTANCE, LOAD_DISTANCE},
};

/// The names `budgets.ron` holds the settlement's and the station's figures
/// under.
const SETTLEMENT: &str = "integration-settlement";
const STATION: &str = "integration-station";
const METROPOLIS: &str = "integration-metropolis";

const USAGE: &str = "usage: slice-stats [--place settlement|station|metropolis] <dir>";

/// Where the plain library is written, under the asset root.
const PLAIN_LIBRARY: &str = "plain/library.materials.ron";

/// Bake and cook threads, and the app's task pool, bounded for this machine.
const THREADS: usize = 3;

/// The frames the spawn may take before the run gives up.
const MOST_FRAMES: usize = 6000;

fn cache() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/budgets/slice-cache"
    ))
}

/// A library that draws every bound key in grey, with no maps and no splat.
fn plain_library(bound: &BTreeSet<String>) -> MaterialLibrary {
    MaterialLibrary {
        materials: bound
            .iter()
            .map(|key| {
                (
                    key.clone(),
                    MaterialDefinition {
                        base_color: [0.5, 0.5, 0.5],
                        surface: Surface::Plain,
                        ..MaterialDefinition::default()
                    },
                )
            })
            .collect(),
    }
}

/// What one file spawns as a root.
#[derive(Clone, Copy, Debug, Default)]
struct Spawned {
    pieces: u64,
    joints: u64,
    /// Loose thing roots.
    things: u64,
    /// Of the pieces, how many are impostor quads; printed, not held.
    impostors: u64,
}

/// One distinct cooked file: its bytes, the keys it binds, the thing files it
/// names, and what it spawns near and far.
#[derive(Debug, Default)]
struct File {
    bytes: u64,
    keys: BTreeSet<String>,
    things: BTreeSet<String>,
    near: Spawned,
    far: Spawned,
}

/// Count the pieces (an `AshlarPiece` or an `AshlarImpostor`, once each) and
/// joints anywhere under `root`.
fn count_under(world: &World, root: Entity) -> Spawned {
    let mut counted = Spawned::default();
    let mut pending = vec![root];
    while let Some(entity) = pending.pop() {
        let entity = world.entity(entity);
        if entity.contains::<AshlarPiece>() || entity.contains::<AshlarImpostor>() {
            counted.pieces += 1;
        }
        if entity.contains::<AshlarImpostor>() {
            counted.impostors += 1;
        }
        if entity.contains::<AshlarJoint>() {
            counted.joints += 1;
        }
        if entity.contains::<AshlarThing>() {
            counted.things += 1;
        }
        if let Some(children) = entity.get::<Children>() {
            pending.extend(children.iter());
        }
    }
    counted
}

/// Spawn every file near and far in one headless app and count what each
/// spawned.
fn spawn_counts(root: &Path, files: &mut BTreeMap<String, File>, load: f32) -> Result<()> {
    let ring = WorldFarRing::new(FAR_DISTANCE);
    let beyond = load - ring.overhang;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins.set(TaskPoolPlugin {
            task_pool_options: TaskPoolOptions::with_num_threads(THREADS),
        }),
        AssetPlugin {
            file_path: root.to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default());
    let server = app.world().resource::<AssetServer>().clone();
    let library: Handle<MaterialLibraryAsset> = server.load(PLAIN_LIBRARY);
    let mut roots = Vec::new();
    for path in files.keys() {
        for far in [false, true] {
            let mut entity = app.world_mut().spawn(AshlarBuilding {
                building: server.load(path.clone()),
                materials: library.clone(),
            });
            if far {
                entity.insert(AshlarSpawnBeyond(beyond));
            }
            roots.push((path.clone(), far, entity.id()));
        }
    }
    let mut frames = 0;
    loop {
        app.update();
        frames += 1;
        let world = app.world();
        if let Some((path, _, entity)) = roots
            .iter()
            .find(|(_, _, entity)| world.entity(*entity).contains::<AshlarFailed>())
        {
            let reason = &world
                .entity(*entity)
                .get::<AshlarFailed>()
                .map(|f| f.0.clone());
            bail!("{path} failed to spawn: {reason:?}");
        }
        let things: Vec<EntityRef> = world
            .iter_entities()
            .filter(EntityRef::contains::<AshlarThing>)
            .collect();
        if let Some(failed) = things.iter().find(|thing| thing.contains::<AshlarFailed>()) {
            let id = failed.get::<AshlarThing>().map(|thing| thing.id.clone());
            let reason = failed.get::<AshlarFailed>().map(|f| f.0.clone());
            bail!("the thing {id:?} failed to spawn: {reason:?}");
        }
        if roots
            .iter()
            .all(|(_, _, entity)| world.entity(*entity).contains::<AshlarSpawned>())
            && things.iter().all(EntityRef::contains::<AshlarSpawned>)
        {
            break;
        }
        ensure!(
            frames < MOST_FRAMES,
            "the files had not all spawned after {MOST_FRAMES} frames"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    // A frame more, so whatever the spawn's commands left (a joint's pieces,
    // an impostor quad) has landed under its root.
    app.update();
    for (path, far, entity) in roots {
        let counted = count_under(app.world(), entity);
        let file = files.get_mut(&path).context("a root of no file")?;
        if far {
            file.far = counted;
        } else {
            file.near = counted;
        }
    }
    eprintln!("slice-stats: every file spawned near and far in {frames} frames");
    Ok(())
}

/// The keys `keys` name and the splat layers those name in `library`.
fn with_splat_layers(keys: &BTreeSet<String>, library: &MaterialLibrary) -> BTreeSet<String> {
    let mut all = keys.clone();
    let mut pending: Vec<String> = keys.iter().cloned().collect();
    while let Some(key) = pending.pop() {
        if let Some(splat) = library
            .materials
            .get(&key)
            .and_then(|definition| definition.terrain_splat.as_ref())
        {
            for layer in &splat.layers {
                if all.insert(layer.clone()) {
                    pending.push(layer.clone());
                }
            }
        }
    }
    all
}

#[expect(
    clippy::too_many_lines,
    reason = "the cook, the spawn and the per-chunk sums, in the order the run takes them"
)]
fn run() -> Result<()> {
    let (mut place, mut dir) = (SETTLEMENT, None);
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--place" => {
                place = match arguments.next().as_deref() {
                    Some("settlement") => SETTLEMENT,
                    Some("station") => STATION,
                    Some("metropolis") => METROPOLIS,
                    other => bail!(
                        "--place wants settlement, station or metropolis, not {other:?}\n{USAGE}"
                    ),
                };
            }
            flag if flag.starts_with("--") => bail!("no option {flag}\n{USAGE}"),
            path => {
                ensure!(dir.is_none(), "one directory, not two\n{USAGE}");
                dir = Some(PathBuf::from(path));
            }
        }
    }
    // The asset server reads a relative root against the executable's
    // directory, not the working one.
    let dir = std::path::absolute(dir.context(USAGE)?)?;
    let assets = dir.join("assets");
    std::fs::create_dir_all(&assets)?;

    let started = Instant::now();
    let content = Content::new(&assets)
        .resolution(Some(512))
        .threads(NonZeroUsize::new(THREADS))
        .cache(Some(cache()));
    let (cooked, (_, definitions)) = if place == STATION {
        let jobs = NonZeroUsize::new(THREADS).context("no threads")?;
        (
            integration_content::station::cook(&content, &[], jobs)
                .context("cooking the station")?,
            integration_content::station::palette::materials(),
        )
    } else if place == METROPOLIS {
        let jobs = NonZeroUsize::new(THREADS).context("no threads")?;
        (
            integration_content::metropolis::cook(&content, &[], jobs)
                .context("cooking the metropolis")?,
            integration_content::metropolis::materials(),
        )
    } else {
        (
            cook(
                &content,
                &CookOptions {
                    outputs: &[],
                    impostors: true,
                },
            )
            .context("cooking the settlement")?,
            integration_content::materials(),
        )
    };
    eprintln!(
        "slice-stats: cooked {place}'s {} chunks in {:.1} s",
        cooked.world.manifest.chunks.len(),
        started.elapsed().as_secs_f64()
    );
    // A far root spawns what is drawn past its world's own load distance.
    let load = if place == SETTLEMENT {
        LOAD_DISTANCE
    } else {
        cooked.world.manifest.stream_load_distance
    };
    let plain = assets.join(PLAIN_LIBRARY);
    std::fs::create_dir_all(plain.parent().context("a library path with no directory")?)?;
    std::fs::write(&plain, ron::to_string(&plain_library(&cooked.bound))?)?;

    let mut files = BTreeMap::new();
    for path in manifest_files(&cooked.world) {
        let bytes = std::fs::read(assets.join(&path)).with_context(|| format!("reading {path}"))?;
        let building = CookedBuilding::read(&bytes).with_context(|| format!("reading {path}"))?;
        files.insert(
            path,
            File {
                bytes: bytes.len() as u64,
                keys: building
                    .bindings
                    .iter()
                    .map(|binding| binding.material.clone())
                    .collect(),
                things: building
                    .things
                    .iter()
                    .map(|thing| thing.asset.clone())
                    .collect(),
                ..File::default()
            },
        );
    }
    // Each thing file's bytes and the keys it binds, which its chunk loads.
    let mut thing_bytes: BTreeMap<String, (u64, BTreeSet<String>)> = BTreeMap::new();
    for path in files.values().flat_map(|file| &file.things) {
        let bytes = std::fs::read(assets.join(path)).with_context(|| format!("reading {path}"))?;
        let thing = CookedBuilding::read(&bytes).with_context(|| format!("reading {path}"))?;
        let keys = thing
            .bindings
            .iter()
            .map(|binding| binding.material.clone())
            .collect();
        thing_bytes.insert(path.clone(), (bytes.len() as u64, keys));
    }
    spawn_counts(&assets, &mut files, load)?;
    eprintln!("file\tbytes\tnear pieces\tfar pieces\tfar impostors\tjoints\tthings");
    for (path, file) in &files {
        eprintln!(
            "{path}\t{}\t{}\t{}\t{}\t{}\t{}",
            file.bytes,
            file.near.pieces,
            file.far.pieces,
            file.far.impostors,
            file.near.joints,
            file.near.things
        );
    }

    let mut worst_near = ChunkWork::default();
    let mut worst_far = ChunkWork::default();
    eprintln!(
        "chunk\tnear roots\tnear pieces\tfar pieces\tjoints\tmaterials\tterrain bytes\tfile bytes\
         \tthings\tthing bytes\tscatter points\tscatter bytes"
    );
    for chunk in &cooked.world.manifest.chunks {
        let terrain = &files[&chunk.terrain_asset];
        let placed: Vec<&String> = chunk
            .structures
            .iter()
            .chain(&chunk.props)
            .map(|placed| &placed.asset)
            .collect();
        // The chunk's scatter file, and the cooked prop of each species it
        // places a point of.
        let (scatter_points, scatter_bytes, species) =
            scatter_of(&assets, chunk, &cooked.world.manifest.scatter_species)?;
        let mut distinct: BTreeSet<&String> = placed.iter().copied().collect();
        distinct.extend(species.iter().copied());
        let mut keys = terrain.keys.clone();
        for path in &distinct {
            keys.extend(files[*path].keys.iter().cloned());
        }
        let file_bytes = distinct.iter().map(|path| files[*path].bytes).sum();
        let thing_files: BTreeSet<&String> = distinct
            .iter()
            .flat_map(|path| &files[*path].things)
            .collect();
        let thing_file_bytes = thing_files.iter().map(|path| thing_bytes[*path].0).sum();
        for path in &thing_files {
            keys.extend(thing_bytes[*path].1.iter().cloned());
        }
        let materials = with_splat_layers(&keys, &definitions).len() as u64;
        let work = |pick: fn(&File) -> Spawned| {
            let mut sum = pick(terrain);
            for path in &placed {
                let spawned = pick(&files[*path]);
                sum.pieces += spawned.pieces;
                sum.joints += spawned.joints;
                sum.things += spawned.things;
            }
            ChunkWork {
                roots: 1 + placed.len() as u64,
                pieces: sum.pieces,
                joints: sum.joints,
                materials,
                terrain_bytes: terrain.bytes,
                file_bytes,
                things: sum.things,
                thing_bytes: thing_file_bytes,
                scatter_points,
                scatter_bytes,
            }
        };
        let near = work(|file| file.near);
        let far = work(|file| file.far);
        eprintln!(
            "{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            chunk.coords,
            near.roots,
            near.pieces,
            far.pieces,
            near.joints,
            near.materials,
            near.terrain_bytes,
            near.file_bytes,
            near.things,
            near.thing_bytes,
            near.scatter_points,
            near.scatter_bytes
        );
        worst_near = worst_near.max(near);
        worst_far = worst_far.max(far);
    }
    let out = ChunksFile {
        world: place.to_owned(),
        chunks: cooked.world.manifest.chunks.len() as u64,
        near: worst_near,
        far: worst_far,
    };
    let path = dir.join("chunks.ron");
    std::fs::write(&path, out.ron()).with_context(|| format!("writing {}", path.display()))?;
    print!("{}", out.ron());
    eprintln!(
        "slice-stats: wrote {} in {:.1} s",
        path.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The points of `chunk`'s scatter file, the file's bytes, and the cooked
/// prop of each species it places a point of; nothing for a chunk without
/// one.
fn scatter_of<'a>(
    assets: &Path,
    chunk: &ashlar::world::ChunkManifest,
    species: &'a BTreeMap<String, String>,
) -> Result<(u64, u64, Vec<&'a String>)> {
    let Some(path) = &chunk.scatter_asset else {
        return Ok((0, 0, Vec::new()));
    };
    let bytes = std::fs::read(assets.join(path)).with_context(|| format!("reading {path}"))?;
    let file =
        ashlar::scatter::ScatterFile::decode(&bytes).with_context(|| format!("reading {path}"))?;
    let points = file
        .layers
        .iter()
        .map(|layer| layer.points.len() as u64)
        .sum();
    let placed = file
        .layers
        .iter()
        .filter(|layer| !layer.points.is_empty())
        .filter_map(|layer| species.get(&layer.species))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    eprintln!(
        "{path}\t{}\t{}",
        bytes.len(),
        file.layers
            .iter()
            .map(|layer| format!("{} {}", layer.id, layer.points.len()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok((points, bytes.len() as u64, placed))
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("slice-stats: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
