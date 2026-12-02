//! The world scenes and the villa as a game draws them, natively and headless,
//! timed along a fixed camera path.
//!
//! `world-frames --scene NAME [--segments near,mid,far,fly] [--frames N]
//!  [--fly-frames N] [--size WxH] [--only-terrain] [--no-far-ring] [--no-scatter] [--no-water] [--handheld-scatter]
//!  [--still] [--chunks-per-frame N]
//!  [--label TEXT] [--recook] [--cook-only] [--out FILE] [--shots DIR]
//!  [--frames-log FILE]`
//!
//! The first run of a scene cooks it the way a game's content step would,
//! under `target/web-probe/world/<scene>/`: every structure through
//! `Content::write_building` with the standard ladder, every distinct prop
//! through `Content::write_prop` with all its levels, the river kingdom through
//! `Content::write_world`, and the materials those files bind through
//! `Content::write_materials`. `cooked.ron` beside them lists what to spawn,
//! the scene's bounds and a height grid of its ground. Later runs reuse it;
//! `--recook` cooks again, which a change to the scene or the cook needs.
//! Bakes and meshings are cached under `target/web-probe/world/cache`.
//!
//! The run spawns the cooked files through `AshlarPlugin` (each prop its own
//! `AshlarBuilding`, the kingdom an `AshlarWorld` streamed around the camera),
//! renders offscreen at `--size` with one shadowed sun, the sky dome and the
//! atmosphere's fog, advances time by a fixed sixtieth of a second a frame,
//! and walks the camera through the segments:
//!
//! - `near`, `mid`, `far`: the camera stands 15, 70 and 280 m from a point
//!   1.5 m above the ground at the middle of the scene and holds still. Each
//!   waits for streaming and loading to settle, saves a picture to `--shots`,
//!   then times `--frames` frames.
//! - `across`: the camera stands 4 m above the ground at 60 % of the way
//!   from the middle to the edge and looks across the middle, slightly down,
//!   so most of the picture is ground tens of metres away. Held like the
//!   three above; not in the default path.
//! - `fly`: the camera flies 25 m above the middle's ground from 320 m beyond
//!   the scene's edge on one side to as far on the other in `--fly-frames`
//!   frames, crossing every level boundary of every asset and, for the
//!   kingdom, every chunk's streaming distance. It does not wait for anything,
//!   so what streams in is timed where it lands.
//! - `walk`, for `integration-settlement` only: the camera stands 1.65 m
//!   above the ground at the spawn and waits as a held view does, which is
//!   what the template game's loading screen waits for. Then it walks the
//!   settlement's `WALK` from the spawn over the bridge to the keep gate at
//!   5 m/s, eye height above the ground (above the deck on the bridge),
//!   looking along the route, and waits for nothing. For
//!   `integration-station` the walk is the station's `WALK`, from the spawn
//!   in the docking collar east through the airlock, the dock, the hab and
//!   the works to the bridge, the eye 1.65 m over the deck; with
//!   `--route arboretum` it goes from the hab's corridor through the mess
//!   and the lobby onto the arboretum's walkway and round its east side, the
//!   garden in view across the ring.
//!
//! One JSON line per segment is appended to `--out`. Frame time is wall time
//! between successive ends of the `Last` schedule. With pipelined rendering
//! off, a frame is the main world's schedules (`main_ms`, from the start of
//! `First` to the end of `Last`) and then the render world's (`render_ms`, from
//! the end of `Last` to the next `First`; a frame's line in `--frames-log`
//! carries the render time of the frame before it). GPU time is the sum of every
//! top-level pass's `elapsed_gpu` from Bevy's `RenderDiagnosticsPlugin`, read
//! each frame, and the pass list averages each one over the segment. Bevy
//! 0.19 does not time the shadow passes, so the GPU sum leaves them out.
//! Triangles are the GPU's own count of primitives (`clipper_invocations`).
//!
//! A frame is busy while anything is still arriving: a chunk or an asset
//! spawned, an asset or a file the world holds still loading or just landed, a
//! new image, a pipeline compiling, or a terrain whose splat layers are not
//! assembled. A hitch window opens on a frame that spawns a chunk or an asset,
//! or on which a file the world holds lands, and closes on the second frame
//! after the scene is quiet again, because what an arrival starts (meshes,
//! maps, splat arrays, pipelines) can land many frames later; the worst hitch
//! is the worst frame inside a window. The line also carries the segment's max
//! frame, which is the number to quote for a fly.
//!
//! The kingdom streams: past its unload distance (155 m) nothing is loaded, so
//! its `far` view at 280 m draws the sky and nothing else.
//!
//! `integration-settlement` is the template's settlement, cooked by
//! `integration_content::cook` with its raw maps at 512 texels and the tree
//! impostors, sharing the template's own cache under
//! `target/integration-content/cache`. It streams as the template game
//! streams it: every file held and a far ring to 300 m. Its ground is read
//! from the terrain files' height fields. Its grass and understory are drawn
//! through `ScatterPlugin` with the game's settings
//! (`ashlar_web_probe::scatter_census::settlement_scatter`), or with
//! `--handheld-scatter` its handheld tier's; `--no-scatter` leaves the plugin
//! out, which is the comparison. A chunk's scatter counts as an asset: the
//! view is not settled until every chunk's tiles are built, and a frame that
//! builds one opens a hitch window. The line carries the tiles and plants of
//! each stratum at the segment's last frame, the draws scatter queued in the
//! main pass, the prepass and the shadow passes on that frame, the most it
//! queued on any frame, and the worst frame on or after a scatter build, once
//! for the measured frames and once for the frames the view settled over.
//! The settlement's far ring holds every chunk from the spawn, so all fifteen
//! are built while the first view settles and none during its walk. This
//! camera has no prepass, where the game's has a depth and a normal one for
//! its ambient occlusion, so a frame here leaves out one pass of every plant.
//!
//! `integration-station` is the template's station, cooked by
//! `integration_content::station::cook` into the same cache, its raw maps
//! under `station/materials`, streamed as the settlement is. It is drawn
//! under the station's space sky, sun and environment light in place of the
//! atmosphere, and every door, the airlock's two among them, is forced open
//! as it spawns, so the walk sees each room it passes. The game's fixtures
//! and its haze are not drawn, as the settlement's lamps are not; the frame
//! is the cooked files' cost and the sun's.
//!
//! A scene whose material library has a water material draws its water
//! through `WaterPlugin`, as the template game does; `--no-water` leaves it
//! to the surface shader. A scene with no water runs without the plugin, and
//! the line's `water_on` says which it was.
//!
//! A held view does not start until every terrain's splat layers are
//! assembled; one that stays unassembled once everything else has arrived
//! fails the run, because that terrain draws white.
//!
//! `--frames-log` appends every frame as a tab-separated line (label, scene,
//! segment, frame, frame/main/render/GPU ms, chunks and assets spawned, busy,
//! then the scatter chunks whose tiles were built on the frame and the
//! pipelines still being created),
//! the settling frames before a held view under `settle-<segment>`, for
//! finding which frame a hitch was and what loading cost.
//!
//! `--only-terrain` spawns the terrain alone, for timing the terrain shader;
//! `--still` stops the wind; `--retention nothing|props|everything` sets a
//! streamed world's `WorldAssetRetention` (default `props`, and `everything`
//! for the settlement).
//!
//! Each line also carries `p95_ms` and `max_ms`, the segment's 95th-percentile
//! and longest frame, where `budgets --native` reads them.
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt::Write as _,
    io::Write as _,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.
// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.
use anyhow::{Context as ContextExt, Result, bail, ensure};
use ashlar::{Building, CookedBuilding, LodPolicy, MaterialLibrary, Pose, prop::Prop};
use ashlar_bevy::{
    anti_tiling::{AntiTilingMaterial, AshlarWind},
    environment::{
        AshlarAtmosphere, AshlarSkyMaterial, AtmosphereCamera, AtmosphereKeyLight, sky_dome_bundle,
    },
    joints::AshlarJoint,
    prelude::{
        AshlarBuilding, AshlarPiece, AshlarPlanet, AshlarPlugin, AshlarSpace,
        AshlarSpaceSkyMaterial, space_dome_bundle, space_environment_light,
    },
    world::{
        AshlarWorld, AshlarWorldAssets, AshlarWorldChunk, WorldAssetRetention, WorldFarRing,
        WorldStreamOrigin, WorldStreamingBudget,
    },
};
use ashlar_content::{Content, LIBRARY_FILE, MaterialOutput, TextureEncoding, flatten_overrides};
use ashlar_showcase::{self as showcase, Scene};
use ashlar_web_probe::scatter_census;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    diagnostic::DiagnosticsStore,
    ecs::system::RunSystemOnce,
    light::CascadeShadowConfigBuilder,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        diagnostic::RenderDiagnosticsPlugin,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{CachedPipelineState, PipelineCache, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};
use serde::{Deserialize, Serialize};

/// The template's settlement, cooked by its own content step.
const SETTLEMENT: &str = "integration-settlement";

/// The template's station, cooked by its own content step.
const STATION: &str = "integration-station";

/// The scenes this knows, in the order `--scene all` would take them.
const SCENES: [&str; 10] = [
    "grove",
    "alpine",
    "canyon",
    "timberline",
    "river-hamlet",
    "river-kingdom",
    "villa",
    "metropolis-large",
    SETTLEMENT,
    STATION,
];

/// Bake and cook threads, bounded for this machine.
const THREADS: Option<NonZeroUsize> = NonZeroUsize::new(3);

/// Distances of the three held views, in metres from the look-at point.
const NEAR: f32 = 15.0;
const MID: f32 = 70.0;
const FAR: f32 = 280.0;

/// How far past the scene's edge the fly-through starts and ends.
const FLY_MARGIN: f32 = 320.0;

