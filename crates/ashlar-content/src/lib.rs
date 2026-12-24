//! The content step: bake a game's buildings and materials into the files it
//! ships.
//!
//! A game at play links `ashlar`, `ashlar-surface` and the default-feature
//! `ashlar-bevy`, and loads files. Something has to write those files, and it
//! is the only place the geometry kernel and the material graph engine are
//! needed: a small binary in the game's own repository, run when content
//! changes, that calls this crate. Its outputs are the three kinds of file the
//! game path reads:
//!
//! - `<directory>/<namespace>/<name>/*.ktx2` and `set.strands`: every baked
//!   material's maps, with their mip chains, and its strand set;
//! - `<directory>/library.materials.ron`: the material library naming those
//!   files, which `ashlar_bevy::prelude::AshlarPlugin` loads as an asset;
//! - `<path>.ashlar`: a cooked building or prop at every level of detail,
//!   which the same plugin loads and spawns;
//! - `<path>.collision`: that building's level-zero collision proxies alone
//!   (`ashlar::collision_file`), for a server or a physics step that must not
//!   parse a render file; the proxies of doors and other jointed elements
//!   come with their joints, shut;
//! - `<directory>/albedo.ktx2` and `normal-depth.ktx2`: a prop's nearest level
//!   baked into an impostor atlas ([`Content::write_impostor`]), which the
//!   prop's last level names and the plugin draws past every other level.
//!
//! ```no_run
//! use ashlar::LodPolicy;
//! use ashlar_content::Content;
//! use ashlar_material::stdlib;
//!
//! # fn my_buildings() -> Vec<(String, ashlar::Building)> { Vec::new() }
//! let content = Content::new("assets");
//! let materials = content.write_materials(&stdlib::graphs(), &stdlib::materials(), "materials")?;
//! println!("{} material sets", materials.sets.len());
//! for (name, building) in my_buildings() {
//!     let baked = content.write_building(&format!("buildings/{name}.ashlar"), &building, &LodPolicy::ladder())?;
//!     println!("{name}: {:?} triangles by level", baked.triangles);
//! }
//! # Ok::<(), ashlar_content::ContentError>(())
//! ```
//!
//! # Per-instance overrides
//!
//! A building may bind a slot with graph parameters of its own — a hull colour
//! per faction, a stone variation per building — and a file cannot take a
//! parameter at runtime. [`flatten_overrides`] resolves every distinct override
//! into a definition of its own before anything bakes, and rewrites the
//! buildings to bind those plainly; [`Content::ship`] does that, the
//! materials and the buildings in one call, in that order.
//!
//! Every write goes through a temporary file and a rename, so a game reading
//! the asset directory while the step runs never sees half a file.
//!
//! # Caching
//!
//! [`Content::cache`] keeps what each bake and each meshing wrote, keyed by a
//! hash of everything that decides it, so a content step re-run after a small
//! change redoes only that change. A material is cached with the definitions
//! it shares a set with, and invalidated by any change to the graph library;
//! a building by its recipe and ladder; an impostor by its prop's nearest
//! level, the definitions and graphs that level wears, and the grid. A prop is
//! not cached: writing one is serialising it, and a key would be those same
//! bytes. A file whose bytes are already on disk
//! is never rewritten, cache or not, so a warm run touches nothing a game's
//! file watcher would reload.
//!
//! # Looking at the maps
//!
//! A KTX2 file is what a game should load and not what an image viewer opens.
//! [`Content::review_pngs`] also writes level 0 of every map as a PNG beside
//! it, for reviewing a material flat or comparing it with a reference. The
//! library names the KTX2 files either way, so the PNGs are for people.
use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry},
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use ashlar::{
    Bake, BakedError, Binding, Building, LodPolicy, MaterialDefinition, MaterialLibrary, MeshError,
    Surface, ThingFile, ValidationError,
    collision_file::{self, CollisionFile, CollisionFileError},
    prop::{ImpostorRef, Prop, PropError, PropLevel},
};
pub use ashlar_impostor::VertexGrade;
use ashlar_impostor::{BackNormal, ImpostorError, ImpostorPiece, ImpostorRequest, PieceMaterial};
use ashlar_manifold::ManifoldMesher;
pub use ashlar_material::export::TextureEncoding;
use ashlar_material::{
    MaterialGraphLibrary,
    bake::{
        Backend, BakeReport, BakeRequest, Encoded, PlaneFormat, bake_with_report, linear_to_srgb,
    },
    export::{ExportError, ExportRequest, export, maps},
    ktx2::{Ktx2Error, Supercompression},
};

mod cache;

/// Bumped when the impostor rasteriser changes what it writes for the same
/// inputs (the grade skipping opaque pieces was revision 2), because the
/// impostor cache key hashes inputs and not code.
const IMPOSTOR_RASTER_REVISION: u32 = 2;

/// The stack each cooking thread gets. A cook recurses through the recipe's
/// geometry tree and the kernel's own calls, and a spawned thread's default
/// stack is a quarter of the main thread's.
const COOK_STACK_BYTES: usize = 16 << 20;

/// The file name of the exported material library, inside the materials
/// directory. The two-part extension is what `ashlar-bevy`'s loader matches.
pub const LIBRARY_FILE: &str = "library.materials.ron";

/// The file name of the graph library the maps were baked from, inside the
/// materials directory: what a tool re-bakes from, and what a reviewer reads.
pub const GRAPHS_FILE: &str = "graphs.ron";

/// The file name of the exported multi-chunk world manifest inside a world
/// directory; its `.world.ron` two-part extension matches `ashlar-bevy`'s loader.
pub const WORLD_FILE: &str = "manifest.world.ron";

/// A chunk coordinate as it appears in a file name, `m3` for `-3`.
fn coord_tag(v: i32) -> String {
    if v < 0 {
        format!("m{}", i64::from(v).abs())
    } else {
        v.to_string()
    }
}

/// The Zstandard level a chunk's `.scatter` file is compressed at, which is the
/// level a strand set and a KTX2 level are written at.
const SCATTER_ZSTD_LEVEL: i32 = 19;

