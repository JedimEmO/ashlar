//! A measurement spike for ADR 0037: what a frame costs when one plant is
//! drawn a thousand, ten thousand and a hundred thousand times, three ways.
//!
//! `scatter-spike --mode entities|binned|instanced --count N [--tile METRES]
//!  [--area METRES] [--scale S] [--level L] [--frames N] [--size WxH]
//!  [--no-indirect] [--shadows] [--label TEXT] [--out FILE] [--shots DIR]`
//!
//! - `entities`: every plant an `AshlarBuilding` root of one cooked oak, the
//!   roots of a tile under one parent, as `spawn_chunk_hierarchy` spawns a
//!   scattered prop. Each root grows a child per piece per level, drawn in
//!   ashlar's own material with its level ranges.
//! - `binned`: every plant one entity with a `Mesh3d`, one shared
//!   `StandardMaterial` and a `Transform`. No hierarchy and no ranges.
//! - `instanced`: one entity per tile of `--tile` metres, holding its plants
//!   as 16 bytes each (position, yaw, scale) in an instance buffer, drawn by
//!   one instanced draw in a pipeline of the spike's own
//!   (`scatter-spike.wesl`). The tile carries the box around its plants, so
//!   Bevy culls it against the frustum.
//!
//! `scatter-spike --mode world [--baseline] [--hide N] [--thin FROM,TO,KEEP]
//!  [--prepass] [--still] [--freeze] [--tile-cells N] [--min-tile METRES]
//!  [--no-ground-cover] [--views LIST] [--cover-thin FROM,TO,KEEP]
//!  [--cover-reach FROM,END] [--cover-tile METRES] [--cover-shadows]
//!  [--cover-plain] [--impostors] [--last-mesh-level]
//!  [--handover BAND,DISSOLVE] [--upright] [--dolly FRAMES,EVERY]` draws a cooked world in place of the one plant: a
//! river valley of three by three chunks of 64 m with a stratum of trees (oak
//! and birch on a 4 m lattice), one of understory (shrub and fern on a 1 m
//! lattice) and one of ground cover (a meadow tuft and a tall dry tuft on a
//! 0.35 m lattice, on turf, off steep slopes), cooked through
//! `Content::write_world` into `target/landscape/scatter-world-grass/` and
//! streamed by `AshlarWorld`. `--no-ground-cover` draws the valley without
//! the third stratum, cooked into `target/landscape/scatter-world/`. Its scatter
//! files are drawn by `ashlar_bevy::scatter::ScatterPlugin`, or with
//! `--baseline` as one `AshlarBuilding` a point, the ground cover left out.
//! `--hide N` hides the N trees
//! nearest the first view before its picture. `--thin` thins the understory.
//! `--prepass` gives the camera a depth and motion-vector prepass, and
//! `--still` stops the wind so two runs can be compared plant for plant, and
//! `--freeze` holds the clock at zero, so the wind bends two runs alike.
//! `--tile-cells` and `--min-tile` set the side of a scatter tile, which is 8
//! cells of its stratum and at least 32 m unless they say otherwise.
//! The ground cover is drawn by `ScatterLayerSettings::ground_cover()`;
//! `--cover-thin`, `--cover-reach`, `--cover-tile` and `--cover-shadows`
//! change one of its numbers each, and `--cover-plain` gives every tuft the
//! same strip of its texture. `--views` names the views to hold, in order,
//! from `edge`, `above`, `ground`, `low` and `slope`.
//!
//! `--impostors` draws a third valley, cooked into
//! `target/landscape/scatter-world-impostor/`: the one with ground cover, whose
//! oak and birch end their mesh levels at 12 m, 24 m and 40 m and are an
//! impostor from there, baked as the integration template bakes its trees'.
//! `--last-mesh-level` draws them with `FarLevels::LastMeshLevel`, the last
//! mesh level in place of the impostor.
//! `--handover` sets how plants change level: the part of a boundary's
//! distance its band of mixed plants is spread over, and the part a plant
//! dissolves across; `0,0` changes every plant at the boundary, at once.
//! `--upright` stands the grass and the ferns straight up, where they
//! otherwise lean to the slope under them.
//!
//! `--dolly FRAMES,EVERY` holds the `ground` view alone and then walks the
//! camera forward from it for `FRAMES` frames at 1.4 m a second, 1.7 m above
//! the terrain, saving a picture every `EVERY` frames into a folder named
//! after the run, with a line a picture in `dolly.jsonl` beside them: how many
//! plants of each stratum are at each level, and how many changed level since
//! the picture before and in how many tiles.
//!
//! The oak is `TreeSpec::broadleaf("spike:oak", 7)`. `entities` cooks it into
//! `target/landscape/spike-content/` with its two materials and draws
//! whatever level each plant's distance asks for. The other two modes
//! generate the same prop in the process and draw level `--level` (1 by
//! default) at every distance: its wood and its leaves joined into one mesh,
//! and the two materials' base colours side by side in one texture, the
//! leaves on the left half and the bark on the right.
//!
//! The plants stand on a jittered grid over a square of `--area` metres
//! centred on the origin; by default the square holds one plant per 4 m^2.
//! Each is scaled by `--scale` (0.4 by default, a 3.8 m sapling) times
//! 0.75 to 1.25.
//!
//! Each held view is timed after the scene settles and a picture is
//! saved: `edge` stands at the middle of the square's +Z edge 1.7 m up and
//! looks level across it, `above` stands over the same point 40 m up and
//! looks 45 degrees down across the square. The world mode has three more. Two
//! are in the valley's most open stretch of turf: `ground` stands 1.7 m up and
//! looks a little down across it, and `low` stands 0.5 m up and looks level
//! through the grass. `slope` stands 0.6 m up beside the steepest turf that
//! still grows grass and looks along the hillside, so the slope crosses the
//! picture and a tuft's foot shows against it. One JSON line per view is
//! appended to `--out`. The harness is `world-frames`' own: no pipelined
//! rendering, so a frame is the main world's schedules and then the render
//! world's, a fixed sixtieth of a second a frame, and GPU time the sum of the
//! top-level passes' `elapsed_gpu`.
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write as _,
    io::Write as _,
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context as ContextExt, Result, bail, ensure};
use ashlar::{
    CookedBuilding, LodPolicy, MaterialLibrary, Surface,
    prop::Prop,
    scatter::{ScatterFile, ScatterId},
    world::WorldManifest,
};
use ashlar_bevy::{
    anti_tiling::AntiTilingMaterial,
    prelude::{
        AshlarBuilding, AshlarChunkReady, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawned,
        AshlarWind, AshlarWorld, AshlarWorldChunk,
    },
    scatter as runtime,
};
use ashlar_content::{Content, LIBRARY_FILE, WORLD_FILE};
use ashlar_organic::{GrassSpec, TreeSpec, generate_tree};
use ashlar_showcase as showcase;
use ashlar_world::{
    GeneratedWorld, ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum, WorldBiome,
    WorldPropArchetype, WorldSpec, generate_world,
};
use bevy::{
    app::ScheduleRunnerPlugin,
    asset::RenderAssetUsages,
    camera::{
        RenderTarget,
        primitives::Aabb,
        visibility::{NoAutoAabb, NoFrustumCulling},
    },
    core_pipeline::{
        core_3d::{AlphaMask3d, Opaque3d, Transparent3d, TransparentSortingInfo3d},
        prepass::{DepthPrepass, MotionVectorPrepass},
    },
    diagnostic::DiagnosticsStore,
    ecs::{
        query::QueryItem,
        system::{
            SystemParamItem,
            lifetimeless::{Read, SRes},
        },
    },
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexBufferLayout},
    pbr::{
        MeshPipeline, MeshPipelineKey, MeshPipelineSystems, RenderMeshInstances, SetMeshBindGroup,
        SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup, ViewKeyCache,
    },
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        batching::NoAutomaticBatching,
        diagnostic::RenderDiagnosticsPlugin,
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        mesh::{RenderMesh, RenderMeshBufferInfo, allocator::MeshAllocator},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_asset::RenderAssets,
        render_phase::{
            AddRenderCommand, DrawFunctions, PhaseItem, PhaseItemExtraIndex, RenderCommand,
            RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewBinnedRenderPhases,
            ViewSortedRenderPhases,
        },
        render_resource::{
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
            BufferInitDescriptor, BufferUsages, CachedPipelineState, Extent3d, PipelineCache,
            RenderPipelineDescriptor, SamplerBindingType, ShaderStages, SpecializedMeshPipeline,
            SpecializedMeshPipelineError, SpecializedMeshPipelines, TextureDimension,
            TextureFormat, TextureSampleType, VertexAttribute, VertexFormat, VertexStepMode,
            binding_types,
        },
        renderer::RenderDevice,
        sync_component::SyncComponent,
        sync_world::MainEntity,
        texture::GpuImage,
        view::{
            ExtractedView, NoIndirectDrawing,
            screenshot::{Screenshot, ScreenshotCaptured},
        },
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The cooked oak, relative to the content directory.
const TREE: &str = "props/spike-oak.ashlar";

/// Bake and cook threads, bounded for this machine.
const THREADS: Option<NonZeroUsize> = NonZeroUsize::new(3);

/// Towards the sun. `TO_SUN` in `scatter-spike.wesl` is this, normalised.
const SUN: Vec3 = Vec3::new(0.5, 0.9, 0.7);

/// The alpha below which a leaf card is cut: the foliage definition's own.
const CUTOFF: f32 = 0.42;

/// Frames without anything arriving before a view counts as settled; more
/// for the first, which also compiles pipelines.
const SETTLE_FIRST: usize = 90;
const SETTLE: usize = 30;

/// The longest the scene may take to load or settle before the run fails.
const SETTLE_BUDGET: Duration = Duration::from_mins(30);

fn target() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
}

// ---------------------------------------------------------------------------
// Arguments

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Entities,
    Binned,
    Instanced,
    World,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Entities => "entities",
            Self::Binned => "binned",
            Self::Instanced => "instanced",
            Self::World => "world",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Edge,
    Above,
    Ground,
    Low,
    Slope,
}

/// Where the views stand.
#[derive(Clone, Copy, Debug, Default)]
struct Stands {
    /// Height of the ground under `edge` and `above`.
    edge: f32,
    /// The ground under `ground` and under `low`, in the valley's most open
    /// turf; `None` outside the world mode.
    open: Option<[Vec3; 2]>,
    /// The eye of `slope` and what it looks at.
    slope: Option<[Vec3; 2]>,
}

