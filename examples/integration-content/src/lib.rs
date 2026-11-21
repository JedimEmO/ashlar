//! The content step of a small game, as functions: a streamed settlement of
//! terrain, buildings, trees and rocks, cooked into the files
//! `integration-game` reads.
//!
//! ```no_run
//! use ashlar_content::{Content, MaterialOutput, TextureEncoding};
//! use integration_content::{ASSETS, CookOptions, cook};
//!
//! let content = Content::new(ASSETS).resolution(Some(512));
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
//! cooked files bind.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use ashlar::prop::PropLevel;
use ashlar::{AntiTiling, Building, CookedBuilding, LodPolicy, MaterialLibrary, ThingFile};
use ashlar_content::{
    Content, ImpostorSettings, LIBRARY_FILE, MaterialOutput, ThingWritten, WorldWritten,
    flatten_overrides,
};
use ashlar_material::MaterialGraphLibrary;
use ashlar_world::{GeneratedWorld, generate_world};

pub mod houses;
pub mod kit;
pub mod palette;
pub mod settlement;
pub mod streets;
pub mod yards;

/// The game's asset root: `integration-game/assets` beside this crate.
pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../integration-game/assets");
/// The world's directory under the asset root. The game loads
/// `world/manifest.world.ron`.
pub const WORLD_DIR: &str = "world";

/// The trees that end in an impostor, by archetype key.
pub const IMPOSTOR_TREES: [&str; 2] = ["oak", "birch"];
/// Where a tree's last mesh level ends and its impostor takes over, in
/// metres.
pub const TREE_REACH: f32 = 150.0;
/// The small props, by archetype key: drawn to [`SMALL_REACH`] and no
/// further.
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
    map.insert("green".to_owned(), kit::village().context("the green")?);
    map.insert(
        "timber-cottage".to_owned(),
        ashlar_showcase::cottage::building().context("the timber cottage")?,
    );
    map.insert(
        "keep-yard".to_owned(),
        ashlar_showcase::yard::building().context("the keep yard")?,
    );
    map.insert(
        "stone-bridge".to_owned(),
        ashlar_showcase::hamlet::stone_arch_bridge().context("the stone bridge")?,
    );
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
/// with the game's tuning of two of its materials and, last, its own palette
/// ([`palette::tune`]).
///
/// Earth plaster has no structure at the scale of a repeat, which is what
/// the anti-tiling lattice suits, so the adobe reads its maps through it.
/// Tile courses would break where the lattice's cells meet, so the roof tiles
/// get parallax relief instead. A phone's `SurfaceQuality::HANDHELD` turns
/// both off.
#[must_use]
pub fn materials() -> (MaterialGraphLibrary, MaterialLibrary) {
    let graphs = ashlar_showcase::materials::graphs();
    let mut definitions = ashlar_showcase::library::materials();
    if let Some(adobe) = definitions.materials.get_mut("library:adobe") {
        adobe.anti_tiling = Some(AntiTiling::default());
    }
    if let Some(tiles) = definitions.materials.get_mut("library:clay-roof-tiles") {
        tiles.parallax_depth = 0.024;
    }
    palette::tune(&mut definitions);
    (graphs, definitions)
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
}

/// Every file the manifest names, terrain, structures and props, once each.
#[must_use]
pub fn manifest_files(world: &WorldWritten) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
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
/// # Errors
///
/// The first part of the step that fails: a world that does not generate, a
/// building or material that does not validate, or a file that does not
/// write. A bound key the library does not hold fails too, since the game
/// would draw it in the missing-material colour.
pub fn cook(content: &Content, options: &CookOptions<'_>) -> Result<Cooked> {
    let mut world = generate_world(&settlement::spec()).context("generating the settlement")?;
    shape_props(&mut world);
    let (graphs, definitions) = materials();
    let mut material_bytes = 0;
    if options.impostors {
        add_impostors(content, &mut world, &graphs, &definitions)?;
        for key in IMPOSTOR_TREES {
            let root = content.root().join(WORLD_DIR).join("impostors").join(key);
            for map in ["albedo.ktx2", "normal-depth.ktx2"] {
                material_bytes += usize::try_from(std::fs::metadata(root.join(map))?.len())?;
            }
        }
    }

    let houses = houses::houses()?;
    let structures = structures_of(&houses, &world)?;
    let (keys, mut recipes): (Vec<String>, Vec<Building>) =
        structures.buildings.clone().into_iter().unzip();
    // The thing files bind the houses' palette, so they are flattened with
    // the houses and share their definitions.
    let mut things = thing_files(&houses);
    things.extend(structures.thing_files());
    recipes.extend(things.iter().map(|file| file.building.clone()));
    let (mut flattened, grown) = flatten_overrides(&recipes, &definitions)?;
    let thing_buildings = flattened.split_off(keys.len());
    let things: Vec<ThingFile> = things
        .into_iter()
        .zip(thing_buildings)
        .map(|(file, building)| ThingFile { building, ..file })
        .collect();
    let mut written_things = content
        .write_things(&things)
        .context("cooking the houses' things")?;
    let mut seen = BTreeSet::new();
    written_things.retain(|thing| seen.insert(thing.path.clone()));
    let structures: BTreeMap<String, Building> = keys.into_iter().zip(flattened).collect();
    let props = structure_props(&houses)?;
    let written = content
        .write_world_with_props(WORLD_DIR, &world, &structures, &props, &LodPolicy::ladder())
        .context("cooking the world")?;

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
    })
}