/// Why the content step failed.
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    /// A material would not bake or export.
    #[error(transparent)]
    Export(#[from] ExportError),
    /// A map would not encode.
    #[error(transparent)]
    Ktx2(#[from] Ktx2Error),
    /// A building would not mesh.
    #[error(transparent)]
    Mesh(#[from] MeshError),
    /// A baked building would not serialize.
    #[error(transparent)]
    Baked(#[from] BakedError),
    /// A baked building has no level to take its collision from.
    #[error(transparent)]
    Collision(#[from] CollisionFileError),
    /// A prop does not validate or would not serialize.
    #[error(transparent)]
    Prop(#[from] PropError),
    /// A multi-chunk world failed validation or was missing a structure recipe.
    #[error(transparent)]
    World(#[from] ashlar_world::WorldError),
    /// A chunk's scatter points did not encode as a `.scatter` file.
    #[error(transparent)]
    Scatter(#[from] ashlar::scatter::ScatterFileError),
    /// A chunk's water field did not encode as a `.ashwater` file.
    #[error(transparent)]
    Water(#[from] ashlar::water::WaterFieldError),
    /// An impostor atlas would not bake.
    #[error(transparent)]
    Impostor(#[from] ImpostorError),
    /// A prop's nearest level cannot be pictured: it is an impostor itself, or
    /// a piece wears a material the content step cannot sample.
    #[error("the impostor of {prop}: {reason}")]
    ImpostorSource {
        /// The prop's id.
        prop: String,
        /// Why, naming the material where one is at fault.
        reason: String,
    },
    /// A library would not serialize.
    #[error("serializing {what}: {message}")]
    Serialize {
        /// Which file.
        what: String,
        /// Why.
        message: String,
    },
    /// A building binds something the library cannot dress, or a rewritten
    /// building no longer validates.
    #[error(transparent)]
    Binding(#[from] ValidationError),
    /// One building of [`Content::ship`] failed; the path it was going to.
    #[error("{path}: {source}")]
    Building {
        /// The building's path under the root.
        path: String,
        /// Why.
        source: Box<ContentError>,
    },
    /// A path to write is absolute or climbs out of the root.
    #[error("{0:?} is not a path under the asset root")]
    OutsideRoot(String),
    /// Two outputs of [`Content::write_materials_as`] name one directory; the
    /// directory.
    #[error("two material outputs are written to {0:?}")]
    SharedOutput(String),
    /// A review PNG would not encode.
    #[error("encoding {}: {message}", path.display())]
    Png {
        /// The file.
        path: PathBuf,
        /// Why.
        message: String,
    },
    /// A file would not write.
    #[error("writing {}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
}

/// The content step over one asset root.
#[derive(Clone, Debug)]
pub struct Content {
    root: PathBuf,
    threads: Option<NonZeroUsize>,
    resolution: Option<u32>,
    supercompression: Supercompression,
    encoding: TextureEncoding,
    raw_namespaces: Vec<String>,
    review_pngs: bool,
    cooked_buildings: bool,
    collision_files: bool,
    jobs: NonZeroUsize,
    cache: Option<cache::Cache>,
}

/// One copy of the materials [`Content::write_materials_as`] writes: where,
/// and in which encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialOutput<'a> {
    /// The directory under the root, as
    /// [`write_materials`](Content::write_materials) takes it. Every output
    /// needs its own.
    pub directory: &'a str,
    /// How this copy's maps are stored: as baked, block-compressed (BC7, BC5,
    /// BC6H, no height map) or ASTC (4x4, emissive raw, no height map).
    /// Namespaces kept raw by [`Content::raw_namespaces`] are raw in every
    /// copy.
    pub encoding: TextureEncoding,
}

/// What [`Content::write_materials`] wrote.
#[derive(Debug)]
pub struct MaterialsWritten {
    /// The library it wrote, naming the files; every `Surface::Graph` of the
    /// input is a `Surface::Files` here, recording what it was baked from. A
    /// map whose bytes another set's map in the same slot already has is
    /// not written: the definition names that map instead.
    pub library: MaterialLibrary,
    /// One report per distinct bake this call ran: the first definition that
    /// asked for it, and the bake's own report.
    pub sets: Vec<(String, BakeReport)>,
    /// The first definition of each set that came from the cache instead.
    pub cached: Vec<String>,
    /// Bytes written, maps and strand sets and both libraries, less the maps
    /// one set shares with another.
    pub bytes: usize,
}

/// What [`Content::ship`] wrote.
#[derive(Debug)]
pub struct Shipped {
    /// The materials.
    pub materials: MaterialsWritten,
    /// Each building by path.
    pub buildings: Vec<(String, BuildingWritten)>,
}

/// What [`Content::write_building`] wrote.
#[derive(Debug)]
pub struct BuildingWritten {
    /// Unique triangles per level, level zero first.
    pub triangles: Vec<usize>,
    /// Bytes written.
    pub bytes: usize,
    /// How long the meshing took; zero when it came from the cache.
    pub elapsed: Duration,
    /// Whether the cache had it.
    pub cached: bool,
}

/// What [`Content::write_things`] wrote for one thing file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThingWritten {
    /// The file, relative to the root.
    pub path: String,
    /// Unique triangles per level, level zero first.
    pub triangles: Vec<usize>,
    /// Bytes of the cooked file.
    pub bytes: usize,
    /// Whether the cache had it.
    pub cached: bool,
}

/// The grid [`Content::write_impostor`] bakes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpostorSettings {
    /// Frames across and down; see `ashlar_impostor::ImpostorRequest::frames`.
    pub frames: u32,
    /// Texels across one frame, a power of two.
    pub frame_px: u32,
    /// Frames over the upper hemisphere only, for a prop on the ground.
    pub hemispherical: bool,
    /// A vertex-attribute shade baked into the albedo; see
    /// [`ashlar_impostor::VertexGrade`]. Part of the cache key, so changing
    /// it rebakes.
    pub grade: Option<ashlar_impostor::VertexGrade<'static>>,
}

impl Default for ImpostorSettings {
    /// Twelve frames across of 128 texels, over the upper hemisphere: a 1536
    /// texel atlas, and a tree two hundred pixels tall at the switch.
    fn default() -> Self {
        Self {
            frames: 12,
            frame_px: 128,
            hemispherical: true,
            grade: None,
        }
    }
}

/// What [`Content::write_impostor`] wrote.
#[derive(Debug)]
pub struct ImpostorWritten {
    /// The level's atlas: both maps' keys under the root and the layout.
    /// Append a [`PropLevel`] carrying it as the prop's last.
    pub impostor: ImpostorRef,
    /// Bytes written, both maps.
    pub bytes: usize,
    /// How long the bake took, materials included; zero from the cache.
    pub elapsed: Duration,
    /// Whether the cache had it.
    pub cached: bool,
}

/// What [`Content::write_prop`] wrote.
#[derive(Debug)]
pub struct PropWritten {
    /// Triangles per level, level zero first; an impostor level counts none.
    pub triangles: Vec<usize>,
    /// Bytes written.
    pub bytes: usize,
}

/// What [`Content::write_world`] wrote.
#[derive(Debug)]
pub struct WorldWritten {
    /// Root-relative path of the written `manifest.world.ron`.
    pub manifest_path: String,
    /// Rewritten [`ashlar::world::WorldManifest`] pointing at cooked `.ashlar` paths.
    pub manifest: ashlar::world::WorldManifest,
    /// Number of terrain chunk `.ashlar` files written.
    pub chunks_written: usize,
    /// Number of deduplicated prop `.ashlar` files written.
    pub props_written: usize,
    /// Number of deduplicated architectural structure `.ashlar` files written.
    pub structures_written: usize,
    /// Number of chunk `.scatter` files written, zero for a world without strata.
    pub scatter_written: usize,
    /// Bytes of those `.scatter` files, which [`Self::bytes`] also counts.
    pub scatter_bytes: usize,
    /// Number of chunk `.ashwater` files written, zero for a world with no
    /// river and no lake.
    pub water_written: usize,
    /// Bytes of those `.ashwater` files, which [`Self::bytes`] also counts.
    pub water_bytes: usize,
    /// Total cooked + manifest bytes written across the world directory.
    pub bytes: usize,
}

impl Content {
    /// The content step writing under `root`, the directory a game's asset
    /// server reads. Eight bake threads shared by two jobs at a time, each
    /// definition's own resolution, and zstd-supercompressed maps.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            threads: NonZeroUsize::new(8),
            resolution: None,
            supercompression: Supercompression::Zstd,
            encoding: TextureEncoding::Raw,
            raw_namespaces: Vec::new(),
            review_pngs: false,
            cooked_buildings: true,
            collision_files: true,
            jobs: NonZeroUsize::MIN.saturating_add(1),
            cache: None,
        }
    }

    /// Run up to this many units of work at once: material sets baking on
    /// the CPU in [`write_materials`](Self::write_materials) and
    /// [`write_materials_as`](Self::write_materials_as), which then share the
    /// [`threads`](Self::threads) budget between them, and buildings cooking
    /// in [`write_buildings`](Self::write_buildings) and [`ship`](Self::ship),
    /// one thread each, with what is left of the budget to light their
    /// vertices. Two by default: a cook of a large scene holds hundreds of
    /// megabytes, and the budget is the caller's to raise. Never more than
    /// [`threads`](Self::threads) where that is set. The files are the same
    /// bytes whatever the count.
    #[must_use]
    pub fn jobs(mut self, jobs: NonZeroUsize) -> Self {
        self.jobs = jobs;
        self
    }

    /// Whether every building is written with its `.collision` file beside it
    /// (`true`, the default). A client that never reads collision, such as a
    /// viewer in a browser, turns it off; the cache keeps the file either way.
    #[must_use]
    pub fn collision_files(mut self, collision_files: bool) -> Self {
        self.collision_files = collision_files;
        self
    }

    /// Keep every bake and meshing under `directory`, keyed by its inputs, and
    /// replay it instead of redoing it when the inputs recur. `None` turns the
    /// cache off, which is the default. Entries are never wrong, only unused,
    /// so deleting the directory is always safe.
    #[must_use]
    pub fn cache(mut self, directory: Option<impl Into<PathBuf>>) -> Self {
        self.cache = directory.map(|directory| cache::Cache::new(directory.into()));
        self
    }

    /// Whether to write each building as the cooked version 5 file a game
    /// draws (`true`, the default) or the full version 1 intermediate file
    /// (`false`). The cache keeps the full file either way, so cooking again
    /// costs the cook and not a meshing.
    #[must_use]
    pub fn cooked_buildings(mut self, cooked: bool) -> Self {
        self.cooked_buildings = cooked;
        self
    }

    /// Bake and cook with this many threads in all, shared by the
    /// [`jobs`](Self::jobs) running at once, which it also caps; `None` is one
    /// per core.
    #[must_use]
    pub fn threads(mut self, threads: Option<NonZeroUsize>) -> Self {
        self.threads = threads;
        self
    }

    /// Bake every material at this resolution instead of its definition's own:
    /// a lower one for a quick iteration, a higher one for a release build.
    #[must_use]
    pub fn resolution(mut self, resolution: Option<u32>) -> Self {
        self.resolution = resolution;
        self
    }

    /// Write the maps as the renderer samples them: BC7 colour and packed
    /// data, BC5 normals, BC6H emissive, and no height map. Impostor atlases
    /// are BC7. The `bc` feature must be on, or the first write fails with
    /// [`Ktx2Error`]'s `NoEncoder`.
    #[must_use]
    pub fn block_compressed(mut self, block_compressed: bool) -> Self {
        self.encoding = if block_compressed {
            TextureEncoding::BlockCompressed
        } else {
            TextureEncoding::Raw
        };
        self
    }

    /// Write the maps in `encoding`: [`TextureEncoding::Raw`], or
    /// [`TextureEncoding::BlockCompressed`] as
    /// [`block_compressed`](Self::block_compressed) sets it, or
    /// [`TextureEncoding::Astc`] for a game that ships to phones alone: ASTC
    /// 4x4 colour, packed data and normals, emissive raw, no height map. An
    /// ASTC encoding leaves impostor atlases raw. Each needs its feature,
    /// `bc` or `astc`, or the first write fails with [`Ktx2Error`]'s
    /// `NoEncoder`.
    #[must_use]
    pub fn encoding(mut self, encoding: TextureEncoding) -> Self {
        self.encoding = encoding;
        self
    }

    /// Keep the materials of these key namespaces (`terrain` for
    /// `terrain:grass`) in the bake's raw formats, height map included, even
    /// under [`block_compressed`](Self::block_compressed): a game that reads a
    /// layer's texels on the CPU needs them as bytes, not blocks.
    #[must_use]
    pub fn raw_namespaces(mut self, namespaces: &[&str]) -> Self {
        self.raw_namespaces = namespaces.iter().map(|&name| name.to_owned()).collect();
        self
    }

    /// Also write level 0 of every map as `<map>.png` beside its KTX2: 8-bit
    /// maps as they are, the 16-bit height as 16-bit grey, and the half-float
    /// emissive through the sRGB transfer, clamped at one.
    #[must_use]
    pub fn review_pngs(mut self, review_pngs: bool) -> Self {
        self.review_pngs = review_pngs;
        self
    }

    /// The asset root this writes under.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Bake every `Surface::Graph` definition into maps and strand sets under
    /// `directory`, and write the file-backed library and the graph library
    /// beside them. Definitions that are not baked are written through as
    /// they are. Two sets whose maps in one slot come out the same bytes, as
    /// an override that changes only a colour does for its normal map, share
    /// one file.
    ///
    /// # Errors
    ///
    /// The first definition that does not bake, or the first file that does
    /// not write.
    pub fn write_materials(
        &self,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        directory: &str,
    ) -> Result<MaterialsWritten, ContentError> {
        let mut written =
            self.write_outputs(graphs, definitions, &[(directory, self.encoding)], None)?;
        Ok(written.remove(0))
    }

    /// [`write_materials`](Self::write_materials) on another backend, such as a GPU baker
    /// a tool supplies. The CPU is the reference.
    ///
    /// # Errors
    ///
    /// As [`write_materials`](Self::write_materials).
    pub fn write_materials_on(
        &self,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        directory: &str,
        backend: Backend<'_>,
    ) -> Result<MaterialsWritten, ContentError> {
        let mut written = self.write_outputs(
            graphs,
            definitions,
            &[(directory, self.encoding)],
            Some(backend),
        )?;
        Ok(written.remove(0))
    }

    /// Bake every `Surface::Graph` definition once and write it in each of
    /// `outputs`, each with its own library and graph library, as
    /// [`write_materials`](Self::write_materials) writes one. A game that
    /// ships a block-compressed copy for desktop GPUs, an ASTC copy for
    /// phones and a raw one for everything else pays for one bake.
    ///
    /// Each copy is the bytes the same `Content` would write with
    /// [`encoding`](Self::encoding) set to that copy's encoding; what this
    /// setting itself says is ignored here. No outputs write nothing and
    /// answer an empty list.
    ///
    /// Only materials come in copies. An impostor atlas is written once, in
    /// the encoding [`block_compressed`](Self::block_compressed) sets, so a
    /// game that ships a raw copy for adapters without BC writes its atlases
    /// raw as well, or writes them twice from two `Content`s.
    ///
    /// # Errors
    ///
    /// As [`write_materials`](Self::write_materials), and
    /// [`ContentError::SharedOutput`] for two outputs in one directory.
    pub fn write_materials_as(
        &self,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        outputs: &[MaterialOutput<'_>],
    ) -> Result<Vec<MaterialsWritten>, ContentError> {
        let outputs: Vec<(&str, TextureEncoding)> = outputs
            .iter()
            .map(|output| (output.directory, output.encoding))
            .collect();
        for (index, (directory, _)) in outputs.iter().enumerate() {
            let trimmed = directory.trim_end_matches('/');
            if outputs[..index]
                .iter()
                .any(|(other, _)| other.trim_end_matches('/') == trimmed)
            {
                return Err(ContentError::SharedOutput(trimmed.to_owned()));
            }
        }
        if outputs.is_empty() {
            return Ok(Vec::new());
        }
        self.write_outputs(graphs, definitions, &outputs, None)
    }

    /// Bake each set once and write it to every `(directory, encoding)` of
    /// `outputs`, which is not empty. On the CPU (`backend` is `None`) up to
    /// [`jobs`](Self::jobs) sets bake at once, sharing the thread budget; a
    /// backend a tool supplies bakes one set at a time.
    fn write_outputs(
        &self,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        outputs: &[(&str, TextureEncoding)],
        backend: Option<Backend<'_>>,
    ) -> Result<Vec<MaterialsWritten>, ContentError> {
        let graphs_text = ron_pretty(graphs, GRAPHS_FILE)?;
        let (passed, groups) = groups(definitions, self.resolution);
        let mut written: Vec<MaterialsWritten> = outputs
            .iter()
            .map(|_| MaterialsWritten {
                library: passed.clone(),
                sets: Vec::new(),
                cached: Vec::new(),
                bytes: 0,
            })
            .collect();
        // One export per set, which is what one export of the whole library
        // does inside: a set is named by its first definition and baked once,
        // so the files are the same bytes either way.
        let mut plans = Vec::with_capacity(groups.len());
        for group in groups {
            let keys = self
                .cache
                .as_ref()
                .map(|_| self.material_keys(&graphs_text, &group, outputs))
                .transpose()?;
            let hits = keys
                .as_ref()
                .zip(self.cache.as_ref())
                .and_then(|(keys, cache)| {
                    keys.iter()
                        .map(|key| cache.materials(key))
                        .collect::<Option<Vec<_>>>()
                });
            plans.push((group, keys, hits));
        }
        let misses: Vec<usize> = (0..plans.len())
            .filter(|&index| plans[index].2.is_none())
            .collect();
        // A bake writes its files as soon as it has them and answers only what
        // the library pass below needs, so no copy's bytes outlive their set.
        let bake = |index: usize, backend: Backend<'_>, threads: Option<NonZeroUsize>| {
            let (group, keys, _) = &plans[misses[index]];
            let copies = self.bake_group(graphs, group, outputs, backend, threads)?;
            if let Some((keys, cache)) = keys.as_ref().zip(self.cache.as_ref()) {
                for (key, (library, files, _)) in keys.iter().zip(&copies) {
                    cache.store_materials(key, library, files)?;
                }
            }
            let mut answered = Vec::with_capacity(copies.len());
            for (library, files, sets) in copies {
                let mut summaries = Vec::with_capacity(files.len());
                for (path, data) in files {
                    self.write_file(&path, &data)?;
                    summaries.push((path, FileSummary::of(&data)));
                }
                answered.push((library, summaries, sets));
            }
            Ok(answered)
        };
        let mut baked = if let Some(backend) = backend {
            (0..misses.len())
                .map(|index| bake(index, backend, self.threads))
                .collect::<Result<Vec<_>, ContentError>>()?
        } else {
            // The budget split between the bakes running at once, which
            // changes how rows are divided and never what a bake writes. No
            // more bakes run at once than the budget has threads.
            let budget = self
                .threads
                .or_else(|| std::thread::available_parallelism().ok())
                .map_or(1, NonZeroUsize::get);
            let jobs = self.jobs.get().min(budget).min(misses.len()).max(1);
            let threads = if jobs > 1 {
                Some(NonZeroUsize::new(budget / jobs).unwrap_or(NonZeroUsize::MIN))
            } else {
                self.threads
            };
            self.in_parallel(jobs, misses.len(), |index| {
                bake(index, &bake_with_report, threads)
            })?
        }
        .into_iter();
        // Every file each copy wrote in this call, by path.
        let mut summaries: Vec<BTreeMap<String, FileSummary>> =
            outputs.iter().map(|_| BTreeMap::new()).collect();
        for (group, _, hits) in plans {
            let first = group.materials.keys().next().cloned();
            if let Some(hits) = hits {
                for ((hit, copy), summaries) in
                    hits.into_iter().zip(&mut written).zip(&mut summaries)
                {
                    self.replay(copy, summaries, hit, first.clone())?;
                }
            } else {
                let copies = baked.next().expect("one bake per miss");
                for (((library, files, sets), copy), summaries) in
                    copies.into_iter().zip(&mut written).zip(&mut summaries)
                {
                    for (path, summary) in files {
                        copy.bytes += summary.length;
                        summaries.insert(path, summary);
                    }
                    copy.library.materials.extend(library.materials);
                    copy.sets.extend(sets);
                }
            }
        }
        for ((copy, (directory, _)), summaries) in written.iter_mut().zip(outputs).zip(&summaries) {
            self.finish_copy(copy, directory, summaries, &graphs_text)?;
        }
        Ok(written)
    }

    /// Write one copy of a set the cache had, and add its definitions to
    /// `copy`, recording each file in `summaries`.
    fn replay(
        &self,
        copy: &mut MaterialsWritten,
        summaries: &mut BTreeMap<String, FileSummary>,
        (entry, data): (cache::MaterialEntry, Vec<Vec<u8>>),
        first: Option<String>,
    ) -> Result<(), ContentError> {
        for (path, data) in entry.files.iter().zip(&data) {
            copy.bytes += data.len();
            self.write_file(path, data)?;
            summaries.insert(path.clone(), FileSummary::of(data));
        }
        copy.library.materials.extend(entry.library.materials);
        copy.cached.extend(first);
        Ok(())
    }

    /// The last of one copy: share its identical maps, then write its
    /// library and graph library under `directory`.
    fn finish_copy(
        &self,
        copy: &mut MaterialsWritten,
        directory: &str,
        summaries: &BTreeMap<String, FileSummary>,
        graphs_text: &str,
    ) -> Result<(), ContentError> {
        copy.bytes -= self.share_identical_maps(&mut copy.library, summaries)?;
        let directory = directory.trim_end_matches('/');
        let library_text = ron_pretty(&copy.library, LIBRARY_FILE)?;
        copy.bytes += library_text.len() + graphs_text.len();
        self.write_file(
            &format!("{directory}/{LIBRARY_FILE}"),
            library_text.as_bytes(),
        )?;
        self.write_file(
            &format!("{directory}/{GRAPHS_FILE}"),
            graphs_text.as_bytes(),
        )
    }

    /// Point every map of `library` whose bytes an earlier map in the same
    /// slot already has at that earlier map, and remove its file: an override
    /// that changes only a colour bakes the normal and packed maps of its
    /// parent again, and one path is one download and one texture.
    ///
    /// `written` is every file this call wrote, by path; a map it did not
    /// write is left alone. Definitions are visited in the library's order and
    /// slots in a fixed one, so the map that stays is the same on every run.
    /// Answers the bytes removed.
    fn share_identical_maps(
        &self,
        library: &mut MaterialLibrary,
        written: &BTreeMap<String, FileSummary>,
    ) -> Result<usize, ContentError> {
        let mut kept: HashMap<(usize, blake3::Hash), String> = HashMap::new();
        let mut dropped: BTreeMap<String, usize> = BTreeMap::new();
        for definition in library.materials.values_mut() {
            let Surface::Files {
                base_color,
                normal,
                orm,
                height,
                emissive,
                ..
            } = &mut definition.surface
            else {
                continue;
            };
            // A slot is part of the key because the runtime loads each slot
            // with its own settings, sRGB for colour and linear for the rest.
            for (slot, path) in [base_color, normal, orm, height, emissive]
                .into_iter()
                .enumerate()
            {
                let Some(path) = path.as_mut() else {
                    continue;
                };
                let Some(summary) = written.get(path.as_str()) else {
                    continue;
                };
                match kept.entry((slot, summary.hash)) {
                    Entry::Vacant(entry) => {
                        entry.insert(path.clone());
                    }
                    Entry::Occupied(entry) => {
                        if entry.get() != path {
                            let duplicate = std::mem::replace(path, entry.get().clone());
                            dropped.insert(duplicate, summary.length);
                        }
                    }
                }
            }
        }
        for path in dropped.keys() {
            let target = self.root.join(path);
            match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(ContentError::Io {
                        path: target,
                        source,
                    });
                }
            }
        }
        Ok(dropped.values().sum())
    }

    /// The cache key of each copy of `group`: the graphs, the group's
    /// definitions, the copy's directory and encoding, and every setting that
    /// changes what a bake writes. The encoding is the one the copy asked
    /// for, before a raw namespace overrides it.
    fn material_keys(
        &self,
        graphs_text: &str,
        group: &MaterialLibrary,
        outputs: &[(&str, TextureEncoding)],
    ) -> Result<Vec<cache::Key>, ContentError> {
        let group_text = ron_pretty(group, "a cache key")?;
        Ok(outputs
            .iter()
            .map(|&(directory, encoding)| {
                cache::Key::of(
                    "materials",
                    &[
                        graphs_text.as_bytes(),
                        group_text.as_bytes(),
                        directory.as_bytes(),
                        format!("{:?}", self.resolution).as_bytes(),
                        format!("{:?}", self.supercompression).as_bytes(),
                        format!("{encoding:?}").as_bytes(),
                        format!("{:?}", self.raw_namespaces).as_bytes(),
                        &[u8::from(self.review_pngs)],
                    ],
                )
            })
            .collect())
    }

    /// The miss half of [`write_outputs`](Self::write_outputs): bake `group`
    /// once, raw, on `threads`, and encode each copy from the same maps under
    /// its own directory. A compressed copy, BC or ASTC, drops the height map, as an
    /// export asked for one directly would, and a group in a raw namespace is
    /// raw in every copy. Answers each copy's library, files and bake reports.
    #[expect(
        clippy::type_complexity,
        reason = "a private triple, named where it is taken apart"
    )]
    fn bake_group(
        &self,
        graphs: &MaterialGraphLibrary,
        group: &MaterialLibrary,
        outputs: &[(&str, TextureEncoding)],
        backend: Backend<'_>,
        threads: Option<NonZeroUsize>,
    ) -> Result<
        Vec<(
            MaterialLibrary,
            Vec<(String, Vec<u8>)>,
            Vec<(String, BakeReport)>,
        )>,
        ContentError,
    > {
        let raw_group = group
            .materials
            .keys()
            .next()
            .and_then(|key| key.split_once(':'))
            .is_some_and(|(namespace, _)| self.raw_namespaces.iter().any(|raw| raw == namespace));
        let first = outputs[0].0.trim_end_matches('/');
        let mut exported = export(&ExportRequest {
            graphs,
            definitions: group,
            directory: first,
            resolution: self.resolution,
            threads,
            backend,
            encoding: TextureEncoding::Raw,
        })?;
        let mut copies = Vec::with_capacity(outputs.len());
        for &(directory, encoding) in outputs {
            let encoding = if raw_group {
                TextureEncoding::Raw
            } else {
                encoding
            };
            let directory = directory.trim_end_matches('/');
            let compressed = !encoding.keeps_height();
            let mut files = Vec::new();
            let mut sets = Vec::new();
            for set in &mut exported.sets {
                let copy_directory = rebased(&set.directory, first, directory);
                let raw_directory = std::mem::replace(&mut set.directory, copy_directory);
                let height = if compressed {
                    set.maps.height.take()
                } else {
                    None
                };
                set.encoding = encoding;
                let set_files = set.files(self.supercompression);
                let pngs = if self.review_pngs {
                    maps(&set.maps)
                        .into_iter()
                        .map(|(name, map)| {
                            let path = format!("{}/{name}.png", set.directory);
                            png(map, set.maps.resolution)
                                .map(|data| (path.clone(), data))
                                .map_err(|message| ContentError::Png {
                                    path: self.root.join(&path),
                                    message,
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()
                } else {
                    Ok(Vec::new())
                };
                set.encoding = TextureEncoding::Raw;
                if height.is_some() {
                    set.maps.height = height;
                }
                set.directory = raw_directory;
                files.extend(set_files?);
                files.extend(pngs?);
                sets.push((set.key.clone(), set.report.clone()));
            }
            let mut library = exported.library.clone();
            for (key, definition) in &mut library.materials {
                let named_set = group
                    .materials
                    .get(key)
                    .and_then(|input| input.strands.as_ref())
                    .is_some_and(|strands| strands.baked_set.is_some());
                rebase_definition(definition, first, directory, compressed, named_set);
            }
            copies.push((library, files, sets));
        }
        Ok(copies)
    }

    /// Mesh `building` at every level of `ladder` and write it to `path`,
    /// relative to the root. Pass `&[]` for the building as authored alone.
    ///
    /// # Errors
    ///
    /// The first element that does not mesh, or a file that does not write.
    pub fn write_building(
        &self,
        path: &str,
        building: &Building,
        ladder: &[LodPolicy],
    ) -> Result<BuildingWritten, ContentError> {
        let mesher = ManifoldMesher::default();
        let key = self
            .cache
            .as_ref()
            .map(|_| {
                Ok::<_, ContentError>(cache::Key::of(
                    "building",
                    &[
                        ron_pretty(building.recipe(), "a cache key")?.as_bytes(),
                        ron_pretty(&ladder, "a cache key")?.as_bytes(),
                        format!("{mesher:?}").as_bytes(),
                        &[u8::from(self.cooked_buildings)],
                    ],
                ))
            })
            .transpose()?;
        let hit = key
            .as_ref()
            .zip(self.cache.as_ref())
            .and_then(|(key, cache)| cache.building(key));
        let (data, collision_bytes, triangles, elapsed, cached) =
            if let Some((data, collision_bytes, triangles)) = hit {
                (data, collision_bytes, triangles, Duration::ZERO, true)
            } else {
                let started = Instant::now();
                let baked = ashlar_manifold::bake(building, ladder, &mesher)?;
                let (data, collision_bytes, triangles) = self.serialise(baked)?;
                let elapsed = started.elapsed();
                if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                    cache.store_building(key, &data, &collision_bytes, &triangles)?;
                }
                (data, collision_bytes, triangles, elapsed, false)
            };
        self.write_building_files(path, &data, &collision_bytes)?;
        Ok(BuildingWritten {
            triangles,
            bytes: data.len(),
            elapsed,
            cached,
        })
    }

    /// [`write_building`](Self::write_building) for every `(path, building)`
    /// of `buildings`, up to [`jobs`](Self::jobs) at once,
    /// answered in the order given. A cook depends on nothing but its own
    /// recipe, so the files are the bytes a serial run writes.
    ///
    /// # Errors
    ///
    /// [`ContentError::Building`] for the first building in `buildings` that
    /// failed, naming its path. Once one fails, no further cook starts.
    pub fn write_buildings(
        &self,
        buildings: &[(String, Building)],
        ladder: &[LodPolicy],
    ) -> Result<Vec<(String, BuildingWritten)>, ContentError> {
        // A cook runs on one thread, so the budget caps how many run at once.
        let jobs = self
            .jobs
            .get()
            .min(self.threads.map_or(usize::MAX, NonZeroUsize::get));
        let written = self.in_parallel(jobs, buildings.len(), |index| {
            let (path, building) = &buildings[index];
            self.write_building(path, building, ladder)
                .map_err(|error| ContentError::Building {
                    path: path.clone(),
                    source: Box::new(error),
                })
        })?;
        Ok(buildings
            .iter()
            .map(|(path, _)| path.clone())
            .zip(written)
            .collect())
    }

    /// Cook every thing file of `files` and write it, up to [`jobs`](Self::jobs)
    /// at once, answered in the order given.
    ///
    /// Each file is a building of one part cooked over its own ladder, each
    /// level casting as its [`shadows`](ashlar::ThingFile::shadows) say, with
    /// its [`meta`](ashlar::ThingFile::meta) as the cooked file's
    /// [`thing`](ashlar::CookedBuilding::thing). A thing file is always
    /// cooked, whatever [`cooked_buildings`](Self::cooked_buildings) says:
    /// the metadata lives only in the cooked file. Many buildings name one
    /// shared file, so a path given twice is cooked and written once and both
    /// answers are the same. Cached by the recipe, the ladder, the shadows and
    /// the metadata.
    ///
    /// # Errors
    ///
    /// [`ContentError::Building`] naming the path of the first file that
    /// failed, or of a path given twice for two different things.
    pub fn write_things(&self, files: &[ThingFile]) -> Result<Vec<ThingWritten>, ContentError> {
        let mut first: BTreeMap<&str, usize> = BTreeMap::new();
        let mut distinct: Vec<usize> = Vec::new();
        for (index, file) in files.iter().enumerate() {
            if let Some(&at) = first.get(file.path.as_str()) {
                let earlier = &files[distinct[at]];
                if earlier.building != file.building
                    || earlier.ladder != file.ladder
                    || earlier.shadows != file.shadows
                    || earlier.meta != file.meta
                {
                    return Err(ContentError::Building {
                        path: file.path.clone(),
                        source: Box::new(ContentError::Binding(ValidationError {
                            path: format!("things[{index}]"),
                            reason: format!(
                                "two different things are written to {:?}; a shared file is one \
                                 thing",
                                file.path
                            ),
                        })),
                    });
                }
            } else {
                first.insert(&file.path, distinct.len());
                distinct.push(index);
            }
        }
        let jobs = self
            .jobs
            .get()
            .min(self.threads.map_or(usize::MAX, NonZeroUsize::get));
        let written = self.in_parallel(jobs, distinct.len(), |at| {
            let file = &files[distinct[at]];
            self.write_thing(file)
                .map_err(|error| ContentError::Building {
                    path: file.path.clone(),
                    source: Box::new(error),
                })
        })?;
        Ok(files
            .iter()
            .map(|file| written[first[file.path.as_str()]].clone())
            .collect())
    }

    /// Cook and write one thing file, or replay it from the cache.
    fn write_thing(&self, file: &ThingFile) -> Result<ThingWritten, ContentError> {
        let mesher = ManifoldMesher::default();
        let key = self
            .cache
            .as_ref()
            .map(|_| {
                let shadows: Vec<u8> = file.shadows.iter().map(|&s| u8::from(s)).collect();
                Ok::<_, ContentError>(cache::Key::of(
                    "thing",
                    &[
                        ron_pretty(file.building.recipe(), "a cache key")?.as_bytes(),
                        ron_pretty(&file.ladder, "a cache key")?.as_bytes(),
                        &shadows,
                        ron_pretty(&file.meta, "a cache key")?.as_bytes(),
                        format!("{mesher:?}").as_bytes(),
                    ],
                ))
            })
            .transpose()?;
        let hit = key
            .as_ref()
            .zip(self.cache.as_ref())
            .and_then(|(key, cache)| cache.building(key));
        let (data, collision_bytes, triangles, cached) =
            if let Some((data, collision_bytes, triangles)) = hit {
                (data, collision_bytes, triangles, true)
            } else {
                let mut baked = ashlar_manifold::bake(&file.building, &file.ladder, &mesher)?
                    .with_thing(file.meta.clone())
                    .with_level_shadows(file.shadows.clone())?;
                baked.cull_abutments();
                let data = baked.write_cooked(&mikktspace_tangents)?;
                let collision_bytes = CollisionFile::from_baked(&baked)?.write();
                let triangles = baked.triangles();
                if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                    cache.store_building(key, &data, &collision_bytes, &triangles)?;
                }
                (data, collision_bytes, triangles, false)
            };
        self.write_building_files(&file.path, &data, &collision_bytes)?;
        Ok(ThingWritten {
            path: file.path.clone(),
            triangles,
            bytes: data.len(),
            cached,
        })
    }

    /// Bake `building` over `ladder`, add `props` to every level at the prop
    /// level drawn where that level starts (see
    /// [`BakedBuilding::with_props`](ashlar::BakedBuilding::with_props)), and
    /// write it to `path` as [`write_building`](Self::write_building) does.
    ///
    /// This is the diorama's writer when it has levels: a scene of buildings
    /// and trees seen from far away draws far trees, where
    /// [`write_meshed_building`](Self::write_meshed_building) writes one level
    /// with every prop at the level its caller chose. Cached by the recipe,
    /// the ladder and each placed prop's own bytes, pose and scale.
    ///
    /// # Errors
    ///
    /// The first element that does not mesh, a prop that does not validate
    /// ([`ContentError::Binding`]), or a file that does not write.
    pub fn write_building_with_props(
        &self,
        path: &str,
        building: &Building,
        ladder: &[LodPolicy],
        props: &[(Prop, ashlar::Pose, f64)],
    ) -> Result<BuildingWritten, ContentError> {
        let mesher = ManifoldMesher::default();
        let key = self
            .cache
            .as_ref()
            .map(|_| {
                let mut placed = Vec::new();
                for (prop, pose, scale) in props {
                    let bytes = prop.write()?;
                    placed.extend((bytes.len() as u64).to_le_bytes());
                    placed.extend(bytes);
                    placed.extend(ron_pretty(pose, "a cache key")?.into_bytes());
                    placed.extend(scale.to_le_bytes());
                }
                Ok::<_, ContentError>(cache::Key::of(
                    "building-with-props",
                    &[
                        ron_pretty(building.recipe(), "a cache key")?.as_bytes(),
                        ron_pretty(&ladder, "a cache key")?.as_bytes(),
                        format!("{mesher:?}").as_bytes(),
                        &[u8::from(self.cooked_buildings)],
                        &placed,
                    ],
                ))
            })
            .transpose()?;
        let hit = key
            .as_ref()
            .zip(self.cache.as_ref())
            .and_then(|(key, cache)| cache.building(key));
        let (data, collision_bytes, triangles, elapsed, cached) =
            if let Some((data, collision_bytes, triangles)) = hit {
                (data, collision_bytes, triangles, Duration::ZERO, true)
            } else {
                let started = Instant::now();
                let baked = ashlar_manifold::bake(building, ladder, &mesher)?.with_props(props)?;
                let (data, collision_bytes, triangles) = self.serialise(baked)?;
                let elapsed = started.elapsed();
                if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                    cache.store_building(key, &data, &collision_bytes, &triangles)?;
                }
                (data, collision_bytes, triangles, elapsed, false)
            };
        self.write_building_files(path, &data, &collision_bytes)?;
        Ok(BuildingWritten {
            triangles,
            bytes: data.len(),
            elapsed,
            cached,
        })
    }

    /// A baked building's file, cooked or not as this step writes them, its
    /// collision file and its triangles per level.
    fn serialise(
        &self,
        mut baked: ashlar::BakedBuilding,
    ) -> Result<(Vec<u8>, Vec<u8>, Vec<usize>), ContentError> {
        ashlar::occlusion::limit_bake_threads(self.threads);
        let data = if self.cooked_buildings {
            baked.cull_abutments();
            baked.write_cooked(&mikktspace_tangents)?
        } else {
            baked.write()?
        };
        let collision_bytes = CollisionFile::from_baked(&baked)?.write();
        Ok((data, collision_bytes, baked.triangles()))
    }

    /// Write a building's file to `path` and, unless
    /// [`collision_files`](Self::collision_files) is off, its collision file
    /// beside it, so physics reads its proxies without parsing a render file.
    fn write_building_files(
        &self,
        path: &str,
        data: &[u8],
        collision: &[u8],
    ) -> Result<(), ContentError> {
        self.write_file(path, data)?;
        if self.collision_files {
            self.write_file(&collision_file::path_for(path), collision)?;
        }
        Ok(())
    }

    /// `work` for every index below `count`, on up to `workers` threads that
    /// each take the next index as they finish one, answered in index order.
    /// The first error by index wins, and no index starts once one has
    /// failed.
    fn in_parallel<T: Send>(
        &self,
        workers: usize,
        count: usize,
        work: impl Fn(usize) -> Result<T, ContentError> + Sync,
    ) -> Result<Vec<T>, ContentError> {
        let workers = workers.min(count);
        if workers <= 1 {
            return (0..count).map(work).collect();
        }
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        let slots: Vec<Mutex<Option<Result<T, ContentError>>>> =
            (0..count).map(|_| Mutex::new(None)).collect();
        std::thread::scope(|scope| {
            for worker in 0..workers {
                let run = || {
                    while !failed.load(Ordering::Relaxed) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count {
                            break;
                        }
                        let result = work(index);
                        if result.is_err() {
                            failed.store(true, Ordering::Relaxed);
                        }
                        *slots[index].lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
                    }
                };
                let spawned = std::thread::Builder::new()
                    .name(format!("ashlar-cook-{worker}"))
                    .stack_size(COOK_STACK_BYTES)
                    .spawn_scoped(scope, run);
                if let Err(source) = spawned {
                    // The workers already running stop after their current
                    // index instead of finishing work that is then dropped.
                    failed.store(true, Ordering::Relaxed);
                    return Err(ContentError::Io {
                        path: self.root.clone(),
                        source,
                    });
                }
            }
            Ok::<_, ContentError>(())
        })?;
        let mut answers = Vec::with_capacity(count);
        for slot in slots {
            match slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                Some(Ok(answer)) => answers.push(answer),
                Some(Err(error)) => return Err(error),
                // Not started because an earlier-started index failed; that
                // error is further on.
                None => {}
            }
        }
        Ok(answers)
    }

    /// Write an already-meshed [`ashlar::MeshedBuilding`] (such as a diorama
    /// combining solid CSG buildings with [`ashlar::MeshedBuilding::with_props`]
    /// terrain and botanical props) to `path`, relative to the root, along with
    /// its sibling `.collision` file.
    ///
    /// The file has one level, which draws at every distance, with each prop
    /// at whatever level the caller placed it. A scene meant to be seen from
    /// far away is written through
    /// [`write_building_with_props`](Self::write_building_with_props), which
    /// bakes a ladder and gives each level the props of its own distance.
    ///
    /// # Errors
    ///
    /// [`ContentError::Baked`] or [`ContentError::Collision`] if serialization
    /// fails, or [`ContentError::Io`] / [`ContentError::OutsideRoot`] if writing fails.
    pub fn write_meshed_building(
        &self,
        path: &str,
        meshed: &ashlar::MeshedBuilding,
    ) -> Result<BuildingWritten, ContentError> {
        let started = Instant::now();
        let baked = ashlar::BakedBuilding::from_meshed(meshed.clone());
        let (data, collision_bytes, triangles) = self.serialise(baked)?;
        let elapsed = started.elapsed();
        self.write_building_files(path, &data, &collision_bytes)?;
        Ok(BuildingWritten {
            triangles,
            bytes: data.len(),
            elapsed,
            cached: false,
        })
    }

    /// Cook `prop` and write it to `path`, relative to the root, as a cooked
    /// version 5 `.ashlar` file.
    ///
    /// # Errors
    ///
    /// [`ContentError::Baked`] for a prop that does not validate or cook, or a
    /// file that does not write.
    pub fn write_prop(&self, path: &str, prop: &Prop) -> Result<PropWritten, ContentError> {
        let data = prop.write_cooked(&mikktspace_tangents)?;
        self.write_file(path, &data)?;
        Ok(PropWritten {
            triangles: prop.triangles(),
            bytes: data.len(),
        })
    }

    /// Cook an entire stitched [`ashlar_world::GeneratedWorld`] under `directory`
    /// (relative to the asset root):
    /// - per-chunk terrain props to `<directory>/chunks/terrain_<cx>_<cz>.ashlar`;
    /// - deduplicated organic/geological props to `<directory>/props/<slug>.ashlar`,
    ///   the species of the world's strata among them;
    /// - for a world with strata, each chunk's points to
    ///   `<directory>/chunks/scatter_<cx>_<cz>.scatter`, Zstandard-compressed;
    /// - deduplicated architectural buildings in `structures` to `<directory>/structures/<slug>.ashlar`
    ///   (with sibling `.collision` proxies);
    /// - rewritten [`WORLD_FILE`] (`manifest.world.ron`) referencing those cooked paths.
    ///
    /// # Errors
    ///
    /// Propagates any missing structure error, meshing/cooking failure, or IO failure.
    pub fn write_world(
        &self,
        directory: &str,
        world: &ashlar_world::GeneratedWorld,
        structures: &std::collections::BTreeMap<String, Building>,
        ladder: &[LodPolicy],
    ) -> Result<WorldWritten, ContentError> {
        self.write_world_with_props(
            directory,
            world,
            structures,
            &std::collections::BTreeMap::new(),
            ladder,
        )
    }

    /// [`write_world`](Self::write_world), with props cooked into the
    /// structures that list them: a structure whose key `props` names, with at
    /// least one prop, is written through
    /// [`write_building_with_props`](Self::write_building_with_props), so its
    /// props are pieces of its own file at every level. Each prop is posed in
    /// the structure's frame. A key `props` names that the world never places
    /// is ignored.
    ///
    /// Ivy grown over a building is the case: it belongs to that building,
    /// streams with it, and should not be a placement of its own.
    ///
    /// # Errors
    ///
    /// As [`write_world`](Self::write_world), and a prop that does not
    /// validate.
    pub fn write_world_with_props(
        &self,
        directory: &str,
        world: &ashlar_world::GeneratedWorld,
        structures: &std::collections::BTreeMap<String, Building>,
        props: &std::collections::BTreeMap<String, Vec<(Prop, ashlar::Pose, f64)>>,
        ladder: &[LodPolicy],
    ) -> Result<WorldWritten, ContentError> {
        let dir = directory.trim_end_matches('/');
        if dir.is_empty() {
            return Err(ContentError::OutsideRoot(directory.to_owned()));
        }

        let slug = |raw: &str| -> String {
            raw.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        };

        let mut bytes = 0_usize;

        // 1. Cook deduplicated prop catalog once.
        let mut prop_paths = std::collections::BTreeMap::new();
        for (key, prop) in &world.prop_catalog {
            let rel_path = format!("{dir}/props/{}.ashlar", slug(key));
            let written = self.write_prop(&rel_path, prop)?;
            bytes += written.bytes;
            prop_paths.insert(key.clone(), rel_path);
        }

        // 2. Cook each referenced architectural structure once.
        let mut structure_keys = std::collections::BTreeSet::new();
        for chunk in &world.manifest.chunks {
            for s in &chunk.structures {
                structure_keys.insert(s.asset.clone());
            }
        }
        let mut structure_paths = std::collections::BTreeMap::new();
        for key in &structure_keys {
            let bldg = structures.get(key).ok_or_else(|| {
                ContentError::World(ashlar_world::WorldError::MissingStructureBuilding(
                    key.clone(),
                ))
            })?;
            let rel_path = format!("{dir}/structures/{}.ashlar", slug(key));
            let written = match props.get(key) {
                Some(placed) if !placed.is_empty() => {
                    self.write_building_with_props(&rel_path, bldg, ladder, placed)?
                }
                _ => self.write_building(&rel_path, bldg, ladder)?,
            };
            bytes += written.bytes;
            structure_paths.insert(key.clone(), rel_path);
        }

        // 3. Cook per-chunk terrain props and scatter files, and rewrite manifest asset paths.
        let mut manifest = world.manifest.clone();
        for chunk in &mut manifest.chunks {
            let terrain_prop = world.terrain_chunks.get(&chunk.coords).ok_or_else(|| {
                ContentError::Binding(ValidationError {
                    path: format!("world.chunks[{}, {}]", chunk.coords[0], chunk.coords[1]),
                    reason: "missing generated terrain chunk prop".into(),
                })
            })?;
            let terrain_rel = format!(
                "{dir}/chunks/terrain_{}_{}.ashlar",
                coord_tag(chunk.coords[0]),
                coord_tag(chunk.coords[1]),
            );
            let written = self.write_prop(&terrain_rel, terrain_prop)?;
            bytes += written.bytes;
            chunk.terrain_asset = terrain_rel;

            for s in &mut chunk.structures {
                if let Some(cooked_path) = structure_paths.get(&s.asset) {
                    s.asset.clone_from(cooked_path);
                }
            }
            for p in &mut chunk.props {
                let cooked_path = prop_paths.get(&p.asset).ok_or_else(|| {
                    ContentError::World(ashlar_world::WorldError::UnknownArchetype(p.asset.clone()))
                })?;
                p.asset.clone_from(cooked_path);
            }
        }
        let (scatter_written, scatter_bytes) =
            self.write_world_scatter(dir, world, &mut manifest, &prop_paths)?;
        bytes += scatter_bytes;
        let (water_written, water_bytes) = self.write_world_water(dir, world, &mut manifest)?;
        bytes += water_bytes;

        manifest.validate()?;
        let manifest_path = format!("{dir}/{WORLD_FILE}");
        let manifest_text = ron_pretty(&manifest, WORLD_FILE)?;
        bytes += manifest_text.len();
        self.write_file(&manifest_path, manifest_text.as_bytes())?;

        Ok(WorldWritten {
            manifest_path,
            chunks_written: manifest.chunks.len(),
            props_written: prop_paths.len(),
            structures_written: structure_paths.len(),
            scatter_written,
            scatter_bytes,
            water_written,
            water_bytes,
            manifest,
            bytes,
        })
    }

    /// Write the `.ashwater` file of every chunk of `manifest` that names one
    /// and point the chunk at it. Answers the number of files and their
    /// bytes, both zero for a world with no water.
    fn write_world_water(
        &self,
        dir: &str,
        world: &ashlar_world::GeneratedWorld,
        manifest: &mut ashlar::world::WorldManifest,
    ) -> Result<(usize, usize), ContentError> {
        let mut written = 0_usize;
        let mut bytes = 0_usize;
        for chunk in &mut manifest.chunks {
            if chunk.water_asset.is_none() {
                continue;
            }
            let Some(field) = world.water.get(&chunk.coords) else {
                return Err(ContentError::Binding(ValidationError {
                    path: format!("world.chunks[{}, {}]", chunk.coords[0], chunk.coords[1]),
                    reason: "missing generated water field".into(),
                }));
            };
            let path = format!(
                "{dir}/chunks/water_{}_{}.{}",
                coord_tag(chunk.coords[0]),
                coord_tag(chunk.coords[1]),
                ashlar::water::EXTENSION,
            );
            let data = field.encode_zstd(SCATTER_ZSTD_LEVEL)?;
            self.write_file(&path, &data)?;
            written += 1;
            bytes += data.len();
            chunk.water_asset = Some(path);
        }
        Ok((written, bytes))
    }

    /// Write the `.scatter` file of every chunk of `manifest` that names one, and
    /// point the chunk and each scattered species at what was cooked. Answers the
    /// number of files and their bytes, both zero for a world without strata.
    fn write_world_scatter(
        &self,
        dir: &str,
        world: &ashlar_world::GeneratedWorld,
        manifest: &mut ashlar::world::WorldManifest,
        prop_paths: &std::collections::BTreeMap<String, String>,
    ) -> Result<(usize, usize), ContentError> {
        let mut written = 0_usize;
        let mut bytes = 0_usize;
        for chunk in &mut manifest.chunks {
            if chunk.scatter_asset.is_none() {
                continue;
            }
            let Some(file) = world.scatter_file(chunk.coords)? else {
                return Err(ContentError::Binding(ValidationError {
                    path: format!("world.chunks[{}, {}]", chunk.coords[0], chunk.coords[1]),
                    reason: "missing generated scatter points".into(),
                }));
            };
            let path = format!(
                "{dir}/chunks/scatter_{}_{}.{}",
                coord_tag(chunk.coords[0]),
                coord_tag(chunk.coords[1]),
                ashlar::scatter::EXTENSION,
            );
            let data = file.encode_zstd(SCATTER_ZSTD_LEVEL)?;
            self.write_file(&path, &data)?;
            written += 1;
            bytes += data.len();
            chunk.scatter_asset = Some(path);
        }
        for (species, asset) in &mut manifest.scatter_species {
            let cooked_path = prop_paths.get(species).ok_or_else(|| {
                ContentError::World(ashlar_world::WorldError::UnknownArchetype(species.clone()))
            })?;
            asset.clone_from(cooked_path);
        }
        Ok((written, bytes))
    }

    /// Bake `prop`'s nearest level into an impostor atlas and write its two
    /// maps under `directory`, relative to the root.
    ///
    /// Each piece's material key is resolved in `definitions`, the library the
    /// prop is drawn with *before* [`write_materials`](Self::write_materials)
    /// rewrote it: a `Surface::Graph` is baked in memory, at
    /// [`resolution`](Self::resolution) or its own, and its level 0 is what
    /// the rasteriser samples; a `Surface::Plain` is its constant colour. The
    /// definition's colour, repeat, offset, cut-out and sides are the piece's,
    /// so the picture is of what the game draws. A back face of a two-sided
    /// piece is lit as Bevy lights the real one: turned round where the
    /// surface has a normal map, kept where it has none.
    ///
    /// What comes back names the files and carries the layout; the caller
    /// appends it as the prop's last level and writes the prop, which this
    /// leaves alone because the prop is the caller's:
    ///
    /// ```no_run
    /// # use ashlar::prop::{Prop, PropLevel};
    /// # use ashlar_content::{Content, ImpostorSettings};
    /// # fn oak() -> Prop { unimplemented!() }
    /// # let (graphs, definitions) = (ashlar_material::stdlib::graphs(), ashlar_material::stdlib::materials());
    /// let content = Content::new("assets");
    /// let mut prop = oak();
    /// let written = content.write_impostor(
    ///     "props/oak",
    ///     &prop,
    ///     &graphs,
    ///     &definitions,
    ///     ImpostorSettings::default(),
    /// )?;
    /// // The last real level now ends where the impostor starts.
    /// prop.levels.last_mut().expect("a level").until = Some(60.0);
    /// prop.levels.push(PropLevel {
    ///     cast_shadows: false,
    ///     impostor: Some(written.impostor),
    ///     ..PropLevel::default()
    /// });
    /// content.write_prop("props/oak.ashlar", &prop)?;
    /// # Ok::<(), ashlar_content::ContentError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ContentError::ImpostorSource`] for a nearest level that is an
    /// impostor, or a piece whose material the library does not hold, names
    /// files (whose bytes this step does not read back) or a live shader (which
    /// has no one picture to take); [`ContentError::Impostor`] for a grid the
    /// baker refuses; or a file that does not write.
    pub fn write_impostor(
        &self,
        directory: &str,
        prop: &Prop,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        settings: ImpostorSettings,
    ) -> Result<ImpostorWritten, ContentError> {
        let fail = |reason: String| ContentError::ImpostorSource {
            prop: prop.id.clone(),
            reason,
        };
        let nearest = prop
            .levels
            .first()
            .filter(|level| level.impostor.is_none() && !level.pieces.is_empty())
            .ok_or_else(|| fail("its nearest level has no pieces to picture".to_owned()))?;
        // Only what the level wears, so a change to another material does not
        // invalidate this atlas.
        let worn: MaterialLibrary = MaterialLibrary {
            materials: nearest
                .pieces
                .iter()
                .map(|piece| {
                    definitions
                        .materials
                        .get(&piece.material)
                        .map(|definition| (piece.material.clone(), definition.clone()))
                        .ok_or_else(|| {
                            fail(format!(
                                "a piece wears {}, which the material library does not hold",
                                piece.material
                            ))
                        })
                })
                .collect::<Result<_, _>>()?,
        };
        let directory = directory.trim_end_matches('/');
        let albedo_path = format!("{directory}/albedo.ktx2");
        let normal_path = format!("{directory}/normal-depth.ktx2");
        let key = self
            .cache
            .as_ref()
            .map(|_| {
                // The level's own bytes: the file format a prop is written in,
                // with nothing but these pieces in it.
                let level = Prop::new(
                    "cache:nearest",
                    vec![PropLevel {
                        pieces: nearest.pieces.clone(),
                        ..PropLevel::default()
                    }],
                    Vec::new(),
                )
                .write()?;
                Ok::<_, ContentError>(cache::Key::of(
                    "impostor",
                    &[
                        &level,
                        ron_pretty(&worn, "a cache key")?.as_bytes(),
                        ron_pretty(graphs, "a cache key")?.as_bytes(),
                        directory.as_bytes(),
                        format!("{settings:?}").as_bytes(),
                        &IMPOSTOR_RASTER_REVISION.to_le_bytes(),
                        format!("{:?}", self.resolution).as_bytes(),
                        format!("{:?}", self.supercompression).as_bytes(),
                        format!("{:?}", self.encoding).as_bytes(),
                    ],
                ))
            })
            .transpose()?;
        let hit = key
            .as_ref()
            .zip(self.cache.as_ref())
            .and_then(|(key, cache)| cache.impostor(key));
        let (impostor, files, elapsed, cached) = if let Some((entry, data)) = hit {
            let files: Vec<(String, Vec<u8>)> = entry.files.into_iter().zip(data).collect();
            (entry.impostor, files, Duration::ZERO, true)
        } else {
            let started = Instant::now();
            let (impostor, files) = self
                .bake_impostor(nearest, &worn, graphs, settings, [albedo_path, normal_path])
                .map_err(|error| match error {
                    Picture::Material(reason) => fail(reason),
                    Picture::Content(error) => error,
                })?;
            if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                cache.store_impostor(key, &impostor, &files)?;
            }
            (impostor, files, started.elapsed(), false)
        };
        let mut bytes = 0;
        for (path, data) in &files {
            bytes += data.len();
            self.write_file(path, data)?;
        }
        Ok(ImpostorWritten {
            impostor,
            bytes,
            elapsed,
            cached,
        })
    }

    /// The miss half of [`write_impostor`](Self::write_impostor): every
    /// material the level wears made samplable, the atlas baked, and both maps
    /// encoded under `paths`.
    fn bake_impostor(
        &self,
        nearest: &PropLevel,
        worn: &MaterialLibrary,
        graphs: &MaterialGraphLibrary,
        settings: ImpostorSettings,
        paths: [String; 2],
    ) -> Result<(ImpostorRef, Vec<(String, Vec<u8>)>), Picture> {
        let [albedo_path, normal_path] = paths;
        let mut materials = std::collections::BTreeMap::new();
        for (key, definition) in &worn.materials {
            let material = self
                .piece_material(key, definition, graphs)
                .map_err(Picture::Material)?;
            materials.insert(key.clone(), material);
        }
        let pieces: Vec<ImpostorPiece<'_>> = nearest
            .pieces
            .iter()
            .map(|piece| ImpostorPiece {
                mesh: &piece.mesh,
                material: &materials[&piece.material],
            })
            .collect();
        let atlas = ashlar_impostor::bake(&ImpostorRequest {
            pieces: &pieces,
            frames: settings.frames,
            frame_px: settings.frame_px,
            hemispherical: settings.hemispherical,
            threads: self.threads,
            grade: settings.grade,
        })?;
        let maps = atlas.ktx2_encoded(self.supercompression, self.encoding)?;
        let impostor = ImpostorRef {
            albedo: albedo_path,
            normal_depth: normal_path,
            layout: atlas.layout,
        };
        let files = vec![
            (impostor.albedo.clone(), maps.albedo),
            (impostor.normal_depth.clone(), maps.normal_depth),
        ];
        Ok((impostor, files))
    }

    /// What the impostor rasteriser samples for one definition, or why it
    /// cannot.
    fn piece_material(
        &self,
        key: &str,
        definition: &MaterialDefinition,
        graphs: &MaterialGraphLibrary,
    ) -> Result<PieceMaterial, String> {
        let [r, g, b] = definition.base_color.map(srgb_to_linear);
        let mut material = match &definition.surface {
            Surface::Plain => PieceMaterial {
                // `ashlar_bevy::mesh` gives every mesh tangents, and Bevy lights
                // the back of a double-sided mesh with tangents and no normal
                // map by its normal as it is.
                back_normal: BackNormal::Keep,
                ..PieceMaterial::solid([1.0; 4])
            },
            Surface::Graph(bake) => {
                let graph = graphs.get(&bake.graph).ok_or_else(|| {
                    format!(
                        "{key} names graph {}, which the graph library does not hold",
                        bake.graph
                    )
                })?;
                let set = ashlar_material::bake::bake(&BakeRequest {
                    graph,
                    library: graphs,
                    params: &bake.params,
                    resolution: self.resolution.unwrap_or(bake.resolution),
                    mips: false,
                    threads: self.threads,
                })
                .map_err(|error| format!("baking {key}: {error}"))?;
                // A baked set always has a normal map, and Bevy turns a
                // back face's mapped normal round.
                PieceMaterial::from_texture_set(&set, [0.0; 2])
            }
            Surface::Files { .. } => {
                return Err(format!(
                    "{key} names texture files, which the content step writes and does not read                      back; picture the prop with the library as authored, where {key} is still                      the graph those files were baked from"
                ));
            }
            Surface::Shader { .. } => {
                return Err(format!(
                    "{key} is a live shader, which has no one picture to take; give the impostor                      a graph or plain definition of it"
                ));
            }
        };
        material.color = [r, g, b, 1.0];
        material.tile_metres = definition.tile_metres.map(f64::from);
        material.uv_offset = definition.uv_offset.map(f64::from);
        material.alpha_cutoff = definition.alpha.cutoff();
        material.double_sided = definition.double_sided;
        Ok(material)
    }

    /// The whole content step for a set of buildings: resolve their
    /// per-instance overrides ([`flatten_overrides`]), bake and write the
    /// materials under `directory`, and bake and write each building to its
    /// path, [`jobs`](Self::jobs) at a time.
    ///
    /// # Errors
    ///
    /// The first binding, material or building that fails, by name.
    pub fn ship(
        &self,
        graphs: &MaterialGraphLibrary,
        definitions: &MaterialLibrary,
        directory: &str,
        buildings: &[(String, Building)],
        ladder: &[LodPolicy],
    ) -> Result<Shipped, ContentError> {
        let in_building = |path: &str, source: ContentError| ContentError::Building {
            path: path.to_owned(),
            source: Box::new(source),
        };
        // One building at a time, so a binding that fails is named by the
        // building's path as well as by its own; the library accumulates, so
        // an override two buildings share is still one definition.
        let mut library = definitions.clone();
        let mut flattened = Vec::with_capacity(buildings.len());
        for (path, building) in buildings {
            let (mut one, grown) = flatten_overrides(std::slice::from_ref(building), &library)
                .map_err(|error| in_building(path, error.into()))?;
            library = grown;
            flattened.append(&mut one);
        }
        let materials = self.write_materials(graphs, &library, directory)?;
        let flattened: Vec<(String, Building)> = buildings
            .iter()
            .map(|(path, _)| path.clone())
            .zip(flattened)
            .collect();
        let written = self.write_buildings(&flattened, ladder)?;
        Ok(Shipped {
            materials,
            buildings: written,
        })
    }

    /// Write one file under the root, through a temporary file and a rename.
    ///
    /// # Errors
    ///
    /// [`ContentError::Io`] naming the file.
    /// A path that is absolute or has a `..` in it is refused rather than
    /// written somewhere the root does not hold.
    pub fn write_file(&self, path: &str, data: &[u8]) -> Result<(), ContentError> {
        let relative = Path::new(path);
        if relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return Err(ContentError::OutsideRoot(path.to_owned()));
        }
        let target = self.root.join(relative);
        // The same bytes already there are left alone, so a warm run rewrites
        // nothing and a watching game reloads nothing.
        if std::fs::read(&target).is_ok_and(|existing| existing == data) {
            return Ok(());
        }
        let io = |source| ContentError::Io {
            path: target.clone(),
            source,
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        // Create beside the target so persist is a rename on the same
        // filesystem. Each writer owns its temporary file, including cleanup
        // on failure; concurrent writers never truncate one another's data.
        let parent = target.parent().unwrap_or(&self.root);
        let mut partial = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
        partial.write_all(data).map_err(io)?;
        partial.persist(&target).map_err(|error| io(error.error))?;
        Ok(())
    }
}

