//! The web demo's content step: the demo's scenes baked to `.ashlar` files,
//! the materials they wear, and the gallery's maps, sized for a download.
//!
//! `cargo run --release -p ashlar-web --features content --example content -- <asset-root> [scene-floor] [gallery-floor] [--threads N] [--cache DIR | --no-cache] [--raw-only]`
//!
//! Writes under `<asset-root>`, which `just site` points at a staging
//! directory under `target/` — never the repository:
//!
//! - `buildings/<scene>.ashlar.gz` for every scene in [`catalog::SCENES`]: the
//!   baked building, gzipped, which the app inflates as it loads. No
//!   `.collision` file: the demo has no physics;
//! - `materials/`: the maps of every material those scenes bind and nothing
//!   else, with `library.materials.ron`;
//! - `gallery/`: every `library:*` material of the default library, with its
//!   own `library.materials.ron`;
//! - `materials-bc/` and `gallery-bc/`: the same maps block-compressed (BC7,
//!   BC5, BC6H), which a GPU with BC samples at a quarter of the memory; the
//!   app picks them when the adapter reports BC. `--raw-only` leaves them out;
//! - `formats.ron`: which copies of the maps this run wrote.
//!
//! `--threads` is the step's thread budget: that many material sets bake at
//! once, and that many buildings cook at once. It defaults to
//! `CARGO_BUILD_JOBS`, or four.
//!
//! Every bake and cook is kept in a cache, so a rerun of the same build of
//! this step replays files instead of baking. A cache key holds a unit's
//! inputs and not the code that cooks it, so the default cache belongs to one
//! build: a directory under `target/web/content-cache` named by this
//! executable's size and modification time, which a rebuild changes. Older
//! builds' directories are removed. `--cache DIR` names a cache that outlives
//! builds, which is only right while the code does not change, and
//! `--no-cache` turns it off, as a deploy does.
//!
//! Each material bakes at the floor — [`catalog::SCENE_RESOLUTION`] and
//! [`catalog::GALLERY_RESOLUTION`] unless the arguments say otherwise — or at
//! its graph's finest lattice where that is finer.
//!
//! This is `examples/showcase/examples/content.rs` narrowed to what a page
//! shows. The whole showcase at each definition's own resolution is well over a
//! hundred megabytes; a visitor downloads the scene they pick.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Instant, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use ashlar::{Building, LodPolicy, MaterialLibrary, Surface};
use ashlar_content::{Content, MaterialOutput, TextureEncoding, flatten_overrides};
use ashlar_material::MaterialGraphLibrary;
use ashlar_material::ktx2::{BlockFormat, inspect, plane_format};
use ashlar_material::stdlib;
use ashlar_showcase::{Scene, building, library, materials};
use ashlar_web::catalog;

/// The thread budget when neither `--threads` nor `CARGO_BUILD_JOBS` gives
/// one. Four, not one per core: this machine and CI runners alike are better
/// served by a bounded bake.
const DEFAULT_THREADS: NonZeroUsize = NonZeroUsize::new(4).expect("four is not zero");

/// Where the default caches live: under the workspace's `target/`, beside
/// the staged assets. Each build of the step has its own directory here.
const DEFAULT_CACHE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/web/content-cache"
);

/// This build's cache, under [`DEFAULT_CACHE`], named by the executable's
/// size and modification time. Cargo relinks the step whenever anything it is
/// built from changes and leaves an unchanged build alone, so a code change
/// starts an empty cache and an unchanged rerun finds the full one. Every
/// other directory there belongs to an older build and is removed.
fn default_cache() -> Result<PathBuf> {
    let executable = std::env::current_exe().context("finding the content step's executable")?;
    let metadata = std::fs::metadata(&executable)
        .with_context(|| format!("reading {}", executable.display()))?;
    let modified = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let name = format!("{}-{}", metadata.len(), modified.as_nanos());
    let parent = PathBuf::from(DEFAULT_CACHE);
    if let Ok(entries) = std::fs::read_dir(&parent) {
        for entry in entries.flatten() {
            if entry.file_name() == name.as_str() {
                continue;
            }
            let path = entry.path();
            let removed = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            removed.with_context(|| format!("removing an older cache, {}", path.display()))?;
        }
    }
    Ok(parent.join(name))
}

