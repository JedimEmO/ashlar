//! The space station: the game's second place, a straight spine of
//! pressure sections in a line on one deck, each a hand-written `Floorplan`
//! dressed with the showcase's station kit.
//!
//! The station frame is the world frame: metres, `+Y` up, `+X` east along the
//! spine and `+Z` north, the finished deck at `y = 0`. One chunk holds it all,
//! and its "terrain" is [`HULL`], the plates that close every built section
//! over and under, since a station has no ground.
//!
//! [`sections`] builds what is built so far, west to east. A doorway onto a
//! section that is not built yet is shut by a seal: a bulkhead with no
//! joints and its lamp red, standing where the neighbour's leaf will stand.
//! [`cook`] writes every structure, the things, the manifest and the bound
//! materials under [`DIR`], beside the settlement and apart from it.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use anyhow::{Context, Result, ensure};
use ashlar::world::{ChunkManifest, PlacedWorldAsset, WORLD_MANIFEST_VERSION, WorldManifest};
use ashlar::{Building, Floorplan, ThingFile, ThingMeta};
use ashlar_content::{Content, LIBRARY_FILE, MaterialOutput};
use ashlar_things::{Disposition, Placement};

use crate::{Cooked, CookedOnly, Flattened, bound_materials, flatten};

pub mod arboretum;
pub mod bridge;
pub mod crew;
pub mod dock;
pub mod exterior;
pub mod garden;
pub mod hab;
pub mod hull;
pub mod palette;
pub mod skin;
pub mod tools;
pub mod village;
pub mod works;

/// Where the station's files go, under the game's assets.
pub const DIR: &str = "station";
/// The world: its manifest and `structures/`.
pub const WORLD_DIR: &str = "station/world";
/// The loose things.
pub const THINGS_DIR: &str = "station/world/things";
/// The maps, and beside them `station/materials-bc` and `-astc`.
pub const MAPS_DIR: &str = "station/materials";
/// The sections west to east.
pub const SECTIONS: [&str; 4] = [
    "station-dock",
    "station-hab",
    "station-works",
    "station-bridge",
];
/// The hull, which is the chunk's ground.
pub const HULL: &str = "station-hull";
/// What the viewports see outside.
pub const EXTERIOR: &str = "station-exterior";
/// The finished deck's height.
pub const DECK: f64 = 0.0;
/// The rib pitch; doors stand in the middle of a bay.
pub const BAY: f64 = 2.4;
/// World `[x, z]` where the player starts: in the docking collar, a step in
/// from the shuttle's hatch, so a walk begins by cycling the airlock. The
/// game's `landmarks::station::SPAWN` is its twin.
pub const SPAWN: [f64; 2] = [-15.6, 0.0];
/// The way the player faces at the spawn, world `[x, z]`: east along the
/// spine, at the airlock's outer door.
pub const SPAWN_FACING: [f64; 2] = [1.0, 0.0];
/// The spine from the spawn to the bridge, world `[x, z]`: down the middle
/// of every section, through every bulkhead on the line `z = 0`, to the
/// bridge's chart table, which stands on that line in front of the helm.
pub const WALK: [[f64; 2]; 2] = [SPAWN, [30.2, 0.0]];
/// The sky a station thing's file is baked as seeing: a room with a
/// viewport or none, and fixtures for its light.
pub const INDOOR_SKY: f32 = 0.02;

/// A built section.
#[derive(Clone, Debug)]
pub struct Section {
    /// Its key, one of [`SECTIONS`].
    pub id: &'static str,
    /// The plan its shell was compiled from.
    pub plan: Floorplan,
    /// Its rooms as the furnisher reads them, kinds set by hand.
    pub rooms: Vec<ashlar::furnish::FurnishRoom>,
    /// Who lives or works in which room.
    pub crew: Vec<(String, ashlar_things::Household)>,
    /// Every thing placed, before [`disposition`] chose how each is drawn.
    pub placements: Vec<Placement>,
    /// The loose things' files.
    pub things: Vec<ThingFile>,
    /// The section with its kit, seals and merged things.
    pub building: Building,
}

/// A section's neighbour to the west and to the east, by key.
fn neighbours(id: &str) -> [Option<&'static str>; 2] {
    let at = SECTIONS.iter().position(|key| *key == id);
    at.map_or([None, None], |k| {
        [
            k.checked_sub(1).map(|w| SECTIONS[w]),
            SECTIONS.get(k + 1).copied(),
        ]
    })
}