/// The walk's speed, metres a second: the template walker's run.
const WALK_SPEED: f32 = 5.0;

/// The walk's eye height above the ground, metres: the template walker's.
const WALK_EYE: f32 = 1.65;

/// Frames without a spawn, a pending asset or a new image before a held view
/// counts as settled; more for the first, which also compiles pipelines.
const SETTLE_FIRST: usize = 90;
const SETTLE: usize = 30;

/// The longest a scene may take to load or settle before the run fails.
const SETTLE_BUDGET: Duration = Duration::from_secs(600);

/// Frames a terrain's splat layers may stay unassembled after everything else
/// has arrived before the run fails: a layer whose map landed unseen is never
/// assembled, and the terrain stays white.
const SPLAT_STUCK: usize = 600;

fn root() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/web-probe"
    ))
}

// ---------------------------------------------------------------------------
// Cooking

/// What `cooked.ron` records about a cooked scene.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Cooked {
    scene: String,
    /// The material library, relative to the scene's directory.
    materials: String,
    /// The world manifest, for a streamed world.
    world: Option<String>,
    spawns: Vec<Spawn>,
    /// The scene's bounds, minimum then maximum.
    bounds: [[f64; 3]; 2],
    ground: Ground,
    /// What cooking took, in seconds.
    cook_s: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Spawn {
    asset: String,
    translation: [f32; 3],
    rotation: [f32; 4],
    scale: f32,
    terrain: bool,
}

/// The highest ground in each cell of a grid over the scene, where terrain is.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Ground {
    min: [f64; 2],
    cell: f64,
    cols: usize,
    rows: usize,
    /// Row-major; `None` where no terrain vertex fell in the cell.
    heights: Vec<Option<f32>>,
    /// What the ground is taken to be where the grid has nothing.
    floor: f32,
}

impl Ground {
    fn new(bounds: [[f64; 3]; 2]) -> Self {
        let [min, max] = bounds;
        let extent = (max[0] - min[0]).max(max[2] - min[2]).max(1.0);
        let cell = (extent / 256.0).max(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a grid of at most a few hundred cells a side"
        )]
        let (cols, rows) = (
            ((max[0] - min[0]) / cell).ceil() as usize + 1,
            ((max[2] - min[2]) / cell).ceil() as usize + 1,
        );
        #[expect(clippy::cast_possible_truncation, reason = "a height in metres")]
        let floor = min[1] as f32;
        Self {
            min: [min[0], min[2]],
            cell,
            cols,
            rows,
            heights: vec![None; cols * rows],
            floor,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cell index inside a grid of at most a few hundred a side"
    )]
    fn index(&self, x: f64, z: f64) -> Option<usize> {
        let (fx, fz) = ((x - self.min[0]) / self.cell, (z - self.min[1]) / self.cell);
        if fx < 0.0 || fz < 0.0 {
            return None;
        }
        let (col, row) = (fx as usize, fz as usize);
        (col < self.cols && row < self.rows).then_some(row * self.cols + col)
    }

    #[expect(clippy::cast_possible_truncation, reason = "a height in metres")]
    fn add(&mut self, point: [f64; 3]) {
        if let Some(index) = self.index(point[0], point[2]) {
            let height = &mut self.heights[index];
            *height = Some(height.map_or(point[1] as f32, |h| h.max(point[1] as f32)));
        }
    }

    /// The ground at `(x, z)`: the highest terrain within two cells, or the
    /// floor where there is none.
    fn at(&self, x: f32, z: f32) -> f32 {
        let mut best: Option<f32> = None;
        for dz in [-2.0, -1.0, 0.0, 1.0, 2.0] {
            for dx in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                let (sx, sz) = (f64::from(x) + dx * self.cell, f64::from(z) + dz * self.cell);
                if let Some(h) = self.index(sx, sz).and_then(|i| self.heights[i]) {
                    best = Some(best.map_or(h, |b| b.max(h)));
                }
            }
        }
        best.unwrap_or(self.floor)
    }
}

/// A scene's parts before cooking: buildings with where they stand, props
/// with where and how large, and a generated world.
#[derive(Default)]
struct Parts {
    buildings: Vec<(String, Building)>,
    props: Vec<(Prop, Pose, f64)>,
    world: Option<(ashlar_world::GeneratedWorld, BTreeMap<String, Building>)>,
}

fn parts(scene: &str) -> Result<Parts> {
    let mut parts = Parts::default();
    match scene {
        "grove" => parts.props = showcase::organic::grove_props()?,
        "canyon" => parts.props = showcase::organic::canyon_props()?,
        "alpine" => {
            parts
                .buildings
                .push(("villa".into(), showcase::villa::building()?));
            parts.props = showcase::organic::alpine_props()?;
        }
        "timberline" => {
            parts
                .buildings
                .push(("cottage".into(), showcase::cottage::building()?));
            parts.props = showcase::organic::timberline_props()?;
        }
        "river-hamlet" => {
            let (building, props) = showcase::hamlet::river_hamlet_parts()?;
            parts.buildings.push(("hamlet".into(), building));
            parts.props = props;
        }
        "river-kingdom" => {
            parts.world = Some((
                showcase::world::river_kingdom_world()?,
                showcase::world::river_kingdom_structures()?,
            ));
        }
        _ => {
            let (_, scene, _) = Scene::ALL
                .into_iter()
                .find(|(name, _, _)| *name == scene)
                .with_context(|| format!("no scene {scene:?}"))?;
            parts
                .buildings
                .push((scene_key(scene), showcase::building(scene)?));
        }
    }
    Ok(parts)
}

fn scene_key(scene: Scene) -> String {
    Scene::ALL
        .into_iter()
        .find(|(_, s, _)| *s == scene)
        .map_or_else(|| "building".to_owned(), |(name, _, _)| name.to_owned())
}

fn slug(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "placements narrow from f64 to Bevy's f32 transforms"
)]
fn spawn_of(asset: String, pose: &Pose, scale: f64, terrain: bool) -> Spawn {
    let t = pose.translation;
    let r = pose.rotation;
    Spawn {
        asset,
        translation: [t.x as f32, t.y as f32, t.z as f32],
        rotation: [r.x as f32, r.y as f32, r.z as f32, r.w as f32],
        scale: if scale.is_finite() && scale > 0.01 {
            scale as f32
        } else {
            1.0
        },
        terrain,
    }
}

/// Grow `bounds` by `box_` placed at `pose` and scaled by `scale`.
fn grow(bounds: &mut [[f64; 3]; 2], box_: [ashlar::glam::DVec3; 2], pose: &Pose, scale: f64) {
    for corner in 0..8 {
        let local = ashlar::glam::DVec3::new(
            if corner & 1 == 0 {
                box_[0].x
            } else {
                box_[1].x
            },
            if corner & 2 == 0 {
                box_[0].y
            } else {
                box_[1].y
            },
            if corner & 4 == 0 {
                box_[0].z
            } else {
                box_[1].z
            },
        ) * scale;
        let point = pose.transform_point(local);
        for axis in 0..3 {
            bounds[0][axis] = bounds[0][axis].min(point[axis]);
            bounds[1][axis] = bounds[1][axis].max(point[axis]);
        }
    }
}

fn is_terrain(prop: &Prop, library: &MaterialLibrary) -> bool {
    prop.levels.iter().flat_map(|l| &l.pieces).any(|piece| {
        library
            .materials
            .get(&piece.material)
            .is_some_and(|d| d.terrain_splat.is_some())
    })
}

/// Every material key the cooked files under `dir` bind, and the splat layers
/// those name.
fn bound_materials(files: &[PathBuf], library: &MaterialLibrary) -> Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    for file in files {
        let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        let cooked = CookedBuilding::read(&bytes)?;
        keys.extend(cooked.bindings.iter().map(|b| b.material.clone()));
    }
    let mut pending: Vec<String> = keys.iter().cloned().collect();
    while let Some(key) = pending.pop() {
        if let Some(splat) = library
            .materials
            .get(&key)
            .and_then(|d| d.terrain_splat.as_ref())
        {
            for layer in &splat.layers {
                if keys.insert(layer.clone()) {
                    pending.push(layer.clone());
                }
            }
        }
    }
    Ok(keys)
}