impl View {
    /// The views every mode holds.
    const BOTH: [Self; 2] = [Self::Edge, Self::Above];
    /// The views of the world mode.
    const WORLD: [Self; 5] = [
        Self::Edge,
        Self::Above,
        Self::Ground,
        Self::Low,
        Self::Slope,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Edge => "edge",
            Self::Above => "above",
            Self::Ground => "ground",
            Self::Low => "low",
            Self::Slope => "slope",
        }
    }

    fn named(name: &str) -> Result<Self> {
        Self::WORLD
            .into_iter()
            .find(|view| view.name() == name)
            .with_context(|| format!("--views wants edge, above, ground, low or slope, not {name}"))
    }

    /// Where the camera stands for a square of `area` metres.
    fn transform(self, area: f32, stands: &Stands) -> Transform {
        let half = area * 0.5;
        let [ground, low] = stands.open.unwrap_or([Vec3::ZERO; 2]);
        match self {
            Self::Edge => {
                Transform::from_xyz(0.0, stands.edge + 1.7, half).looking_to(Vec3::NEG_Z, Vec3::Y)
            }
            Self::Above => Transform::from_xyz(0.0, stands.edge + 40.0, half)
                .looking_to(Vec3::new(0.0, -1.0, -1.0).normalize(), Vec3::Y),
            Self::Ground => Transform::from_translation(ground + Vec3::Y * 1.7)
                .looking_to(Vec3::new(0.0, -0.16, -1.0).normalize(), Vec3::Y),
            Self::Low => {
                Transform::from_translation(low + Vec3::Y * 0.5).looking_to(Vec3::NEG_Z, Vec3::Y)
            }
            Self::Slope => {
                let [eye, at] = stands.slope.unwrap_or([Vec3::Z, Vec3::ZERO]);
                Transform::from_translation(eye).looking_at(at, Vec3::Y)
            }
        }
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag of the command line each"
)]
struct Args {
    mode: Mode,
    count: usize,
    tile: f32,
    area: f32,
    scale: f32,
    level: usize,
    frames: usize,
    size: UVec2,
    no_indirect: bool,
    shadows: bool,
    label: String,
    out: PathBuf,
    shots: PathBuf,
    /// `world`: draw every point as an `AshlarBuilding` and not as scatter.
    baseline: bool,
    /// `world`: how many of the trees nearest the first view to hide.
    hide: usize,
    /// `world`: the understory's thinning, as from, to and keep.
    thin: Option<[f32; 3]>,
    /// `world`: a depth and motion-vector prepass on the camera.
    prepass: bool,
    /// `world`: no wind.
    still: bool,
    /// The clock stands at zero, so the wind bends every run alike.
    freeze: bool,
    /// `world`: a scatter tile's side in cells of its stratum, and its
    /// shortest side in metres, where the run names them.
    tile_cells: Option<f32>,
    min_tile: Option<f32>,
    /// `world`: the valley without its ground cover.
    no_ground_cover: bool,
    /// The views held, in order.
    views: Vec<View>,
    /// `world`: the ground cover's thinning, reach and shortest tile where
    /// the run names them, whether it casts shadows, and whether every tuft
    /// reads the same strip of its texture.
    cover_thin: Option<[f32; 3]>,
    cover_reach: Option<[f32; 2]>,
    cover_tile: Option<f32>,
    cover_shadows: bool,
    cover_plain: bool,
    /// `world`: the valley whose trees end in an impostor.
    impostors: bool,
    /// `world`: `FarLevels::LastMeshLevel` in place of impostors.
    last_mesh_level: bool,
    /// `world`: the band and the dissolve of a change of level.
    handover: Option<[f32; 2]>,
    /// `world`: grass and ferns stand straight up on a slope.
    upright: bool,
    /// `world`: frames to walk forward from the `ground` view, and how many
    /// frames lie between two pictures.
    dolly: Option<[usize; 2]>,
}

/// `--flag A,B,..` as `N` numbers.
fn numbers<const N: usize>(text: &str, flag: &str) -> Result<[f32; N]> {
    let parts: Vec<f32> = text
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .with_context(|| format!("{flag} wants {N} numbers"))?;
    parts
        .try_into()
        .map_err(|_| anyhow::anyhow!("{flag} wants {N} numbers"))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a plant count of at most a few hundred thousand"
)]
#[expect(clippy::too_many_lines, reason = "one arm a flag of the command line")]
fn parse() -> Result<Args> {
    let mut mode = None;
    let mut area = None;
    let (mut out, mut shots) = (None, None);
    let mut args = Args {
        mode: Mode::Entities,
        count: 1000,
        tile: 64.0,
        area: 0.0,
        scale: 0.4,
        level: 1,
        frames: 240,
        size: UVec2::new(1280, 800),
        no_indirect: false,
        shadows: false,
        label: String::new(),
        out: target().join("landscape/scatter-spike.jsonl"),
        shots: target().join("landscape/spike-shots"),
        baseline: false,
        hide: 0,
        thin: None,
        prepass: false,
        still: false,
        freeze: false,
        tile_cells: None,
        min_tile: None,
        no_ground_cover: false,
        views: Vec::new(),
        cover_thin: None,
        cover_reach: None,
        cover_tile: None,
        cover_shadows: false,
        cover_plain: false,
        impostors: false,
        last_mesh_level: false,
        handover: None,
        upright: false,
        dolly: None,
    };
    let mut all = std::env::args().skip(1);
    while let Some(flag) = all.next() {
        let mut value = || all.next().with_context(|| format!("{flag} wants a value"));
        match flag.as_str() {
            "--mode" => {
                mode = Some(match value()?.as_str() {
                    "entities" => Mode::Entities,
                    "binned" => Mode::Binned,
                    "instanced" => Mode::Instanced,
                    "world" => Mode::World,
                    other => {
                        bail!("--mode wants entities, binned, instanced or world, not {other}")
                    }
                });
            }
            "--count" => args.count = value()?.parse()?,
            "--tile" => args.tile = value()?.parse()?,
            "--area" => area = Some(value()?.parse()?),
            "--scale" => args.scale = value()?.parse()?,
            "--level" => args.level = value()?.parse()?,
            "--frames" => args.frames = value()?.parse()?,
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').context("--size wants WxH")?;
                args.size = UVec2::new(w.parse()?, h.parse()?);
            }
            "--no-indirect" => args.no_indirect = true,
            "--shadows" => args.shadows = true,
            "--label" => args.label = value()?,
            "--out" => out = Some(PathBuf::from(value()?)),
            "--shots" => shots = Some(PathBuf::from(value()?)),
            "--baseline" => args.baseline = true,
            "--hide" => args.hide = value()?.parse()?,
            "--thin" => args.thin = Some(numbers(&value()?, "--thin")?),
            "--no-ground-cover" => args.no_ground_cover = true,
            "--views" => {
                args.views = value()?
                    .split(',')
                    .map(View::named)
                    .collect::<Result<_>>()?;
            }
            "--cover-thin" => args.cover_thin = Some(numbers(&value()?, "--cover-thin")?),
            "--cover-reach" => args.cover_reach = Some(numbers(&value()?, "--cover-reach")?),
            "--cover-tile" => args.cover_tile = Some(value()?.parse()?),
            "--cover-shadows" => args.cover_shadows = true,
            "--cover-plain" => args.cover_plain = true,
            "--impostors" => args.impostors = true,
            "--last-mesh-level" => args.last_mesh_level = true,
            "--handover" => args.handover = Some(numbers(&value()?, "--handover")?),
            "--upright" => args.upright = true,
            "--dolly" => {
                let [frames, every] = numbers::<2>(&value()?, "--dolly")?;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "frame counts typed as whole numbers"
                )]
                let counts = [frames.max(1.0) as usize, every.max(1.0) as usize];
                args.dolly = Some(counts);
            }
            "--prepass" => args.prepass = true,
            "--still" => args.still = true,
            "--freeze" => args.freeze = true,
            "--tile-cells" => args.tile_cells = Some(value()?.parse()?),
            "--min-tile" => args.min_tile = Some(value()?.parse()?),
            other => bail!("unknown option {other}"),
        }
    }
    args.mode = mode.context("--mode wants entities, binned, instanced or world")?;
    if args.mode == Mode::World {
        args.out = target().join("landscape/scatter-world.jsonl");
        args.shots = target().join("landscape/scatter-world-shots");
    }
    if args.views.is_empty() {
        args.views = match args.mode {
            Mode::World => View::WORLD.to_vec(),
            _ => View::BOTH.to_vec(),
        };
    }
    if args.no_ground_cover {
        // The valley without grass has no slope of grass to look at.
        args.views.retain(|view| *view != View::Slope);
    }
    ensure!(
        args.mode == Mode::World || args.views.iter().all(|view| View::BOTH.contains(view)),
        "the ground, low and slope views are the world mode's"
    );
    ensure!(
        args.mode == Mode::World || (!args.impostors && args.dolly.is_none()),
        "--impostors and --dolly are the world mode's"
    );
    ensure!(
        !(args.impostors && args.no_ground_cover),
        "the valley with impostors has its ground cover"
    );
    ensure!(
        !(args.baseline && args.dolly.is_some()),
        "--dolly walks through scatter, not through the baseline"
    );
    if args.dolly.is_some() {
        args.views = vec![View::Ground];
    }
    if let Some(out) = out {
        args.out = out;
    }
    if let Some(shots) = shots {
        args.shots = shots;
    }
    // One plant per 4 m^2 unless told otherwise; the world is 192 m a side.
    args.area = area.unwrap_or_else(|| match args.mode {
        Mode::World => WORLD_CHUNK * 3.0,
        _ => (args.count as f32 * 4.0).sqrt(),
    });
    ensure!(
        args.count > 0 && args.frames > 0 && args.tile > 0.0 && args.area > 0.0,
        "count, frames, tile and area must be positive"
    );
    ensure!(
        args.scale > 0.0 && args.scale * 1.25 < 4.0,
        "--scale must be positive and under 3.2"
    );
    ensure!(args.level < 3, "--level is 0, 1 or 2");
    Ok(args)
}

// ---------------------------------------------------------------------------
// The plant and where its copies stand

/// The oak, generated; and cooked with its materials if it is not on disk.
fn cook(dir: &std::path::Path) -> Result<Prop> {
    let prop = generate_tree(&TreeSpec::broadleaf("spike:oak", 7))?;
    let library_file = dir.join("materials").join(LIBRARY_FILE);
    if dir.join(TREE).exists() && library_file.exists() {
        return Ok(prop);
    }
    eprintln!("scatter-spike: cooking the oak and its materials");
    std::fs::create_dir_all(dir)?;
    let content = Content::new(dir)
        .threads(THREADS)
        .cache(Some(target().join("web-probe/world/cache")));
    content.write_prop(TREE, &prop)?;
    let keys: HashSet<&str> = prop
        .levels
        .iter()
        .flat_map(|level| &level.pieces)
        .map(|piece| piece.material.as_str())
        .collect();
    let mut subset = showcase::library::materials();
    subset
        .materials
        .retain(|key, _| keys.contains(key.as_str()));
    ensure!(
        subset.materials.len() == keys.len(),
        "the showcase library lacks one of {keys:?}"
    );
    content.write_materials(&showcase::materials::graphs(), &subset, "materials")?;
    Ok(prop)
}

/// The base colour map a cooked library names for `key`.
fn base_colour(library: &MaterialLibrary, key: &str) -> Result<String> {
    match library.materials.get(key).map(|d| &d.surface) {
        Some(Surface::Files {
            base_color: Some(path),
            ..
        }) => Ok(path.clone()),
        _ => bail!("the cooked library has no base colour map for {key}"),
    }
}

#[derive(Clone, Copy)]
struct Plant {
    at: Vec3,
    yaw: f32,
    scale: f32,
}

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A number in `0..1` from `index` and `salt`.
#[expect(
    clippy::cast_precision_loss,
    reason = "24 bits of a hash, which an f32 holds exactly"
)]
fn unit(index: usize, salt: u64) -> f32 {
    (mix(index as u64 ^ salt.wrapping_mul(0xD6E8_FEB8_6659_FD93)) >> 40) as f32 / 16_777_216.0
}

/// `count` plants on a jittered grid over a square of `area` metres.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a grid of at most a few hundred cells a side"
)]
fn plants(count: usize, area: f32, scale: f32) -> Vec<Plant> {
    let side = (count as f32).sqrt().ceil() as usize;
    let cell = area / side as f32;
    (0..count)
        .map(|index| {
            let (col, row) = (index % side, index / side);
            let x = (col as f32 + 0.1 + 0.8 * unit(index, 1)) * cell - area * 0.5;
            let z = (row as f32 + 0.1 + 0.8 * unit(index, 2)) * cell - area * 0.5;
            Plant {
                at: Vec3::new(x, 0.0, z),
                yaw: unit(index, 3) * std::f32::consts::TAU,
                scale: scale * (0.75 + 0.5 * unit(index, 4)),
            }
        })
        .collect()
}

/// The plants by the tile they stand in.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a tile index of at most a few hundred"
)]
fn by_tile(plants: &[Plant], tile: f32) -> BTreeMap<(i32, i32), Vec<Plant>> {
    let mut tiles: BTreeMap<(i32, i32), Vec<Plant>> = BTreeMap::new();
    for plant in plants {
        let key = (
            (plant.at.x / tile).floor() as i32,
            (plant.at.z / tile).floor() as i32,
        );
        tiles.entry(key).or_default().push(*plant);
    }
    tiles
}

/// The box around a tile's plants, each as large as the prop's bounds turned
/// any way round.
#[expect(clippy::cast_possible_truncation, reason = "renderer coordinates")]
fn tile_box(plants: &[Plant], bounds: [ashlar::glam::DVec3; 2]) -> Aabb {
    let reach = bounds[0]
        .x
        .abs()
        .max(bounds[1].x.abs())
        .hypot(bounds[0].z.abs().max(bounds[1].z.abs())) as f32;
    let (low, high) = (bounds[0].y as f32, bounds[1].y as f32);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for plant in plants {
        let r = reach * plant.scale;
        min = min.min(plant.at + Vec3::new(-r, low * plant.scale, -r));
        max = max.max(plant.at + Vec3::new(r, high * plant.scale, r));
    }
    Aabb::from_min_max(min, max)
}