/// Which of the sections are built, from each module's `BUILT`, so asking
/// builds nothing: a section's builder asks about its neighbours to choose its
/// seals, and building them to answer would build each section several times
/// a cook.
fn built() -> BTreeSet<&'static str> {
    let mut out = BTreeSet::from([hab::ID]);
    for (key, is_built) in [
        (dock::ID, dock::BUILT),
        (works::ID, works::BUILT),
        (bridge::ID, bridge::BUILT),
    ] {
        if is_built {
            out.insert(key);
        }
    }
    out
}

/// Whether the section `id`'s neighbour on `side` (0 west, 1 east) is built.
///
/// # Errors
///
/// None now; the `Result` stays so a section's builder keeps its `?`.
pub fn neighbour_built(id: &str, side: usize) -> Result<bool> {
    let built = built();
    Ok(neighbours(id)[side].is_some_and(|key| built.contains(key)))
}

/// The built sections, west to east, with seals where a neighbour is
/// missing, and the crew's tools laid in them.
///
/// # Errors
///
/// A section that does not build or dress.
pub fn sections() -> Result<Vec<Section>> {
    let mut out = Vec::new();
    if let Some(section) = dock::build()? {
        out.push(section);
    }
    out.push(hab::build()?.context("the hab is always built")?);
    if let Some(section) = works::build()? {
        out.push(section);
    }
    if let Some(section) = bridge::build()? {
        out.push(section);
    }
    // The arboretum stands off the hab's mess, across the spine; its lobby's
    // tube is cut back from every other section's rooms.
    if let Some(section) = arboretum::build(&out)? {
        out.push(section);
    }
    // The crew's tools lie where their work is done, which the crew's village says.
    let mut places = village::places(&out)?;
    village::tool_spots(&mut places)?;
    let laid = tools::placements(&places, &out)?;
    tools::lay(&mut out, &laid)?;
    // Each section's viewports glow from far off, from its own file, so they
    // go dark with its power.
    for section in &mut out {
        skin::add_glow(section)?;
    }
    Ok(out)
}

/// Every structure the station places: the built sections, the hull, and
/// the exterior once built.
///
/// # Errors
///
/// As [`sections`], or a hull that does not build.
pub fn structures() -> Result<BTreeMap<String, Building>> {
    structures_of(&sections()?)
}

/// [`structures`] over sections already built.
fn structures_of(sections: &[Section]) -> Result<BTreeMap<String, Building>> {
    let mut out: BTreeMap<String, Building> = sections
        .iter()
        .map(|section| (section.id.to_owned(), section.building.clone()))
        .collect();
    out.insert(HULL.to_owned(), hull::build(sections)?);
    if let Some(exterior) = exterior::build(sections)? {
        out.insert(EXTERIOR.to_owned(), exterior);
    }
    Ok(out)
}

/// The keys [`structures`] answers, without building them.
#[must_use]
pub fn structure_keys() -> Vec<String> {
    // In the order `sections` answers them, west to east.
    let built = built();
    let mut keys: Vec<String> = SECTIONS
        .iter()
        .filter(|key| built.contains(*key))
        .map(|key| (*key).to_owned())
        .collect();
    if arboretum::BUILT {
        keys.push(arboretum::ID.to_owned());
    }
    keys.push(HULL.to_owned());
    if exterior::BUILT {
        keys.push(EXTERIOR.to_owned());
    }
    keys
}

/// How the station draws each thing, by its family: what the play layer acts on is loose,
/// one file a variant; a console placed by hand is loose and unique, since
/// it reads its own text; everything else is merged into its room.
#[must_use]
pub fn disposition(placement: &Placement, meta: &ThingMeta) -> Disposition {
    if placement.id.as_str().starts_with("console-") {
        return Disposition::Unique;
    }
    let _ = meta;
    match placement.family.as_str() {
        "scifi:locker" | "scifi:cargo-case" | "scifi:crate" | "scifi:mug" | "scifi:tray"
        | "scifi:slate" | "scifi:cartridge" | "scifi:tool" | "scifi:hand-tool" => {
            Disposition::Instanced
        }
        _ => Disposition::Merged,
    }
}

/// Where the station writes the structure keyed `key`, under the assets.
#[must_use]
pub fn structure_path(key: &str) -> String {
    format!("{WORLD_DIR}/structures/{key}.ashlar")
}