/// What [`Content::write_outputs`] keeps of a file it wrote: its length and a
/// hash of its bytes, which is what finding two identical maps takes.
#[derive(Clone, Copy)]
struct FileSummary {
    length: usize,
    hash: blake3::Hash,
}

impl FileSummary {
    fn of(data: &[u8]) -> Self {
        Self {
            length: data.len(),
            hash: blake3::hash(data),
        }
    }
}

/// Why [`Content::bake_impostor`] stopped: a material it cannot sample, which
/// the caller names the prop in, or anything else the step can fail with.
enum Picture {
    Material(String),
    Content(ContentError),
}

impl From<ImpostorError> for Picture {
    fn from(error: ImpostorError) -> Self {
        Self::Content(error.into())
    }
}

impl From<Ktx2Error> for Picture {
    fn from(error: Ktx2Error) -> Self {
        Self::Content(error.into())
    }
}

/// The sRGB transfer function's inverse: a definition's colour multiplier is
/// sRGB, as Bevy reads it, and the rasteriser multiplies in linear light.
fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// `path` under `to` where it was under `from`; a path not under `from` is
/// left as it is.
fn rebased(path: &str, from: &str, to: &str) -> String {
    if from == to {
        return path.to_owned();
    }
    path.strip_prefix(from)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .map_or_else(|| path.to_owned(), |rest| format!("{to}{rest}"))
}

