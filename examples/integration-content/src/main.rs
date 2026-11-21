//! The content step of a small game: a streamed settlement of terrain,
//! buildings, trees and rocks, cooked into the game's assets.
//!
//! ```text
//! cargo run --release -p integration-content                      # maps as baked
//! cargo run --release -p integration-content --features bc,astc   # and BC and ASTC copies
//! cargo run --release -p integration-game
//! ```
//!
//! The step itself is the library's [`cook`]; this binary picks its outputs
//! and says what it wrote. The world goes to `world/`: a manifest, one
//! terrain file per chunk, one file per building and prop, and the two trees'
//! impostor atlases. The first run bakes everything, which took 76 s on three
//! threads of a desktop with `--features bc`; later runs replay the cache
//! under `target/integration-content/cache` and take about 7 s, most of it
//! generating the world and the houses. The last line says where the time
//! went. A change to a house's dressing misses the cache for that house, and
//! its cook, one thread for up to 25 s, is most of the next run; the step
//! cooks three structures at once.
//!
//! The maps go to `materials/` as baked, which every device samples. Built
//! with `--features bc`, the step also writes `materials-bc/`: BC7, BC5 and
//! BC6H, a quarter of the memory on a desktop GPU, and nothing a phone can
//! sample. With `--features astc` it writes `materials-astc/`: ASTC 4x4, a
//! quarter of the memory on a phone, which most desktop GPUs cannot sample.
//! The game loads the copy `MapCopy::best` names for its adapter among the
//! ones that are there, and the raw one when that copy will not load. The
//! impostor atlases are written once, raw, so every adapter can sample them.
//!
//! `--only house-stone,house-stone-yard` cooks those structures again over
//! what the last whole run wrote, and nothing else: each one's file and its
//! loose things, the same bytes the whole step writes for them
//! ([`integration_content::cook_only`]). It is how `just look` takes a still
//! of one house a few seconds after a change to it. `--at X,Z`, given once or
//! more, cooks again the houses those world points stand in, and runs the
//! whole step when one stands in none. `--threads N` bakes and cooks on N
//! threads in place of three, so `--threads 1` cooks one structure at a time.
//!
//! `integration-content populated` writes nothing into the game's assets: it
//! prints how full each room and yard is, what `just populated` shows (see
//! `populated` below).
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use ashlar_content::{Content, MaterialOutput, TextureEncoding};
use integration_content::{
    ASSETS, CACHE, CookOptions, cook_jobs, cook_only, cook_with, stages_line,
};

/// Bytes as megabytes, for a progress line.
#[expect(
    clippy::cast_precision_loss,
    reason = "a progress line, to one decimal"
)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}

/// Where `populated` cooks, beside the content step's cache and apart from
/// the game's assets, which it leaves alone.
const REPORT_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/populated/assets");

/// `integration-content populated`: how full each room of the four houses,
/// each yard, the common and each street is, as a table, the figures of
/// [`integration_content::populated`]. Each structure is cooked as the step
/// cooks it, into `target/populated/assets`, through the step's own cache,
/// for its triangles and bytes, so one the step has cooked replays.
/// `--no-cook` leaves those two columns out, `--only a,b` measures only those
/// structures, `--json` prints the rows as JSON and `--threads N` cooks on N
/// threads in place of three.
fn populated(arguments: impl Iterator<Item = String>) -> Result<()> {
    use integration_content::{FIXED, populated, select, structure_keys};

    let (mut json, mut cook, mut threads) = (false, true, 3);
    let mut only: Vec<String> = Vec::new();
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--json" => json = true,
            "--no-cook" => cook = false,
            "--only" => only.extend(list(arguments.next())),
            "--threads" => {
                threads = arguments
                    .next()
                    .and_then(|n| n.parse().ok())
                    .context("--threads takes a count")?;
            }
            other => bail!(
                "unknown argument {other:?}; the report takes --only, --json, --no-cook and \
                 --threads"
            ),
        }
    }
    if only.is_empty() {
        only = structure_keys()
            .into_iter()
            .filter(|key| !FIXED.contains(&key.as_str()))
            .collect();
    }
    let started = Instant::now();
    let selected = select(&only)?;
    let built = started.elapsed();
    let mut fills = populated::measure(&selected);
    if cook {
        let content = Content::new(REPORT_ROOT)
            .resolution(Some(512))
            .threads(NonZeroUsize::new(threads))
            .cache(Some(CACHE));
        populated::costs(&content, &selected, &mut fills, cook_jobs(threads))?;
    }
    if json {
        println!("{}", populated::json(&fills));
    } else {
        print!("{}", populated::table(&fills));
    }
    eprintln!(
        "populated: {} rows in {:.1?}, {built:.1?} of it building{}",
        fills.len(),
        started.elapsed(),
        if cook { " and the rest cooking" } else { "" }
    );
    Ok(())
}