/// Bytes as megabytes, for a progress line.
#[expect(
    clippy::cast_precision_loss,
    reason = "a progress line, to one decimal"
)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}

/// Every material key a building binds, on its palette or on an instance.
fn bound(building: &Building) -> BTreeSet<String> {
    let recipe = building.recipe();
    recipe
        .materials
        .values()
        .chain(
            recipe
                .instances
                .iter()
                .flat_map(|instance| instance.materials.values()),
        )
        .map(|binding| binding.material.clone())
        .collect()
}

/// A library narrowed to `keys` and baked at `floor` or each graph's lattice,
/// with strand layers dropped: the demo draws the relief a strand layer leaves
/// in the maps and grows no blades, so a strand set would be bytes nobody
/// reads.
fn narrowed(
    library: &MaterialLibrary,
    keys: &BTreeSet<String>,
    graphs: &MaterialGraphLibrary,
    floor: u32,
) -> MaterialLibrary {
    MaterialLibrary {
        materials: library
            .materials
            .iter()
            .filter(|(key, _)| keys.contains(*key))
            .map(|(key, definition)| {
                let mut definition = definition.clone();
                definition.strands = None;
                if let Surface::Graph(bake) = &mut definition.surface {
                    bake.resolution = catalog::resolution(graphs, &bake.graph, &bake.params, floor);
                }
                (key.clone(), definition)
            })
            .collect(),
    }
}

/// Drop what the demo never reads from a written materials directory: each
/// set's height map, which reaches no material slot and whose sixteen-bit
/// format WebGL2 could not upload anyway, and the graph library, since the app
/// builds the default library's graphs itself. The file-backed library is
/// written again without the height paths, so it names no file that is not
/// there. About two fifths of the bytes.
fn trim(content: &Content, directory: &str, library: &MaterialLibrary) -> Result<MaterialLibrary> {
    let mut library = library.clone();
    for definition in library.materials.values_mut() {
        if let Surface::Files { height, .. } = &mut definition.surface
            && let Some(path) = height.take()
        {
            let on_disk = content.root().join(&path);
            if on_disk.exists() {
                std::fs::remove_file(&on_disk)
                    .with_context(|| format!("removing {}", on_disk.display()))?;
            }
        }
    }
    let graphs = content
        .root()
        .join(directory)
        .join(ashlar_content::GRAPHS_FILE);
    if graphs.exists() {
        std::fs::remove_file(&graphs)?;
    }
    let text = ron::ser::to_string_pretty(&library, ron::ser::PrettyConfig::default())?;
    content.write_file(
        &format!("{directory}/{}", ashlar_content::LIBRARY_FILE),
        text.as_bytes(),
    )?;
    Ok(library)
}

/// A resolution argument, or the default.
fn floor(argument: Option<String>, default: u32) -> Result<u32> {
    argument.map_or(Ok(default), |value| {
        value
            .parse()
            .with_context(|| format!("{value:?} is not a resolution"))
    })
}

const USAGE: &str = "usage: content <asset-root> [scene-floor] [gallery-floor] \
                     [--threads N] [--cache DIR | --no-cache] [--raw-only]";