#[expect(
    clippy::too_many_lines,
    reason = "one pass over a scene's parts, in the order a content step takes them"
)]
fn cook(scene: &str, dir: &Path) -> Result<Cooked> {
    let started = Instant::now();
    eprintln!("{scene}: building the scene's parts");
    let parts = parts(scene)?;
    let content = Content::new(dir)
        .threads(THREADS)
        .cache(Some(root().join("world/cache")));
    let library = showcase::library::materials();
    let ladder = LodPolicy::ladder();
    let mut cooked_files = Vec::new();
    let mut spawns = Vec::new();
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let mut terrains: Vec<(&Prop, Pose, f64)> = Vec::new();

    let (keys, recipes): (Vec<String>, Vec<Building>) = parts.buildings.iter().cloned().unzip();
    let (flattened, mut grown) = flatten_overrides(&recipes, &library)?;
    for (key, building) in keys.iter().zip(&flattened) {
        eprintln!("{scene}: cooking building {key}");
        let path = format!("buildings/{key}.ashlar");
        content.write_building(&path, building, &ladder)?;
        let file = dir.join(&path);
        let cooked = CookedBuilding::read(&std::fs::read(&file)?)?;
        grow(&mut bounds, cooked.bounds, &Pose::default(), 1.0);
        cooked_files.push(file);
        spawns.push(spawn_of(path, &Pose::default(), 1.0, false));
    }

    let mut written: BTreeMap<String, String> = BTreeMap::new();
    for (prop, pose, scale) in &parts.props {
        let path = if let Some(path) = written.get(&prop.id) {
            path.clone()
        } else {
            let path = format!("props/{}.ashlar", slug(&prop.id));
            content.write_prop(&path, prop)?;
            cooked_files.push(dir.join(&path));
            written.insert(prop.id.clone(), path.clone());
            path
        };
        let terrain = is_terrain(prop, &library);
        grow(&mut bounds, prop.bounds, pose, *scale);
        if terrain {
            terrains.push((prop, *pose, *scale));
        }
        spawns.push(spawn_of(path, pose, *scale, terrain));
    }
    eprintln!("{scene}: {} distinct props cooked", written.len());

    let mut world_path = None;
    if let Some((generated, structures)) = &parts.world {
        let (keys, recipes): (Vec<String>, Vec<Building>) = structures
            .iter()
            .map(|(k, b)| (k.clone(), b.clone()))
            .unzip();
        let (flattened, world_grown) = flatten_overrides(&recipes, &grown)?;
        grown = world_grown;
        let structures: BTreeMap<String, Building> = keys.into_iter().zip(flattened).collect();
        eprintln!("{scene}: cooking the world");
        let written = content.write_world("world", generated, &structures, &ladder)?;
        for chunk in &written.manifest.chunks {
            cooked_files.push(dir.join(&chunk.terrain_asset));
            for placed in chunk.structures.iter().chain(&chunk.props) {
                cooked_files.push(dir.join(&placed.asset));
            }
        }
        cooked_files.sort();
        cooked_files.dedup();
        for (coords, prop) in &generated.terrain_chunks {
            let chunk = written
                .manifest
                .chunks
                .iter()
                .find(|c| c.coords == *coords)
                .context("a terrain chunk the manifest does not list")?;
            let pose = Pose::at(chunk.terrain_translation);
            grow(&mut bounds, prop.bounds, &pose, 1.0);
            terrains.push((prop, pose, 1.0));
        }
        world_path = Some(written.manifest_path.clone());
    }

    let keys = bound_materials(&cooked_files, &grown)?;
    let mut subset = grown.clone();
    subset.materials.retain(|key, _| keys.contains(key));
    eprintln!(
        "{scene}: baking {} of {} materials",
        subset.materials.len(),
        grown.materials.len()
    );
    content.write_materials(&showcase::materials::graphs(), &subset, "materials")?;

    ensure!(
        bounds[0].iter().chain(&bounds[1]).all(|v| v.is_finite()),
        "{scene} has no bounds"
    );
    let mut ground = Ground::new(bounds);
    for (prop, pose, scale) in terrains {
        for piece in prop.levels.first().map_or(&[][..], |l| l.pieces.as_slice()) {
            for point in &piece.mesh.positions {
                ground.add(pose.transform_point(*point * scale).to_array());
            }
        }
    }
    Ok(Cooked {
        scene: scene.to_owned(),
        materials: format!("materials/{LIBRARY_FILE}"),
        world: world_path,
        spawns,
        bounds,
        ground,
        cook_s: started.elapsed().as_secs_f64(),
    })
}

/// The settlement through the template's own content step, with the ground
/// grid read from its terrain files' height fields.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "heights narrow from f64 to the ground grid's f32, over a grid a few hundred cells a side"
)]
fn cook_settlement(dir: &Path) -> Result<Cooked> {
    let started = Instant::now();
    let content = Content::new(dir)
        .resolution(Some(512))
        .threads(THREADS)
        .cache(Some(root().join("../integration-content/cache")));
    eprintln!("{SETTLEMENT}: cooking the settlement and its raw maps");
    let cooked = integration_content::cook(
        &content,
        &integration_content::CookOptions {
            outputs: &[MaterialOutput {
                directory: "materials",
                encoding: TextureEncoding::Raw,
            }],
            impostors: true,
        },
    )?;
    let mut terrains = Vec::new();
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for chunk in &cooked.world.manifest.chunks {
        let file = dir.join(&chunk.terrain_asset);
        let terrain = CookedBuilding::read(&std::fs::read(&file)?)
            .with_context(|| format!("reading {}", file.display()))?;
        let pose = Pose::at(chunk.terrain_translation);
        grow(&mut bounds, terrain.bounds, &pose, 1.0);
        let field = terrain
            .root_colliders
            .into_iter()
            .find(|collider| matches!(collider, ashlar::prop::PropCollider::HeightField { .. }))
            .with_context(|| format!("{} has no height field", file.display()))?;
        terrains.push((field, chunk.terrain_translation));
    }
    ensure!(!terrains.is_empty(), "the settlement has no terrain");
    let mut ground = Ground::new(bounds);
    for row in 0..ground.rows {
        for col in 0..ground.cols {
            let x = ground.min[0] + (col as f64 + 0.5) * ground.cell;
            let z = ground.min[1] + (row as f64 + 0.5) * ground.cell;
            let height = terrains
                .iter()
                .filter_map(|(field, at)| Some(field.height_at(x - at[0], z - at[2])? + at[1]))
                .fold(None, |best: Option<f64>, h| {
                    Some(best.map_or(h, |b| b.max(h)))
                });
            ground.heights[row * ground.cols + col] = height.map(|h| h as f32);
        }
    }
    Ok(Cooked {
        scene: SETTLEMENT.to_owned(),
        materials: cooked
            .libraries
            .first()
            .cloned()
            .context("the settlement wrote no material library")?,
        world: Some(cooked.world.manifest_path.clone()),
        spawns: Vec::new(),
        bounds,
        ground,
        cook_s: started.elapsed().as_secs_f64(),
    })
}

/// The station through the template's own content step. It has no height
/// field; its ground is the deck, at the floor of an empty grid.
fn cook_station(dir: &Path) -> Result<Cooked> {
    use integration_content::station;
    let started = Instant::now();
    let content = Content::new(dir)
        .resolution(Some(512))
        .threads(THREADS)
        .cache(Some(root().join("../integration-content/cache")));
    eprintln!("{STATION}: cooking the station and its raw maps");
    let cooked = station::cook(
        &content,
        &[MaterialOutput {
            directory: station::MAPS_DIR,
            encoding: TextureEncoding::Raw,
        }],
        THREADS.context("no threads")?,
    )?;
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for path in integration_content::manifest_files(&cooked.world) {
        let file = dir.join(&path);
        let building = CookedBuilding::read(&std::fs::read(&file)?)
            .with_context(|| format!("reading {}", file.display()))?;
        grow(&mut bounds, building.bounds, &Pose::default(), 1.0);
    }
    let mut ground = Ground::new(bounds);
    #[expect(clippy::cast_possible_truncation, reason = "a height in metres")]
    let deck = station::DECK as f32;
    ground.floor = deck;
    Ok(Cooked {
        scene: STATION.to_owned(),
        materials: cooked
            .libraries
            .first()
            .cloned()
            .context("the station wrote no material library")?,
        world: Some(cooked.world.manifest_path.clone()),
        spawns: Vec::new(),
        bounds,
        ground,
        cook_s: started.elapsed().as_secs_f64(),
    })
}

/// Whether the scene's material library has a water material, the one thing
/// `WaterPlugin` dresses. Only the bound materials are baked into a scene's
/// library, so a library with water is a scene with water.
fn has_water(dir: &Path, cooked: &Cooked) -> Result<bool> {
    let file = dir.join(&cooked.materials);
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let library: MaterialLibrary =
        ron::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;
    Ok(library.materials.values().any(|d| d.water.is_some()))
}

fn cooked(scene: &str, recook: bool) -> Result<(PathBuf, Cooked)> {
    let dir = root().join("world").join(scene);
    let record = dir.join("cooked.ron");
    if !recook && let Ok(text) = std::fs::read_to_string(&record) {
        return Ok((dir, ron::from_str(&text)?));
    }
    std::fs::create_dir_all(&dir)?;
    let cooked = if scene == SETTLEMENT {
        cook_settlement(&dir)?
    } else if scene == STATION {
        cook_station(&dir)?
    } else {
        cook(scene, &dir)?
    };
    std::fs::write(
        &record,
        ron::ser::to_string_pretty(&cooked, ron::ser::PrettyConfig::default())?,
    )?;
    eprintln!("{scene}: cooked in {:.1}s", cooked.cook_s);
    Ok((dir, cooked))
}

// ---------------------------------------------------------------------------
// The camera path

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    Near,
    Mid,
    Far,
    Across,
    Fly,
    Walk,
}

impl Segment {
    fn name(self) -> &'static str {
        match self {
            Self::Near => "near",
            Self::Mid => "mid",
            Self::Far => "far",
            Self::Across => "across",
            Self::Fly => "fly",
            Self::Walk => "walk",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "near" => Self::Near,
            "mid" => Self::Mid,
            "far" => Self::Far,
            "across" => Self::Across,
            "fly" => Self::Fly,
            "walk" => Self::Walk,
            other => bail!("unknown segment {other}"),
        })
    }

    /// Whether the camera moves through the segment instead of holding a
    /// view and taking a picture.
    fn moves(self) -> bool {
        matches!(self, Self::Fly | Self::Walk)
    }
}

#[derive(Clone, Debug)]
struct CameraPath {
    look: Vec3,
    radius: f32,
    ground: Ground,
    /// The settlement's walk at eye height, from the spawn to the keep gate;
    /// empty for every other scene.
    walk: Vec<Vec3>,
}

impl CameraPath {
    #[expect(clippy::cast_possible_truncation, reason = "renderer coordinates")]
    fn of(cooked: &Cooked, arboretum: bool) -> Self {
        let [min, max] = cooked.bounds;
        let (x, z) = (
            f64::midpoint(min[0], max[0]) as f32,
            f64::midpoint(min[2], max[2]) as f32,
        );
        let ground = cooked.ground.clone();
        let look = Vec3::new(x, ground.at(x, z) + 1.5, z);
        let radius = ((max[0] - min[0]).hypot(max[2] - min[2]) * 0.5) as f32;
        let walk = match cooked.scene.as_str() {
            SETTLEMENT => settlement_walk(&ground),
            STATION if arboretum => arboretum_walk(),
            STATION => station_walk(),
            _ => Vec::new(),
        };
        Self {
            look,
            radius,
            ground,
            walk,
        }
    }

