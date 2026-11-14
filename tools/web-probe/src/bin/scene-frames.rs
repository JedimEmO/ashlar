//! The web demo's app run natively and headless, measured: what it spawned,
//! what one view draws, and how long its frames take.
//!
//! `scene-frames --scene NAME [--night|--day] [--quality full|handheld]
//!  [--lod N|bands] [--walk] [--interior] [--storey N] [--frames N]
//!  [--maps auto|raw|bc|astc] [--assets DIR] [--out FILE]`
//!
//! This is `ashlar_web::app` with `--screenshot` set, which renders offscreen
//! at 1280 by 800 with no window, no UI and no pipelined rendering, advances
//! time by a fixed sixtieth of a second a frame, and waits for the scene and
//! every map it wears to load before it captures. Here the capture is where
//! measuring starts: the exit the capture asks for is held back while `frames`
//! more frames are timed, and then one JSON line is appended to `out`.
//!
//! Frame time is wall time between successive ends of the `Last` schedule, so
//! it is the whole frame: the main world's update and the render world's,
//! serially. Per-pass GPU and CPU times come from Bevy's
//! `RenderDiagnosticsPlugin`, averaged over its history.
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write as _,
    io::Write as _,
    path::PathBuf,
    time::{Duration, Instant},
};

use ashlar_bevy::{anti_tiling::AntiTilingMaterial, prelude::AshlarPiece};
use ashlar_web::{LodView, Maps, Options, Quality};
use bevy::{
    diagnostic::DiagnosticsStore, ecs::entity_disabling::Disabled, prelude::*,
    render::diagnostic::RenderDiagnosticsPlugin,
};

#[derive(PartialEq, Eq)]
enum Phase {
    Loading,
    Measuring,
    Done,
}

#[derive(Resource)]
struct Measure {
    phase: Phase,
    started: Instant,
    loaded: Option<Duration>,
    last: Option<Instant>,
    frames: Vec<f64>,
    want: usize,
    out: PathBuf,
    label: String,
    scene: String,
}

fn parse() -> Result<(Options, usize, PathBuf, String), String> {
    let mut options = Options::default();
    let mut frames = 300;
    let mut out = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/web-probe/native/frames.jsonl"
    ));
    let mut label = Vec::new();
    // The run's name: its arguments, less where it writes.
    let all: Vec<String> = std::env::args().skip(1).collect();
    let mut skip = false;
    for arg in &all {
        if std::mem::take(&mut skip) {
            continue;
        }
        if arg == "--out" {
            skip = true;
            continue;
        }
        label.push(arg.trim_start_matches("--").to_owned());
    }
    let mut args = all.into_iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} wants a value"));
        match flag.as_str() {
            "--scene" => options.scene = Some(value()?),
            "--night" => options.night = Some(true),
            "--day" => options.night = Some(false),
            "--walk" => options.walk = true,
            "--interior" => options.hide_exterior = true,
            "--storey" => {
                options.max_storey = Some(value()?.parse().map_err(|_| "--storey wants a number")?);
            }
            "--quality" => {
                options.quality = match value()?.as_str() {
                    "full" => Quality::Full,
                    "handheld" => Quality::Handheld,
                    other => return Err(format!("unknown quality {other}")),
                };
            }
            "--lod" => {
                options.lod = match value()?.as_str() {
                    "bands" => LodView::Bands,
                    level => {
                        LodView::Force(level.parse().map_err(|_| "--lod wants bands or a level")?)
                    }
                };
            }
            "--frames" => frames = value()?.parse().map_err(|_| "--frames wants a number")?,
            "--maps" => {
                options.maps = match value()?.as_str() {
                    "auto" => Maps::Auto,
                    "raw" => Maps::Raw,
                    "bc" => Maps::BlockCompressed,
                    "astc" => Maps::Astc,
                    other => return Err(format!("unknown maps {other}")),
                };
            }
            "--assets" => options.assets = Some(value()?),
            "--out" => out = PathBuf::from(value()?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.assets.is_none() {
        options.assets =
            Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/web-probe/assets").into());
    }
    let shot = out.with_file_name(format!("{}.png", label.join("_").replace(['/', ' '], "-")));
    options.screenshot = Some(shot.to_string_lossy().into_owned());
    Ok((options, frames, out, label.join(" ")))
}

fn main() {
    let (options, frames, out, label) = match parse() {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("scene-frames: {error}");
            std::process::exit(2);
        }
    };
    let scene = options.scene.clone().unwrap_or_default();
    let mut app = ashlar_web::app(options);
    app.add_plugins(RenderDiagnosticsPlugin)
        .insert_resource(Measure {
            phase: Phase::Loading,
            started: Instant::now(),
            loaded: None,
            last: None,
            frames: Vec::new(),
            want: frames,
            out,
            label,
            scene,
        })
        .add_systems(Last, measure);
    app.run();
}