/// One level of the prop as one mesh: the wood, then the leaves. A leaf's
/// texture coordinates are squeezed into the left half of the joined texture
/// and the wood's, wrapped, into the right.
#[expect(
    clippy::cast_possible_truncation,
    reason = "geometry narrows from f64 to the renderer's f32"
)]
fn joined_mesh(prop: &Prop, level: usize) -> Result<(Mesh, usize)> {
    let level = prop
        .levels
        .get(level)
        .context("the oak has no such level")?;
    ensure!(level.pieces.len() == 2, "an oak level is wood and leaves");
    let (mut positions, mut normals, mut uvs, mut indices) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (index, piece) in level.pieces.iter().enumerate() {
        let leaves = index == 1;
        let base = u32::try_from(positions.len())?;
        let mesh = &piece.mesh;
        positions.extend(mesh.positions.iter().map(|p| p.as_vec3().to_array()));
        normals.extend(mesh.normals.iter().map(|n| n.as_vec3().to_array()));
        uvs.extend(mesh.uvs.iter().map(|uv| {
            let (u, v) = (uv[0] as f32, uv[1] as f32);
            if leaves {
                [u.clamp(0.0, 1.0) * 0.5, v.clamp(0.0, 1.0)]
            } else {
                [
                    f32::midpoint(1.0, 0.02 + 0.96 * u.rem_euclid(1.0)),
                    v.rem_euclid(1.0),
                ]
            }
        }));
        indices.extend(mesh.indices.iter().map(|i| base + i));
    }
    let triangles = indices.len() / 3;
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    Ok((mesh, triangles))
}

/// The top mip of a loaded colour map as `width`, `height` and RGBA bytes.
fn top_mip(image: &Image, what: &str) -> Result<(usize, usize, Vec<u8>)> {
    let format = image.texture_descriptor.format;
    ensure!(
        matches!(
            format,
            TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm
        ),
        "the {what} map is {format:?}, and the spike reads RGBA8 alone"
    );
    let (width, height) = (image.width() as usize, image.height() as usize);
    let data = image
        .data
        .as_ref()
        .with_context(|| format!("the {what} map kept no pixels in the main world"))?;
    ensure!(
        data.len() >= width * height * 4,
        "the {what} map is short of its top mip"
    );
    Ok((width, height, data[..width * height * 4].to_vec()))
}

/// The leaves' colour map and the bark's side by side, with mips: the leaves
/// in the left half, the bark, opaque, in the right.
fn joined_texture(leaves: &Image, bark: &Image) -> Result<Image> {
    let (width, height, leaf) = top_mip(leaves, "foliage")?;
    let (bark_width, bark_height, wood) = top_mip(bark, "bark")?;
    let mut top = vec![0_u8; width * 2 * height * 4];
    for y in 0..height {
        for x in 0..width {
            let to = (y * width * 2 + x) * 4;
            let from = (y * width + x) * 4;
            top[to..to + 4].copy_from_slice(&leaf[from..from + 4]);
            let to = to + width * 4;
            let from = ((y * bark_height / height) * bark_width + x * bark_width / width) * 4;
            top[to..to + 3].copy_from_slice(&wood[from..from + 3]);
            top[to + 3] = 255;
        }
    }
    let (mut w, mut h) = (width * 2, height);
    let mut data = top.clone();
    let mut last = top;
    let mut mips = 1;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0_u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                for channel in 0..4 {
                    let mut sum = 0_u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                        sum += u32::from(last[(sy * w + sx) * 4 + channel]);
                    }
                    next[(y * nw + x) * 4 + channel] = u8::try_from(sum / 4)?;
                }
            }
        }
        data.extend_from_slice(&next);
        last = next;
        (w, h) = (nw, nh);
        mips += 1;
    }
    let mut image = Image::new(
        Extent3d {
            width: u32::try_from(width * 2)?,
            height: u32::try_from(height)?,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data[..width * 2 * height * 4].to_vec(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = mips;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    Ok(image)
}

// ---------------------------------------------------------------------------
// The instanced mode's pipeline, after Bevy's `custom_shader_instancing`

/// A tile's plants as the instance buffer takes them, 16 bytes each, with
/// the texture they are drawn in and the middle of their box.
#[derive(Component, Clone)]
struct ScatterTile {
    instances: Arc<Vec<u8>>,
    count: u32,
    centre: Vec3,
    texture: AssetId<Image>,
}

/// A plant as 16 bytes: its place as three floats, then its yaw as a
/// sixteenth-bit fraction of a turn and its scale as one of four.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fractions in 0..1 scaled to sixteen bits"
)]
fn instance_bytes(plants: &[Plant]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(plants.len() * 16);
    for plant in plants {
        for value in plant.at.to_array() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let turn = (plant.yaw / std::f32::consts::TAU * 65535.0).round() as u16;
        let scale = (plant.scale / 4.0 * 65535.0).round() as u16;
        bytes.extend_from_slice(&turn.to_le_bytes());
        bytes.extend_from_slice(&scale.to_le_bytes());
    }
    bytes
}

impl SyncComponent<RenderApp> for ScatterTile {
    type Target = Self;
}

impl ExtractComponent<RenderApp> for ScatterTile {
    type QueryData = (&'static ScatterTile, &'static ViewVisibility);
    type QueryFilter = ();
    type Out = Self;

    /// A tile no view sees is taken out of the render world, so it is not
    /// queued; its buffer stays.
    fn extract_component((tile, visible): QueryItem<'_, '_, Self::QueryData>) -> Option<Self> {
        visible.get().then(|| tile.clone())
    }
}

#[derive(Component)]
struct InstanceBuffer {
    buffer: Buffer,
    count: u32,
}

/// The shader, handed to the render world.
#[derive(Resource, Clone)]
struct ScatterShader(Handle<Shader>);

#[derive(Resource)]
struct ScatterPipeline {
    shader: Handle<Shader>,
    mesh_pipeline: MeshPipeline,
    texture_layout: BindGroupLayoutDescriptor,
}

#[derive(Resource)]
struct ScatterBindGroup(BindGroup);

struct ScatterPlugin;

impl Plugin for ScatterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractComponentPlugin::<ScatterTile>::default());
        app.sub_app_mut(RenderApp)
            .add_render_command::<Transparent3d, DrawScatter>()
            .init_resource::<SpecializedMeshPipelines<ScatterPipeline>>()
            .add_systems(
                RenderStartup,
                init_scatter_pipeline.after(MeshPipelineSystems),
            )
            .add_systems(
                Render,
                (
                    queue_scatter.in_set(RenderSystems::QueueMeshes),
                    prepare_instance_buffers.in_set(RenderSystems::PrepareResources),
                    prepare_scatter_bind_group.in_set(RenderSystems::PrepareBindGroups),
                ),
            );
    }
}

fn init_scatter_pipeline(
    mut commands: Commands,
    shader: Res<ScatterShader>,
    mesh_pipeline: Res<MeshPipeline>,
) {
    commands.insert_resource(ScatterPipeline {
        shader: shader.0.clone(),
        mesh_pipeline: mesh_pipeline.clone(),
        texture_layout: BindGroupLayoutDescriptor::new(
            "scatter spike texture",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    binding_types::texture_2d(TextureSampleType::Float { filterable: true }),
                    binding_types::sampler(SamplerBindingType::Filtering),
                ),
            ),
        ),
    });
}

impl SpecializedMeshPipeline for ScatterPipeline {
    type Key = MeshPipelineKey;

    fn specialize(
        &self,
        key: Self::Key,
        layout: &MeshVertexBufferLayoutRef,
    ) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let mut descriptor = self.mesh_pipeline.specialize(key, layout)?;
        descriptor.label = Some("scatter spike pipeline".into());
        descriptor.vertex.shader = self.shader.clone();
        descriptor.vertex.buffers.push(VertexBufferLayout {
            array_stride: 16,
            step_mode: VertexStepMode::Instance,
            attributes: vec![
                VertexAttribute {
                    format: VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 8,
                },
                VertexAttribute {
                    format: VertexFormat::Unorm16x2,
                    offset: 12,
                    shader_location: 9,
                },
            ],
        });
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader = self.shader.clone();
        }
        // Groups 0 to 2 are the mesh pipeline's: the view, its binding arrays
        // and the mesh. The texture takes the material's place.
        descriptor.layout.truncate(3);
        descriptor.layout.push(self.texture_layout.clone());
        // Leaf cards are seen from both sides.
        descriptor.primitive.cull_mode = None;
        Ok(descriptor)
    }
}

fn prepare_instance_buffers(
    mut commands: Commands,
    tiles: Query<(Entity, &ScatterTile), Without<InstanceBuffer>>,
    device: Res<RenderDevice>,
) {
    for (entity, tile) in &tiles {
        let buffer = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("scatter spike instances"),
            contents: tile.instances.as_slice(),
            usage: BufferUsages::VERTEX,
        });
        commands.entity(entity).insert(InstanceBuffer {
            buffer,
            count: tile.count,
        });
    }
}

fn prepare_scatter_bind_group(
    mut commands: Commands,
    existing: Option<Res<ScatterBindGroup>>,
    tiles: Query<&ScatterTile>,
    pipeline: Res<ScatterPipeline>,
    pipeline_cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
) {
    if existing.is_some() {
        return;
    }
    let Some(image) = tiles
        .iter()
        .next()
        .and_then(|tile| images.get(tile.texture))
    else {
        return;
    };
    let layout = pipeline_cache.get_bind_group_layout(&pipeline.texture_layout);
    commands.insert_resource(ScatterBindGroup(device.create_bind_group(
        "scatter spike texture",
        &layout,
        &BindGroupEntries::sequential((&image.texture_view, &image.sampler)),
    )));
}

fn queue_scatter(
    draw_functions: Res<DrawFunctions<Transparent3d>>,
    (scatter_pipeline, mut pipelines, pipeline_cache): (
        Res<ScatterPipeline>,
        ResMut<SpecializedMeshPipelines<ScatterPipeline>>,
        Res<PipelineCache>,
    ),
    (meshes, mesh_instances): (Res<RenderAssets<RenderMesh>>, Res<RenderMeshInstances>),
    tiles: Query<(Entity, &MainEntity, &ScatterTile)>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    (views, view_keys): (Query<&ExtractedView>, Res<ViewKeyCache>),
) {
    if tiles.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawScatter>();
    for view in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        let Some(&view_key) = view_keys.get(&view.retained_view_entity) else {
            continue;
        };
        let eye = view.world_from_view.translation();
        for (entity, main_entity, tile) in &tiles {
            let Some(instance) = mesh_instances.render_mesh_queue_data(*main_entity) else {
                continue;
            };
            let Some(mesh) = meshes.get(instance.mesh_asset_id()) else {
                continue;
            };
            let key = view_key
                | MeshPipelineKey::from_primitive_topology_and_strip_index(
                    mesh.primitive_topology(),
                    mesh.index_format(),
                );
            let Ok(pipeline) =
                pipelines.specialize(&pipeline_cache, &scatter_pipeline, key, &mesh.layout)
            else {
                continue;
            };
            phase.add_transient(Transparent3d {
                // The phase sorts back to front. These tiles write depth and
                // are better drawn nearest first, so each is sorted by its
                // middle mirrored through the eye.
                sorting_info: TransparentSortingInfo3d::Sorted {
                    mesh_center: 2.0 * eye - tile.centre,
                    depth_bias: 0.0,
                },
                entity: (entity, *main_entity),
                pipeline,
                draw_function: draw,
                distance: 0.0,
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::None,
                indexed: true,
            });
        }
    }
}

type DrawScatter = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetMeshBindGroup<2>,
    SetScatterBindGroup,
    DrawTile,
);

struct SetScatterBindGroup;

impl<P: PhaseItem> RenderCommand<P> for SetScatterBindGroup {
    type Param = Option<SRes<ScatterBindGroup>>;
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        _item: &P,
        _view: (),
        _entity: Option<()>,
        bind_group: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let Some(bind_group) = bind_group else {
            return RenderCommandResult::Skip;
        };
        pass.set_bind_group(3, &bind_group.into_inner().0, &[]);
        RenderCommandResult::Success
    }
}

struct DrawTile;