    /// The walk's length, metres.
    fn walk_length(&self) -> f32 {
        self.walk
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum()
    }

    /// Frames the walk takes at a sixtieth of a second each.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a walk of a few hundred metres, in frames"
    )]
    fn walk_frames(&self) -> usize {
        ((self.walk_length() / WALK_SPEED * 60.0).ceil() as usize).max(2)
    }

    /// The point `distance` metres along the walk.
    fn along(&self, distance: f32) -> Vec3 {
        let mut left = distance.max(0.0);
        for pair in self.walk.windows(2) {
            let length = pair[0].distance(pair[1]);
            if left <= length && length > 0.0 {
                return pair[0].lerp(pair[1], left / length);
            }
            left -= length;
        }
        self.walk.last().copied().unwrap_or(self.look)
    }

    /// The walk at `t` in `0..=1`, looking 10 m on along it.
    fn walk(&self, t: f32) -> Transform {
        let length = self.walk_length();
        let eye = self.along(t * length);
        let mut ahead = self.along(t * length + 10.0);
        if ahead.distance(eye) < 1.0 {
            ahead = eye + (eye - self.along(t * length - 10.0)).normalize_or(Vec3::X);
        }
        ahead.y = eye.y;
        Transform::from_translation(eye).looking_at(ahead, Vec3::Y)
    }

    /// The camera held `distance` from the look-at point, above the ground.
    fn held(&self, distance: f32, pitch: f32) -> Transform {
        let rotation = Quat::from_rotation_y(-0.5) * Quat::from_rotation_x(pitch);
        let mut eye = self.look + rotation * Vec3::NEG_Z * distance;
        eye.y = eye.y.max(self.ground.at(eye.x, eye.z) + 2.0);
        Transform::from_translation(eye).looking_at(self.look, Vec3::Y)
    }

    fn view(&self, segment: Segment) -> Transform {
        match segment {
            Segment::Near => self.held(NEAR, 0.35),
            Segment::Mid => self.held(MID, 0.3),
            Segment::Far => self.held(FAR, 0.22),
            Segment::Across => self.across(),
            Segment::Fly => self.fly(0.0),
            Segment::Walk => self.walk(0.0),
        }
    }

    /// Four metres above the ground near the scene's edge, looking across
    /// its middle: most of the picture is ground tens of metres off.
    fn across(&self) -> Transform {
        let across = Quat::from_rotation_y(-0.5) * Vec3::NEG_Z;
        let mut eye = self.look - across * (self.radius * 0.6);
        eye.y = self.ground.at(eye.x, eye.z) + 4.0;
        let ahead = Vec3::new(self.look.x, eye.y - 6.0, self.look.z);
        Transform::from_translation(eye).looking_at(ahead, Vec3::Y)
    }

    /// The fly-through at `t` in `0..=1`.
    fn fly(&self, t: f32) -> Transform {
        let across = Quat::from_rotation_y(-0.5) * Vec3::NEG_Z;
        let reach = self.radius + FLY_MARGIN;
        let from = self.look - across * reach;
        let mut eye = from + across * (2.0 * reach * t);
        eye.y = self.look.y + 25.0;
        eye.y = eye.y.max(self.ground.at(eye.x, eye.z) + 2.0);
        let ahead = eye + across * 40.0 - Vec3::Y * 8.0;
        Transform::from_translation(eye).looking_at(ahead, Vec3::Y)
    }
}

/// The settlement's `WALK` at eye height over `ground`, one point a metre so
/// the eye follows the ground between the route's corners. On the bridge,
/// whose deck the ground grid does not hold, the eye stands over the deck.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "renderer coordinates, and a step count of at most a few hundred"
)]
fn settlement_walk(ground: &Ground) -> Vec<Vec3> {
    use integration_content::settlement::{BRIDGE, BRIDGE_DECK, WALK};
    let corners: Vec<Vec2> = WALK
        .iter()
        .map(|&[x, z]| Vec2::new(x as f32, z as f32))
        .collect();
    let mut points = Vec::new();
    for pair in corners.windows(2) {
        let steps = pair[0].distance(pair[1]).ceil().max(1.0);
        for step in 0..steps as u32 {
            #[expect(clippy::cast_precision_loss, reason = "a step count under a thousand")]
            points.push(pair[0].lerp(pair[1], step as f32 / steps));
        }
    }
    points.extend(corners.last());
    // The road meets the deck `BRIDGE_END` either side of the bridge's middle.
    let end = ashlar_showcase::hamlet::BRIDGE_END as f32;
    let on_bridge =
        |at: Vec2| (at.x - BRIDGE[0] as f32).abs() <= end && (at.y - BRIDGE[1] as f32).abs() <= 3.0;
    points
        .into_iter()
        .map(|at| {
            let mut height = ground.at(at.x, at.y);
            if on_bridge(at) {
                height = height.max(BRIDGE_DECK as f32);
            }
            Vec3::new(at.x, height + WALK_EYE, at.y)
        })
        .collect()
}

/// The station's `WALK` at eye height over its deck, one point a metre.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "renderer coordinates, and a step count of at most a few hundred"
)]
fn station_walk() -> Vec<Vec3> {
    use integration_content::station::{DECK, WALK};
    let corners: Vec<Vec2> = WALK
        .iter()
        .map(|&[x, z]| Vec2::new(x as f32, z as f32))
        .collect();
    let mut points = Vec::new();
    for pair in corners.windows(2) {
        let steps = pair[0].distance(pair[1]).ceil().max(1.0);
        for step in 0..steps as u32 {
            #[expect(clippy::cast_precision_loss, reason = "a step count under a thousand")]
            points.push(pair[0].lerp(pair[1], step as f32 / steps));
        }
    }
    points.extend(corners.last());
    points
        .into_iter()
        .map(|at| Vec3::new(at.x, DECK as f32 + WALK_EYE, at.y))
        .collect()
}

/// The walk through the station's arboretum at eye height over the deck:
/// from the hab's corridor at the mess's arch, through the mess and the
/// lobby onto the dome's walkway, and round its east side to the south,
/// with the garden in view across the ring.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a walk of a few dozen metres, in renderer coordinates and steps"
)]
fn arboretum_walk() -> Vec<Vec3> {
    use integration_content::station::{DECK, arboretum};
    let [cx, cz] = arboretum::CENTRE;
    let x = arboretum::DOOR_X;
    let mut corners: Vec<Vec2> = [[3.6, -0.5], [3.6, -3.0], [x, -6.6], [x, cz + 12.0]]
        .iter()
        .map(|&[x, z]| Vec2::new(x as f32, z as f32))
        .collect();
    // Round the walkway's middle, from north through east to south.
    let r = f64::midpoint(arboretum::RING + arboretum::PLANTER[0], arboretum::R_IN);
    for k in 0..=12 {
        let a = std::f64::consts::FRAC_PI_2 - f64::from(k) * std::f64::consts::PI / 12.0;
        corners.push(Vec2::new(
            (cx + r * a.cos() * 0.98) as f32,
            (cz + r * a.sin() * 0.98) as f32,
        ));
    }
    let mut points = Vec::new();
    for pair in corners.windows(2) {
        let steps = pair[0].distance(pair[1]).ceil().max(1.0);
        for step in 0..steps as u32 {
            #[expect(clippy::cast_precision_loss, reason = "a step count under a thousand")]
            points.push(pair[0].lerp(pair[1], step as f32 / steps));
        }
    }
    points.extend(corners.last());
    points
        .into_iter()
        .map(|at| Vec3::new(at.x, DECK as f32 + WALK_EYE, at.y))
        .collect()
}

// ---------------------------------------------------------------------------
// The run

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command-line switches"
)]
struct Args {
    scene: String,
    segments: Vec<Segment>,
    frames: usize,
    fly_frames: usize,
    size: UVec2,
    only_terrain: bool,
    /// Streams the template's places with no far ring, to tell what the ring costs.
    no_far_ring: bool,
    /// Draws the settlement and the station without `ScatterPlugin`.
    no_scatter: bool,
    /// Draws water through the surface shader, without `WaterPlugin`.
    no_water: bool,
    /// Draws the settlement's scatter with the game's handheld settings.
    handheld_scatter: bool,
    still: bool,
    chunks_per_frame: Option<usize>,
    /// `None` takes the scene's own.
    retention: Option<WorldAssetRetention>,
    label: String,
    recook: bool,
    cook_only: bool,
    out: PathBuf,
    shots: PathBuf,
    /// Where to write every measured frame as a tab-separated line.
    frames_log: Option<PathBuf>,
    /// The station's walk goes through the arboretum in place of along the
    /// spine: `--route arboretum`.
    arboretum: bool,
}

