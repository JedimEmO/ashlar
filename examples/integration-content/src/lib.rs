//! The content step of a small game, as functions: a streamed settlement of
//! terrain, buildings, trees and rocks, cooked into the files
//! `integration-game` reads.
//!
//! ```no_run
//! use ashlar_content::{Content, MaterialOutput, TextureEncoding};
//! use integration_content::{ASSETS, CACHE, CookOptions, cook};
//!
//! let content = Content::new(ASSETS).resolution(Some(512)).cache(Some(CACHE));
//! let outputs = [MaterialOutput { directory: "materials", encoding: TextureEncoding::Raw }];
//! let cooked = cook(&content, &CookOptions { outputs: &outputs, impostors: true })?;
//! println!("{} chunks", cooked.world.chunks_written);
//! # Ok::<(), anyhow::Error>(())
//! ```
//!
//! The settlement mixes three sources of buildings, as a game would. The
//! adobe green is the game's own, authored by hand in [`kit`]. The keep yard,
//! the timber cottage and the stone bridge come from `ashlar-showcase`, which
//! stands in for a kit crate; so does its material library. The four houses
//! in [`houses`] are generated from a seed and furnished by rule.
//! [`settlement`] places them all on a river valley and says where everything
//! is.
//!
//! [`cook`] runs the whole step. It generates the world, draws each prop only
//! as far as it is worth drawing, bakes the two trees' impostors, resolves
//! per-instance colours into materials of their own, cooks the houses' loose
//! things, every chunk and every building, and bakes only the materials the
//! cooked files bind. [`cook_only`] cooks a few structures again over what
//! the whole step left, for a look at one house without the rest, and
//! [`populated`] measures how full each room and yard is from the same
//! buildings.
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use ashlar::prop::PropLevel;
use ashlar::{AntiTiling, Building, CookedBuilding, LodPolicy, MaterialLibrary, ThingFile};
use ashlar_content::{
    Content, ImpostorSettings, LIBRARY_FILE, MaterialOutput, ThingWritten, WorldWritten,
    flatten_overrides,
};
use ashlar_material::MaterialGraphLibrary;
use ashlar_world::{GeneratedWorld, generate_world};

pub mod cast_tables;
pub mod houses;
pub mod kit;
pub mod metropolis;
pub mod palette;
pub mod people;
pub mod populated;
pub mod settlement;
pub mod species;
pub mod station;
pub mod streets;
pub mod village;
pub mod yards;

/// The game's asset root: `integration-game/assets` beside this crate.
pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../integration-game/assets");
/// Where the content step keeps its bakes and meshings between runs: the
/// workspace's target directory, which nothing ships. The population report
/// cooks through it too, so a structure the step cooked is not cooked again.
pub const CACHE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/integration-content/cache"
);
/// The world's directory under the asset root. The game loads
/// `world/manifest.world.ron`.
pub const WORLD_DIR: &str = "world";

/// The trees that end in an impostor, by archetype key.
pub const IMPOSTOR_TREES: [&str; 2] = ["oak", "birch"];
/// Where a tree's last mesh level ends and its impostor takes over, in
/// metres.
pub const TREE_REACH: f32 = 150.0;
/// The small plants, by archetype key: drawn to [`SMALL_REACH`] and no
/// further. They are the species of the settlement's understory
/// ([`settlement::understory`]).
pub const SMALL_PROPS: [&str; 4] = ["shrub", "fern", "reeds-a", "reeds-b"];
/// How far a shrub, a fern or a clump of reeds is drawn. Under the far ring's
/// filter of 80 m, so a far chunk spawns none of them.
pub const SMALL_REACH: f32 = 70.0;
/// The rocks and logs scattered over the valley, by archetype key: drawn to
/// [`ROCK_REACH`].
pub const ROCKS: [&str; 2] = ["boulder", "log"];
/// How far a boulder or a fallen log is drawn.
pub const ROCK_REACH: f32 = 200.0;

/// The impostor grid: 8 by 8 frames of 64 texels over the upper hemisphere,
/// a 512 texel atlas.
pub const IMPOSTOR: ImpostorSettings = ImpostorSettings {
    frames: 8,
    frame_px: 64,
    hemispherical: true,
    grade: None,
};

/// The structures the settlement places, by the key its spec names:
/// `"green"` ([`kit::village`]), `"timber-cottage"`, `"keep-yard"`,
/// `"stone-bridge"`, the four houses of [`houses::SITES`] each under its own
/// id, their yards and the timber cottage's ([`yards::LOTS`]), the common
/// and each chunk's street ([`streets`]).
///
/// # Errors
///
/// A building that does not validate, by name.
pub fn structures() -> Result<BTreeMap<String, Building>> {
    let world = generate_world(&settlement::spec()).context("generating the settlement")?;
    Ok(structures_of(&houses::houses()?, &world)?.buildings)
}