fn stats(values: &[f64]) -> String {
    let mut sorted = values.to_vec();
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
        "{{\"n\":{},\"median\":{:.2},\"p95\":{:.2},\"max\":{:.2},\"mean\":{:.2}}}",
        sorted.len(),
        at(0.5),
        at(0.95),
        sorted[sorted.len() - 1],
        mean
    )
}

fn texture_bytes(image: &Image) -> u64 {
    let descriptor = &image.texture_descriptor;
    let format = descriptor.format;
    let block = u64::from(format.block_copy_size(None).unwrap_or(4));
    let (bw, bh) = format.block_dimensions();
    let mut total = 0;
    for level in 0..descriptor.mip_level_count.max(1) {
        let w = (descriptor.size.width >> level).max(1).div_ceil(bw);
        let h = (descriptor.size.height >> level).max(1).div_ceil(bh);
        total +=
            u64::from(w) * u64::from(h) * u64::from(descriptor.size.depth_or_array_layers) * block;
    }
    total
}

/// What the scene spawned and what this view draws of it, as JSON fields.
fn census(world: &mut World) -> String {
    let disabled = world
        .query_filtered::<(), (With<AshlarPiece>, With<Disabled>)>()
        .iter(world)
        .count();
    let entities = world.query::<()>().iter(world).count();
    let all_disabled = world
        .query_filtered::<(), With<Disabled>>()
        .iter(world)
        .count();

    // Per level: (enabled, visible), and the visible meshes and materials.
    // Triangles are not counted here: a cooked mesh's indices leave the main
    // world when it is uploaded. The GPU's own count of what the main pass
    // drew is `render/main_opaque_pass_3d/clipper_invocations`.
    let mut levels: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut visible_meshes = HashSet::new();
    let mut visible_materials = HashSet::new();
    let mut all_materials = HashSet::new();
    let mut visible_extension = 0;
    let mut query = world.query::<(
        &AshlarPiece,
        &ViewVisibility,
        Option<&Mesh3d>,
        Option<&MeshMaterial3d<StandardMaterial>>,
        Option<&MeshMaterial3d<AntiTilingMaterial>>,
    )>();
    for (piece, visibility, mesh, standard, extension) in query.iter(world) {
        let entry = levels.entry(piece.level).or_default();
        entry.0 += 1;
        let material = standard
            .map(|m| format!("s{:?}", m.0.id()))
            .or_else(|| extension.map(|m| format!("e{:?}", m.0.id())));
        if let Some(material) = &material {
            all_materials.insert(material.clone());
        }
        if !visibility.get() {
            continue;
        }
        entry.1 += 1;
        if let Some(mesh) = mesh {
            visible_meshes.insert(mesh.0.id());
        }
        if let Some(material) = material {
            visible_materials.insert(material);
        }
        if extension.is_some() {
            visible_extension += 1;
        }
    }
    let mut other_visible = 0;
    let mut others =
        world.query_filtered::<&ViewVisibility, (With<Mesh3d>, Without<AshlarPiece>)>();
    for visibility in others.iter(world) {
        if visibility.get() {
            other_visible += 1;
        }
    }
    let (mut images, mut image_bytes) = (0, 0);
    for (_, image) in world.resource::<Assets<Image>>().iter() {
        images += 1;
        image_bytes += texture_bytes(image);
    }
    let lights = world.query::<&PointLight>().iter(world).count()
        + world.query::<&SpotLight>().iter(world).count();
    let mut levels_json = String::from("[");
    for (level, (enabled, visible)) in &levels {
        if levels_json.len() > 1 {
            levels_json.push(',');
        }
        let _ = write!(
            levels_json,
            "{{\"level\":{level},\"enabled\":{enabled},\"visible\":{visible} }}"
        );
    }
    levels_json.push(']');
    format!(
        "\"entities\":{entities},\"disabled_entities\":{all_disabled},\"pieces_enabled\":{},\"pieces_disabled\":{disabled},\
         \"levels\":{levels_json},\"visible_pieces\":{},\"visible_extension_pieces\":{visible_extension},\
         \"visible_distinct_meshes\":{},\
         \"visible_distinct_materials\":{},\"spawned_distinct_materials\":{},\
         \"other_visible_meshes\":{other_visible},\
         \"point_and_spot_lights\":{lights},\"images\":{images},\"image_gpu_bytes\":{image_bytes}",
        levels.values().map(|l| l.0).sum::<usize>(),
        levels.values().map(|l| l.1).sum::<usize>(),
        visible_meshes.len(),
        visible_materials.len(),
        all_materials.len(),
    )
}