impl<P: PhaseItem> RenderCommand<P> for DrawTile {
    type Param = (
        SRes<RenderAssets<RenderMesh>>,
        SRes<RenderMeshInstances>,
        SRes<MeshAllocator>,
    );
    type ViewQuery = ();
    type ItemQuery = Read<InstanceBuffer>;

    fn render<'w>(
        item: &P,
        _view: (),
        instances: Option<&'w InstanceBuffer>,
        (meshes, mesh_instances, allocator): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let allocator = allocator.into_inner();
        let Some(instance) = mesh_instances.render_mesh_queue_data(item.main_entity()) else {
            return RenderCommandResult::Skip;
        };
        let Some(mesh) = meshes.into_inner().get(instance.mesh_asset_id()) else {
            return RenderCommandResult::Skip;
        };
        let Some(instances) = instances else {
            return RenderCommandResult::Skip;
        };
        let Some(vertices) = allocator.mesh_vertex_slice(&instance.mesh_asset_id()) else {
            return RenderCommandResult::Skip;
        };
        pass.set_vertex_buffer(0, vertices.buffer.slice(..));
        pass.set_vertex_buffer(1, instances.buffer.slice(..));
        match &mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                index_format,
                count,
            } => {
                let Some(indices) = allocator.mesh_index_slice(&instance.mesh_asset_id()) else {
                    return RenderCommandResult::Skip;
                };
                pass.set_index_buffer(indices.buffer.slice(..), *index_format);
                #[expect(clippy::cast_possible_wrap, reason = "a base vertex inside one slab")]
                pass.draw_indexed(
                    indices.range.start..(indices.range.start + count),
                    vertices.range.start as i32,
                    0..instances.count,
                );
            }
            RenderMeshBufferInfo::NonIndexed => {
                pass.draw(vertices.range, 0..instances.count);
            }
        }
        RenderCommandResult::Success
    }
}

// ---------------------------------------------------------------------------
// The world mode: a cooked valley and its scatter files

/// Side of a chunk of the world mode's valley, in metres.
const WORLD_CHUNK: f32 = 64.0;

/// The stratum `--hide` picks its plants from.
const TREES: &str = "trees";

/// The stratum `--thin` thins.
const UNDERSTORY: &str = "understory";

/// The stratum of grass tufts, which `--no-ground-cover` leaves out.
const GROUND: &str = "ground-cover";

/// The valleys the world mode cooks and draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Valley {
    /// Trees and understory.
    Bare,
    /// With ground cover.
    Grass,
    /// With ground cover, and the oak and the birch on a short ladder that
    /// ends in an impostor.
    Impostor,
}

impl Valley {
    fn of(args: &Args) -> Self {
        if args.impostors {
            Self::Impostor
        } else if args.no_ground_cover {
            Self::Bare
        } else {
            Self::Grass
        }
    }

    fn ground_cover(self) -> bool {
        self != Self::Bare
    }
}

/// Where the oak's and the birch's mesh levels end in the valley with
/// impostors, short enough that one view holds all three and the impostor.
const SHORT_LADDER: [f32; 3] = [12.0, 24.0, 40.0];

/// Where each valley is cooked.
fn world_dir(valley: Valley) -> PathBuf {
    target().join(match valley {
        Valley::Bare => "landscape/scatter-world",
        Valley::Grass => "landscape/scatter-world-grass",
        Valley::Impostor => "landscape/scatter-world-impostor",
    })
}

/// The file the `ground`, `low` and `slope` views' places are kept in, beside
/// the valley that has ground cover: every valley is looked at from the same
/// places.
fn stands_file() -> PathBuf {
    world_dir(Valley::Grass).join("stands.txt")
}

/// The valley: nine chunks, four species of tree and understory in two
/// strata, and with `ground_cover` two tufts in a third.
fn world_spec(ground_cover: bool) -> WorldSpec {
    let patchy =
        |base: f64, size: f64| ScatterDensity::new(base).with_patch(ScatterPatch::new(size, 0.85));
    let spec = WorldSpec::new(
        "spike:valley",
        11,
        f64::from(WORLD_CHUNK),
        WorldBiome::RiverValley,
    )
    .with_rect_chunks(-1..=1, -1..=1)
    .with_archetype(WorldPropArchetype::tree(
        "oak",
        TreeSpec::broadleaf("spike:oak", 7),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "birch",
        TreeSpec::birch("spike:birch", 3),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "shrub",
        TreeSpec::shrub("spike:shrub", 5),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "fern",
        TreeSpec::fern("spike:fern", 9),
    ))
    .with_stratum(
        ScatterStratum::new(TREES, 4.0)
            .with_layer(
                ScatterLayer::new("oak", "oak", patchy(0.45, 28.0)).with_scale_range([0.8, 1.2]),
            )
            .with_layer(
                ScatterLayer::new("birch", "birch", patchy(0.35, 19.0))
                    .with_scale_range([0.8, 1.15]),
            ),
    )
    .with_stratum(
        ScatterStratum::new(UNDERSTORY, 1.0)
            .with_layer(
                ScatterLayer::new("shrub", "shrub", patchy(0.12, 9.0)).with_scale_range([0.7, 1.2]),
            )
            .with_layer(
                ScatterLayer::new("fern", "fern", patchy(0.3, 6.0)).with_scale_range([0.7, 1.3]),
            ),
    );
    if !ground_cover {
        return spec;
    }
    // Grass grows on turf and nowhere else, and gives out between 28 and 40
    // degrees of slope. The meadow tuft thins in patches about 7 m across;
    // the dry tuft stands in the same lattice, in patches of its own.
    let turf = |base: f64, size: f64, strength: f64| {
        ScatterDensity::new(base)
            .with_splat([1.0, 0.0, 0.0, 0.0])
            .with_slope([28.0, 40.0])
            .with_patch(ScatterPatch::new(size, strength))
    };
    spec.with_archetype(WorldPropArchetype::grass(
        "meadow-tuft",
        GrassSpec::meadow("spike:meadow-tuft", 21),
    ))
    .with_archetype(WorldPropArchetype::grass(
        "dry-tuft",
        GrassSpec::dry_tall("spike:dry-tuft", 23),
    ))
    .with_stratum(
        ScatterStratum::new(GROUND, 0.35)
            .with_layer(
                ScatterLayer::new("meadow", "meadow-tuft", turf(0.66, 7.0, 0.4))
                    .with_scale_range([0.8, 1.3]),
            )
            .with_layer(
                ScatterLayer::new("dry", "dry-tuft", turf(0.14, 11.0, 0.9))
                    .with_scale_range([0.8, 1.25]),
            ),
    )
}

/// The most open stretch of turf near the valley's middle, as the ground
/// under the `ground` view and under the `low` view.
///
/// It is the place in front of a camera looking down -Z that is furthest
/// from any tree and has most of the grass a place can have within 4 m, with
/// no shrub or fern standing in either camera's way.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "renderer coordinates of a valley 192 m wide"
)]
fn open_turf(world: &GeneratedWorld) -> [Vec3; 2] {
    let chunk = f64::from(WORLD_CHUNK);
    let (mut trees, mut tufts, mut understory) = (Vec::new(), Vec::new(), Vec::new());
    for (coords, layers) in &world.scatter {
        let centre = [f64::from(coords[0]) * chunk, f64::from(coords[1]) * chunk];
        for layer in layers {
            let into = match layer.stratum.as_str() {
                TREES => &mut trees,
                GROUND => &mut tufts,
                UNDERSTORY => &mut understory,
                _ => continue,
            };
            into.extend(layer.points.iter().map(|point| {
                Vec2::new(
                    (centre[0] + point.position[0]) as f32,
                    (centre[1] + point.position[2]) as f32,
                )
            }));
        }
    }
    // Tufts in each cell of a 2 m grid, to count the ones near a place.
    let cell = |at: Vec2| ((at.x / 2.0).floor() as i32, (at.y / 2.0).floor() as i32);
    let mut cells: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    for &tuft in &tufts {
        *cells.entry(cell(tuft)).or_default() += 1;
    }
    let grass_near = |at: Vec2| -> u32 {
        let (cx, cz) = cell(at);
        (-2..=2)
            .flat_map(|dx| (-2..=2).map(move |dz| (cx + dx, cz + dz)))
            .filter_map(|key| cells.get(&key))
            .sum()
    };
    let clear = |of: &[Vec2], at: Vec2| -> f32 {
        of.iter()
            .map(|plant| plant.distance(at))
            .fold(f32::INFINITY, f32::min)
    };
    let clear_of_trees = |at: Vec2| clear(&trees, at);
    // No shrub or fern within 3 m of either camera, nor in the 6 m before
    // the low one.
    let way_is_open = |at: Vec2| {
        let (high, low) = (at + Vec2::new(0.0, 7.0), at + Vec2::new(0.0, 3.5));
        clear(&understory, high) > 3.0
            && clear(&understory, low) > 3.0
            && !understory.iter().any(|plant| {
                (plant.x - low.x).abs() < 1.6 && plant.y < low.y && plant.y > low.y - 6.0
            })
    };
    let places: Vec<Vec2> = (-30..=30)
        .flat_map(|ix| (-30..=30).map(move |iz| Vec2::new(ix as f32 * 2.0, iz as f32 * 2.0)))
        .collect();
    let lushest = places.iter().map(|&at| grass_near(at)).max().unwrap_or(0);
    let best = places
        .iter()
        .copied()
        .filter(|&at| grass_near(at) * 10 >= lushest * 8)
        .filter(|&at| clear_of_trees(at + Vec2::new(0.0, 6.0)) > 2.5)
        .filter(|&at| way_is_open(at))
        .max_by(|&a, &b| clear_of_trees(a).total_cmp(&clear_of_trees(b)))
        .unwrap_or(Vec2::ZERO);
    let on_ground = |at: Vec2| {
        let height = world.sample_height(f64::from(at.x), f64::from(at.y));
        Vec3::new(at.x, height as f32, at.y)
    };
    [
        on_ground(best + Vec2::new(0.0, 7.0)),
        on_ground(best + Vec2::new(0.0, 3.5)),
    ]
}

/// The steepest turf of the valley that still grows a field of grass, as the
/// eye of the `slope` view and what it looks at, and the slope there in
/// degrees.
///
/// The valley is cut into squares of 4 m. Of the squares that hold at least
/// half the tufts the lushest holds, and have no tree within 4 m, the one
/// whose tufts stand on the steepest ground on average is taken. The eye
/// stands 3.5 m from its middle along the hillside, 0.6 m up, so the slope
/// runs across the picture.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "renderer coordinates of a valley 192 m wide"
)]
fn steep_turf(world: &GeneratedWorld) -> ([Vec3; 2], f32) {
    let chunk = f64::from(WORLD_CHUNK);
    let mut trees = Vec::new();
    // By square: tufts, and the sum of their ground normals.
    let mut squares: BTreeMap<(i32, i32), (u32, Vec3)> = BTreeMap::new();
    for (coords, layers) in &world.scatter {
        let centre = [f64::from(coords[0]) * chunk, f64::from(coords[1]) * chunk];
        for layer in layers {
            for point in &layer.points {
                let at = Vec2::new(
                    (centre[0] + point.position[0]) as f32,
                    (centre[1] + point.position[2]) as f32,
                );
                match layer.stratum.as_str() {
                    TREES => trees.push(at),
                    GROUND => {
                        let key = ((at.x / 4.0).floor() as i32, (at.y / 4.0).floor() as i32);
                        let entry = squares.entry(key).or_insert((0, Vec3::ZERO));
                        entry.0 += 1;
                        entry.1 += Vec3::from(point.normal.map(|v| v as f32));
                    }
                    _ => {}
                }
            }
        }
    }
    let lushest = squares.values().map(|square| square.0).max().unwrap_or(0);
    let middle = |key: &(i32, i32)| Vec2::new(key.0 as f32 + 0.5, key.1 as f32 + 0.5) * 4.0;
    let best = squares
        .iter()
        .filter(|(_, (count, _))| count * 2 >= lushest)
        .filter(|(key, _)| trees.iter().all(|tree| tree.distance(middle(key)) > 4.0))
        .map(|(key, (_, normals))| (middle(key), normals.normalize_or(Vec3::Y)))
        .min_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let Some((at, normal)) = best else {
        return ([Vec3::Z, Vec3::ZERO], 0.0);
    };
    let on_ground = |at: Vec2| {
        let height = world.sample_height(f64::from(at.x), f64::from(at.y));
        Vec3::new(at.x, height as f32, at.y)
    };
    // Along the hillside: level, and square to the way the ground falls.
    let along = Vec2::new(normal.z, -normal.x).normalize_or(Vec2::X);
    let eye = on_ground(at + along * 3.5) + Vec3::Y * 0.6;
    let looks_at = on_ground(at) + Vec3::Y * 0.15;
    (
        [eye, looks_at],
        normal.y.clamp(-1.0, 1.0).acos().to_degrees(),
    )
}

