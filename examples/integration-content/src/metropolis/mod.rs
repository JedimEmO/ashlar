//! The metropolis: the game's third place, a district of the dark city by
//! night, walked at street level.
//!
//! The buildings are the showcase's city kit, block by block
//! ([`ashlar_showcase::city::district`]): towers four to a lot with back
//! alleys between them, a landmark on its forecourt, tenements and a night
//! market. Nothing of the kit is written again here. What is the game's is
//! the plan of the district ([`lots`]), how it is cut into chunks, where the
//! player starts and who lives in it.
//!
//! The frame is the kit's: metres, `+Y` up, the carriageways at `y = 0` and
//! the pavements at [`KERB`]. A street runs along every grid line, node
//! `(i, j)` at `(i * PITCH, j * PITCH)`, and block `(i, j)` stands north-east
//! of it. One chunk holds a node, the carriageways east and north of it and
//! the block between them, so a chunk's square is one pitch a side and the
//! world streams block by block: the blocks near the player are drawn whole
//! and the rest from their far levels, the kit's stand-ins. The chunk's
//! "terrain" is its streets, as the station's is its hull, since a city has
//! no height field. A last row and column of chunks hold the streets that
//! close the grid and no block.
//!
//! Past the district the city goes on as a [`skyline`]: a ring of towers
//! cooked at their far levels only, which nobody walks among.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use anyhow::{Context, Result, ensure};
use ashlar::world::{ChunkManifest, PlacedWorldAsset, WORLD_MANIFEST_VERSION, WorldManifest};
use ashlar::{Building, LodPolicy};
use ashlar_content::{Content, LIBRARY_FILE, MaterialOutput};
use ashlar_showcase::city::{self, DistrictBlock, LotKind};

use crate::{Cooked, Flattened, bound_materials, flatten};

pub use ashlar_showcase::city::{BLOCK, KERB, LOT, PITCH, ROAD, SIDEWALK};

pub mod cast;
pub mod village;

/// Where the metropolis's files go, under the game's assets.
pub const DIR: &str = "metropolis";
/// The world: its manifest and `structures/`.
pub const WORLD_DIR: &str = "metropolis/world";
/// The maps, and beside them `metropolis/materials-bc` and `-astc`.
pub const MAPS_DIR: &str = "metropolis/materials";
/// The seed the district's towers are drawn from.
pub const SEED: u64 = 7;
/// Blocks east to west and south to north.
pub const BLOCKS: [u32; 2] = [3, 3];
/// The skyline's structure.
pub const SKYLINE: &str = "metropolis-skyline";

/// What each lot holds, `lots()[j][i]` for block `(i, j)`, south row first.
///
/// The walk starts in the south-west and the landmark stands in the middle,
/// so it is over the rooftops from every street. The market is the block
/// west of it, and the tenements stand south and north of the market, so
/// the people who live in them are a street away from it: a game hour is a
/// minute, and somebody who lives three blocks from the stalls spends the
/// evening walking to them.
#[must_use]
pub fn lots() -> Vec<Vec<LotKind>> {
    use LotKind::{Landmark, Market, Tenements, Towers};
    vec![
        vec![Tenements([7, 9]), Towers(24), Towers(16)],
        vec![Market, Landmark(64), Towers(28)],
        vec![Tenements([8, 6]), Towers(22), Towers(20)],
    ]
}

/// The blocks of the district, each a building in the district's frame.
///
/// # Errors
///
/// A block that does not validate, which would be a bug in the kit.
pub fn blocks() -> Result<Vec<DistrictBlock>> {
    Ok(city::district(SEED, &lots())?)
}

/// The key of block `(i, j)`'s structure.
#[must_use]
pub fn block_key(coords: [u32; 2]) -> String {
    format!("metropolis-block-{}-{}", coords[0], coords[1])
}

/// The key of the streets a node lays, by whether a carriageway leaves it
/// east and north.
#[must_use]
pub fn streets_key(east: bool, north: bool) -> &'static str {
    match (east, north) {
        (true, true) => "metropolis-streets",
        (true, false) => "metropolis-streets-east",
        (false, true) => "metropolis-streets-north",
        (false, false) => "metropolis-streets-node",
    }
}

/// Every structure the place cooks, by key: the blocks, the four street
/// cells and the skyline.
///
/// # Errors
///
/// A recipe that does not validate.
pub fn structures() -> Result<BTreeMap<String, Building>> {
    let mut out = BTreeMap::new();
    for block in blocks()? {
        out.insert(block_key(block.coords), block.building);
    }
    for (east, north) in [(true, true), (true, false), (false, true), (false, false)] {
        out.insert(
            streets_key(east, north).to_owned(),
            city::street_cell(east, north)?,
        );
    }
    out.insert(SKYLINE.to_owned(), skyline()?);
    Ok(out)
}

