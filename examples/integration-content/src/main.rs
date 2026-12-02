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
//! terrain file per chunk and one scatter file beside it for the chunk's
//! grass and understory, one file per building and prop, and the two trees'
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
//! `--people-maps half` cooks every person's maps at half the side, a quarter
//! of the bytes, which is what the site asks for.
//!
//! `integration-content diary [DAY] [--at HOUR] [--place station|metropolis]` prints what
//! the village's people, the station's crew or the city's people do on a day, or where
//! each of them is at an hour, from the place's village file.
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
    ASSETS, CACHE, CookOptions, cook_jobs, cook_only, cook_with, people::PeopleMaps, stages_line,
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
    let mut place = "settlement".to_owned();
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--json" => json = true,
            "--no-cook" => cook = false,
            "--only" => only.extend(list(arguments.next())),
            "--place" => place = arguments.next().context("--place takes a name")?,
            "--threads" => {
                threads = arguments
                    .next()
                    .and_then(|n| n.parse().ok())
                    .context("--threads takes a count")?;
            }
            other => bail!(
                "unknown argument {other:?}; the report takes --only, --json, --no-cook, \
                 --threads and --place"
            ),
        }
    }
    if place == "station" {
        return station_populated(&only, json, cook.then_some(threads));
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

/// `populated --place station`: each room of each built station section,
/// measured from the sections the station's step builds, `--only` keeping
/// the sections it names. With `cook` (threads) the sections are cooked
/// into `target/populated/assets` as the houses are, through the step's
/// cache, for the cost columns; `--no-cook` leaves them empty.
fn station_populated(only: &[String], json: bool, cook: Option<usize>) -> Result<()> {
    use integration_content::{populated, station};
    let started = Instant::now();
    let mut fills = Vec::new();
    let mut sections = station::sections()?;
    sections.retain(|section| only.is_empty() || only.iter().any(|id| id == section.id));
    for section in &sections {
        let rows = populated::station(section);
        let whole = populated::Fill {
            room: "-".into(),
            kind: "section".into(),
            household: "-".into(),
            area: rows.iter().map(|row| row.area).sum(),
            floor_things: rows.iter().map(|row| row.floor_things).sum(),
            wall: rows.iter().map(|row| row.wall).sum(),
            covered: rows.iter().map(|row| row.covered).sum(),
            longest_empty: rows.iter().map(|r| r.longest_empty).fold(0.0, f64::max),
            surfaces: rows.iter().map(|row| row.surfaces).sum(),
            filled: rows.iter().map(|row| row.filled).sum(),
            loose: rows.iter().map(|row| row.loose).sum(),
            merged: rows.iter().map(|row| row.merged).sum(),
            cost: None,
            structure: section.id.to_owned(),
        };
        fills.extend(rows);
        fills.push(whole);
    }
    if let Some(threads) = cook {
        let content = Content::new(REPORT_ROOT)
            .resolution(Some(512))
            .threads(NonZeroUsize::new(threads))
            .cache(Some(CACHE));
        populated::station_costs(&content, &sections, &mut fills, cook_jobs(threads))?;
    }
    if json {
        println!("{}", populated::json(&fills));
    } else {
        print!("{}", populated::table(&fills));
    }
    eprintln!(
        "populated, station: {} rows in {:.1?}",
        fills.len(),
        started.elapsed()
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
/// for the whole step, the threads, the place, `settlement` unless
/// `--place` names another, and how large the people's maps are, full unless
/// `--people-maps half`.
fn step_arguments(
    mut arguments: impl Iterator<Item = String>,
) -> Result<(Vec<String>, usize, String, PeopleMaps)> {
    let mut place = "settlement".to_owned();
    let mut people_maps = PeopleMaps::Full;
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
            "--place" => place = arguments.next().context("--place takes a name")?,
            "--people-maps" => {
                people_maps = arguments
                    .next()
                    .as_deref()
                    .and_then(PeopleMaps::parse)
                    .context("--people-maps takes full or half")?;
            }
            other => {
                bail!(
                    "unknown argument {other:?}; the step takes --only, --at, --threads, \
                     --place and --people-maps"
                )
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
    match place.as_str() {
        "settlement" | "station" | "metropolis" => Ok((only, threads, place, people_maps)),
        other => {
            bail!("there is no place {other:?}; the places are settlement, station and metropolis")
        }
    }
}

/// The copies of the maps a build writes, under `station/` for the station,
/// and the directories of the copies it does not, which an earlier build
/// with the feature may have left.
fn map_outputs(place: &str) -> (Vec<MaterialOutput<'static>>, Vec<&'static str>) {
    let maps = |directory: &'static str| -> &'static str {
        match (place, directory) {
            ("station", "materials") => "station/materials",
            ("station", "materials-bc") => "station/materials-bc",
            ("station", _) => "station/materials-astc",
            ("metropolis", "materials") => "metropolis/materials",
            ("metropolis", "materials-bc") => "metropolis/materials-bc",
            ("metropolis", _) => "metropolis/materials-astc",
            _ => directory,
        }
    };
    let mut outputs = vec![MaterialOutput {
        directory: maps("materials"),
        encoding: TextureEncoding::Raw,
    }];
    let mut stale = Vec::new();
    for (wanted, directory, encoding) in [
        (
            cfg!(feature = "bc"),
            maps("materials-bc"),
            TextureEncoding::BlockCompressed,
        ),
        (
            cfg!(feature = "astc"),
            maps("materials-astc"),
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
    (outputs, stale)
}

/// `--place station`: the station's whole step, or its `--only` structures
/// again, under `station/`.
fn station_step(
    content: &Content,
    only: &[String],
    outputs: &[MaterialOutput<'_>],
    stale: &[&str],
    (threads, people_maps): (usize, PeopleMaps),
    started: Instant,
) -> Result<()> {
    use integration_content::station;
    if !only.is_empty() {
        let cooked = station::cook_only(content, only, outputs, cook_jobs(threads))?;
        for (path, bytes) in &cooked.structures {
            println!("{path}, {:.2} MB", megabytes(*bytes));
        }
        println!(
            "station, only {}: {:.1?}",
            only.join(","),
            started.elapsed()
        );
        return Ok(());
    }
    for directory in stale {
        let stale = Path::new(ASSETS).join(directory);
        if stale.exists() {
            std::fs::remove_dir_all(&stale)?;
        }
    }
    let cooked = station::cook(content, outputs, cook_jobs(threads))?;
    for structure in &cooked.world.manifest.chunks[0].structures {
        println!("{}", structure.asset);
    }
    println!(
        "{} structures, {:.1} MB; {} loose thing files, {:.2} MB; {} bound materials, {:.1} MB",
        cooked.world.structures_written,
        megabytes(cooked.world.bytes),
        cooked.things.len(),
        megabytes(cooked.things.iter().map(|thing| thing.bytes).sum()),
        cooked.bound.len(),
        megabytes(cooked.material_bytes)
    );
    let people_started = Instant::now();
    let sections = station::sections()?;
    let people = integration_content::people::cook_station(
        Path::new(ASSETS),
        Path::new(integration_content::people::SOURCE),
        threads,
        people_maps,
        &sections,
    )?;
    say_people(
        &people,
        integration_content::people::STATION,
        people_started,
    );
    println!(
        "station step: {:.1?} ({})",
        started.elapsed(),
        stages_line(&cooked.stages)
    );
    Ok(())
}

/// `--place metropolis`: the metropolis's whole step, under `metropolis/`.
fn metropolis_step(
    content: &Content,
    outputs: &[MaterialOutput<'_>],
    stale: &[&str],
    (threads, people_maps): (usize, PeopleMaps),
    started: Instant,
) -> Result<()> {
    use integration_content::metropolis;
    for directory in stale {
        let stale = Path::new(ASSETS).join(directory);
        if stale.exists() {
            std::fs::remove_dir_all(&stale)?;
        }
    }
    let cooked = metropolis::cook(content, outputs, cook_jobs(threads))?;
    println!(
        "{} chunks, {} structures, {:.1} MB; {} loose thing files, {:.2} MB; {} bound materials, {:.1} MB",
        cooked.world.chunks_written,
        cooked.world.structures_written,
        megabytes(cooked.world.bytes),
        cooked.things.len(),
        megabytes(cooked.things.iter().map(|thing| thing.bytes).sum()),
        cooked.bound.len(),
        megabytes(cooked.material_bytes)
    );
    let people_started = Instant::now();
    let people = integration_content::people::cook_metropolis(
        Path::new(ASSETS),
        Path::new(integration_content::people::SOURCE),
        threads,
        people_maps,
        &metropolis::blocks()?,
    )?;
    say_people(
        &people,
        integration_content::people::METROPOLIS,
        people_started,
    );
    println!(
        "metropolis step: {:.1?} ({})",
        started.elapsed(),
        stages_line(&cooked.stages)
    );
    Ok(())
}

/// Says what a cook of people wrote.
fn say_people(
    people: &integration_content::people::CookedPeople,
    cast: integration_content::people::Cast,
    started: Instant,
) {
    match &people.skipped {
        Some(why) => println!("no people: {why}"),
        None => println!(
            "people: {} files written and {} bodies and wardrobes kept under {}, {:.1} MB, {:.1?}",
            people.written.len(),
            people.kept,
            cast.dir,
            megabytes(people.bytes),
            started.elapsed()
        ),
    }
    if people.bc_bytes > 0 {
        println!(
            "and with BC7 maps under {}, {:.1} MB",
            cast.bc_dir,
            megabytes(people.bc_bytes)
        );
    }
}

/// `integration-content diary [DAY] [--at HOUR] [--place station]`: what the village's
/// people do on a day, read from the village's file as the game reads it. With `--at`,
/// where each of them is at that hour and what they are about. With `--place station`,
/// the station's crew.
fn diary(mut arguments: impl Iterator<Item = String>) -> Result<()> {
    use ashlar_people_life::{Life, Village};
    let mut day = 1_u32;
    let mut at = None;
    let mut file_name = integration_content::village::VILLAGE_FILE;
    while let Some(argument) = arguments.next() {
        if argument == "--place" {
            file_name = match arguments.next().as_deref() {
                Some("station") => integration_content::station::village::VILLAGE_FILE,
                Some("metropolis") => integration_content::metropolis::village::VILLAGE_FILE,
                Some("settlement") => integration_content::village::VILLAGE_FILE,
                other => {
                    bail!(
                        "there is no place {other:?}; the places are settlement, station and \
                         metropolis"
                    )
                }
            };
        } else if argument == "--at" {
            at = Some(
                arguments
                    .next()
                    .and_then(|hour| hour.parse::<f32>().ok())
                    .context("--at takes an hour")?,
            );
        } else {
            day = argument.parse().context("the day is a number, from 1")?;
        }
    }
    let file = Path::new(ASSETS).join(file_name);
    let text = std::fs::read_to_string(&file)
        .with_context(|| format!("{}; run the content step first", file.display()))?;
    let village: Village = ron::from_str(&text).context("the village's file")?;
    let mut life = Life::new(village)?;
    for resident in 0..life.village().residents.len() {
        let who = life.village().residents[resident].clone();
        if let Some(hour) = at {
            let time = life.time_of(day, hour);
            let moment = life.moment(resident, time);
            println!(
                "{:<16} {:<12} [{:6.1}, {:6.1}] {}{}",
                who.name,
                who.calling,
                moment.at.x,
                moment.at.y,
                life.about(resident, time),
                if moment.seen { "" } else { " (unseen)" }
            );
        } else {
            println!("{} the {}, day {day}", who.name, who.calling);
            // Their day starts when they wake, so noon is in it.
            for line in life.diary(resident, life.time_of(day, 12.0)) {
                println!("  {line}");
            }
        }
    }
    Ok(())
}

/// Cooks the settlement's people and says what was written.
fn cook_people(threads: usize, maps: PeopleMaps, lamps: &[[f64; 2]]) -> Result<()> {
    let people_started = Instant::now();
    let people = integration_content::people::cook(
        Path::new(ASSETS),
        Path::new(integration_content::people::SOURCE),
        threads,
        maps,
        lamps,
    )?;
    say_people(&people, integration_content::people::HAMLET, people_started);
    if let Some(seconds) = people.close_workshop {
        println!("the workshop for close-ups took {seconds:.1} s to set up");
    }
    for (name, plain, bc, seconds) in &people.close_ups {
        println!(
            "close-up head {name}: {:.2} MB, {:.2} MB with BC7 maps{}",
            megabytes(*plain),
            megabytes(*bc),
            seconds.map_or_else(|| ", kept".to_owned(), |s| format!(", cooked in {s:.1} s"))
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1).peekable();
    if arguments.peek().map(String::as_str) == Some("populated") {
        return populated(arguments.skip(1));
    }
    if arguments.peek().map(String::as_str) == Some("diary") {
        return diary(arguments.skip(1));
    }
    let (only, threads, place, people_maps) = step_arguments(arguments)?;
    let content = Content::new(ASSETS)
        .resolution(Some(512))
        .threads(NonZeroUsize::new(threads))
        .cache(Some(CACHE));
    let station = place == "station";
    let (outputs, stale) = map_outputs(&place);

    let started = Instant::now();
    if place == "metropolis" {
        return metropolis_step(&content, &outputs, &stale, (threads, people_maps), started);
    }
    if station {
        return station_step(
            &content,
            &only,
            &outputs,
            &stale,
            (threads, people_maps),
            started,
        );
    }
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
        "{} scatter files beside the terrain, the grass and the understory, {:.1} MB",
        world.scatter_written,
        megabytes(world.scatter_bytes)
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
    cook_people(threads, people_maps, &cooked.lamps)?;
    println!(
        "content step: {:.1?} ({})",
        started.elapsed(),
        stages_line(&cooked.stages)
    );
    Ok(())
}