/// The places [`open_turf`] and [`steep_turf`] found when a valley with
/// ground cover was cooked: the ground under `ground` and `low`, and the eye
/// and the aim of `slope`.
fn read_stands() -> Result<([Vec3; 2], [Vec3; 2])> {
    let file = stands_file();
    let text = std::fs::read_to_string(&file).with_context(|| {
        format!(
            "{} is not there: run the world mode with its ground cover once, which cooks it",
            file.display()
        )
    })?;
    let values: Vec<f32> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    ensure!(
        values.len() == 12,
        "{} wants twelve numbers: delete its folder and run the world mode once, which cooks it again",
        file.display()
    );
    let place = |at: usize| Vec3::new(values[at], values[at + 1], values[at + 2]);
    Ok(([place(0), place(3)], [place(6), place(9)]))
}

/// Finds the places of the `ground`, `low` and `slope` views in a valley with
/// ground cover and writes them to [`stands_file`].
fn write_stands(world: &GeneratedWorld) -> Result<()> {
    let [ground, low] = open_turf(world);
    let ([eye, looks_at], degrees) = steep_turf(world);
    eprintln!("scatter-spike: the slope view looks at turf of {degrees:.1} degrees at {looks_at}");
    let mut text = String::new();
    for place in [ground, low, eye, looks_at] {
        let _ = writeln!(text, "{} {} {}", place.x, place.y, place.z);
    }
    if let Some(parent) = stands_file().parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(stands_file(), text)?;
    Ok(())
}

/// The showcase library and its graphs with the grass blades, which it does
/// not hold: the materials of the valley as authored.
fn valley_materials() -> (ashlar_material::MaterialGraphLibrary, MaterialLibrary) {
    let mut library = showcase::library::materials();
    library
        .materials
        .extend(ashlar_material::foliage::grass_materials().materials);
    let mut graphs = showcase::materials::graphs();
    graphs.insert(ashlar_material::foliage::grass_blade());
    (graphs, library)
}

/// Cooks the valley and the materials its files bind, unless they are on
/// disk, and reads back its manifest.
fn cook_world(dir: &std::path::Path, valley: Valley) -> Result<WorldManifest> {
    let ground_cover = valley.ground_cover();
    let manifest_file = dir.join("world").join(WORLD_FILE);
    let library_file = dir.join("materials").join(LIBRARY_FILE);
    let cooked = manifest_file.exists() && library_file.exists();
    if cooked && ground_cover && !stands_file().exists() {
        // The valley is cooked and only the views' places are gone: they
        // come from the generated world, which is not cooked again.
        write_stands(&generate_world(&world_spec(true))?)?;
    }
    if !cooked {
        eprintln!("scatter-spike: cooking the valley");
        std::fs::create_dir_all(dir)?;
        let content = Content::new(dir)
            .threads(THREADS)
            .cache(Some(target().join("web-probe/world/cache")));
        let mut world = generate_world(&world_spec(ground_cover))?;
        let (graphs, library) = valley_materials();
        if valley == Valley::Impostor {
            // A short ladder, and then the impostor the integration template
            // gives its own oak and birch.
            for key in integration_content::IMPOSTOR_TREES {
                let prop = world
                    .prop_catalog
                    .get_mut(key)
                    .with_context(|| format!("the valley has no {key}"))?;
                let meshes = prop.levels.iter_mut().filter(|l| l.impostor.is_none());
                for (level, until) in meshes.zip(SHORT_LADDER) {
                    level.until = Some(until);
                }
                eprintln!(
                    "scatter-spike: {key} levels end at {:?}",
                    prop.levels.iter().map(|l| l.until).collect::<Vec<_>>()
                );
            }
            let baked =
                integration_content::add_impostors(&content, &mut world, &graphs, &library)?;
            eprintln!("scatter-spike: baked {baked} impostors");
        }
        let written =
            content.write_world("world", &world, &BTreeMap::new(), &LodPolicy::ladder())?;
        eprintln!(
            "scatter-spike: {} chunks, {} props, {} scatter files of {} bytes",
            written.chunks_written,
            written.props_written,
            written.scatter_written,
            written.scatter_bytes
        );
        for (coords, layers) in &world.scatter {
            let mut line = format!("scatter-spike: chunk {coords:?}:");
            for layer in layers {
                let _ = write!(line, " {} {}", layer.layer, layer.points.len());
            }
            let bytes = match world.scatter_file(*coords)? {
                Some(file) => file.encode()?.len(),
                None => 0,
            };
            eprintln!("{line}, {bytes} bytes");
        }
        if ground_cover {
            write_stands(&world)?;
        }
        let mut keys: HashSet<String> = HashSet::new();
        let files = written
            .manifest
            .chunks
            .iter()
            .map(|chunk| &chunk.terrain_asset)
            .chain(written.manifest.scatter_species.values());
        for file in files {
            let cooked = CookedBuilding::read(&std::fs::read(dir.join(file))?)?;
            keys.extend(cooked.bindings.iter().map(|b| b.material.clone()));
        }
        let mut pending: Vec<String> = keys.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            let layers = library
                .materials
                .get(&key)
                .and_then(|d| d.terrain_splat.as_ref())
                .map(|splat| splat.layers.clone())
                .unwrap_or_default();
            for layer in layers {
                if keys.insert(layer.clone()) {
                    pending.push(layer);
                }
            }
        }
        // A splat names an unused layer by an empty key.
        keys.remove("");
        let mut subset = library;
        subset.materials.retain(|key, _| keys.contains(key));
        ensure!(
            subset.materials.len() == keys.len(),
            "the showcase library lacks one of {keys:?}"
        );
        content.write_materials(&graphs, &subset, "materials")?;
    }
    let manifest: WorldManifest = ron::from_str(&std::fs::read_to_string(&manifest_file)?)?;
    Ok(manifest)
}

/// One point of the valley's scatter, in world space.
struct WorldPoint {
    tree: bool,
    /// Whether the point is ground cover, which the baseline does not draw.
    cover: bool,
    asset: String,
    at: Vec3,
    yaw: f32,
    scale: f32,
}

/// Every point of every chunk's scatter file, and the points a layer holds
/// by species.
#[expect(clippy::cast_possible_truncation, reason = "renderer coordinates")]
fn world_points(
    dir: &std::path::Path,
    manifest: &WorldManifest,
) -> Result<(Vec<WorldPoint>, BTreeMap<String, usize>)> {
    let mut points = Vec::new();
    let mut by_species: BTreeMap<String, usize> = BTreeMap::new();
    for chunk in &manifest.chunks {
        let Some(path) = &chunk.scatter_asset else {
            continue;
        };
        let file = ScatterFile::decode(&std::fs::read(dir.join(path))?)?;
        let centre = Vec3::new(chunk.center_xz[0] as f32, 0.0, chunk.center_xz[1] as f32);
        for layer in &file.layers {
            let asset = manifest
                .scatter_species
                .get(&layer.species)
                .with_context(|| format!("the manifest names no prop for {}", layer.species))?;
            let stratum = file
                .strata
                .get(layer.stratum as usize)
                .map_or("", |stratum| stratum.id.as_str());
            let (tree, cover) = (stratum == TREES, stratum == GROUND);
            *by_species.entry(layer.species.clone()).or_default() += layer.points.len();
            for point in &layer.points {
                points.push(WorldPoint {
                    tree,
                    cover,
                    asset: asset.clone(),
                    at: centre + Vec3::from(point.position),
                    yaw: point.yaw,
                    scale: point.scale,
                });
            }
        }
    }
    Ok((points, by_species))
}

/// On a baseline root: the point it stands for.
#[derive(Component)]
struct BaselinePlant {
    tree: bool,
}

/// What the world mode keeps for its report and for `--hide`.
#[derive(Resource)]
struct WorldRun {
    by_species: BTreeMap<String, usize>,
    /// The ids hidden, nearest first; empty until the first view has settled.
    hidden: Vec<ScatterId>,
    hide_done: bool,
}