/// What the command line asks for.
struct Options {
    root: String,
    scene_floor: u32,
    gallery_floor: u32,
    threads: NonZeroUsize,
    cache: Option<PathBuf>,
    block_compressed: bool,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut positional = Vec::new();
        let mut threads = None;
        // `None` until an option names one: this build's own cache.
        let mut cache: Option<Option<PathBuf>> = None;
        let mut block_compressed = true;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--threads" => {
                    let value = args.next().context(USAGE)?;
                    threads = Some(
                        value
                            .parse()
                            .with_context(|| format!("{value:?} is not a thread count"))?,
                    );
                }
                "--cache" => cache = Some(Some(PathBuf::from(args.next().context(USAGE)?))),
                "--no-cache" => cache = Some(None),
                "--raw-only" => block_compressed = false,
                flag if flag.starts_with("--") => bail!("unknown option {flag}; {USAGE}"),
                _ => positional.push(arg),
            }
        }
        let mut positional = positional.into_iter();
        let root = positional.next().context(USAGE)?;
        let scene_floor = floor(positional.next(), catalog::SCENE_RESOLUTION)?;
        let gallery_floor = floor(positional.next(), catalog::GALLERY_RESOLUTION)?;
        let threads = match threads {
            Some(threads) => threads,
            None => std::env::var("CARGO_BUILD_JOBS")
                .ok()
                .and_then(|jobs| jobs.parse().ok())
                .unwrap_or(DEFAULT_THREADS),
        };
        let cache = match cache {
            Some(cache) => cache,
            None => Some(default_cache()?),
        };
        Ok(Self {
            root,
            scene_floor,
            gallery_floor,
            threads,
            cache,
            block_compressed,
        })
    }

    /// The content step these options describe, writing under the root.
    fn content(&self) -> Content {
        Content::new(&self.root)
            .threads(Some(self.threads))
            .jobs(self.threads)
            .collision_files(false)
            .cache(self.cache.as_ref())
    }

    /// Where each copy of the maps under `raw` goes: `raw` itself, and its
    /// block-compressed twin when there is one.
    fn outputs<'a>(&self, raw: &'a str, block_compressed: &'a str) -> Vec<MaterialOutput<'a>> {
        let mut outputs = vec![MaterialOutput {
            directory: raw,
            encoding: TextureEncoding::Raw,
        }];
        if self.block_compressed {
            outputs.push(MaterialOutput {
                directory: block_compressed,
                encoding: TextureEncoding::BlockCompressed,
            });
        }
        outputs
    }

    /// Remove the block-compressed copies a run that writes none leaves
    /// behind, so a root never holds a copy `formats.ron` does not list.
    fn remove_stale_copies(&self) -> Result<()> {
        if self.block_compressed {
            return Ok(());
        }
        for directory in [catalog::SCENE_MATERIALS_BC, catalog::GALLERY_MATERIALS_BC] {
            let path = Path::new(&self.root).join(directory);
            if path.exists() {
                std::fs::remove_dir_all(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
            }
        }
        Ok(())
    }
}

/// What one map costs: its bytes on disk, and its levels as the GPU holds them.
fn map_cost(root: &Path, path: &str) -> Result<(u64, u64)> {
    let bytes = std::fs::read(root.join(path)).with_context(|| format!("reading {path}"))?;
    let info = inspect(&bytes).with_context(|| format!("inspecting {path}"))?;
    let mut gpu = 0;
    for level in 0..info.levels {
        let width = u64::from((info.width >> level).max(1));
        let height = u64::from((info.height >> level).max(1));
        gpu += if BlockFormat::from_vk_format(info.vk_format).is_some() {
            width.div_ceil(4) * height.div_ceil(4) * 16
        } else {
            let texel = match plane_format(info.vk_format) {
                Some(ashlar_material::bake::PlaneFormat::R16Unorm) => 2,
                Some(ashlar_material::bake::PlaneFormat::Rgba16Float) => 8,
                _ => 4,
            };
            width * height * texel
        };
    }
    Ok((bytes.len() as u64, gpu))
}