/// The city past the district: a ring of blocks round it, two deep, of
/// towers and nothing else, drawn from their far levels ([`skyline_ladder`]).
///
/// # Errors
///
/// A recipe that does not validate.
pub fn skyline() -> Result<Building> {
    Ok(city::skyline(SEED, BLOCKS, SKYLINE_DEPTH)?)
}

/// How many blocks deep the skyline stands round the district.
pub const SKYLINE_DEPTH: u32 = 2;

/// The ladder the skyline is cooked with: the last level of
/// [`LodPolicy::ladder`] alone, since nobody comes nearer than a street's
/// width to it.
#[must_use]
pub fn skyline_ladder() -> Vec<LodPolicy> {
    LodPolicy::ladder().split_off(2)
}

/// The graphs and definitions the metropolis cooks against: the showcase's,
/// which hold the city kit's.
#[must_use]
pub fn materials() -> (
    ashlar_material::MaterialGraphLibrary,
    ashlar::MaterialLibrary,
) {
    (
        ashlar_showcase::materials::graphs(),
        ashlar_showcase::library::materials(),
    )
}

/// Where the metropolis writes the structure keyed `key`, under the assets.
#[must_use]
pub fn structure_path(key: &str) -> String {
    format!("{WORLD_DIR}/structures/{key}.ashlar")
}

/// World `[x, z]` of node `(i, j)`.
#[must_use]
pub fn node(i: u32, j: u32) -> [f64; 2] {
    [f64::from(i) * PITCH, f64::from(j) * PITCH]
}

/// The manifest: a chunk for every node of the grid, its streets as its
/// ground and, inside the district, its block. The skyline is placed by the
/// middle chunk, which is near from everywhere in the district.
#[must_use]
pub fn manifest() -> WorldManifest {
    let [nx, nz] = BLOCKS;
    let mut chunks = Vec::new();
    for j in 0..=nz {
        for i in 0..=nx {
            let [x, z] = node(i, j);
            let (east, north) = (i < nx, j < nz);
            let placed = |key: &str| PlacedWorldAsset {
                id: key.to_owned(),
                asset: structure_path(key),
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                wet: 0.0,
                tint: [1.0; 3],
                wear: 0.0,
                room: None,
            };
            let mut structures = Vec::new();
            if east && north {
                structures.push(placed(&block_key([i, j])));
            }
            if [i, j] == [nx / 2, nz / 2] {
                structures.push(placed(SKYLINE));
            }
            chunks.push(ChunkManifest {
                coords: [i32::try_from(i).unwrap_or(0), i32::try_from(j).unwrap_or(0)],
                // The square from half a carriageway west and south of the
                // node, so it holds both carriageways whole and the block.
                center_xz: [x + PITCH / 2.0 - ROAD / 2.0, z + PITCH / 2.0 - ROAD / 2.0],
                terrain_asset: structure_path(streets_key(east, north)),
                terrain_translation: [x, 0.0, z],
                structures,
                props: Vec::new(),
                scatter_asset: None,
                water_asset: None,
            });
        }
    }
    WorldManifest {
        version: WORLD_MANIFEST_VERSION,
        id: "integration:metropolis".into(),
        chunk_size: PITCH,
        stream_load_distance: LOAD_DISTANCE,
        stream_unload_distance: UNLOAD_DISTANCE,
        chunks,
        scatter_species: BTreeMap::new(),
    }
}

/// A chunk whose square comes this near the player is drawn whole: the block
/// stood on and the ones across its streets. A far chunk spawns only what is
/// drawn past this less the far ring's 20 m overhang, so it has to be that
/// much more than where a block's nearest level ends ([`NEAR_LEVEL`]), or a
/// far block spawns every chair and bottle it will never draw.
pub const LOAD_DISTANCE: f32 = 64.0;
/// A whole chunk is let go to its far levels past this.
pub const UNLOAD_DISTANCE: f32 = 76.0;
/// Where a block's nearest level ends, metres from a piece: its interiors,
/// furniture and goods are drawn to here.
pub const NEAR_LEVEL: f32 = 36.0;

/// The ladder a block and the streets are cooked with: [`LodPolicy::ladder`]
/// with its first level ending at [`NEAR_LEVEL`].
#[must_use]
pub fn block_ladder() -> Vec<LodPolicy> {
    let mut ladder = LodPolicy::ladder();
    ladder[0].until = Some(NEAR_LEVEL);
    ladder
}