/// What the settlement builds over its world: every structure's building,
/// and the yards, the common and the streets as they were dressed.
#[derive(Clone, Debug)]
pub struct Structures {
    /// Every structure's building, by the key the spec names.
    pub buildings: BTreeMap<String, Building>,
    /// The yards, in the order of [`yards::LOTS`].
    pub yards: Vec<yards::Yard>,
    /// The common, then each street.
    pub streets: Vec<streets::Built>,
}

impl Structures {
    /// Every loose thing file the yards, the common and the streets name.
    #[must_use]
    pub fn thing_files(&self) -> Vec<ThingFile> {
        self.yards
            .iter()
            .flat_map(|yard| yard.things.iter().cloned())
            .chain(
                self.streets
                    .iter()
                    .flat_map(|built| built.things.iter().cloned()),
            )
            .collect()
    }
}

/// [`structures`], with the houses already generated, over `world`: the
/// yards, the common and the streets are built after it, on its ground, at
/// the places it gave their structures.
///
/// # Errors
///
/// A building that does not validate, by name.
pub fn structures_of(houses: &[houses::House], world: &GeneratedWorld) -> Result<Structures> {
    let mut map = BTreeMap::new();
    for id in FIXED {
        map.insert(id.to_owned(), fixed(id)?);
    }
    for house in houses {
        map.insert(house.site.id.to_owned(), house.building.clone());
    }
    let yards = yards::yards(houses, world)?;
    for yard in &yards {
        map.insert(yard.plan.id.to_owned(), yard.building.clone());
    }
    let mut built =
        vec![streets::common(world, yards::placed(world, streets::COMMON)?).context("the common")?];
    for chunk in streets::STREET_CHUNKS {
        let id = streets::street_id(chunk);
        if let Some(street) = streets::street(chunk, world, &yards, yards::placed(world, &id)?)
            .with_context(|| format!("the street of {id}"))?
        {
            built.push(street);
        }
    }
    for each in &built {
        map.insert(each.id.clone(), each.building.clone());
    }
    Ok(Structures {
        buildings: map,
        yards,
        streets: built,
    })
}

/// The structures that are the same on every run, whatever the world: the
/// green, which is the game's own, and the three the showcase's kit gives.
pub const FIXED: [&str; 4] = ["green", "timber-cottage", "keep-yard", "stone-bridge"];

/// The structure of [`FIXED`] called `id`.
///
/// # Errors
///
/// No such structure, or a building that does not validate.
pub fn fixed(id: &str) -> Result<Building> {
    match id {
        "green" => kit::village().context("the green"),
        "timber-cottage" => ashlar_showcase::cottage::building().context("the timber cottage"),
        "keep-yard" => ashlar_showcase::yard::building().context("the keep yard"),
        "stone-bridge" => ashlar_showcase::hamlet::stone_arch_bridge().context("the stone bridge"),
        other => bail!("{other} is not one of the fixed structures {FIXED:?}"),
    }
}

/// The props cooked into a structure's own file, by the structure's key: the
/// ivy grown over two of the houses.
///
/// # Errors
///
/// A house that does not mesh, or ivy that does not grow.
pub fn structure_props(houses: &[houses::House]) -> Result<BTreeMap<String, Vec<Placed>>> {
    let mut map = BTreeMap::new();
    for house in houses {
        let props = house.props()?;
        if !props.is_empty() {
            map.insert(house.site.id.to_owned(), props);
        }
    }
    Ok(map)
}

/// A prop posed in a structure's frame, at a scale.
pub type Placed = (ashlar::prop::Prop, ashlar::Pose, f64);

/// The graphs and definitions the settlement wears: the showcase's library,
/// the two grass blades its ground cover is made of
/// ([`ashlar_material::foliage::grass_materials`]), which that library does
/// not hold, the game's tuning of two of its materials and, last, its own
/// palette ([`palette::tune`]).
///
/// Earth plaster has no structure at the scale of a repeat, which is what
/// the anti-tiling lattice suits, so the adobe reads its maps through it.
/// Tile courses would break where the lattice's cells meet, so the roof tiles
/// get parallax relief instead. A phone's `SurfaceQuality::HANDHELD` turns
/// both off.
#[must_use]
pub fn materials() -> (MaterialGraphLibrary, MaterialLibrary) {
    let mut graphs = ashlar_showcase::materials::graphs();
    graphs.insert(ashlar_material::foliage::grass_blade());
    let mut definitions = ashlar_showcase::library::materials();
    definitions
        .materials
        .extend(ashlar_material::foliage::grass_materials().materials);
    if let Some(adobe) = definitions.materials.get_mut("library:adobe") {
        adobe.anti_tiling = Some(AntiTiling::default());
    }
    if let Some(tiles) = definitions.materials.get_mut("library:clay-roof-tiles") {
        tiles.parallax_depth = 0.024;
    }
    palette::tune(&mut definitions);
    plants(&mut definitions);
    // The settlement's water refracts: the bed is seen through it.
    // The river: clear over its gravel and a dark green-blue by its middle,
    // seen through and bent by its ripples.
    if let Some(water) = definitions
        .materials
        .get_mut("showcase:river-water")
        .and_then(|river| river.water.as_mut())
    {
        water.refraction = 1.0;
        water.deep_color = [0.010, 0.046, 0.033];
        water.clarity = 1.7;
    }
    // The pond's water: stiller, greener and less clear than the river's,
    // lifted by a pond's waves.
    if let Some(mut pond) = definitions.materials.get("showcase:river-water").cloned() {
        if let Some(water) = &mut pond.water {
            water.swell = pond_waves();
            water.deep_color = [0.012, 0.040, 0.020];
            water.clarity = 1.25;
            water.wave_amplitude = 0.30;
        }
        definitions.materials.insert(POND_WATER.into(), pond);
    }
    (graphs, definitions)
}