fn diagnostics(world: &World) -> String {
    let mut out = String::from("{");
    let mut paths: Vec<(String, f64)> = world
        .resource::<DiagnosticsStore>()
        .iter()
        .filter_map(|d| Some((d.path().to_string(), d.average()?)))
        .collect();
    paths.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, value) in paths {
        if out.len() > 1 {
            out.push(',');
        }
        let _ = write!(out, "\"{path}\":{value:.4}");
    }
    out.push('}');
    out
}

fn measure(world: &mut World) {
    let exit = !world.resource::<Messages<AppExit>>().is_empty();
    let now = Instant::now();
    let phase = &world.resource::<Measure>().phase;
    match phase {
        Phase::Loading => {
            if !exit {
                return;
            }
            // The capture has been taken: everything is loaded and has
            // drawn for thirty frames.
            world.resource_mut::<Messages<AppExit>>().clear();
            let mut measure = world.resource_mut::<Measure>();
            measure.loaded = Some(measure.started.elapsed());
            measure.phase = Phase::Measuring;
            measure.last = Some(now);
        }
        Phase::Measuring => {
            if exit {
                world.resource_mut::<Messages<AppExit>>().clear();
            }
            let mut measure = world.resource_mut::<Measure>();
            if let Some(last) = measure.last {
                measure.frames.push((now - last).as_secs_f64() * 1000.0);
            }
            measure.last = Some(now);
            if measure.frames.len() < measure.want {
                return;
            }
            measure.phase = Phase::Done;
            let census = census(world);
            let diagnostics = diagnostics(world);
            let measure = world.resource::<Measure>();
            let line = format!(
                "{{\"label\":\"{}\",\"scene\":\"{}\",\"load_s\":{:.2},\"frame_ms\":{},{census},\"diagnostics\":{diagnostics}}}\n",
                measure.label,
                measure.scene,
                measure.loaded.unwrap_or_default().as_secs_f64(),
                stats(&measure.frames),
            );
            print!("{line}");
            if let Some(parent) = measure.out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&measure.out)
            {
                let _ = file.write_all(line.as_bytes());
            }
            world.write_message(AppExit::Success);
        }
        Phase::Done => {}
    }
}