fn parse() -> Result<Args> {
    let mut args = Args {
        scene: String::new(),
        segments: vec![Segment::Near, Segment::Mid, Segment::Far, Segment::Fly],
        frames: 240,
        fly_frames: 600,
        size: UVec2::new(1280, 800),
        only_terrain: false,
        no_far_ring: false,
        no_scatter: false,
        no_water: false,
        handheld_scatter: false,
        still: false,
        chunks_per_frame: None,
        retention: None,
        label: String::new(),
        recook: false,
        cook_only: false,
        out: root().join("native/world-frames.jsonl"),
        shots: root().join("native/world-shots"),
        frames_log: None,
        arboretum: false,
    };
    let mut all = std::env::args().skip(1);
    while let Some(flag) = all.next() {
        let mut value = || all.next().with_context(|| format!("{flag} wants a value"));
        match flag.as_str() {
            "--scene" => args.scene = value()?,
            "--segments" => {
                args.segments = value()?
                    .split(',')
                    .map(Segment::parse)
                    .collect::<Result<_>>()?;
            }
            "--frames" => args.frames = value()?.parse()?,
            "--fly-frames" => args.fly_frames = value()?.parse()?,
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').context("--size wants WxH")?;
                args.size = UVec2::new(w.parse()?, h.parse()?);
            }
            "--only-terrain" => args.only_terrain = true,
            "--no-far-ring" => args.no_far_ring = true,
            "--no-scatter" => args.no_scatter = true,
            "--no-water" => args.no_water = true,
            "--handheld-scatter" => args.handheld_scatter = true,
            "--still" => args.still = true,
            "--chunks-per-frame" => args.chunks_per_frame = Some(value()?.parse()?),
            "--retention" => {
                args.retention = Some(match value()?.as_str() {
                    "nothing" => WorldAssetRetention::Nothing,
                    "props" => WorldAssetRetention::Props,
                    "everything" => WorldAssetRetention::Everything,
                    other => bail!("--retention wants nothing, props or everything, not {other}"),
                });
            }
            "--label" => args.label = value()?,
            "--recook" => args.recook = true,
            "--cook-only" => args.cook_only = true,
            "--out" => args.out = PathBuf::from(value()?),
            "--shots" => args.shots = PathBuf::from(value()?),
            "--frames-log" => args.frames_log = Some(PathBuf::from(value()?)),
            "--route" => match value()?.as_str() {
                "spine" => args.arboretum = false,
                "arboretum" => args.arboretum = true,
                other => bail!("--route wants spine or arboretum, not {other}"),
            },
            other => bail!("unknown option {other}"),
        }
    }
    ensure!(
        SCENES.contains(&args.scene.as_str()),
        "--scene wants one of {}",
        SCENES.join(", ")
    );
    ensure!(
        args.frames > 0 && args.fly_frames > 1,
        "frames must be positive"
    );
    ensure!(
        !args.arboretum || args.scene == STATION,
        "--route arboretum is the {STATION} scene's"
    );
    ensure!(
        [SETTLEMENT, STATION].contains(&args.scene.as_str())
            || !args.segments.contains(&Segment::Walk),
        "the walk segment is the {SETTLEMENT} and {STATION} scenes'"
    );
    Ok(args)
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Phase {
    Settling,
    Shooting,
    Measuring,
}

#[derive(Default, Clone, Copy)]
struct Sample {
    frame_ms: f64,
    main_ms: f64,
    render_ms: f64,
    gpu_ms: f64,
    chunks: usize,
    assets: usize,
    /// Scatter chunks whose tiles were built on this frame.
    scatter_built: usize,
    /// Draws scatter queued on the frame rendered before this one, every pass.
    scatter_draws: usize,
    /// Pipelines the render world was still creating as of its last frame.
    compiling: usize,
    /// A file the world holds finished loading on this frame.
    landed: bool,
    /// Something was still arriving on this frame.
    busy: bool,
}

#[derive(Resource)]
struct Harness {
    args: Args,
    path: CameraPath,
    target: Handle<Image>,
    segment: usize,
    phase: Phase,
    /// Frames in a row that saw nothing load or spawn.
    quiet: usize,
    images: usize,
    /// Files the worlds hold that had finished loading, as of the last frame.
    held_loaded: usize,
    settle_started: Instant,
    settle_frames: usize,
    /// The frames of the settling before the segment being measured.
    settle: Vec<Sample>,
    /// Frames in a row on which only splat layers were still waiting.
    splat_stuck: usize,
    frame_started: Option<Instant>,
    main_ended: Option<Instant>,
    /// The render world's time for the frame before this one.
    render_ms: f64,
    samples: Vec<Sample>,
    passes: BTreeMap<String, (f64, usize)>,
    /// Pictures saved so far, counted by the observer that saves them.
    shots: Arc<AtomicUsize>,
    /// The count `shots` has to reach before measuring starts.
    shots_wanted: usize,
    /// The next picture is taken again, because it is the run's first.
    reshoot: bool,
    loaded_s: Option<f64>,
    started: Instant,
    /// `WaterPlugin` dresses the scene's water.
    water_on: bool,
}

/// Counted once, so a chunk or an asset is a spawn on one frame only.
#[derive(Component)]
struct Counted;

/// Pipelines the render world is still compiling, as of its last frame.
///
/// A piece whose pipeline is not ready is not drawn, so a view is not
/// settled while any are waiting.
#[derive(Resource, Clone, Default)]
struct WaitingPipelines(Arc<AtomicUsize>);

fn count_waiting_pipelines(cache: Res<PipelineCache>, waiting: Res<WaitingPipelines>) {
    // Only compiles in flight: a pipeline whose shader nothing loads stays
    // waiting for ever, and was never going to draw anything.
    let compiling = cache
        .pipelines()
        .filter(|p| matches!(p.state, CachedPipelineState::Creating(_)))
        .count();
    waiting.0.store(compiling, Ordering::Relaxed);
}

fn main() {
    if let Err(error) = run() {
        eprintln!("world-frames: {error:#}");
        std::process::exit(1);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the app, its plugins and the render world's pipeline count, set up in one place"
)]
fn run() -> Result<()> {
    let mut args = parse()?;
    let (dir, cooked) = cooked(&args.scene, args.recook)?;
    if args.cook_only {
        return Ok(());
    }
    let path = CameraPath::of(&cooked, args.arboretum);
    let size = args.size;
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: dir.to_string_lossy().into_owned(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(bevy::app::TaskPoolPlugin {
                task_pool_options: bevy::app::TaskPoolOptions::with_num_threads(3),
            })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>(),
    )
    .add_plugins((
        ScheduleRunnerPlugin::run_loop(Duration::ZERO),
        AshlarPlugin {
            stand_in_shadows: Some(7),
            ..AshlarPlugin::default()
        },
        RenderDiagnosticsPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / 60.0,
    )))
    .insert_resource(AshlarAtmosphere::day())
    .insert_resource(if args.still {
        AshlarWind::still()
    } else {
        AshlarWind::default()
    })
    .insert_resource(GlobalAmbientLight {
        brightness: 400.0,
        ..default()
    });
    // The settlement's strata and the station's garden, drawn as the
    // template game draws them.
    if [SETTLEMENT, STATION].contains(&args.scene.as_str()) && !args.no_scatter {
        app.add_plugins(ashlar_bevy::scatter::ScatterPlugin)
            .insert_resource(scatter_census::settlement_scatter(args.handheld_scatter));
        scatter_census::count_scatter_draws(&mut app);
    }
    // Water in its own material, as the template game draws it, unless
    // `--no-water` leaves it to the surface shader. A scene with no water
    // material runs without the plugin, as it did before the plugin was added,
    // so its frame times stay comparable with older runs. This camera keeps no
    // copy of the frame, so the water is blended and nothing refracts.
    let water_on = !args.no_water && has_water(&dir, &cooked)?;
    if water_on {
        app.add_plugins(ashlar_bevy::water::WaterPlugin);
    }
    if let Some(chunks) = args.chunks_per_frame {
        app.insert_resource(WorldStreamingBudget {
            chunks_per_frame: chunks,
            ..default()
        });
    }
    let target = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            size.x,
            size.y,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let waiting = WaitingPipelines::default();
    app.insert_resource(waiting.clone());
    app.sub_app_mut(RenderApp)
        .insert_resource(waiting)
        .add_systems(
            Render,
            count_waiting_pipelines.in_set(RenderSystems::Cleanup),
        );
    let first = args.segments.first().copied().unwrap_or(Segment::Near);
    let camera = path.view(first);
    // The template's two places stream as the template game streams them.
    let settlement = [SETTLEMENT, STATION].contains(&args.scene.as_str());
    let station = args.scene == STATION;
    if station {
        app.add_systems(Startup, light_station_camera)
            .add_systems(Update, open_doors);
    }
    let retention = args.retention.unwrap_or(if settlement {
        WorldAssetRetention::Everything
    } else {
        WorldAssetRetention::default()
    });
    args.retention = Some(retention);
    let far = (settlement && !args.no_far_ring)
        .then(|| WorldFarRing::new(integration_content::settlement::FAR_DISTANCE));
    spawn_scene(
        app.world_mut(),
        &dir,
        &cooked,
        (args.only_terrain, retention, far, station),
        camera,
        &target,
    )?;
    app.insert_resource(Harness {
        args,
        path,
        target,
        segment: 0,
        phase: Phase::Settling,
        quiet: 0,
        images: 0,
        held_loaded: 0,
        settle_started: Instant::now(),
        settle_frames: 0,
        settle: Vec::new(),
        splat_stuck: 0,
        frame_started: None,
        main_ended: None,
        render_ms: 0.0,
        samples: Vec::new(),
        passes: BTreeMap::new(),
        shots: Arc::new(AtomicUsize::new(0)),
        shots_wanted: 0,
        reshoot: false,
        loaded_s: None,
        started: Instant::now(),
        water_on,
    })
    .add_systems(First, begin_frame)
    .add_systems(Last, step);
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => bail!("the run failed ({code})"),
    }
}

/// The chunks a cooked world manifest lists.
fn terrain_chunks(dir: &Path, manifest: &str) -> Result<Vec<ashlar::world::ChunkManifest>> {
    let text = std::fs::read_to_string(dir.join(manifest))
        .with_context(|| format!("reading {manifest}"))?;
    let manifest: ashlar::world::WorldManifest = ron::from_str(&text)?;
    Ok(manifest.chunks)
}