/// The material key of the pond's water.
pub const POND_WATER: &str = "settlement:pond-water";

/// The pond's waves, fanned about the way the settlement's wind blows. The
/// game floats a log on the same description.
#[must_use]
pub fn pond_waves() -> ashlar::WaterWaves {
    // A pond 22 m across in a light wind lifts by millimetres: an eighth of
    // a small lake's waves, so its mirror holds still under its ripples.
    let mut waves = ashlar::WaterWaves::pond([1.0, 0.35]);
    for wave in &mut waves.waves {
        wave.amplitude *= 0.125;
    }
    waves
}

/// The settlement's tuning of what grows on its turf.
///
/// The grass blades' roots are lightened toward the turf under them: at the
/// library's root a tuft is a dark spot on the ground, and the gaps between
/// tufts show. The fern, the shrub and the reeds are tinted toward the turf's
/// yellower green and a little darker. As the library has them they are the
/// oak's green or paler, which suits a crown against the sky and stands out
/// of a meadow.
pub(crate) fn plants(definitions: &mut MaterialLibrary) {
    use ashlar::{ParamValue, Surface};
    for (key, root) in [
        ("foliage:grass-blade", [0.070, 0.095, 0.018]),
        ("foliage:dry-grass-blade", [0.090, 0.100, 0.030]),
    ] {
        if let Some(Surface::Graph(bake)) = definitions
            .materials
            .get_mut(key)
            .map(|definition| &mut definition.surface)
        {
            bake.params.insert("root".into(), ParamValue::Color(root));
        }
    }
    // The turf under the grass: fewer pale blade tips, less thatch and no
    // wear on its high points, which at the library's values speckle the
    // ground lighter than the blades standing on it.
    if let Some(turf) = definitions.materials.get_mut("showcase:alpine-turf") {
        if let Surface::Graph(bake) = &mut turf.surface {
            bake.params
                .insert("tip_brightness".into(), ParamValue::Float(0.2));
            bake.params.insert("dryness".into(), ParamValue::Float(0.1));
        }
        if let Some(smart) = &mut turf.smart {
            smart.edge_wear = 0.0;
        }
    }
    for (key, tint) in [
        ("foliage:fern-frond", [0.85, 0.68, 0.52]),
        ("foliage:shrub-sprig", [0.88, 0.82, 0.60]),
        ("foliage:reed-blades", [0.84, 0.80, 0.58]),
    ] {
        if let Some(definition) = definitions.materials.get_mut(key) {
            definition.base_color = tint;
        }
    }
}

/// The last level of `prop` that draws meshes rather than an impostor.
fn last_mesh_level(levels: &mut [PropLevel]) -> Option<&mut PropLevel> {
    levels
        .iter_mut()
        .rev()
        .find(|level| level.impostor.is_none())
}

/// Give each prop of `world` the distance it stops being drawn at: the oak's
/// and the birch's last mesh level ends at [`TREE_REACH`], shrubs, ferns and
/// reeds at [`SMALL_REACH`], boulders and logs at [`ROCK_REACH`]. The bluff
/// and the terrain are left alone, so both are drawn at every distance.
///
/// A tree with no impostor after this is not drawn past 150 m;
/// [`add_impostors`] gives it one from there on.
pub fn shape_props(world: &mut GeneratedWorld) {
    for (key, prop) in &mut world.prop_catalog {
        let reach = if IMPOSTOR_TREES.contains(&key.as_str()) {
            TREE_REACH
        } else if SMALL_PROPS.contains(&key.as_str()) {
            SMALL_REACH
        } else if ROCKS.contains(&key.as_str()) {
            ROCK_REACH
        } else {
            continue;
        };
        if let Some(level) = last_mesh_level(&mut prop.levels) {
            level.until = Some(reach);
        }
    }
}