/// A definition [`export`] wrote under `from`, naming its files under `to`
/// instead, and naming no height map when the copy is compressed. A
/// strand set the input already named (`named_set`) is the caller's file,
/// which no copy writes, so its path stays as it was.
fn rebase_definition(
    definition: &mut MaterialDefinition,
    from: &str,
    to: &str,
    compressed: bool,
    named_set: bool,
) {
    if let Surface::Files {
        base_color,
        normal,
        orm,
        height,
        emissive,
        ..
    } = &mut definition.surface
    {
        if compressed {
            *height = None;
        }
        for path in [base_color, normal, orm, height, emissive]
            .into_iter()
            .flatten()
        {
            *path = rebased(path, from, to);
        }
    }
    if named_set {
        return;
    }
    if let Some(set) = definition
        .strands
        .as_mut()
        .and_then(|settings| settings.baked_set.as_mut())
    {
        *set = rebased(set, from, to);
    }
}

/// Split a library the way [`export`] groups it: the definitions it passes
/// through, and one library per set, where a set is every definition that
/// bakes the same graph at the same parameters and resolution and grows the
/// same strand layers. Keys stay in order, so each set's first key, which
/// names its directory, is the one a single export would have used.
fn groups(
    definitions: &MaterialLibrary,
    resolution: Option<u32>,
) -> (MaterialLibrary, Vec<MaterialLibrary>) {
    let mut passed = MaterialLibrary::default();
    let mut groups: Vec<(Bake, Option<Vec<String>>, MaterialLibrary)> = Vec::new();
    for (key, definition) in &definitions.materials {
        let Surface::Graph(bake) = &definition.surface else {
            passed.materials.insert(key.clone(), definition.clone());
            continue;
        };
        let bake = Bake {
            resolution: resolution.unwrap_or(bake.resolution),
            ..bake.clone()
        };
        let layers = definition
            .strands
            .as_ref()
            .filter(|settings| settings.baked_set.is_none())
            .map(|settings| settings.layers.clone());
        let group = if let Some(index) = groups
            .iter()
            .position(|(other, other_layers, _)| *other == bake && *other_layers == layers)
        {
            &mut groups[index].2
        } else {
            groups.push((bake, layers, MaterialLibrary::default()));
            &mut groups.last_mut().expect("just pushed").2
        };
        group.materials.insert(key.clone(), definition.clone());
    }
    (
        passed,
        groups.into_iter().map(|(_, _, group)| group).collect(),
    )
}