/// Hides the `count` trees nearest `eye`: as ids in `ScatterHidden`, or in the
/// baseline by despawning their roots. Returns how many were hidden.
fn hide_nearest(world: &mut World, eye: Vec3, count: usize, baseline: bool) -> usize {
    if baseline {
        let mut roots: Vec<(f32, Entity)> = world
            .query::<(Entity, &BaselinePlant, &Transform)>()
            .iter(world)
            .filter(|(_, plant, _)| plant.tree)
            .map(|(entity, _, transform)| (transform.translation.distance(eye), entity))
            .collect();
        roots.sort_by(|a, b| a.0.total_cmp(&b.0));
        roots.truncate(count);
        for &(_, entity) in &roots {
            world.entity_mut(entity).despawn();
        }
        return roots.len();
    }
    let mut trees: Vec<(f32, ScatterId)> = world
        .query::<(&runtime::ScatterTile, &GlobalTransform)>()
        .iter(world)
        .filter(|(tile, _)| tile.stratum() == TREES)
        .flat_map(|(tile, transform)| {
            tile.points()
                .map(|(id, point)| {
                    let at = transform.transform_point(Vec3::from(point.position));
                    (at.distance(eye), id)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    trees.sort_by(|a, b| a.0.total_cmp(&b.0));
    trees.truncate(count);
    let ids: Vec<ScatterId> = trees.iter().map(|&(_, id)| id).collect();
    world
        .resource_mut::<runtime::ScatterHidden>()
        .0
        .extend(ids.iter().copied());
    let hidden = ids.len();
    world.resource_mut::<WorldRun>().hidden = ids;
    hidden
}

/// Chunks and scatter chunks still coming in, in the world mode.
fn world_waiting(world: &mut World) -> usize {
    let chunks = world
        .query_filtered::<(), (With<AshlarWorldChunk>, Without<AshlarChunkReady>)>()
        .iter(world)
        .count();
    let scatter = world
        .query_filtered::<(), (
            With<runtime::ScatterChunk>,
            Without<runtime::ScatterChunkBuilt>,
        )>()
        .iter(world)
        .count();
    chunks + scatter
}

/// The world mode's part of a report line: tiles, plants drawn and levels.
#[expect(
    clippy::too_many_lines,
    reason = "one pass over the tiles, and the line it is written as"
)]
fn world_census(world: &mut World) -> String {
    let Some(run) = world.get_resource::<WorldRun>() else {
        return String::new();
    };
    let mut species = String::from("{");
    for (key, count) in &run.by_species {
        if species.len() > 1 {
            species.push(',');
        }
        let _ = write!(species, "\"{key}\":{count}");
    }
    species.push('}');
    let hidden = run.hidden.len();
    let settings = world
        .get_resource::<runtime::ScatterSettings>()
        .cloned()
        .unwrap_or_default();
    let eye = world
        .query_filtered::<&GlobalTransform, With<Camera3d>>()
        .iter(world)
        .next()
        .map_or(Vec3::ZERO, GlobalTransform::translation);
    let (mut tiles, mut seen, mut drawn) = (0_usize, 0_usize, 0_u64);
    let mut levels: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    // By stratum: tiles in view, plants handed to the GPU, and plants the
    // vertex stage draws at any size, worked out here as it works them out.
    let mut strata: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    // By stratum and level: the plants drawn at it.
    let mut stratum_levels: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for (tile, visible, transform) in world
        .query::<(&runtime::ScatterTile, &ViewVisibility, &GlobalTransform)>()
        .iter(world)
    {
        tiles += 1;
        if !visible.get() {
            continue;
        }
        seen += 1;
        drawn += u64::from(tile.drawn());
        let layer = settings.layer_of(tile.species(), tile.stratum());
        // The plants the vertex stage draws at any size, and the level of
        // each, by its own rule.
        let mut shown = 0_u64;
        #[expect(clippy::cast_precision_loss, reason = "a tile's plants")]
        for (index, (_, point)) in tile.points().enumerate() {
            let rank = (index as f32 + 0.5) / tile.shown().max(1) as f32;
            let at = transform.transform_point(Vec3::from(point.position));
            let distance = at.distance(eye);
            if layer.share(distance) * (1.0 + runtime::tiles::SHARE_EDGE) <= rank {
                continue;
            }
            let level = tile.level_of(distance, point.seed);
            if level != runtime::TileLevel::Beyond {
                shown += 1;
            }
            levels.entry(level_name(level)).or_default().1 += 1;
            *stratum_levels
                .entry(tile.stratum().to_owned())
                .or_default()
                .entry(level_name(level))
                .or_default() += 1;
        }
        let entry = strata.entry(tile.stratum().to_owned()).or_default();
        entry.0 += 1;
        entry.1 += u64::from(tile.drawn());
        entry.2 += shown;
        // A tile across a boundary is counted under each level it draws; a
        // plant is counted under the one level it is drawn at.
        for level in tile.levels() {
            levels.entry(level_name(level)).or_default().0 += 1;
        }
        if tile
            .level()
            .is_none_or(|level| level == runtime::TileLevel::Beyond)
        {
            levels.entry("beyond".into()).or_default().0 += 1;
        }
    }
    let mut by_level = String::from("{");
    for (level, (tiles, plants)) in &levels {
        if by_level.len() > 1 {
            by_level.push(',');
        }
        let _ = write!(
            by_level,
            "\"{level}\":{{\"tiles\":{tiles},\"plants\":{plants}}}"
        );
    }
    by_level.push('}');
    let mut by_stratum = String::from("{");
    for (stratum, (tiles, handed, shown)) in &strata {
        if by_stratum.len() > 1 {
            by_stratum.push(',');
        }
        let _ = write!(
            by_stratum,
            "\"{stratum}\":{{\"tiles\":{tiles},\"handed\":{handed},\"shown\":{shown}"
        );
        for (level, plants) in stratum_levels.get(stratum).into_iter().flatten() {
            let _ = write!(by_stratum, ",\"{level}\":{plants}");
        }
        by_stratum.push('}');
    }
    by_stratum.push('}');
    format!(
        ",\"species_points\":{species},\"hidden\":{hidden},\"scatter_tiles\":{tiles},\
         \"scatter_tiles_in_view\":{seen},\"scatter_plants_drawn\":{drawn},\
         \"scatter_levels\":{by_level},\"scatter_strata\":{by_stratum}"
    )
}

// ---------------------------------------------------------------------------
// The harness, after `world-frames`

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Phase {
    Settling,
    Shooting,
    Measuring,
    /// `--dolly`'s walk, after the `ground` view is measured.
    Walking,
}

#[derive(Default, Clone, Copy)]
/// One frame's times, milliseconds.
struct Sample {
    frame: f64,
    main: f64,
    render: f64,
    gpu: f64,
}

/// What the render world queued for the camera's main passes, as of its
/// last frame.
#[derive(Default, Clone, Copy, Debug)]
struct DrawCounts {
    /// Multi-draw batch sets in the opaque and alpha-mask phases: a
    /// multi-draw call each where the adapter has one.
    batch_sets: usize,
    /// Bins drawn directly, a draw call each.
    bins: usize,
    /// Meshes that could not be batched, a draw call each.
    unbatchable: usize,
    /// Items in the sorted phase the instanced tiles are queued in, a draw
    /// call each.
    sorted: usize,
    /// Non-mesh items of the opaque and alpha-mask phases, which is where the
    /// world mode's scatter is queued, a draw call each.
    non_mesh: usize,
    /// Non-mesh items of the camera's prepass phases, and of every shadow
    /// view's phase.
    non_mesh_prepass: usize,
    non_mesh_shadow: usize,
}

#[derive(Resource, Clone, Default)]
struct Draws(Arc<Mutex<DrawCounts>>);

fn count_draws(
    opaque: Res<ViewBinnedRenderPhases<Opaque3d>>,
    mask: Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    sorted: Res<ViewSortedRenderPhases<Transparent3d>>,
    (prepass_opaque, prepass_mask, shadow): (
        Res<ViewBinnedRenderPhases<bevy::core_pipeline::prepass::Opaque3dPrepass>>,
        Res<ViewBinnedRenderPhases<bevy::core_pipeline::prepass::AlphaMask3dPrepass>>,
        Res<ViewBinnedRenderPhases<bevy::pbr::Shadow>>,
    ),
    draws: Res<Draws>,
) {
    let mut counts = DrawCounts::default();
    for phase in opaque.0.values() {
        counts.batch_sets += phase.multidrawable_meshes.len();
        counts.bins += phase.batchable_meshes.len();
        counts.unbatchable += phase.unbatchable_meshes.len();
        counts.non_mesh += phase
            .non_mesh_items
            .values()
            .map(|bin| bin.entities.len())
            .sum::<usize>();
    }
    for phase in mask.0.values() {
        counts.batch_sets += phase.multidrawable_meshes.len();
        counts.bins += phase.batchable_meshes.len();
        counts.unbatchable += phase.unbatchable_meshes.len();
        counts.non_mesh += phase
            .non_mesh_items
            .values()
            .map(|bin| bin.entities.len())
            .sum::<usize>();
    }
    for phase in sorted.0.values() {
        counts.sorted += phase.items.len();
    }
    for phase in prepass_opaque.0.values() {
        counts.non_mesh_prepass += phase
            .non_mesh_items
            .values()
            .map(|bin| bin.entities.len())
            .sum::<usize>();
    }
    for phase in prepass_mask.0.values() {
        counts.non_mesh_prepass += phase
            .non_mesh_items
            .values()
            .map(|bin| bin.entities.len())
            .sum::<usize>();
    }
    for phase in shadow.0.values() {
        counts.non_mesh_shadow += phase
            .non_mesh_items
            .values()
            .map(|bin| bin.entities.len())
            .sum::<usize>();
    }
    if let Ok(mut held) = draws.0.lock() {
        *held = counts;
    }
}

/// Pipelines the render world is still compiling, as of its last frame.
#[derive(Resource, Clone, Default)]
struct WaitingPipelines(Arc<AtomicUsize>);

fn count_waiting_pipelines(cache: Res<PipelineCache>, waiting: Res<WaitingPipelines>) {
    let compiling = cache
        .pipelines()
        .filter(|p| matches!(p.state, CachedPipelineState::Creating(_)))
        .count();
    waiting.0.store(compiling, Ordering::Relaxed);
}

/// What the two modes that draw a joined mesh wait for before they spawn.
#[derive(Resource)]
struct Pending {
    prop: Prop,
    plants: Vec<Plant>,
    leaves: Handle<Image>,
    bark: Handle<Image>,
}

#[derive(Resource)]
struct Harness {
    args: Args,
    target: Handle<Image>,
    view: usize,
    phase: Phase,
    quiet: usize,
    images: usize,
    spawned: usize,
    settle_started: Instant,
    settle_frames: usize,
    frame_started: Option<Instant>,
    main_ended: Option<Instant>,
    render_ms: f64,
    samples: Vec<Sample>,
    passes: BTreeMap<String, (f64, usize)>,
    shots: Arc<AtomicUsize>,
    shots_wanted: usize,
    reshoot: bool,
    loaded_s: Option<f64>,
    started: Instant,
    tiles: usize,
    /// Where the views stand.
    stands: Stands,
    /// The eye of each frame of `--dolly`'s walk, how many frames of it are
    /// done, and the level each plant had at the walk's last picture.
    walk: Vec<Vec3>,
    walked: usize,
    walk_levels: std::collections::HashMap<ScatterId, runtime::TileLevel>,
    /// Triangles of each level of the oak, and of the level the joined mesh
    /// draws.
    level_triangles: Vec<usize>,
    plant_triangles: usize,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("scatter-spike: {error:#}");
        std::process::exit(1);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the app, its plugins and the scene, set up in one place"
)]
fn run() -> Result<()> {
    let mut args = parse()?;
    let in_world = args.mode == Mode::World;
    let which = Valley::of(&args);
    let dir = if in_world {
        world_dir(which)
    } else {
        target().join("landscape/spike-content")
    };
    // The world mode draws a cooked valley; the others one cooked oak.
    let (prop, valley) = if in_world {
        let manifest = cook_world(&dir, which)?;
        let (points, by_species) = world_points(&dir, &manifest)?;
        args.count = points.len();
        (None, Some((points, by_species)))
    } else {
        (Some(cook(&dir)?), None)
    };
    let plants = if in_world {
        Vec::new()
    } else {
        plants(args.count, args.area, args.scale)
    };
    let tiles = by_tile(&plants, args.tile);
    let level_triangles = prop.as_ref().map(Prop::triangles).unwrap_or_default();
    // The first two views stand at the middle of the +Z edge, on the ground
    // there: the height of the nearest tree or understory plant, which both
    // valleys have.
    let ground = valley.as_ref().map_or(0.0, |(points, _)| {
        let stand = Vec3::new(0.0, 0.0, args.area * 0.5);
        points
            .iter()
            .filter(|point| !point.cover)
            .min_by(|a, b| {
                let flat = |p: &WorldPoint| Vec3::new(p.at.x, 0.0, p.at.z).distance(stand);
                flat(a).total_cmp(&flat(b))
            })
            .map_or(0.0, |point| point.at.y)
    });
    let wants_open = args
        .views
        .iter()
        .any(|view| matches!(view, View::Ground | View::Low | View::Slope));
    let places = if in_world && wants_open {
        Some(read_stands()?)
    } else {
        None
    };
    let stands = Stands {
        edge: ground,
        open: places.map(|(open, _)| open),
        slope: places.map(|(_, slope)| slope),
    };
    // The walk's eyes, a frame each: forward from the `ground` view at 1.4 m
    // a second, 1.7 m above the terrain, which is generated again to ask.
    let walk = match args.dolly {
        Some([frames, _]) => {
            let terrain = generate_world(&world_spec(which.ground_cover()))?;
            let from = View::Ground.transform(args.area, &stands).translation;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_precision_loss,
                reason = "renderer coordinates and a frame count"
            )]
            let eyes = (0..frames)
                .map(|frame| {
                    let z = from.z - 1.4 / 60.0 * frame as f32;
                    let height = terrain.sample_height(f64::from(from.x), f64::from(z));
                    Vec3::new(from.x, height as f32 + 1.7, z)
                })
                .collect();
            eyes
        }
        None => Vec::new(),
    };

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
        AshlarPlugin::default(),
        RenderDiagnosticsPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / 60.0,
    )))
    .insert_resource(ClearColor(Color::srgb(0.55, 0.70, 0.90)))
    .insert_resource(GlobalAmbientLight {
        brightness: 400.0,
        ..default()
    });
    if args.mode == Mode::Instanced {
        let shader = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .add(Shader::from_wesl(
                include_str!("scatter-spike.wesl"),
                "ashlar/scatter-spike.wesl",
            ));
        app.sub_app_mut(RenderApp)
            .insert_resource(ScatterShader(shader));
        app.add_plugins(ScatterPlugin);
    }
    if in_world && !args.baseline {
        app.add_plugins(runtime::ScatterPlugin);
        let mut settings = app.world_mut().resource_mut::<runtime::ScatterSettings>();
        if let Some(cells) = args.tile_cells {
            settings.tile_footprints = cells;
        }
        if let Some(side) = args.min_tile {
            settings.min_tile_side = side;
        }
        if let Some([band, dissolve]) = args.handover {
            settings.handover = runtime::Handover { band, dissolve };
        }
        let mut understory = runtime::ScatterLayerSettings::default();
        if let Some([thin_from, thin_to, keep]) = args.thin {
            understory.thinning = runtime::Thinning {
                thin_from,
                thin_to,
                keep,
            };
            settings.strata.insert(UNDERSTORY.into(), understory);
        }
        // A fern's fronds lie along the ground it grows on; a shrub is wood
        // and stands up.
        let follow_slope = if args.upright { 0.0 } else { 1.0 };
        settings.species.insert(
            "fern".into(),
            runtime::ScatterLayerSettings {
                follow_slope,
                ..understory
            },
        );
        let mut cover = runtime::ScatterLayerSettings::ground_cover();
        cover.follow_slope = follow_slope;
        if let Some([thin_from, thin_to, keep]) = args.cover_thin {
            cover.thinning = runtime::Thinning {
                thin_from,
                thin_to,
                keep,
            };
        }
        if let Some([fade_from, end]) = args.cover_reach {
            cover.reach = runtime::Reach { fade_from, end };
        }
        if let Some(side) = args.cover_tile {
            cover.min_tile_side = Some(side);
        }
        cover.shadows = args.cover_shadows;
        if args.cover_plain {
            cover.seed_tint = 0.0;
        }
        settings.strata.insert(GROUND.into(), cover);
    }
    if args.last_mesh_level {
        app.insert_resource(ashlar_bevy::baked::FarLevels::LastMeshLevel);
    }
    if in_world {
        // Without the resource the surface material's wind has no strength.
        app.insert_resource(if args.still {
            AshlarWind::still()
        } else {
            AshlarWind::default()
        });
    }
    if args.freeze {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    }
    let size = args.size;
    let target_image =
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                size.x,
                size.y,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
    let waiting = WaitingPipelines::default();
    let draws = Draws::default();
    app.insert_resource(waiting.clone())
        .insert_resource(draws.clone());
    app.sub_app_mut(RenderApp)
        .insert_resource(waiting)
        .insert_resource(draws)
        .add_systems(
            Render,
            (
                count_waiting_pipelines.in_set(RenderSystems::Cleanup),
                count_draws
                    .after(RenderSystems::PhaseSort)
                    .before(RenderSystems::Render),
            ),
        );

    let world = app.world_mut();
    let server = world.resource::<AssetServer>().clone();
    // The ground, the sun and the camera.
    let ground_mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Plane3d::new(Vec3::Y, Vec2::splat(args.area * 0.5 + 60.0)));
    let soil = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::srgb(0.20, 0.24, 0.12),
            perceptual_roughness: 1.0,
            ..default()
        });
    if !in_world {
        world.spawn((
            Mesh3d(ground_mesh),
            MeshMaterial3d(soil),
            Transform::IDENTITY,
        ));
    }
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: args.shadows,
            ..default()
        },
        Transform::default().looking_to(-SUN.normalize(), Vec3::Y),
    ));
    let mut camera = world.spawn((
        Camera3d::default(),
        RenderTarget::Image(target_image.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            far: 4000.0,
            ..default()
        }),
        args.views[0].transform(args.area, &stands),
    ));
    if args.no_indirect {
        camera.insert(NoIndirectDrawing);
    }
    if args.prepass {
        camera.insert((DepthPrepass, MotionVectorPrepass));
    }

    match args.mode {
        Mode::Entities => {
            let building = server.load(TREE);
            let materials = server.load(format!("materials/{LIBRARY_FILE}"));
            for tile in tiles.values() {
                let parent = world.spawn((Transform::IDENTITY, Visibility::Visible)).id();
                for plant in tile {
                    world.spawn((
                        AshlarBuilding {
                            building: building.clone(),
                            materials: materials.clone(),
                        },
                        Transform {
                            translation: plant.at,
                            rotation: Quat::from_rotation_y(plant.yaw),
                            scale: Vec3::splat(plant.scale),
                        },
                        Visibility::default(),
                        ChildOf(parent),
                    ));
                }
            }
        }
        Mode::World => {
            let materials = server.load(format!("materials/{LIBRARY_FILE}"));
            // Every chunk is in from the start: the run measures drawing, not
            // streaming.
            let mut streamed = AshlarWorld::new(
                server.load(format!("world/{WORLD_FILE}")),
                materials.clone(),
            );
            streamed.load_distance_override = Some(4000.0);
            streamed.unload_distance_override = Some(5000.0);
            world.spawn(streamed);
            let (points, by_species) = valley.context("the world mode cooked no valley")?;
            if args.baseline {
                let batch: Vec<_> = points
                    .iter()
                    .filter(|point| !point.cover)
                    .map(|point| {
                        (
                            AshlarBuilding {
                                building: server.load(point.asset.clone()),
                                materials: materials.clone(),
                            },
                            Transform {
                                translation: point.at,
                                rotation: Quat::from_rotation_y(point.yaw),
                                scale: Vec3::splat(point.scale),
                            },
                            Visibility::default(),
                            BaselinePlant { tree: point.tree },
                        )
                    })
                    .collect();
                world.spawn_batch(batch);
            }
            world.insert_resource(WorldRun {
                by_species,
                hidden: Vec::new(),
                hide_done: false,
            });
        }
        Mode::Binned | Mode::Instanced => {
            let prop = prop.as_ref().context("the oak was not cooked")?;
            let text = std::fs::read_to_string(dir.join("materials").join(LIBRARY_FILE))?;
            let library: MaterialLibrary = ron::from_str(&text)?;
            let level = &prop.levels[args.level];
            let bark = base_colour(&library, &level.pieces[0].material)?;
            let leaves = base_colour(&library, &level.pieces[1].material)?;
            world.insert_resource(Pending {
                prop: prop.clone(),
                plants: plants.clone(),
                leaves: server.load(leaves),
                bark: server.load(bark),
            });
            app.add_systems(Update, spawn_joined);
        }
    }
    let plant_triangles = level_triangles.get(args.level).copied().unwrap_or(0);
    app.insert_resource(Harness {
        tiles: tiles.len(),
        stands,
        walk,
        walked: 0,
        walk_levels: std::collections::HashMap::new(),
        args,
        target: target_image,
        view: 0,
        phase: Phase::Settling,
        quiet: 0,
        images: 0,
        spawned: 0,
        settle_started: Instant::now(),
        settle_frames: 0,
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
        level_triangles,
        plant_triangles,
    })
    .add_systems(First, begin_frame)
    .add_systems(Last, step);
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => bail!("the run failed ({code})"),
    }
}