/// World `[x, z]` where the player starts: on the pavement at the district's
/// south-west corner, under the first block's towers. The game's
/// `landmarks::metropolis::SPAWN` is its twin.
pub const SPAWN: [f64; 2] = [12.0, 7.6];
/// The way the player faces at the spawn: east along the pavement, turned a
/// little to the road so the street and not the wall fills the first frame.
pub const SPAWN_FACING: [f64; 2] = [0.995, -0.0998];

/// The whole metropolis step under `content`'s root: every structure to
/// [`structure_path`], the manifest, and the bound materials into each of
/// `outputs`, which name directories under [`DIR`].
///
/// # Errors
///
/// A recipe, a cook or a write that fails, or a bound material the library
/// does not hold.
pub fn cook(
    content: &Content,
    outputs: &[MaterialOutput<'_>],
    jobs: NonZeroUsize,
) -> Result<Cooked> {
    let started = std::time::Instant::now();
    let structures = structures()?;
    let built = started.elapsed();
    let (graphs, definitions) = materials();
    let Flattened {
        structures,
        library,
        ..
    } = flatten(structures, Vec::new(), &definitions)?;
    let written = write(content, &structures, jobs)?;
    let files: BTreeSet<String> = written.iter().map(|(path, _)| path.clone()).collect();
    let manifest = manifest();
    manifest.validate()?;
    let world = ashlar_world::GeneratedWorld {
        manifest: manifest.clone(),
        terrain_chunks: BTreeMap::new(),
        prop_catalog: BTreeMap::new(),
        chunk_specs: BTreeMap::new(),
        scatter_strata: Vec::new(),
        scatter: BTreeMap::new(),
        plantings: Vec::new(),
        water: BTreeMap::new(),
    };
    let manifest_path = format!("{WORLD_DIR}/{}", ashlar_content::WORLD_FILE);
    let text = world.manifest_ron()?;
    let full = content.root().join(&manifest_path);
    std::fs::create_dir_all(full.parent().context("a manifest has a directory")?)?;
    std::fs::write(&full, &text).with_context(|| format!("writing {}", full.display()))?;
    let bound = bound_materials(content.root(), &files, &library)?;
    let missing: Vec<&String> = bound
        .iter()
        .filter(|key| !library.materials.contains_key(*key))
        .collect();
    ensure!(
        missing.is_empty(),
        "the metropolis binds materials the library does not hold: {missing:?}"
    );
    let mut subset = library;
    subset.materials.retain(|key, _| bound.contains(key));
    let materials = content
        .write_materials_as(&graphs, &subset, outputs)
        .context("baking the metropolis's materials")?;
    let bytes: usize = written.iter().map(|(_, bytes)| bytes).sum::<usize>() + text.len();
    Ok(Cooked {
        world: ashlar_content::WorldWritten {
            manifest_path,
            chunks_written: manifest.chunks.len(),
            props_written: 0,
            structures_written: written.len(),
            scatter_written: 0,
            water_written: 0,
            water_bytes: 0,
            scatter_bytes: 0,
            manifest,
            bytes,
        },
        things: Vec::new(),
        libraries: outputs
            .iter()
            .map(|output| format!("{}/{LIBRARY_FILE}", output.directory.trim_end_matches('/')))
            .collect(),
        bound,
        material_bytes: materials.iter().map(|m| m.bytes).sum(),
        stages: vec![
            ("metropolis", built),
            ("cook", started.elapsed().saturating_sub(built)),
        ],
        lamps: Vec::new(),
    })
}

/// Cook each of `structures` to [`structure_path`], `jobs` at once: the
/// skyline with [`skyline_ladder`] and every other with [`block_ladder`].
/// Answers each file and its bytes.
fn write(
    content: &Content,
    structures: &BTreeMap<String, Building>,
    jobs: NonZeroUsize,
) -> Result<Vec<(String, usize)>> {
    let content = content.clone().jobs(jobs);
    let (far, near): (Vec<_>, Vec<_>) = structures
        .iter()
        .map(|(key, building)| (key, (structure_path(key), building.clone())))
        .partition(|(key, _)| key.as_str() == SKYLINE);
    let mut written = Vec::new();
    for (work, ladder) in [(near, block_ladder()), (far, skyline_ladder())] {
        let work: Vec<(String, Building)> = work.into_iter().map(|(_, job)| job).collect();
        if work.is_empty() {
            continue;
        }
        written.extend(
            content
                .write_buildings(&work, &ladder)
                .context("cooking the metropolis")?,
        );
    }
    written.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(written
        .into_iter()
        .map(|(path, w)| (path, w.bytes))
        .collect())
}