/// The station's sections and their things, flattened over the station's
/// definitions.
fn flattened(sections: &[Section], structures: BTreeMap<String, Building>) -> Result<Flattened> {
    let (_, definitions) = palette::materials();
    let mut things: Vec<ThingFile> = Vec::new();
    for section in sections {
        things.extend(section.things.iter().cloned());
    }
    flatten(structures, things, &definitions)
}

/// The whole station step under `content`'s root: every structure to
/// [`structure_path`], the loose things under [`THINGS_DIR`], the manifest
/// with one chunk whose ground is the hull, and the bound materials into
/// each of `outputs`, which name directories under [`DIR`].
///
/// # Errors
///
/// A section, a cook or a write that fails, or a bound material the library
/// does not hold.
pub fn cook(
    content: &Content,
    outputs: &[MaterialOutput<'_>],
    jobs: NonZeroUsize,
) -> Result<Cooked> {
    let started = std::time::Instant::now();
    let sections = sections()?;
    let structures = structures_of(&sections)?;
    let built = started.elapsed();
    let Flattened {
        structures,
        things,
        library,
    } = flattened(&sections, structures)?;
    let mut written_things = content
        .write_things(&things)
        .context("cooking the station's things")?;
    let mut files = BTreeSet::new();
    written_things.retain(|thing| files.insert(thing.path.clone()));
    let written = write(content, &structures, jobs)?;
    files.extend(written.iter().map(|(path, _)| path.clone()));
    // The arboretum's garden: a world of its own set down in the dome.
    let garden = if arboretum::BUILT {
        let world = garden::generate()?;
        let cooked = garden::cook(content, &world, CHUNK_SIZE)?;
        files.extend(cooked.files.iter().cloned());
        cooked
    } else {
        garden::Written::default()
    };
    let manifest = manifest(&structures, &garden);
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
        "the station binds materials the library does not hold: {missing:?}"
    );
    let mut subset = library;
    subset.materials.retain(|key, _| bound.contains(key));
    let (graphs, _) = palette::materials();
    let materials = content
        .write_materials_as(&graphs, &subset, outputs)
        .context("baking the station's materials")?;
    let bytes: usize =
        written.iter().map(|(_, bytes)| bytes).sum::<usize>() + text.len() + garden.bytes;
    Ok(Cooked {
        world: ashlar_content::WorldWritten {
            manifest_path,
            chunks_written: 1,
            props_written: garden.files.len().saturating_sub(1),
            structures_written: written.len(),
            scatter_written: usize::from(garden.scatter.is_some()),
            water_written: usize::from(garden.water.is_some()),
            water_bytes: garden.water_bytes,
            scatter_bytes: garden.scatter_bytes,
            manifest,
            bytes,
        },
        things: written_things,
        libraries: outputs
            .iter()
            .map(|output| format!("{}/{LIBRARY_FILE}", output.directory.trim_end_matches('/')))
            .collect(),
        bound,
        material_bytes: materials.iter().map(|m| m.bytes).sum(),
        stages: vec![
            ("station", built),
            ("cook", started.elapsed().saturating_sub(built)),
        ],
        lamps: Vec::new(),
    })
}

/// The side of the station's one chunk, metres.
pub const CHUNK_SIZE: f64 = 128.0;

/// The station's manifest: one chunk at the origin whose ground is the
/// hull, every other structure placed at the identity, and the garden's
/// ground, rocks, trees, plants and water as [`garden::cook`] wrote them.
#[must_use]
pub fn manifest(
    structures: &BTreeMap<String, Building>,
    garden: &garden::Written,
) -> WorldManifest {
    let placed = structures
        .keys()
        .filter(|key| key.as_str() != HULL)
        .map(|key| PlacedWorldAsset {
            id: key.clone(),
            asset: structure_path(key),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            wet: 0.0,
            tint: [1.0; 3],
            wear: 0.0,
            room: None,
        })
        .collect();
    WorldManifest {
        version: WORLD_MANIFEST_VERSION,
        id: "integration:station".into(),
        chunk_size: CHUNK_SIZE,
        stream_load_distance: 100.0,
        stream_unload_distance: 122.0,
        chunks: vec![ChunkManifest {
            coords: [0, 0],
            center_xz: [0.0, 0.0],
            terrain_asset: structure_path(HULL),
            terrain_translation: [0.0; 3],
            structures: placed,
            props: garden.placed.clone(),
            scatter_asset: garden.scatter.clone(),
            water_asset: garden.water.clone(),
        }],
        scatter_species: garden.species.clone(),
    }
}