/// Once both colour maps have loaded: join them, join the level's meshes,
/// and spawn the plants as the mode draws them.
fn spawn_joined(world: &mut World) {
    let Some(pending) = world.get_resource::<Pending>() else {
        return;
    };
    let images = world.resource::<Assets<Image>>();
    let (Some(leaves), Some(bark)) = (images.get(&pending.leaves), images.get(&pending.bark))
    else {
        return;
    };
    let joined = joined_texture(leaves, bark);
    let Some(pending) = world.remove_resource::<Pending>() else {
        return;
    };
    let harness = world.resource::<Harness>();
    let (mode, level, tile) = (harness.args.mode, harness.args.level, harness.args.tile);
    let built = joined.and_then(|texture| Ok((texture, joined_mesh(&pending.prop, level)?)));
    let (texture, (mesh, triangles)) = match built {
        Ok(built) => built,
        Err(error) => {
            eprintln!("scatter-spike: {error:#}");
            world.write_message(AppExit::error());
            return;
        }
    };
    world.resource_mut::<Harness>().plant_triangles = triangles;
    let texture = world.resource_mut::<Assets<Image>>().add(texture);
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    match mode {
        Mode::Binned => {
            let material = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(StandardMaterial {
                    base_color_texture: Some(texture),
                    alpha_mode: AlphaMode::Mask(CUTOFF),
                    perceptual_roughness: 0.9,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                });
            let batch: Vec<_> = pending
                .plants
                .iter()
                .map(|plant| {
                    (
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform {
                            translation: plant.at,
                            rotation: Quat::from_rotation_y(plant.yaw),
                            scale: Vec3::splat(plant.scale),
                        },
                    )
                })
                .collect();
            world.spawn_batch(batch);
        }
        Mode::Instanced => {
            for plants in by_tile(&pending.plants, tile).values() {
                let aabb = tile_box(plants, pending.prop.bounds);
                world.spawn((
                    Mesh3d(mesh.clone()),
                    ScatterTile {
                        instances: Arc::new(instance_bytes(plants)),
                        count: u32::try_from(plants.len()).unwrap_or(u32::MAX),
                        centre: aabb.center.into(),
                        texture: texture.id(),
                    },
                    Transform::IDENTITY,
                    Visibility::Visible,
                    aabb,
                    // Bevy would otherwise replace the box with the mesh's own.
                    NoAutoAabb,
                    // Two tiles are one mesh in one pipeline, and Bevy's
                    // batching would fold them into the first one's draw.
                    NoAutomaticBatching,
                ));
            }
            // Keeps the texture alive: nothing else holds its handle.
            world.insert_resource(HeldTexture(texture));
        }
        Mode::Entities | Mode::World => {}
    }
}