fn spawn_scene(
    world: &mut World,
    dir: &Path,
    cooked: &Cooked,
    (only_terrain, retention, far, station): (
        bool,
        WorldAssetRetention,
        Option<WorldFarRing>,
        bool,
    ),
    camera: Transform,
    target: &Handle<Image>,
) -> Result<()> {
    let server = world.resource::<AssetServer>().clone();
    let materials = server.load(cooked.materials.clone());
    for spawn in cooked.spawns.iter().filter(|s| s.terrain || !only_terrain) {
        world.spawn((
            AshlarBuilding {
                building: server.load(spawn.asset.clone()),
                materials: materials.clone(),
            },
            Transform {
                translation: Vec3::from_array(spawn.translation),
                rotation: Quat::from_array(spawn.rotation).normalize(),
                scale: Vec3::splat(spawn.scale),
            },
        ));
    }
    if let Some(manifest) = &cooked.world {
        if only_terrain {
            // Every chunk's terrain, placed as streaming would place it, and
            // nothing that stands on it.
            for chunk in &terrain_chunks(dir, manifest)? {
                #[expect(clippy::cast_possible_truncation, reason = "renderer coordinates")]
                let translation = Vec3::new(
                    chunk.terrain_translation[0] as f32,
                    chunk.terrain_translation[1] as f32,
                    chunk.terrain_translation[2] as f32,
                );
                world.spawn((
                    AshlarBuilding {
                        building: server.load(chunk.terrain_asset.clone()),
                        materials: materials.clone(),
                    },
                    Transform::from_translation(translation),
                ));
            }
        } else {
            let mut streamed = AshlarWorld::new(server.load(manifest.clone()), materials)
                .with_retention(retention);
            if let Some(far) = far {
                streamed = streamed.with_far_ring(far);
            }
            world.spawn((streamed, Transform::IDENTITY));
        }
    }
    if station {
        spawn_station_sky(world, camera, target);
        return Ok(());
    }
    let dome = |mut commands: Commands,
                mut meshes: ResMut<Assets<Mesh>>,
                mut skies: ResMut<Assets<AshlarSkyMaterial>>,
                atmosphere: Res<AshlarAtmosphere>| {
        commands.spawn(sky_dome_bundle(&mut meshes, &mut skies, &atmosphere));
    };
    if let Err(error) = world.run_system_once(dome) {
        eprintln!("world-frames: no sky dome: {error}");
    }
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        bevy::camera::visibility::RenderLayers::from_layers(&[0, 7]),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            maximum_distance: 300.0,
            ..default()
        }
        .build(),
        AtmosphereKeyLight::default(),
        Transform::from_xyz(-10.0, 18.0, -14.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((
        Camera3d::default(),
        RenderTarget::Image(target.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            far: 4000.0,
            ..default()
        }),
        AtmosphereCamera::default(),
        DistanceFog::default(),
        WorldStreamOrigin,
        camera,
    ));
    Ok(())
}

/// The station's sky as the template game draws it: the space dome, a sun
/// of 1,500 lux low in the west with its shadows, no ambient, and the
/// space's environment light on the camera in place of the atmosphere and
/// its fog.
fn spawn_station_sky(world: &mut World, camera: Transform, target: &Handle<Image>) {
    let space = AshlarSpace {
        sun: Vec3::new(-0.9, 0.3, -0.2).normalize(),
        galaxy_pole: Vec3::new(0.3, 0.2, 0.93).normalize(),
        planet: Some(AshlarPlanet {
            centre: Vec3::new(0.0, -0.45, 0.89).normalize(),
            ..AshlarPlanet::default()
        }),
        ..AshlarSpace::default()
    };
    let dome = {
        let space = space.clone();
        move |mut commands: Commands,
              mut meshes: ResMut<Assets<Mesh>>,
              mut skies: ResMut<Assets<AshlarSpaceSkyMaterial>>| {
            commands.spawn(space_dome_bundle(&mut meshes, &mut skies, &space));
        }
    };
    if let Err(error) = world.run_system_once(dome) {
        eprintln!("world-frames: no space dome: {error}");
    }
    world.insert_resource(GlobalAmbientLight {
        brightness: 0.0,
        ..default()
    });
    world.spawn((
        DirectionalLight {
            illuminance: 1500.0,
            shadow_maps_enabled: true,
            ..default()
        },
        bevy::camera::visibility::RenderLayers::from_layers(&[0, 7]),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            maximum_distance: 300.0,
            ..default()
        }
        .build(),
        Transform::default().looking_to(-space.sun, Vec3::Y),
    ));
    world.spawn((
        Camera3d::default(),
        RenderTarget::Image(target.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            far: 4000.0,
            ..default()
        }),
        WorldStreamOrigin,
        camera,
    ));
    world.insert_resource(space);
}

/// The space's environment light on the camera, once the app's plugins have
/// finished: Bevy's environment map generation registers what the light
/// needs only then, and refuses a light spawned before it.
fn light_station_camera(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    space: Res<AshlarSpace>,
    cameras: Query<Entity, With<Camera3d>>,
) {
    for camera in &cameras {
        commands
            .entity(camera)
            .insert(space_environment_light(&mut images, &space, None));
    }
}

/// Every door of the station open as it spawns, the airlock's two among
/// them, and standing there at once: the walk passes through each doorway,
/// and a door still sliding would draw a room a frame late.
fn open_doors(mut joints: Query<&mut AshlarJoint, Added<AshlarJoint>>) {
    for mut joint in &mut joints {
        if joint.id.starts_with("door-") {
            joint.open();
            joint.position = joint.target;
        }
    }
}

fn begin_frame(mut harness: ResMut<Harness>) {
    let now = Instant::now();
    if let Some(ended) = harness.main_ended {
        harness.render_ms = (now - ended).as_secs_f64() * 1000.0;
    }
    harness.frame_started = Some(now);
}

/// Newly spawned chunks and assets, each counted once, and assets still
/// waiting for their files; an asset that failed ends the run.
fn census_spawns(world: &mut World) -> Result<(usize, usize, usize, usize)> {
    let chunks: Vec<Entity> = world
        .query_filtered::<Entity, (With<AshlarWorldChunk>, Without<Counted>)>()
        .iter(world)
        .collect();
    let assets: Vec<Entity> = world
        .query_filtered::<Entity, (
            With<AshlarBuilding>,
            With<ashlar_bevy::prelude::AshlarSpawned>,
            Without<Counted>,
        )>()
        .iter(world)
        .collect();
    let waiting = world
        .query_filtered::<(), (
            With<AshlarBuilding>,
            Without<ashlar_bevy::prelude::AshlarSpawned>,
        )>()
        .iter(world)
        .count();
    if let Some(failed) = world
        .query::<&ashlar_bevy::prelude::AshlarFailed>()
        .iter(world)
        .next()
    {
        bail!("an asset failed: {}", failed.0);
    }
    // A chunk's scatter arrives as an asset does: it waits for its files, and
    // the frame its tiles are built on is a spawn.
    let (scatter_built, scatter_waiting) = scatter_census::scatter_chunks(world);
    let scatter: Vec<Entity> = scatter_built
        .into_iter()
        .filter(|entity| !world.entity(*entity).contains::<Counted>())
        .collect();
    for &entity in chunks.iter().chain(&assets).chain(&scatter) {
        world.entity_mut(entity).insert(Counted);
    }
    Ok((
        chunks.len(),
        assets.len() + scatter.len(),
        waiting + scatter_waiting,
        scatter.len(),
    ))
}

/// Terrain materials in use whose splat layers are not assembled yet.
fn pending_splats(world: &mut World) -> usize {
    let used: HashSet<AssetId<AntiTilingMaterial>> = world
        .query::<&MeshMaterial3d<AntiTilingMaterial>>()
        .iter(world)
        .map(|material| material.0.id())
        .collect();
    let store = world.resource::<Assets<AntiTilingMaterial>>();
    used.iter()
        .filter(|id| {
            store
                .get(**id)
                .is_some_and(|material| material.extension.pending_splat.is_some())
        })
        .count()
}

/// Files the worlds hold that are still loading, and that have loaded; one
/// that failed ends the run.
fn held_files(world: &mut World) -> Result<(usize, usize)> {
    let server = world.resource::<AssetServer>().clone();
    let (mut loading, mut loaded) = (0, 0);
    for assets in world.query::<&AshlarWorldAssets>().iter(world) {
        for handle in assets.held() {
            match server.get_load_state(handle.id()) {
                Some(bevy::asset::LoadState::Failed(error)) => {
                    bail!("a held file failed: {error}")
                }
                Some(bevy::asset::LoadState::Loaded) => loaded += 1,
                None => {}
                Some(_) => loading += 1,
            }
        }
    }
    Ok((loading, loaded))
}

/// Whether every texture a spawned piece's material names has loaded.
fn textures_ready(world: &mut World) -> bool {
    let server = world.resource::<AssetServer>().clone();
    let mut handles = HashSet::new();
    for material in world
        .query::<&MeshMaterial3d<AntiTilingMaterial>>()
        .iter(world)
    {
        handles.insert(material.0.id());
    }
    let store = world.resource::<Assets<AntiTilingMaterial>>();
    handles.iter().all(|id| {
        store.get(*id).is_none_or(|material| {
            [
                &material.base.base_color_texture,
                &material.base.normal_map_texture,
                &material.base.metallic_roughness_texture,
            ]
            .into_iter()
            .flatten()
            .all(|image| {
                server.get_load_state(image.id()).is_none()
                    || server.is_loaded_with_dependencies(image.id())
            })
        })
    })
}