/// Bake the oak's and the birch's impostors under
/// `<WORLD_DIR>/impostors/<key>/` and append each as its prop's last level.
/// Answers how many it baked.
///
/// `graphs` and `definitions` are the library as authored, before the
/// content step turned its graphs into files: the impostor is a picture of
/// the materials, and a file-backed definition has nothing left to picture.
/// An impostor already on a prop is replaced, so running this twice gives
/// the same props.
///
/// # Errors
///
/// A tree missing from the catalog, or an impostor that does not bake or
/// write.
pub fn add_impostors(
    content: &Content,
    world: &mut GeneratedWorld,
    graphs: &MaterialGraphLibrary,
    definitions: &MaterialLibrary,
) -> Result<usize> {
    let mut baked = 0;
    for key in IMPOSTOR_TREES {
        let prop = world
            .prop_catalog
            .get_mut(key)
            .with_context(|| format!("the settlement has no {key} to give an impostor"))?;
        prop.levels.retain(|level| level.impostor.is_none());
        let written = content
            .write_impostor(
                &format!("{WORLD_DIR}/impostors/{key}"),
                prop,
                graphs,
                definitions,
                IMPOSTOR,
            )
            .with_context(|| format!("the {key}'s impostor"))?;
        if let Some(level) = prop.levels.last_mut() {
            level.until.get_or_insert(TREE_REACH);
        }
        prop.levels.push(PropLevel {
            cast_shadows: false,
            impostor: Some(written.impostor),
            ..PropLevel::default()
        });
        baked += 1;
    }
    Ok(baked)
}

/// What [`cook`] writes besides the world.
#[derive(Clone, Copy, Debug)]
pub struct CookOptions<'a> {
    /// The copies of the maps to write; empty writes no material library at
    /// all.
    pub outputs: &'a [MaterialOutput<'a>],
    /// Whether to bake the tree impostors. Without them the trees end at
    /// 150 m.
    pub impostors: bool,
}

/// What [`cook`] wrote.
#[derive(Debug)]
pub struct Cooked {
    /// The world: its manifest, rewritten to the cooked paths, and what it
    /// wrote.
    pub world: WorldWritten,
    /// Every loose thing file the houses, the yards, the common and the
    /// streets name, once each, in the order they first name them.
    pub things: Vec<ThingWritten>,
    /// Root-relative path of each written `library.materials.ron`, one per
    /// output.
    pub libraries: Vec<String>,
    /// Every material key a cooked file binds, splat layers included.
    pub bound: BTreeSet<String>,
    /// Bytes written for the materials, every copy together, and for the
    /// impostors.
    pub material_bytes: usize,
    /// How long each part of the step took, in the order it ran.
    pub stages: Vec<(&'static str, Duration)>,
    /// Where the street's lamp posts stand, world `[x, z]`.
    pub lamps: Vec<[f64; 2]>,
}

/// The time each part of a step took: [`Stages::lap`] closes the part that
/// ran since the last lap.
#[derive(Debug)]
struct Stages {
    last: Instant,
    took: Vec<(&'static str, Duration)>,
}

impl Stages {
    fn new() -> Self {
        Self {
            last: Instant::now(),
            took: Vec::new(),
        }
    }