/// Level 0 of one map as PNG bytes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a clamped, normalised display channel"
)]
fn png(map: &Encoded, resolution: u32) -> Result<Vec<u8>, String> {
    use image::{ColorType, ImageEncoder, codecs::png::PngEncoder};
    let level = map.mips.first().ok_or("a bake writes level 0")?;
    let (bytes, colour) = match map.format {
        // The encoder takes native-endian samples and the map is little-endian.
        PlaneFormat::R16Unorm => (
            level
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|sample| u16::from_le_bytes(*sample).to_ne_bytes())
                .collect(),
            ColorType::L16,
        ),
        PlaneFormat::Rgba16Float => (
            level
                .as_chunks::<8>()
                .0
                .iter()
                .flat_map(|texel| {
                    let mut rgba = [255_u8; 4];
                    for (channel, out) in rgba.iter_mut().take(3).enumerate() {
                        let linear =
                            half::f16::from_le_bytes([texel[channel * 2], texel[channel * 2 + 1]])
                                .to_f32();
                        *out = (linear_to_srgb(linear.clamp(0.0, 1.0)) * 255.0).round() as u8;
                    }
                    rgba
                })
                .collect(),
            ColorType::Rgba8,
        ),
        PlaneFormat::Rgba8Srgb | PlaneFormat::Rgba8Unorm => (level.clone(), ColorType::Rgba8),
    };
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&bytes, resolution, resolution, colour.into())
        .map_err(|error| error.to_string())?;
    Ok(out)
}