/// Per scene, what the maps it binds cost in each copy: bytes to download
/// and bytes on the GPU. A map two scenes share counts in both; one two
/// definitions of a scene share counts once.
fn report_sizes(
    root: &Path,
    scenes: &[(String, BTreeSet<String>)],
    copies: &[(&str, &MaterialLibrary)],
) -> Result<()> {
    eprintln!("scene maps, MB on disk / MB on the GPU, by copy:");
    let mut costs = BTreeMap::new();
    for (scene, keys) in scenes {
        let mut line = format!("  {scene:<16}");
        for (name, library) in copies {
            let paths: BTreeSet<&str> = keys
                .iter()
                .filter_map(|key| library.materials.get(key))
                .flat_map(|definition| match &definition.surface {
                    Surface::Files {
                        base_color,
                        normal,
                        orm,
                        height,
                        emissive,
                        ..
                    } => [base_color, normal, orm, height, emissive]
                        .into_iter()
                        .flatten()
                        .map(String::as_str)
                        .collect(),
                    _ => Vec::new(),
                })
                .collect();
            let (mut disk, mut gpu) = (0, 0);
            for path in paths {
                let cost = if let Some(cost) = costs.get(path) {
                    *cost
                } else {
                    let cost = map_cost(root, path)?;
                    costs.insert(path.to_owned(), cost);
                    cost
                };
                disk += cost.0;
                gpu += cost.1;
            }
            #[expect(
                clippy::cast_precision_loss,
                reason = "a progress line, to one decimal"
            )]
            let (disk, gpu) = (disk as f64 / 1e6, gpu as f64 / 1e6);
            write!(line, "  {name} {disk:6.1} / {gpu:6.1}")?;
        }
        eprintln!("{line}");
    }
    Ok(())
}

/// `formats.ron`: which copies of the maps this run wrote, by the library
/// that names each, so a loader or a deploy script can tell which exist.
fn manifest(copies: &[(&str, &str, &str)]) -> String {
    let mut text = String::from(
        "// Written by the web demo's content step: each copy of the maps, by the\n\
         // library that names it. `raw` is RGBA8 and half-float as baked, without\n\
         // height maps; `bc` is BC7, BC5 and BC6H.\n(\n",
    );
    for (field, raw, block_compressed) in copies {
        let _ = write!(
            text,
            "    {field}: [\n        (encoding: \"raw\", library: \"{raw}\"),\n"
        );
        if !block_compressed.is_empty() {
            let _ = writeln!(
                text,
                "        (encoding: \"bc\", library: \"{block_compressed}\"),"
            );
        }
        text += "    ],\n";
    }
    text + ")\n"
}