/// Sum of every top-level pass's latest GPU time, in milliseconds.
fn gpu_now(world: &World, passes: &mut BTreeMap<String, (f64, usize)>, record: bool) -> f64 {
    let mut total = 0.0;
    for diagnostic in world.resource::<DiagnosticsStore>().iter() {
        let path = diagnostic.path().as_str();
        let Some(pass) = path
            .strip_prefix("render/")
            .and_then(|rest| rest.strip_suffix("/elapsed_gpu"))
        else {
            continue;
        };
        if pass.contains('/') {
            continue;
        }
        let Some(value) = diagnostic.measurement().map(|m| m.value) else {
            continue;
        };
        total += value;
        if record {
            let entry = passes.entry(pass.to_owned()).or_default();
            entry.0 += value;
            entry.1 += 1;
        }
    }
    total
}

fn step(world: &mut World) {
    if let Err(error) = try_step(world) {
        eprintln!("world-frames: {error:#}");
        world.write_message(AppExit::error());
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the run's state machine, one phase per arm"
)]
fn try_step(world: &mut World) -> Result<()> {
    let now = Instant::now();
    let (chunks, assets, waiting, scatter_built) = census_spawns(world)?;
    let scatter_draws = world
        .get_resource::<scatter_census::ScatterDraws>()
        .map_or(0, |draws| draws.last().iter().sum());
    let (held, held_loaded) = held_files(world)?;
    let splats = pending_splats(world);
    let images = world.resource::<Assets<Image>>().len();
    let compiling = world
        .resource::<WaitingPipelines>()
        .0
        .load(Ordering::Relaxed);
    let mut harness = world.resource_mut::<Harness>();
    let main_ms = harness
        .frame_started
        .map_or(0.0, |started| (now - started).as_secs_f64() * 1000.0);
    let frame_ms = harness
        .main_ended
        .map_or(0.0, |ended| (now - ended).as_secs_f64() * 1000.0);
    harness.main_ended = Some(now);
    let segment = harness.args.segments[harness.segment];
    let phase = harness.phase;
    let landed = held_loaded > harness.held_loaded;
    harness.held_loaded = held_loaded;
    let arrived = chunks == 0
        && assets == 0
        && waiting == 0
        && held == 0
        && !landed
        && compiling == 0
        && images == harness.images;
    let quiet_now = arrived && splats == 0;
    harness.images = images;
    let render_ms = harness.render_ms;
    let sample = Sample {
        frame_ms,
        main_ms,
        render_ms,
        gpu_ms: 0.0,
        chunks,
        assets,
        scatter_built,
        scatter_draws,
        compiling,
        landed,
        busy: !quiet_now,
    };
    match phase {
        Phase::Settling => {
            harness.settle.push(sample);
            harness.quiet = if quiet_now { harness.quiet + 1 } else { 0 };
            harness.splat_stuck = if arrived && splats > 0 {
                harness.splat_stuck + 1
            } else {
                0
            };
            ensure!(
                harness.splat_stuck < SPLAT_STUCK,
                "segment {}: {splats} terrain materials kept unassembled splat layers for \
                 {SPLAT_STUCK} frames after everything else arrived; the terrain draws white",
                segment.name()
            );
            harness.settle_frames += 1;
            if harness.settle_frames.is_multiple_of(600) {
                eprintln!(
                    "{}: settling for {} frames: {chunks} chunks and {assets} assets spawned, \
                     {waiting} assets, {held} held files and {compiling} pipelines waiting, \
                     {splats} splat materials pending, {images} images",
                    segment.name(),
                    harness.settle_frames
                );
            }
            ensure!(
                harness.settle_started.elapsed() < SETTLE_BUDGET,
                "segment {} did not settle in {}s ({waiting} assets waiting)",
                segment.name(),
                SETTLE_BUDGET.as_secs()
            );
            let need = if harness.loaded_s.is_none() {
                SETTLE_FIRST
            } else {
                SETTLE
            };
            if harness.quiet < need || (segment != Segment::Fly && !textures_ready(world)) {
                return Ok(());
            }
            let mut harness = world.resource_mut::<Harness>();
            if harness.loaded_s.is_none() {
                harness.loaded_s = Some(harness.started.elapsed().as_secs_f64());
            }
            if segment.moves() {
                harness.phase = Phase::Measuring;
                harness.samples.clear();
                harness.passes.clear();
                return Ok(());
            }
            harness.phase = Phase::Shooting;
            // The first picture of a run comes back black while the capture's
            // own pipeline compiles, so the first view takes two and keeps the
            // second.
            harness.reshoot = harness.shots.load(Ordering::SeqCst) == 0;
            harness.shots_wanted = harness.shots.load(Ordering::SeqCst) + 1;
            request_shot(world, segment)?;
        }
        Phase::Shooting => {
            if harness.shots.load(Ordering::SeqCst) >= harness.shots_wanted
                && std::mem::take(&mut harness.reshoot)
            {
                harness.shots_wanted += 1;
                request_shot(world, segment)?;
            } else if harness.shots.load(Ordering::SeqCst) >= harness.shots_wanted {
                harness.phase = Phase::Measuring;
                harness.samples.clear();
                harness.passes.clear();
            }
        }
        Phase::Measuring => {
            let mut passes = std::mem::take(&mut harness.passes);
            let gpu_ms = gpu_now(world, &mut passes, true);
            let mut harness = world.resource_mut::<Harness>();
            harness.passes = passes;
            harness.samples.push(Sample { gpu_ms, ..sample });
            let want = match segment {
                Segment::Fly => harness.args.fly_frames,
                Segment::Walk => harness.path.walk_frames(),
                _ => harness.args.frames,
            };
            let done = harness.samples.len();
            if segment.moves() {
                #[expect(clippy::cast_precision_loss, reason = "a frame count")]
                let t = (done as f32 / (want - 1) as f32).min(1.0);
                let transform = if segment == Segment::Walk {
                    harness.path.walk(t)
                } else {
                    harness.path.fly(t)
                };
                move_camera(world, transform);
            }
            if done < want {
                return Ok(());
            }
            report(world)?;
            let mut harness = world.resource_mut::<Harness>();
            harness.segment += 1;
            if harness.segment == harness.args.segments.len() {
                world.write_message(AppExit::Success);
                return Ok(());
            }
            let next = harness.args.segments[harness.segment];
            let transform = harness.path.view(next);
            harness.phase = Phase::Settling;
            harness.quiet = 0;
            harness.settle_frames = 0;
            harness.settle.clear();
            harness.splat_stuck = 0;
            harness.settle_started = Instant::now();
            move_camera(world, transform);
        }
    }
    Ok(())
}

/// Save a picture of what the camera sees to `--shots`.
fn request_shot(world: &mut World, segment: Segment) -> Result<()> {
    let harness = world.resource::<Harness>();
    let shots = Arc::clone(&harness.shots);
    let file = harness.args.shots.join(format!(
        "{}{}{}-{}.png",
        harness.args.scene,
        if harness.args.label.is_empty() {
            String::new()
        } else {
            format!("-{}", slug(&harness.args.label))
        },
        if harness.args.only_terrain {
            "-terrain"
        } else {
            ""
        },
        segment.name()
    ));
    let target = harness.target.clone();
    std::fs::create_dir_all(&harness.args.shots)?;
    world
        .spawn(Screenshot::image(target))
        .observe(move |event: On<ScreenshotCaptured>| {
            let saved = event
                .image
                .clone()
                .try_into_dynamic()
                .map_err(anyhow::Error::from)
                .and_then(|image| image.to_rgb8().save(&file).map_err(anyhow::Error::from));
            match saved {
                Ok(()) => eprintln!("saved {}", file.display()),
                Err(error) => eprintln!("saving {} failed: {error:#}", file.display()),
            }
            shots.fetch_add(1, Ordering::SeqCst);
        });
    Ok(())
}

fn move_camera(world: &mut World, transform: Transform) {
    let cameras: Vec<Entity> = world
        .query_filtered::<Entity, With<Camera3d>>()
        .iter(world)
        .collect();
    for camera in cameras {
        world.entity_mut(camera).insert(transform);
    }
}

/// The `q` quantile of `values`, as `stats` takes it; zero for none.
fn percentile(values: impl Iterator<Item = f64>, q: f64) -> f64 {
    let mut sorted: Vec<f64> = values.collect();
    sorted.sort_by(f64::total_cmp);
    if sorted.is_empty() {
        return 0.0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "an index into a short sorted list"
    )]
    let at = ((q * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1);
    sorted[at]
}

fn stats(values: impl Iterator<Item = f64>) -> String {
    let mut sorted: Vec<f64> = values.collect();
    sorted.sort_by(f64::total_cmp);
    if sorted.is_empty() {
        return "null".into();
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "an index into a short sorted list"
    )]
    let at =
        |q: f64| sorted[((q * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1)];
    #[expect(clippy::cast_precision_loss, reason = "a mean of frame times")]
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    format!(
        "{{\"median\":{:.3},\"p95\":{:.3},\"max\":{:.3},\"mean\":{:.3}}}",
        at(0.5),
        at(0.95),
        sorted[sorted.len() - 1],
        mean
    )
}