fn ron_pretty(value: &impl serde::Serialize, what: &str) -> Result<String, ContentError> {
    ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default()).map_err(|error| {
        ContentError::Serialize {
            what: what.to_owned(),
            message: error.to_string(),
        }
    })
}

/// Resolve every per-instance graph override into a definition of its own.
///
/// Answers the buildings rewritten to bind those definitions by key alone, and
/// the library with one definition added per distinct overriding binding. An
/// override's definition is its base's with the parameters written in, keyed
/// `<namespace>:<name>--<hash>` where the hash is of the parameters, so the same
/// override from any number of buildings is one definition and one bake.
/// Bindings without parameters are left as they are, and so is one the
/// library cannot dress, such as a palette entry no element uses; a binding
/// that is used is checked before anything is rewritten.
///
/// # Errors
///
/// A binding naming a material the library does not hold, or overriding
/// parameters of a surface that has none, by the building's own path; and an
/// override whose key the library already holds as a definition of its own.
pub fn flatten_overrides(
    buildings: &[Building],
    definitions: &MaterialLibrary,
) -> Result<(Vec<Building>, MaterialLibrary), ValidationError> {
    let mut library = definitions.clone();
    let mut flattened = Vec::with_capacity(buildings.len());
    for building in buildings {
        definitions.check_for(building)?;
        let mut recipe = building.recipe().clone();
        let mut plain = |binding: &mut Binding, path: String| {
            if binding.params.is_empty() {
                return Ok(());
            }
            let key = override_key(binding);
            let Some(dressed) = definitions
                .materials
                .get(&binding.material)
                .and_then(|base| base.overridden(binding))
            else {
                return Ok(());
            };
            match library.materials.get(&key) {
                Some(existing) if *existing != *dressed => {
                    return Err(ValidationError {
                        path,
                        reason: format!(
                            "the override's key {key:?} is already a different definition"
                        ),
                    });
                }
                Some(_) => {}
                None => {
                    library.materials.insert(key.clone(), dressed.into_owned());
                }
            }
            *binding = Binding::new(key);
            Ok(())
        };
        for (slot, binding) in &mut recipe.materials {
            plain(binding, format!("materials[{slot}]"))?;
        }
        for instance in &mut recipe.instances {
            for (slot, binding) in &mut instance.materials {
                plain(
                    binding,
                    format!("instances[{}].materials[{slot}]", instance.id),
                )?;
            }
        }
        flattened.push(recipe.build()?);
    }
    Ok((flattened, library))
}