/// A comma-separated list's entries, trimmed, the empty ones left out.
fn list(value: Option<String>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The step's own arguments: the structures `--only` and `--at` name, empty
/// for the whole step, and the threads.
fn step_arguments(mut arguments: impl Iterator<Item = String>) -> Result<(Vec<String>, usize)> {
    let mut only: Vec<String> = Vec::new();
    let mut at_points: Vec<[f64; 2]> = Vec::new();
    // Three threads: the step is a background job on a developer's machine,
    // and a cache makes every run after the first quick anyway.
    let mut threads = 3;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--only" => only.extend(list(arguments.next())),
            "--at" => {
                let point = arguments.next().unwrap_or_default();
                let at: Vec<f64> = point
                    .split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect();
                let [x, z] = at[..] else {
                    bail!("--at takes X,Z, not {point:?}");
                };
                at_points.push([x, z]);
            }
            "--threads" => {
                threads = arguments
                    .next()
                    .and_then(|n| n.parse().ok())
                    .context("--threads takes a count")?;
            }
            other => {
                bail!("unknown argument {other:?}; the step takes --only, --at and --threads")
            }
        }
    }
    if !at_points.is_empty() {
        let found: Vec<Option<&str>> = at_points
            .iter()
            .map(|point| integration_content::houses::house_at(*point))
            .collect();
        if found.iter().all(Option::is_some) {
            for id in found.into_iter().flatten() {
                if !only.iter().any(|each| each == id) {
                    only.push(id.to_owned());
                }
            }
        } else {
            println!("a point stands in no house, so the whole step runs");
            only.clear();
        }
    }
    Ok((only, threads))
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1).peekable();
    if arguments.peek().map(String::as_str) == Some("populated") {
        return populated(arguments.skip(1));
    }
    let (only, threads) = step_arguments(arguments)?;
    let content = Content::new(ASSETS)
        .resolution(Some(512))
        .threads(NonZeroUsize::new(threads))
        .cache(Some(CACHE));
    let mut outputs = vec![MaterialOutput {
        directory: "materials",
        encoding: TextureEncoding::Raw,
    }];
    let mut stale = Vec::new();
    for (wanted, directory, encoding) in [
        (
            cfg!(feature = "bc"),
            "materials-bc",
            TextureEncoding::BlockCompressed,
        ),
        (
            cfg!(feature = "astc"),
            "materials-astc",
            TextureEncoding::Astc,
        ),
    ] {
        if wanted {
            outputs.push(MaterialOutput {
                directory,
                encoding,
            });
        } else {
            stale.push(directory);
        }
    }

    let started = Instant::now();
    if !only.is_empty() {
        let cooked = cook_only(&content, &only, &outputs, cook_jobs(threads))?;
        for (path, bytes) in &cooked.structures {
            println!("{path}, {:.2} MB", megabytes(*bytes));
        }
        println!(
            "{} loose thing files, {:.2} MB",
            cooked.things.len(),
            megabytes(cooked.things.iter().map(|thing| thing.bytes).sum())
        );
        println!(
            "content step, only {}: {:.1?} ({})",
            only.join(","),
            started.elapsed(),
            stages_line(&cooked.stages)
        );
        return Ok(());
    }
    for directory in stale {
        // A copy left by an earlier run with the feature would be loaded in
        // place of the maps this run wrote.
        let stale = Path::new(ASSETS).join(directory);
        if stale.exists() {
            std::fs::remove_dir_all(&stale)?;
        }
    }
    // The content has a cache, so the structures are cooked into it a few at
    // once before the world's writer comes to them.
    let cooked = cook_with(
        &content,
        &CookOptions {
            outputs: &outputs,
            impostors: true,
        },
        Some(cook_jobs(threads)),
    )?;
    let world = &cooked.world;
    let directories: Vec<&str> = outputs.iter().map(|output| output.directory).collect();
    println!(
        "{} chunks; {} files ({} terrain, {} structures, {} props) and {}, {:.1} MB",
        world.chunks_written,
        world.chunks_written + world.structures_written + world.props_written,
        world.chunks_written,
        world.structures_written,
        world.props_written,
        world.manifest_path,
        megabytes(world.bytes)
    );
    println!(
        "{} loose thing files under {}, {:.1} MB",
        cooked.things.len(),
        integration_content::houses::THINGS_DIR,
        megabytes(cooked.things.iter().map(|thing| thing.bytes).sum())
    );
    println!(
        "{} bound materials into {}; maps and impostors {:.1} MB",
        cooked.bound.len(),
        directories.join(" and "),
        megabytes(cooked.material_bytes)
    );
    println!(
        "content step: {:.1?} ({})",
        started.elapsed(),
        stages_line(&cooked.stages)
    );
    Ok(())
}