#[derive(Resource)]
struct HeldTexture(#[expect(dead_code, reason = "held so the asset lives")] Handle<Image>);

fn begin_frame(mut harness: ResMut<Harness>) {
    let now = Instant::now();
    if let Some(ended) = harness.main_ended {
        harness.render_ms = (now - ended).as_secs_f64() * 1000.0;
    }
    harness.frame_started = Some(now);
}

/// Roots spawned so far and roots still waiting for their file; one that
/// failed ends the run.
fn census_spawns(world: &mut World) -> Result<(usize, usize)> {
    let spawned = world
        .query_filtered::<(), (With<AshlarBuilding>, With<AshlarSpawned>)>()
        .iter(world)
        .count();
    let waiting = world
        .query_filtered::<(), (With<AshlarBuilding>, Without<AshlarSpawned>)>()
        .iter(world)
        .count();
    if let Some(failed) = world.query::<&AshlarFailed>().iter(world).next() {
        bail!("an asset failed: {}", failed.0);
    }
    Ok((spawned, waiting))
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
fn gpu_now(world: &World, passes: &mut BTreeMap<String, (f64, usize)>) -> f64 {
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
        let entry = passes.entry(pass.to_owned()).or_default();
        entry.0 += value;
        entry.1 += 1;
    }
    total
}

fn step(world: &mut World) {
    if let Err(error) = try_step(world) {
        eprintln!("scatter-spike: {error:#}");
        world.write_message(AppExit::error());
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one step of the run's three phases, which share the harness"
)]
fn try_step(world: &mut World) -> Result<()> {
    let now = Instant::now();
    let (spawned, waiting) = census_spawns(world)?;
    let pending = world.contains_resource::<Pending>() || world_waiting(world) > 0;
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
    let quiet_now = waiting == 0
        && spawned == harness.spawned
        && !pending
        && compiling == 0
        && images == harness.images;
    harness.images = images;
    harness.spawned = spawned;
    let sample = Sample {
        frame: frame_ms,
        main: main_ms,
        render: harness.render_ms,
        gpu: 0.0,
    };
    let view = harness.args.views[harness.view];
    match harness.phase {
        Phase::Settling => {
            harness.quiet = if quiet_now { harness.quiet + 1 } else { 0 };
            harness.settle_frames += 1;
            if harness.settle_frames.is_multiple_of(300) {
                eprintln!(
                    "{}: settling for {} frames ({:.0}s): {spawned} roots spawned, {waiting} \
                     waiting, {compiling} pipelines compiling, {images} images",
                    view.name(),
                    harness.settle_frames,
                    harness.settle_started.elapsed().as_secs_f64(),
                );
            }
            ensure!(
                harness.settle_started.elapsed() < SETTLE_BUDGET,
                "view {} did not settle in {}s ({spawned} roots spawned, {waiting} waiting)",
                view.name(),
                SETTLE_BUDGET.as_secs()
            );
            let need = if harness.loaded_s.is_none() {
                SETTLE_FIRST
            } else {
                SETTLE
            };
            if harness.quiet < need || !textures_ready(world) {
                return Ok(());
            }
            // The trees nearest the first view are hidden once it has
            // settled, and the view settles again without them.
            let harness = world.resource::<Harness>();
            let (hide, baseline) = (harness.args.hide, harness.args.baseline);
            let (area, stands) = (harness.args.area, harness.stands);
            if hide > 0
                && world
                    .get_resource::<WorldRun>()
                    .is_some_and(|run| !run.hide_done)
            {
                let eye = view.transform(area, &stands).translation;
                let hidden = hide_nearest(world, eye, hide, baseline);
                eprintln!("scatter-spike: hid the {hidden} trees nearest the eye");
                world.resource_mut::<WorldRun>().hide_done = true;
                world.resource_mut::<Harness>().quiet = 0;
                return Ok(());
            }
            let mut harness = world.resource_mut::<Harness>();
            if harness.loaded_s.is_none() {
                harness.loaded_s = Some(harness.started.elapsed().as_secs_f64());
            }
            harness.phase = Phase::Shooting;
            // The first picture of a run comes back black while the capture's
            // own pipeline compiles, so the first view takes two.
            harness.reshoot = harness.shots.load(Ordering::SeqCst) == 0;
            harness.shots_wanted = harness.shots.load(Ordering::SeqCst) + 1;
            request_shot(world, view)?;
        }
        Phase::Shooting => {
            if harness.shots.load(Ordering::SeqCst) >= harness.shots_wanted
                && std::mem::take(&mut harness.reshoot)
            {
                harness.shots_wanted += 1;
                request_shot(world, view)?;
            } else if harness.shots.load(Ordering::SeqCst) >= harness.shots_wanted {
                harness.phase = Phase::Measuring;
                harness.samples.clear();
                harness.passes.clear();
            }
        }
        Phase::Measuring => {
            let mut passes = std::mem::take(&mut harness.passes);
            let gpu_ms = gpu_now(world, &mut passes);
            let mut harness = world.resource_mut::<Harness>();
            harness.passes = passes;
            harness.samples.push(Sample {
                gpu: gpu_ms,
                ..sample
            });
            if harness.samples.len() < harness.args.frames {
                return Ok(());
            }
            report(world)?;
            let mut harness = world.resource_mut::<Harness>();
            if !harness.walk.is_empty() {
                harness.phase = Phase::Walking;
                return Ok(());
            }
            harness.view += 1;
            if harness.view == harness.args.views.len() {
                world.write_message(AppExit::Success);
                return Ok(());
            }
            let transform =
                harness.args.views[harness.view].transform(harness.args.area, &harness.stands);
            harness.phase = Phase::Settling;
            harness.quiet = 0;
            harness.settle_frames = 0;
            harness.settle_started = Instant::now();
            let cameras: Vec<Entity> = world
                .query_filtered::<Entity, With<Camera3d>>()
                .iter(world)
                .collect();
            for camera in cameras {
                world.entity_mut(camera).insert(transform);
            }
        }
        Phase::Walking => walk_step(world)?,
    }
    Ok(())
}

/// The level name a report uses.
fn level_name(level: runtime::TileLevel) -> String {
    match level {
        runtime::TileLevel::Mesh(index) => format!("L{index}"),
        runtime::TileLevel::Impostor => "impostor".into(),
        runtime::TileLevel::Beyond => "beyond".into(),
    }
}

/// One frame of `--dolly`'s walk: the camera takes the frame's place, and
/// every so many frames a picture is asked for and a line written of what
/// changed level since the last one. The pictures arrive a frame or two after
/// they are asked for, so the run ends a few frames after the walk does.
fn walk_step(world: &mut World) -> Result<()> {
    let harness = world.resource::<Harness>();
    let frame = harness.walked;
    let [frames, every] = harness.args.dolly.unwrap_or([0, 1]);
    let folder = harness
        .args
        .shots
        .join(format!("dolly-{}", run_name(&harness.args)));
    if frame >= frames {
        // Every picture asked for has been saved, or the run waits.
        let wanted = frames.div_ceil(every) + harness.shots_wanted;
        if harness.shots.load(Ordering::SeqCst) >= wanted || frame >= frames + 600 {
            world.write_message(AppExit::Success);
        }
        world.resource_mut::<Harness>().walked += 1;
        return Ok(());
    }
    let eye = harness.walk[frame];
    let aim = View::Ground.transform(harness.args.area, &harness.stands);
    let transform = aim.with_translation(eye);
    let cameras: Vec<Entity> = world
        .query_filtered::<Entity, With<Camera3d>>()
        .iter(world)
        .collect();
    for camera in cameras {
        world.entity_mut(camera).insert(transform);
    }
    world.resource_mut::<Harness>().walked += 1;
    if !frame.is_multiple_of(every) {
        return Ok(());
    }

    // The level of every plant in a tile in view, by the vertex stage's rule
    // for a pass with no dither. The tiles' own levels are a frame old here,
    // which the rule does not read.
    let mut now: std::collections::HashMap<ScatterId, runtime::TileLevel> = default();
    // By stratum: plants a level, plants that changed, and tiles that hold one.
    let mut strata: BTreeMap<String, (BTreeMap<String, u32>, u32, u32)> = BTreeMap::new();
    let before = std::mem::take(&mut world.resource_mut::<Harness>().walk_levels);
    for (tile, visible, place) in world
        .query::<(&runtime::ScatterTile, &ViewVisibility, &GlobalTransform)>()
        .iter(world)
    {
        if !visible.get() {
            continue;
        }
        let entry = strata.entry(tile.stratum().to_owned()).or_default();
        let mut changed_here = 0;
        for (id, point) in tile.points() {
            let at = place.transform_point(Vec3::from(point.position));
            let level = tile.level_of(at.distance(eye), point.seed);
            *entry.0.entry(level_name(level)).or_default() += 1;
            if before.get(&id).is_some_and(|&was| was != level) {
                changed_here += 1;
            }
            now.insert(id, level);
        }
        entry.1 += changed_here;
        entry.2 += u32::from(changed_here > 0);
    }
    let mut line = format!(
        "{{\"frame\":{frame},\"eye\":[{:.2},{:.2},{:.2}]",
        eye.x, eye.y, eye.z
    );
    for (stratum, (levels, changed, tiles)) in &strata {
        let _ = write!(
            line,
            ",\"{stratum}\":{{\"changed\":{changed},\"tiles_changed\":{tiles}"
        );
        for (level, plants) in levels {
            let _ = write!(line, ",\"{level}\":{plants}");
        }
        line.push('}');
    }
    line.push_str("}\n");
    std::fs::create_dir_all(&folder)?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("dolly.jsonl"))?
        .write_all(line.as_bytes())?;
    world.resource_mut::<Harness>().walk_levels = now;
    save_shot(world, folder.join(format!("f{frame:04}.png")))
}

/// The run's name in file names: mode, count, how it draws, and the label.
fn run_name(args: &Args) -> String {
    let what = if args.mode == Mode::World {
        if args.baseline {
            "world-baseline".to_owned()
        } else {
            "world-scatter".to_owned()
        }
    } else {
        args.mode.name().to_owned()
    };
    format!(
        "{what}{}-{}-{}{}{}{}{}",
        if args.mode == Mode::World && args.no_ground_cover {
            "-bare"
        } else if args.impostors {
            "-impostor"
        } else {
            ""
        },
        args.count,
        if args.no_indirect {
            "direct"
        } else {
            "indirect"
        },
        if args.shadows { "-shadows" } else { "" },
        if args.prepass { "-prepass" } else { "" },
        if args.hide > 0 { "-hidden" } else { "" },
        if args.label.is_empty() {
            String::new()
        } else {
            format!("-{}", args.label)
        },
    )
}

fn request_shot(world: &mut World, view: View) -> Result<()> {
    let harness = world.resource::<Harness>();
    let file = harness
        .args
        .shots
        .join(format!("{}-{}.png", run_name(&harness.args), view.name()));
    save_shot(world, file)
}

/// Asks for a picture of the camera's target, saved to `file` when it comes.
fn save_shot(world: &mut World, file: PathBuf) -> Result<()> {
    let harness = world.resource::<Harness>();
    let shots = Arc::clone(&harness.shots);
    let target = harness.target.clone();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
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

/// This process's resident memory, in megabytes.
fn resident_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .and_then(|rest| {
                    rest.trim()
                        .trim_end_matches("kB")
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
        })
        .map_or(0.0, |kb| kb / 1024.0)
}

/// What this view draws: entities, pieces by level, visible meshes, the
/// queued draws and the GPU's triangle counts.
fn census(world: &mut World) -> String {
    let entities = world.query::<()>().iter(world).count();
    let mut levels: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    for (piece, visibility) in world.query::<(&AshlarPiece, &ViewVisibility)>().iter(world) {
        let entry = levels.entry(piece.level).or_default();
        entry.0 += 1;
        if visibility.get() {
            entry.1 += 1;
        }
    }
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
    let visible_meshes = world
        .query::<(&ViewVisibility, &Mesh3d)>()
        .iter(world)
        .filter(|(v, _)| v.get())
        .count();
    let visible_plants: u64 = world
        .query::<(&ViewVisibility, &ScatterTile)>()
        .iter(world)
        .filter(|(v, _)| v.get())
        .map(|(_, tile)| u64::from(tile.count))
        .sum();
    let unculled = world
        .query_filtered::<(), With<NoFrustumCulling>>()
        .iter(world)
        .count();
    let draws = world
        .resource::<Draws>()
        .0
        .lock()
        .map(|d| *d)
        .unwrap_or_default();
    let store = world.resource::<DiagnosticsStore>();
    let counted = |pass: &str, what: &str| {
        store
            .iter()
            .find(|d| d.path().as_str() == format!("render/{pass}/{what}"))
            .and_then(bevy::diagnostic::Diagnostic::average)
            .unwrap_or(0.0)
    };
    let triangles = |pass: &str| counted(pass, "clipper_invocations");
    format!(
        "\"entities\":{entities},\"pieces\":{levels_json},\
         \"visible_mesh_entities\":{visible_meshes},\"visible_instanced_plants\":{visible_plants},\
         \"no_frustum_culling\":{unculled},\
         \"batch_sets\":{},\"bins\":{},\"unbatchable\":{},\"sorted_items\":{},\"non_mesh_items\":{},\"non_mesh_prepass\":{},\"non_mesh_shadow\":{},\
         \"opaque_pass_triangles\":{:.0},\"transparent_pass_triangles\":{:.0},\
         \"main_pass_triangles\":{:.0},\"prepass_triangles\":{:.0},\
         \"main_pass_triangles_out\":{:.0},\"main_pass_vertices\":{:.0},\
         \"main_pass_fragments\":{:.0}",
        draws.batch_sets,
        draws.bins,
        draws.unbatchable,
        draws.sorted,
        draws.non_mesh,
        draws.non_mesh_prepass,
        draws.non_mesh_shadow,
        triangles("main_opaque_pass_3d"),
        triangles("main_transparent_pass_3d"),
        triangles("main_opaque_pass_3d") + triangles("main_transparent_pass_3d"),
        triangles("early prepass"),
        counted("main_opaque_pass_3d", "clipper_primitives_out"),
        counted("main_opaque_pass_3d", "vertex_shader_invocations"),
        counted("main_opaque_pass_3d", "fragment_shader_invocations"),
    )
}

fn report(world: &mut World) -> Result<()> {
    let census = census(world) + &world_census(world);
    let harness = world.resource::<Harness>();
    let args = &harness.args;
    let view = args.views[harness.view];
    let samples = &harness.samples;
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
    let eye = view.transform(args.area, &harness.stands).translation;
    let line = format!(
        "{{\"label\":\"{}\",\"mode\":\"{}\",\"baseline\":{},\"ground_cover\":{},\"prepass\":{},\"count\":{},\"indirect\":{},\"shadows\":{},\
         \"view\":\"{}\",\"tile\":{},\"tiles\":{},\"area\":{:.1},\"scale\":{},\"level\":{},\
         \"level_triangles\":{:?},\"plant_triangles\":{},\"size\":\"{}x{}\",\"frames\":{},\
         \"eye\":[{:.1},{:.1},{:.1}],\"loaded_s\":{:.2},\"resident_mb\":{:.0},\
         \"frame_ms\":{},\"main_ms\":{},\"render_ms\":{},\"gpu_ms\":{},\"gpu_passes\":{passes},\
         {census}}}\n",
        args.label,
        args.mode.name(),
        args.baseline,
        args.mode == Mode::World && !args.no_ground_cover && !args.baseline,
        args.prepass,
        args.count,
        !args.no_indirect,
        args.shadows,
        view.name(),
        args.tile,
        harness.tiles,
        args.area,
        args.scale,
        args.level,
        harness.level_triangles,
        harness.plant_triangles,
        args.size.x,
        args.size.y,
        samples.len(),
        eye.x,
        eye.y,
        eye.z,
        harness.loaded_s.unwrap_or_default(),
        resident_mb(),
        stats(samples.iter().map(|s| s.frame)),
        stats(samples.iter().map(|s| s.main)),
        stats(samples.iter().map(|s| s.render)),
        stats(samples.iter().map(|s| s.gpu)),
    );
    print!("{line}");
    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&args.out)?
        .write_all(line.as_bytes())?;
    Ok(())
}