/// `<material>--<16 hex digits of an FNV-1a hash of the parameters' RON>`.
fn override_key(binding: &Binding) -> String {
    let text = ron::to_string(&binding.params).unwrap_or_default();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{}--{hash:016x}", binding.material)
}

/// The tangents Bevy's `Mesh::generate_tangents` makes, which is what a
/// renderer computed for every building mesh at spawn before the cooked file:
/// mikktspace over the indexed mesh, a tangent written per corner so the last
/// corner of a vertex wins, and the handedness flipped because mikktspace
/// assumes a left-handed frame. Pass it to
/// [`BakedBuilding::write_cooked`](ashlar::BakedBuilding::write_cooked).
///
/// # Errors
///
/// The text of mikktspace's refusal, for a mesh it cannot make tangents for.
pub fn mikktspace_tangents(input: &ashlar::TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    struct Geometry<'a> {
        input: &'a ashlar::TangentInput<'a>,
        out: Vec<[f32; 4]>,
    }

    impl Geometry<'_> {
        fn index(&self, face: usize, vert: usize) -> usize {
            self.input.indices[face * 3 + vert] as usize
        }
    }

    impl bevy_mikktspace::Geometry for Geometry<'_> {
        fn num_faces(&self) -> usize {
            self.input.indices.len() / 3
        }

        fn num_vertices_of_face(&self, _: usize) -> usize {
            3
        }

        fn position(&self, face: usize, vert: usize) -> [f32; 3] {
            self.input.positions[self.index(face, vert)]
        }

        fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
            self.input.normals[self.index(face, vert)]
        }

        fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
            self.input.uvs[self.index(face, vert)]
        }

        fn set_tangent(
            &mut self,
            tangent_space: Option<bevy_mikktspace::TangentSpace>,
            face: usize,
            vert: usize,
        ) {
            let at = self.index(face, vert);
            self.out[at] = tangent_space.unwrap_or_default().tangent_encoded();
        }
    }

    let mut geometry = Geometry {
        input,
        out: vec![[0.0; 4]; input.positions.len()],
    };
    bevy_mikktspace::generate_tangents(&mut geometry).map_err(|error| format!("{error:?}"))?;
    Ok(geometry
        .out
        .into_iter()
        .map(|t| [t[0], t[1], t[2], -t[3]])
        .collect())
}