/// Cook every scene, at most `threads` at once, and gzip each file where
/// the app requests it.
fn write_buildings(
    scenes: &Content,
    buildings: &[(String, Building)],
    flattened: &[Building],
    threads: NonZeroUsize,
) -> Result<()> {
    let cooking = Instant::now();
    let plain: Vec<(String, Building)> = buildings
        .iter()
        .zip(flattened)
        .map(|((path, _), recipe)| {
            path.strip_suffix(".gz")
                .map(|plain| (plain.to_owned(), recipe.clone()))
                .with_context(|| format!("{path} is not a .gz path"))
        })
        .collect::<Result<_>>()?;
    let baked = scenes.write_buildings(&plain, &LodPolicy::ladder())?;
    for ((path, _), (plain, baked)) in buildings.iter().zip(&baked) {
        // Written plain, then gzipped beside itself and the plain one removed:
        // `write_buildings` is the one place a building is meshed and
        // serialized, and this step only changes how it travels.
        let on_disk = scenes.root().join(plain);
        let bytes = std::fs::read(&on_disk)?;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(&bytes)?;
        let gzipped = encoder.finish()?;
        scenes.write_file(path, &gzipped)?;
        std::fs::remove_file(&on_disk)?;
        eprintln!(
            "{path}: {:?} triangles by level, {:.1} MB, {:.1} MB gzipped, {}",
            baked.triangles,
            megabytes(baked.bytes),
            megabytes(gzipped.len()),
            if baked.cached {
                "from the cache".to_owned()
            } else {
                format!("{:.1?}", baked.elapsed)
            }
        );
    }
    eprintln!(
        "buildings: {:.1?} on {} threads",
        cooking.elapsed(),
        threads
    );
    Ok(())
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    let started = Instant::now();
    eprintln!(
        "thread budget {}, cache {}",
        options.threads,
        options
            .cache
            .as_ref()
            .map_or_else(|| "off".to_owned(), |cache| cache.display().to_string())
    );

    let mut buildings = Vec::new();
    for demo in &catalog::SCENES {
        let (_, scene, _) = Scene::ALL
            .into_iter()
            .find(|(name, _, _)| *name == demo.name)
            .with_context(|| format!("the showcase has no scene {:?}", demo.name))?;
        let recipe = building(scene).with_context(|| format!("building {}", demo.name))?;
        buildings.push((demo.path(), recipe));
    }
    let recipes: Vec<Building> = buildings.iter().map(|(_, recipe)| recipe.clone()).collect();
    let (flattened, grown) = flatten_overrides(&recipes, &library::materials())?;
    let keys: BTreeSet<String> = flattened.iter().flat_map(bound).collect();
    let graphs = materials::graphs();
    let scene_library = narrowed(&grown, &keys, &graphs, options.scene_floor);
    // A compiled surface is a shader, and the game path draws files. The
    // study kit is the one that binds any, and it is not in the demo.
    for (key, definition) in &scene_library.materials {
        if matches!(definition.surface, Surface::Shader { .. }) {
            bail!("{key} is a compiled surface, which the web demo cannot draw");
        }
    }

    let scenes = options.content();
    let written = scenes.write_materials_as(
        &graphs,
        &scene_library,
        &options.outputs(catalog::SCENE_MATERIALS, catalog::SCENE_MATERIALS_BC),
    )?;
    let mut scene_copies = Vec::new();
    for (copy, directory) in written
        .iter()
        .zip([catalog::SCENE_MATERIALS, catalog::SCENE_MATERIALS_BC])
    {
        scene_copies.push(trim(&scenes, directory, &copy.library)?);
    }
    eprintln!(
        "scene materials: {} definitions, {} sets baked, {} from the cache, {:.1} MB before trimming, {:.1?}",
        scene_library.materials.len(),
        written[0].sets.len(),
        written[0].cached.len(),
        megabytes(written.iter().map(|copy| copy.bytes).sum()),
        started.elapsed()
    );
    write_buildings(&scenes, &buildings, &flattened, options.threads)?;

    let defaults = stdlib::materials();
    let every: BTreeSet<String> = defaults.materials.keys().cloned().collect();
    let library_graphs = stdlib::graphs();
    let gallery_content = options.content();
    let gallery = gallery_content.write_materials_as(
        &library_graphs,
        &narrowed(&defaults, &every, &library_graphs, options.gallery_floor),
        &options.outputs(catalog::GALLERY_MATERIALS, catalog::GALLERY_MATERIALS_BC),
    )?;
    for (copy, directory) in gallery
        .iter()
        .zip([catalog::GALLERY_MATERIALS, catalog::GALLERY_MATERIALS_BC])
    {
        trim(&gallery_content, directory, &copy.library)?;
    }
    eprintln!(
        "gallery: {} sets baked, {} from the cache, {:.1} MB before trimming",
        gallery[0].sets.len(),
        gallery[0].cached.len(),
        megabytes(gallery.iter().map(|copy| copy.bytes).sum())
    );

    options.remove_stale_copies()?;
    let (scene_bc, gallery_bc) = if options.block_compressed {
        (catalog::SCENE_LIBRARY_BC, catalog::GALLERY_LIBRARY_BC)
    } else {
        ("", "")
    };
    scenes.write_file(
        "formats.ron",
        manifest(&[
            ("scene_materials", catalog::SCENE_LIBRARY, scene_bc),
            ("gallery", catalog::GALLERY_LIBRARY, gallery_bc),
        ])
        .as_bytes(),
    )?;
    let names = ["raw", "bc"];
    let copies: Vec<(&str, &MaterialLibrary)> = names.into_iter().zip(&scene_copies).collect();
    let per_scene: Vec<(String, BTreeSet<String>)> = catalog::SCENES
        .iter()
        .zip(&flattened)
        .map(|(demo, recipe)| (demo.name.to_owned(), bound(recipe)))
        .collect();
    report_sizes(scenes.root(), &per_scene, &copies)?;
    eprintln!("web content step: {:.1?}", started.elapsed());
    Ok(())
}