/// Cook `sections` under `content`'s root as [`cook`] cooks them, for a
/// report: each section's file and its loose things, and nothing else, no
/// hull, manifest or maps. Answers each section's key and file, and the
/// loose thing files written.
///
/// # Errors
///
/// A section that does not flatten, or a cook that fails.
pub fn cook_sections(
    content: &Content,
    sections: &[Section],
    jobs: NonZeroUsize,
) -> Result<(Vec<(String, String)>, Vec<ashlar_content::ThingWritten>)> {
    let structures: BTreeMap<String, Building> = sections
        .iter()
        .map(|section| (section.id.to_owned(), section.building.clone()))
        .collect();
    let Flattened {
        structures, things, ..
    } = flattened(sections, structures)?;
    let written_things = content
        .write_things(&things)
        .context("cooking the station's things")?;
    write(content, &structures, jobs)?;
    let paths = structures
        .keys()
        .map(|key| (key.clone(), structure_path(key)))
        .collect();
    Ok((paths, written_things))
}

/// The ladder the structure keyed `key` is cooked with: the exterior's
/// own, [`exterior::ladder`], and [`ashlar::LodPolicy::ladder`] for every
/// other.
#[must_use]
pub fn ladder_of(key: &str) -> Vec<ashlar::LodPolicy> {
    if key == EXTERIOR {
        exterior::ladder()
    } else {
        ashlar::LodPolicy::ladder()
    }
}

/// Cook each of `structures` to [`structure_path`], `jobs` at once, each
/// with its [`ladder_of`].
fn write(
    content: &Content,
    structures: &BTreeMap<String, Building>,
    jobs: NonZeroUsize,
) -> Result<Vec<(String, usize)>> {
    let content = content.clone().jobs(jobs);
    let (outside, inside): (Vec<_>, Vec<_>) = structures
        .iter()
        .map(|(key, building)| (key, (structure_path(key), building.clone())))
        .partition(|(key, _)| key.as_str() == EXTERIOR);
    let mut written = Vec::new();
    for (work, key) in [(inside, HULL), (outside, EXTERIOR)] {
        let work: Vec<(String, Building)> = work.into_iter().map(|(_, job)| job).collect();
        if work.is_empty() {
            continue;
        }
        written.extend(
            content
                .write_buildings(&work, &ladder_of(key))
                .context("cooking the station")?,
        );
    }
    written.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(written
        .into_iter()
        .map(|(path, w)| (path, w.bytes))
        .collect())
}

/// Cook again the station structures `ids` names over what [`cook`] last
/// wrote: each one's file and its loose things, and nothing else.
///
/// # Errors
///
/// A key [`structure_keys`] does not list, a structure never cooked under
/// this root, or a build or cook that fails.
pub fn cook_only(
    content: &Content,
    ids: &[String],
    outputs: &[MaterialOutput<'_>],
    jobs: NonZeroUsize,
) -> Result<CookedOnly> {
    let started = std::time::Instant::now();
    let keys = structure_keys();
    for id in ids {
        ensure!(
            keys.contains(id),
            "the station has no structure {id}; it has {keys:?}"
        );
        let path = structure_path(id);
        ensure!(
            content.root().join(&path).exists(),
            "{path} was never cooked; run the station's whole step once first"
        );
    }
    let sections = sections()?;
    let mut structures = structures_of(&sections)?;
    structures.retain(|key, _| ids.contains(key));
    let Flattened {
        structures,
        things,
        library,
    } = flattened(&sections, structures)?;
    let mut written_things = content
        .write_things(&things)
        .context("cooking the station's things")?;
    let mut files = BTreeSet::new();
    written_things.retain(|thing| files.insert(thing.path.clone()));
    let written = write(content, &structures, jobs)?;
    files.extend(written.iter().map(|(path, _)| path.clone()));
    let bound = bound_materials(content.root(), &files, &library)?;
    for output in outputs {
        let path = content
            .root()
            .join(output.directory.trim_end_matches('/'))
            .join(LIBRARY_FILE);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let missing: Vec<&String> = bound
            .iter()
            .filter(|key| !text.contains(&format!("\"{key}\"")))
            .collect();
        ensure!(
            missing.is_empty(),
            "{} holds none of {missing:?}; run the whole step",
            path.display()
        );
    }
    Ok(CookedOnly {
        structures: written,
        things: written_things,
        stages: vec![("station", started.elapsed())],
    })
}