#[cfg(test)]
mod meshed_cook_tests {
    use super::*;
    use ashlar::glam::DVec3;
    use ashlar::prop::{Prop, PropLevel, PropPiece};
    use ashlar::{
        Building, Collision, CookedBuilding, Element, FaceSource, Geometry, Instance, Part, Pose,
        TriangleMesh,
    };

    #[test]
    fn write_meshed_building_cooks_composed_building_and_props_to_v2_and_collision() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = Part::builder("test:shrine")
            .element(
                Element::new("body", Geometry::cuboid([2.0, 2.5, 2.0]), "stone")
                    .collision(Collision::Bounds),
            )
            .build()
            .expect("part");
        let building = Building::builder("test:composed-shrine")
            .part(part)
            .material("stone", "library:ashlar-blocks")
            .instance(Instance::new("shrine", "test:shrine"))
            .build()
            .expect("building");

        let meshed =
            ashlar_manifold::mesh_building(&building, &ManifoldMesher::default()).expect("meshed");

        let prop_mesh = TriangleMesh {
            positions: vec![
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(0.0, 0.0, 1.0),
                DVec3::new(1.0, 0.0, 0.0),
            ],
            normals: vec![DVec3::Y; 3],
            uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
            indices: vec![0, 1, 2],
            sources: vec![FaceSource::BODY],
            ..TriangleMesh::default()
        };
        let prop = Prop {
            id: "test:flagstone".into(),
            levels: vec![PropLevel {
                until: None,
                cast_shadows: true,
                pieces: vec![PropPiece {
                    material: "library:soi-cobblestone".into(),
                    mesh: prop_mesh,
                }],
                impostor: None,
            }],
            colliders: Vec::new(),
            bounds: [DVec3::ZERO, DVec3::new(1.0, 0.1, 1.0)],
            tables: std::collections::BTreeMap::new(),
            mounts: Vec::new(),
        };
        let composed = meshed
            .with_props(&[(prop, Pose::at([4.0, 0.0, 0.0]), 1.0)])
            .expect("composed");

        let content = Content::new(dir.path());
        let written = content
            .write_meshed_building("scenes/shrine.ashlar", &composed)
            .expect("write_meshed_building");
        assert!(written.bytes > 0);
        assert_eq!(written.triangles.len(), 1);
        assert!(written.triangles[0] >= 13);

        let cooked_bytes =
            std::fs::read(dir.path().join("scenes/shrine.ashlar")).expect("read cooked");
        let cooked = CookedBuilding::read(&cooked_bytes).expect("parse cooked v2");
        assert_eq!(cooked.levels.len(), 1);

        let coll_bytes =
            std::fs::read(dir.path().join("scenes/shrine.collision")).expect("read collision");
        let coll = CollisionFile::read(&coll_bytes).expect("parse collision");
        assert_eq!(coll.colliders.len(), 1);
    }
}