/// What this view draws: entities, pieces by level, distinct meshes and
/// materials, and the GPU's triangle counts.
fn census(world: &mut World) -> String {
    let eye = world
        .query_filtered::<&GlobalTransform, With<Camera3d>>()
        .iter(world)
        .next()
        .map_or(Vec3::ZERO, GlobalTransform::translation);
    let scatter = scatter_census::census(world, eye);
    let entities = world.query::<()>().iter(world).count();
    let mut levels: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut meshes = HashSet::new();
    let mut materials = HashSet::new();
    let mut query = world.query::<(
        &AshlarPiece,
        &ViewVisibility,
        Option<&Mesh3d>,
        Option<&MeshMaterial3d<AntiTilingMaterial>>,
    )>();
    for (piece, visibility, mesh, material) in query.iter(world) {
        let entry = levels.entry(piece.level).or_default();
        entry.0 += 1;
        if !visibility.get() {
            continue;
        }
        entry.1 += 1;
        if let Some(mesh) = mesh {
            meshes.insert(mesh.0.id());
        }
        if let Some(material) = material {
            materials.insert(material.0.id());
        }
    }
    let visible_meshes = world
        .query::<(&ViewVisibility, &Mesh3d)>()
        .iter(world)
        .filter(|(v, _)| v.get())
        .count();
    let chunks = world
        .query_filtered::<(), With<AshlarWorldChunk>>()
        .iter(world)
        .count();
    let mut levels_json = String::from("[");
    for (level, (spawned, visible)) in &levels {
        if levels_json.len() > 1 {
            levels_json.push(',');
        }
        let _ = write!(
            levels_json,
            "{{\"level\":{level},\"spawned\":{spawned},\"visible\":{visible}}}"
        );
    }
    levels_json.push(']');
    let store = world.resource::<DiagnosticsStore>();
    let triangles = |pass: &str| {
        store
            .iter()
            .find(|d| d.path().as_str() == format!("render/{pass}/clipper_invocations"))
            .and_then(bevy::diagnostic::Diagnostic::average)
            .unwrap_or(0.0)
    };
    format!(
        "\"entities\":{entities},\"chunks\":{chunks},\"pieces\":{levels_json},\
         \"visible_mesh_entities\":{visible_meshes},\"visible_distinct_meshes\":{},\
         \"visible_distinct_materials\":{},\"main_pass_triangles\":{:.0},\
         \"prepass_triangles\":{:.0},{scatter}",
        meshes.len(),
        materials.len(),
        triangles("main_opaque_pass_3d"),
        triangles("early prepass"),
    )
}

/// The worst frame from a spawn or a held file landing until the second frame
/// after the scene is quiet again, with its index, and how many frames spawned.
///
/// The second quiet frame, because a frame's time ends with the main world
/// and starts with the render world of the frame before it.
fn worst_hitch(samples: &[Sample]) -> (Option<(f64, usize)>, usize) {
    let mut hitch: Option<(f64, usize)> = None;
    let mut spawn_frames = 0;
    // Quiet frames seen since the last spawn, or `None` outside a window.
    let mut window: Option<usize> = None;
    for (index, sample) in samples.iter().enumerate() {
        let spawned = sample.chunks + sample.assets > 0;
        if spawned {
            spawn_frames += 1;
        }
        if spawned || sample.landed {
            window = Some(0);
        }
        let Some(quiet) = window else {
            continue;
        };
        if hitch.is_none_or(|(ms, _)| sample.frame_ms > ms) {
            hitch = Some((sample.frame_ms, index));
        }
        let quiet = if sample.busy { 0 } else { quiet + 1 };
        window = (quiet < 2).then_some(quiet);
    }
    (hitch, spawn_frames)
}

/// The worst frame on which a scatter chunk's tiles were built, or the frame
/// after it, where the render world uploads them; `None` when none was built.
fn scatter_build_worst(samples: &[Sample]) -> Option<f64> {
    samples
        .iter()
        .enumerate()
        .filter(|(_, sample)| sample.scatter_built > 0)
        .map(|(index, sample)| {
            samples
                .get(index + 1)
                .map_or(sample.frame_ms, |next| sample.frame_ms.max(next.frame_ms))
        })
        .reduce(f64::max)
}

fn report(world: &mut World) -> Result<()> {
    let census = census(world);
    let splats_at_end = pending_splats(world);
    let harness = world.resource::<Harness>();
    let segment = harness.args.segments[harness.segment];
    let samples = &harness.samples;
    let (hitch, spawn_frames) = worst_hitch(samples);
    let mut passes = String::from("{");
    for (pass, (sum, count)) in &harness.passes {
        if passes.len() > 1 {
            passes.push(',');
        }
        #[expect(clippy::cast_precision_loss, reason = "a frame count")]
        let mean = sum / *count as f64;
        let _ = write!(passes, "\"{pass}\":{mean:.4}");
    }
    passes.push('}');
    let transform = harness.path.view(segment);
    let line = format!(
        "{{\"label\":\"{}\",\"scene\":\"{}\",\"segment\":\"{}\",\"size\":\"{}x{}\",\
         \"only_terrain\":{},\"wind\":{},\"loaded_s\":{:.2},\"frames\":{},\
         \"eye_at_start\":[{:.1},{:.1},{:.1}],\
         \"frame_ms\":{},\"main_ms\":{},\"render_ms\":{},\"gpu_ms\":{},\"gpu_passes\":{passes},\
         \"chunk_spawns\":{},\"max_chunk_spawns_in_a_frame\":{},\"asset_spawns\":{},\
         \"spawn_frames\":{spawn_frames},\"worst_hitch_ms\":{},\"worst_hitch_frame\":{},\
         \"max_frame_ms\":{:.3},\"p95_ms\":{:.3},\"max_ms\":{:.3},\"settle_frames\":{},\"settle_max_ms\":{:.3},\
         \"retention\":\"{:?}\",\"pending_splat_at_end\":{splats_at_end},\
         \"scatter_on\":{},\"scatter_builds\":{},\"scatter_build_worst_ms\":{},\
         \"scatter_settle_builds\":{},\"scatter_settle_build_worst_ms\":{},\
         \"scatter_draws_max\":{},\"water_on\":{},{census}}}\n",
        harness.args.label,
        harness.args.scene,
        segment.name(),
        harness.args.size.x,
        harness.args.size.y,
        harness.args.only_terrain,
        !harness.args.still,
        harness.loaded_s.unwrap_or_default(),
        samples.len(),
        transform.translation.x,
        transform.translation.y,
        transform.translation.z,
        stats(samples.iter().map(|s| s.frame_ms)),
        stats(samples.iter().map(|s| s.main_ms)),
        stats(samples.iter().map(|s| s.render_ms)),
        stats(samples.iter().map(|s| s.gpu_ms)),
        samples.iter().map(|s| s.chunks).sum::<usize>(),
        samples.iter().map(|s| s.chunks).max().unwrap_or(0),
        samples.iter().map(|s| s.assets).sum::<usize>(),
        hitch.map_or_else(|| "null".to_owned(), |(ms, _)| format!("{ms:.3}")),
        hitch.map_or_else(|| "null".to_owned(), |(_, index)| index.to_string()),
        samples.iter().map(|s| s.frame_ms).fold(0.0, f64::max),
        percentile(samples.iter().map(|s| s.frame_ms), 0.95),
        samples.iter().map(|s| s.frame_ms).fold(0.0, f64::max),
        harness.settle.len(),
        harness
            .settle
            .iter()
            .skip(1)
            .map(|s| s.frame_ms)
            .fold(0.0, f64::max),
        harness.args.retention.unwrap_or_default(),
        [SETTLEMENT, STATION].contains(&harness.args.scene.as_str()) && !harness.args.no_scatter,
        samples.iter().map(|s| s.scatter_built).sum::<usize>(),
        scatter_build_worst(samples).map_or_else(|| "null".to_owned(), |ms| format!("{ms:.3}")),
        harness
            .settle
            .iter()
            .map(|s| s.scatter_built)
            .sum::<usize>(),
        scatter_build_worst(&harness.settle)
            .map_or_else(|| "null".to_owned(), |ms| format!("{ms:.3}")),
        samples.iter().map(|s| s.scatter_draws).max().unwrap_or(0),
        harness.water_on,
    );
    print!("{line}");
    if let Some(path) = &harness.args.frames_log {
        write_frames_log(path, harness, segment)?;
    }
    if let Some(parent) = harness.args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&harness.args.out)?
        .write_all(line.as_bytes())?;
    Ok(())
}

/// Append the settling and the measured frames of a segment to `--frames-log`.
fn write_frames_log(path: &Path, harness: &Harness, segment: Segment) -> Result<()> {
    let mut text = String::new();
    let settle = format!("settle-{}", segment.name());
    let frames = harness
        .settle
        .iter()
        .enumerate()
        .map(|(index, sample)| (settle.as_str(), index, sample))
        .chain(
            harness
                .samples
                .iter()
                .enumerate()
                .map(|(index, sample)| (segment.name(), index, sample)),
        );
    for (name, index, sample) in frames {
        let _ = writeln!(
            text,
            "{}\t{}\t{name}\t{index}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{}\t{}\t{}",
            harness.args.label,
            harness.args.scene,
            sample.frame_ms,
            sample.main_ms,
            sample.render_ms,
            sample.gpu_ms,
            sample.chunks,
            sample.assets,
            u8::from(sample.busy),
            sample.scatter_built,
            sample.compiling
        );
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(frame_ms: f64, assets: usize, landed: bool, busy: bool) -> Sample {
        Sample {
            frame_ms,
            assets,
            landed,
            busy,
            ..Sample::default()
        }
    }

    #[test]
    fn a_hitch_window_runs_from_an_arrival_to_the_second_quiet_frame() {
        let samples = [
            frame(30.0, 0, false, false),
            // A spawn, two busy frames, then quiet: the window ends on index 5.
            frame(5.0, 3, false, true),
            frame(6.0, 0, false, true),
            frame(18.0, 0, false, true),
            frame(4.0, 0, false, false),
            frame(9.0, 0, false, false),
            frame(25.0, 0, false, false),
        ];
        let (hitch, spawns) = worst_hitch(&samples);
        assert_eq!(
            hitch,
            Some((18.0, 3)),
            "a frame before the spawn and one after the window do not count"
        );
        assert_eq!(spawns, 1);

        // A held file landing opens a window as a spawn does, and is not a spawn.
        let samples = [frame(4.0, 0, true, true), frame(21.0, 0, false, false)];
        assert_eq!(worst_hitch(&samples), (Some((21.0, 1)), 0));
        assert_eq!(worst_hitch(&[frame(40.0, 0, false, false)]), (None, 0));
    }
}