    fn lap(&mut self, name: &'static str) {
        let now = Instant::now();
        self.took.push((name, now - self.last));
        self.last = now;
    }
}

/// The stages as one line: `houses 3.1 s, things 0.2 s, ...`.
#[must_use]
pub fn stages_line(stages: &[(&'static str, Duration)]) -> String {
    stages
        .iter()
        .map(|(name, took)| format!("{name} {:.1} s", took.as_secs_f64()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Buildings and thing files with every per-instance override resolved into
/// a definition of its own, as [`flatten_overrides`] does, and the library
/// grown by those definitions.
#[derive(Clone, Debug)]
pub struct Flattened {
    /// Every structure's building, by key.
    pub structures: BTreeMap<String, Building>,
    /// The loose thing files, in the order given.
    pub things: Vec<ThingFile>,
    /// `definitions` and the override definitions.
    pub library: MaterialLibrary,
}

/// Flatten `structures` and `things` together over `definitions`. The thing
/// files bind the houses' palette, so they are flattened with the houses and
/// share their definitions. An override's key is a hash of its parameters,
/// so flattening a few structures gives each the bytes the whole set gives
/// it.
///
/// # Errors
///
/// A binding the library cannot resolve.
pub fn flatten(
    structures: BTreeMap<String, Building>,
    things: Vec<ThingFile>,
    definitions: &MaterialLibrary,
) -> Result<Flattened> {
    let (keys, mut recipes): (Vec<String>, Vec<Building>) = structures.into_iter().unzip();
    recipes.extend(things.iter().map(|file| file.building.clone()));
    let (mut flattened, library) = flatten_overrides(&recipes, definitions)?;
    let thing_buildings = flattened.split_off(keys.len());
    let things = things
        .into_iter()
        .zip(thing_buildings)
        .map(|(file, building)| ThingFile { building, ..file })
        .collect();
    Ok(Flattened {
        structures: keys.into_iter().zip(flattened).collect(),
        things,
        library,
    })
}

/// Every cooked building file the manifest names, terrain, structures, props
/// and the species of its strata, once each. A species is placed by no chunk,
/// so the manifest lists it apart.
#[must_use]
pub fn manifest_files(world: &WorldWritten) -> BTreeSet<String> {
    let mut files: BTreeSet<String> = world.manifest.scatter_species.values().cloned().collect();
    for chunk in &world.manifest.chunks {
        files.insert(chunk.terrain_asset.clone());
        for placed in chunk.structures.iter().chain(&chunk.props) {
            files.insert(placed.asset.clone());
        }
    }
    files
}

/// Every loose thing file `houses` name, in the order they name them. A file
/// two houses name is listed twice; [`Content::write_things`] writes it once.
#[must_use]
pub fn thing_files(houses: &[houses::House]) -> Vec<ThingFile> {
    houses
        .iter()
        .flat_map(|house| house.things.iter().cloned())
        .collect()
}

/// Every material key the cooked `files` under `root` bind, and the splat
/// layers those name in `library`.
///
/// # Errors
///
/// A file that does not read or is not a cooked file.
pub fn bound_materials(
    root: &Path,
    files: &BTreeSet<String>,
    library: &MaterialLibrary,
) -> Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    for file in files {
        let path = root.join(file);
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let cooked =
            CookedBuilding::read(&bytes).with_context(|| format!("reading {}", path.display()))?;
        keys.extend(
            cooked
                .bindings
                .iter()
                .map(|binding| binding.material.clone()),
        );
    }
    let mut pending: Vec<String> = keys.iter().cloned().collect();
    while let Some(key) = pending.pop() {
        if let Some(splat) = library
            .materials
            .get(&key)
            .and_then(|definition| definition.terrain_splat.as_ref())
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

/// The whole content step under `content`'s root: generate the world, shape
/// its props, bake the impostors, flatten the overrides, cook the houses'
/// loose things into [`houses::THINGS_DIR`] over their classes' ladders, cook
/// the world and its structures with [`LodPolicy::ladder`], then bake the
/// materials the cooked files bind into each of `options.outputs`.
///
/// Only bound materials are baked, so a material the showcase holds and the
/// settlement never wears costs nothing.
///
/// The structures are cooked into the cache [`COOK_JOBS`] at once before the
/// world's writer comes to them, so `content` wants a cache. Without one each
/// is cooked twice; [`cook_with`] says how many to cook at once, or none.
///
/// # Errors
///
/// The first part of the step that fails: a world that does not generate, a
/// building or material that does not validate, or a file that does not
/// write. A bound key the library does not hold fails too, since the game
/// would draw it in the missing-material colour.
pub fn cook(content: &Content, options: &CookOptions<'_>) -> Result<Cooked> {
    cook_with(content, options, Some(DEFAULT_JOBS))
}

/// [`cook`], with the structures cooked into the cache `precook` at once
/// before the world's writer comes to them, or, with `None`, only by the
/// writer, one at a time: the choice for a `content` without a cache, which
/// would cook each twice.
///
/// # Errors
///
/// As [`cook`].
pub fn cook_with(
    content: &Content,
    options: &CookOptions<'_>,
    precook: Option<NonZeroUsize>,
) -> Result<Cooked> {
    let mut stages = Stages::new();
    let mut world = generate_world(&settlement::spec()).context("generating the settlement")?;
    shape_props(&mut world);
    let (graphs, definitions) = materials();
    stages.lap("world");
    let mut material_bytes = 0;
    if options.impostors {
        add_impostors(content, &mut world, &graphs, &definitions)?;
        for key in IMPOSTOR_TREES {
            let root = content.root().join(WORLD_DIR).join("impostors").join(key);
            for map in ["albedo.ktx2", "normal-depth.ktx2"] {
                material_bytes += usize::try_from(std::fs::metadata(root.join(map))?.len())?;
            }
        }
        stages.lap("impostors");
    }

    let houses = houses::houses()?;
    stages.lap("houses");
    let structures = structures_of(&houses, &world)?;
    let lamps = streets::lamp_posts(&structures.streets);
    stages.lap("yards and streets");
    let mut things = thing_files(&houses);
    things.extend(structures.thing_files());
    let Flattened {
        structures,
        things,
        library: grown,
    } = flatten(structures.buildings, things, &definitions)?;
    stages.lap("flatten");
    let mut written_things = content
        .write_things(&things)
        .context("cooking the houses' things")?;
    let mut seen = BTreeSet::new();
    written_things.retain(|thing| seen.insert(thing.path.clone()));
    stages.lap("things");
    let props = structure_props(&houses)?;
    stages.lap("ivy");
    // The world's writer cooks its structures one at a time. Cooked here
    // first, a few at once, each is in the cache when the writer comes to
    // it, and the files it writes are the same.
    if let Some(jobs) = precook {
        let placed: BTreeSet<&str> = world
            .manifest
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.structures)
            .map(|structure| structure.asset.as_str())
            .collect();
        let first: BTreeMap<String, Building> = structures
            .iter()
            .filter(|(key, _)| placed.contains(key.as_str()))
            .map(|(key, building)| (key.clone(), building.clone()))
            .collect();
        write_structures(content, &first, &props, jobs)?;
        stages.lap("structures");
    }
    let written = content
        .write_world_with_props(WORLD_DIR, &world, &structures, &props, &LodPolicy::ladder())
        .context("cooking the world")?;
    stages.lap("world files");

    let mut files = manifest_files(&written);
    files.extend(seen);
    let bound = bound_materials(content.root(), &files, &grown)?;
    let missing: Vec<&String> = bound
        .iter()
        .filter(|key| !grown.materials.contains_key(*key))
        .collect();
    ensure!(
        missing.is_empty(),
        "the cooked files bind materials the library does not hold: {missing:?}"
    );
    let mut subset = grown;
    subset.materials.retain(|key, _| bound.contains(key));
    let materials = content
        .write_materials_as(&graphs, &subset, options.outputs)
        .context("baking the bound materials")?;
    material_bytes += materials.iter().map(|written| written.bytes).sum::<usize>();
    stages.lap("materials");
    let libraries = options
        .outputs
        .iter()
        .map(|output| format!("{}/{LIBRARY_FILE}", output.directory.trim_end_matches('/')))
        .collect();
    Ok(Cooked {
        world: written,
        things: written_things,
        libraries,
        bound,
        material_bytes,
        stages: stages.took,
        lamps,
    })
}

/// Where the whole step writes the structure keyed `key`, under the asset
/// root: `world/structures/<key>.ashlar`, with any character but a letter, a
/// digit, `-` and `_` written as `_`, as `Content::write_world_with_props`
/// names it.
#[must_use]
pub fn structure_path(key: &str) -> String {
    let slug: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{WORLD_DIR}/structures/{slug}.ashlar")
}

/// Every structure key the settlement places: [`FIXED`], the houses, the
/// yards, the common and the streets.
#[must_use]
pub fn structure_keys() -> Vec<String> {
    let mut keys: Vec<String> = FIXED.iter().map(|id| (*id).to_owned()).collect();
    keys.extend(houses::SITES.iter().map(|site| site.id.to_owned()));
    keys.extend(yards::LOTS.iter().map(|plan| plan.id.to_owned()));
    keys.push(streets::COMMON.to_owned());
    keys.extend(
        streets::STREET_CHUNKS
            .iter()
            .map(|c| streets::street_id(*c)),
    );
    keys
}

/// A few structures built as the whole step builds them, with what they need
/// and nothing else.
#[derive(Clone, Debug, Default)]
pub struct Selected {
    /// Each structure's building, by key.
    pub buildings: BTreeMap<String, Building>,
    /// The loose thing files they name.
    pub things: Vec<ThingFile>,
    /// The props cooked into their files, by key.
    pub props: BTreeMap<String, Vec<Placed>>,
    /// The houses that were generated for them: each house asked for, the
    /// house of each yard asked for, and every house for a street, whose
    /// signposts read every yard.
    pub houses: Vec<houses::House>,
    /// The yards that were built.
    pub yards: Vec<yards::Yard>,
    /// The common and the streets that were built.
    pub streets: Vec<streets::Built>,
}

/// Build the structures `ids` names as [`structures_of`] builds them, and
/// only what they need: a house alone needs no world, a yard needs its own
/// house, and a street needs every yard.
///
/// # Errors
///
/// A key [`structure_keys`] does not list, or a building that does not
/// build.
pub fn select(ids: &[String]) -> Result<Selected> {
    let known = structure_keys();
    for id in ids {
        ensure!(
            known.contains(id),
            "no structure is called {id}; the structures are {}",
            known.join(", ")
        );
    }
    let street = |id: &str| {
        streets::STREET_CHUNKS
            .iter()
            .copied()
            .find(|chunk| streets::street_id(*chunk) == id)
    };
    let any_street = ids.iter().any(|id| street(id).is_some());
    let wanted = |site: &str| {
        any_street
            || ids.iter().any(|id| {
                id == site
                    || yards::LOTS
                        .iter()
                        .any(|plan| plan.id == id && plan.house == site)
            })
    };
    let built: Vec<houses::House> = houses::SITES
        .into_iter()
        .filter(|site| wanted(site.id))
        .map(houses::House::new)
        .collect::<Result<_>>()?;
    let outdoors = ids
        .iter()
        .any(|id| !FIXED.contains(&id.as_str()) && houses::site(id).is_err());
    let world = if outdoors {
        Some(generate_world(&settlement::spec()).context("generating the settlement")?)
    } else {
        None
    };
    let every_yard = match (&world, any_street) {
        (Some(world), true) => yards::yards(&built, world)?,
        _ => Vec::new(),
    };
    let mut out = Selected::default();
    for id in ids {
        if FIXED.contains(&id.as_str()) {
            out.buildings.insert(id.clone(), fixed(id)?);
            continue;
        }
        if let Some(house) = built.iter().find(|house| house.site.id == id) {
            out.buildings.insert(id.clone(), house.building.clone());
            out.things.extend(house.things.iter().cloned());
            let props = house.props()?;
            if !props.is_empty() {
                out.props.insert(id.clone(), props);
            }
            continue;
        }
        let world = world
            .as_ref()
            .context("a yard or a street without a world")?;
        if let Some(plan) = yards::LOTS.iter().find(|plan| plan.id == id) {
            let yard = match every_yard.iter().find(|yard| yard.plan.id == id) {
                Some(yard) => yard.clone(),
                None => yards::yard(plan, &built, world, yards::placed(world, plan.id)?)?,
            };
            out.buildings.insert(id.clone(), yard.building.clone());
            out.things.extend(yard.things.iter().cloned());
            out.yards.push(yard);
            continue;
        }
        let each = if id == streets::COMMON {
            streets::common(world, yards::placed(world, streets::COMMON)?).context("the common")?
        } else {
            let chunk = street(id).with_context(|| format!("no street {id}"))?;
            streets::street(chunk, world, &every_yard, yards::placed(world, id)?)
                .with_context(|| format!("the street of {id}"))?
                .with_context(|| format!("{id} has nothing in it"))?
        };
        out.buildings.insert(id.clone(), each.building.clone());
        out.things.extend(each.things.iter().cloned());
        out.streets.push(each);
    }
    out.houses = built;
    Ok(out)
}

/// How many structures cook at once when the cache does not hold them. A
/// house's cook is one thread for 10 to 25 s, and a change to the dressing
/// rules misses every house and yard, so one at a time took over a minute.
/// Three is the step's thread budget.
pub const COOK_JOBS: usize = 3;

/// [`COOK_JOBS`], as the count [`write_structures`] takes.
const DEFAULT_JOBS: NonZeroUsize = NonZeroUsize::new(COOK_JOBS).expect("three is not zero");

/// How many structures cook at once on a budget of `threads`: [`COOK_JOBS`],
/// or fewer when the budget is smaller, and one when it is zero. A cook runs
/// on one thread, so three at once on a budget of one would be three
/// threads.
#[must_use]
pub fn cook_jobs(threads: usize) -> NonZeroUsize {
    NonZeroUsize::new(COOK_JOBS.min(threads)).unwrap_or(NonZeroUsize::MIN)
}

/// The stack each cooking thread gets, as `ashlar-content` gives its own: a
/// cook recurses through the recipe's geometry and the kernel's calls, and a
/// person's through the tailor's fitting and the material graphs.
const COOK_STACK: usize = 16 << 20;

/// `each` of `items` on up to `jobs` threads named `name`, each with a
/// 16 MiB stack and taking the next item when it finishes one; each
/// item's answer, in the order of `items`. The answers are the same however
/// many threads run.
///
/// # Errors
///
/// A thread that does not start, or one whose cook panicked.
pub fn on_cook_threads<T: Sync, R: Send>(
    name: &str,
    items: &[T],
    jobs: NonZeroUsize,
    each: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<Result<R>>> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<R>>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| -> Result<()> {
        let mut workers = Vec::new();
        for worker in 0..jobs.get().min(items.len()) {
            let run = || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    let done = each(item);
                    if let Ok(mut slot) = slots[index].lock() {
                        *slot = Some(done);
                    }
                }
            };
            workers.push(
                std::thread::Builder::new()
                    .name(format!("{name}-{worker}"))
                    .stack_size(COOK_STACK)
                    .spawn_scoped(scope, run)?,
            );
        }
        for worker in workers {
            if worker.join().is_err() {
                bail!("a {name} thread panicked");
            }
        }
        Ok(())
    })?;
    Ok(slots
        .into_iter()
        .map(|slot| {
            slot.into_inner()
                .ok()
                .flatten()
                .unwrap_or_else(|| Err(anyhow::anyhow!("a {name} thread stopped early")))
        })
        .collect())
}

/// Cook each of `structures` to [`structure_path`] over
/// [`LodPolicy::ladder`], with the props `props` names cooked into its file,
/// as `Content::write_world_with_props` cooks a world's structures, up to
/// `jobs` at once ([`cook_jobs`]). Answers each file's path and bytes, in key
/// order. The bytes are the same however many run at once.
///
/// # Errors
///
/// A structure that does not cook, by key.
pub fn write_structures(
    content: &Content,
    structures: &BTreeMap<String, Building>,
    props: &BTreeMap<String, Vec<Placed>>,
    jobs: NonZeroUsize,
) -> Result<Vec<(String, usize)>> {
    let ladder = LodPolicy::ladder();
    let work: Vec<(&String, &Building)> = structures.iter().collect();
    let cook_one = |&(key, building): &(&String, &Building)| -> Result<(String, usize)> {
        let path = structure_path(key);
        let bytes = match props.get(key) {
            Some(placed) if !placed.is_empty() => {
                content.write_building_with_props(&path, building, &ladder, placed)
            }
            _ => content.write_building(&path, building, &ladder),
        }
        .with_context(|| format!("cooking {key}"))?
        .bytes;
        Ok((path, bytes))
    };
    on_cook_threads("structure-cook", &work, jobs, cook_one)?
        .into_iter()
        .collect()
}

/// What [`cook_only`] wrote.
#[derive(Debug)]
pub struct CookedOnly {
    /// Each structure's file, root-relative, and its bytes.
    pub structures: Vec<(String, usize)>,
    /// Every loose thing file they name, once each.
    pub things: Vec<ThingWritten>,
    /// How long each part took.
    pub stages: Vec<(&'static str, Duration)>,
}

/// Cook the structures `ids` names again, over the files the whole step
/// ([`cook`]) last wrote under `content`'s root: each structure's file and
/// the loose thing files it names, as the whole step writes them, byte for
/// byte. Nothing else is written, so the manifest, the terrain, the props,
/// the materials and every other structure stay as the whole step left them.
///
/// That is right for the structure asked for and may leave another one
/// stale: a yard is laid round its house's windows, and a street's signposts
/// read every yard, so a change to a house's plan wants its yard cooked with
/// it. A material the structures now bind that `outputs`' libraries do not
/// hold fails the call, after the files are written; the whole step bakes
/// it. The structures cook `jobs` at once ([`cook_jobs`]).
///
/// # Errors
///
/// A key [`structure_keys`] does not list, a structure the whole step has not
/// cooked under this root, a building that does not build or cook, or a
/// bound material the written libraries do not hold.
pub fn cook_only(
    content: &Content,
    ids: &[String],
    outputs: &[MaterialOutput<'_>],
    jobs: NonZeroUsize,
) -> Result<CookedOnly> {
    let mut stages = Stages::new();
    for id in ids {
        let path = structure_path(id);
        ensure!(
            content.root().join(&path).exists(),
            "{path} was never cooked under {}; run the whole step once first",
            content.root().display()
        );
    }
    let selected = select(ids)?;
    stages.lap("build");
    let (_, definitions) = materials();
    let Flattened {
        structures,
        things,
        library,
    } = flatten(selected.buildings, selected.things, &definitions)?;
    stages.lap("flatten");
    let mut written_things = content
        .write_things(&things)
        .context("cooking the things")?;
    let mut files = BTreeSet::new();
    written_things.retain(|thing| files.insert(thing.path.clone()));
    stages.lap("things");
    let written = write_structures(content, &structures, &selected.props, jobs)?;
    files.extend(written.iter().map(|(path, _)| path.clone()));
    stages.lap("structures");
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
            "{} holds none of {missing:?}, which the structures now bind; run the whole step",
            path.display()
        );
    }
    Ok(CookedOnly {
        structures: written,
        things: written_things,
        stages: stages.took,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{COOK_JOBS, cook_jobs, on_cook_threads};

    #[test]
    fn cook_threads_answer_in_order_and_never_run_more_than_asked() {
        let running = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let items: Vec<usize> = (0..24).collect();
        let jobs = NonZeroUsize::new(3).expect("three");
        let answers = on_cook_threads("test-cook", &items, jobs, |item| {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(2));
            running.fetch_sub(1, Ordering::SeqCst);
            Ok(item * 2)
        })
        .expect("the threads run");
        let answers: Vec<usize> = answers
            .into_iter()
            .map(|a| a.expect("each cooks"))
            .collect();
        assert_eq!(answers, items.iter().map(|i| i * 2).collect::<Vec<_>>());
        assert!(most.load(Ordering::SeqCst) <= 3, "{most:?} ran at once");
    }

    #[test]
    fn no_more_structures_cook_at_once_than_there_are_threads() {
        assert_eq!(cook_jobs(0).get(), 1);
        assert_eq!(cook_jobs(1).get(), 1);
        assert_eq!(cook_jobs(2).get(), 2);
        assert_eq!(cook_jobs(COOK_JOBS).get(), COOK_JOBS);
        assert_eq!(cook_jobs(12).get(), COOK_JOBS);
    }
}
