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
//!   parse a render file;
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
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ashlar::{
    Bake, BakedError, Binding, Building, LodPolicy, MaterialDefinition, MaterialLibrary, MeshError,
    Surface, ValidationError,
    collision_file::{self, CollisionFile, CollisionFileError},
    prop::{ImpostorRef, Prop, PropError, PropLevel},
};
pub use ashlar_impostor::VertexGrade;
use ashlar_impostor::{BackNormal, ImpostorError, ImpostorPiece, ImpostorRequest, PieceMaterial};
use ashlar_manifold::ManifoldMesher;
use ashlar_material::{
    MaterialGraphLibrary,
    bake::{
        Backend, BakeReport, BakeRequest, Encoded, PlaneFormat, bake_with_report, linear_to_srgb,
    },
    export::{ExportError, ExportRequest, TextureEncoding, export, maps},
    ktx2::{Ktx2Error, Supercompression},
};

mod cache;

/// Bumped when the impostor rasteriser changes what it writes for the same
/// inputs (the grade skipping opaque pieces was revision 2), because the
/// impostor cache key hashes inputs and not code.
const IMPOSTOR_RASTER_REVISION: u32 = 2;

/// The file name of the exported material library, inside the materials
/// directory. The two-part extension is what `ashlar-bevy`'s loader matches.
pub const LIBRARY_FILE: &str = "library.materials.ron";

/// The file name of the graph library the maps were baked from, inside the
/// materials directory: what a tool re-bakes from, and what a reviewer reads.
pub const GRAPHS_FILE: &str = "graphs.ron";

/// The file name of the exported multi-chunk world manifest inside a world
/// directory; its `.world.ron` two-part extension matches `ashlar-bevy`'s loader.
pub const WORLD_FILE: &str = "manifest.world.ron";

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
    cache: Option<cache::Cache>,
}

/// What [`Content::write_materials`] wrote.
#[derive(Debug)]
pub struct MaterialsWritten {
    /// The library it wrote, naming the files; every `Surface::Graph` of the
    /// input is a `Surface::Files` here, recording what it was baked from.
    pub library: MaterialLibrary,
    /// One report per distinct bake this call ran: the first definition that
    /// asked for it, and the bake's own report.
    pub sets: Vec<(String, BakeReport)>,
    /// The first definition of each set that came from the cache instead.
    pub cached: Vec<String>,
    /// Bytes written, maps and strand sets and both libraries.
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
    /// Total cooked + manifest bytes written across the world directory.
    pub bytes: usize,
}

impl Content {
    /// The content step writing under `root`, the directory a game's asset
    /// server reads. Eight bake threads, each definition's own resolution, and
    /// zstd-supercompressed maps.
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
            cache: None,
        }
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

    /// Whether to write each building as the cooked version 2 file a game
    /// draws (`true`, the default) or the full version 1 intermediate file
    /// (`false`). The cache keeps the full file either way, so cooking again
    /// costs the cook and not a meshing.
    #[must_use]
    pub fn cooked_buildings(mut self, cooked: bool) -> Self {
        self.cooked_buildings = cooked;
        self
    }

    /// Bake with this many threads; `None` is one per core.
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
    /// they are.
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
        self.write_materials_on(graphs, definitions, directory, &bake_with_report)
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
        let graphs_text = ron_pretty(graphs, GRAPHS_FILE)?;
        let (mut library, groups) = groups(definitions, self.resolution);
        let mut bytes = 0;
        let mut sets = Vec::new();
        let mut cached = Vec::new();
        // One export per set, which is what one export of the whole library
        // does inside: a set is named by its first definition and baked once,
        // so the files are the same bytes either way.
        for group in groups {
            let key = self
                .cache
                .as_ref()
                .map(|_| {
                    let group_text = ron_pretty(&group, "a cache key")?;
                    Ok::<_, ContentError>(cache::Key::of(
                        "materials",
                        &[
                            graphs_text.as_bytes(),
                            group_text.as_bytes(),
                            directory.as_bytes(),
                            format!("{:?}", self.resolution).as_bytes(),
                            format!("{:?}", self.supercompression).as_bytes(),
                            format!("{:?}", self.encoding).as_bytes(),
                            format!("{:?}", self.raw_namespaces).as_bytes(),
                            &[u8::from(self.review_pngs)],
                        ],
                    ))
                })
                .transpose()?;
            let hit = key
                .as_ref()
                .zip(self.cache.as_ref())
                .and_then(|(key, cache)| cache.materials(key));
            let encoding = group
                .materials
                .keys()
                .next()
                .and_then(|key| key.split_once(':'))
                .filter(|(namespace, _)| self.raw_namespaces.iter().any(|raw| raw == namespace))
                .map_or(self.encoding, |_| TextureEncoding::Raw);
            let (exported, files) = if let Some((entry, data)) = hit {
                cached.extend(group.materials.keys().next().cloned());
                (entry.library, entry.files.into_iter().zip(data).collect())
            } else {
                let exported = export(&ExportRequest {
                    graphs,
                    definitions: &group,
                    directory,
                    resolution: self.resolution,
                    threads: self.threads,
                    backend,
                    encoding,
                })?;
                let mut files = Vec::new();
                for set in &exported.sets {
                    files.extend(set.files(self.supercompression)?);
                    if self.review_pngs {
                        for (name, map) in maps(&set.maps) {
                            let path = format!("{}/{name}.png", set.directory);
                            let data = png(map, set.maps.resolution).map_err(|message| {
                                ContentError::Png {
                                    path: self.root.join(&path),
                                    message,
                                }
                            })?;
                            files.push((path, data));
                        }
                    }
                    sets.push((set.key.clone(), set.report.clone()));
                }
                if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                    cache.store_materials(key, &exported.library, &files)?;
                }
                (exported.library, files)
            };
            for (path, data) in &files {
                bytes += data.len();
                self.write_file(path, data)?;
            }
            library.materials.extend(exported.materials);
        }
        let directory = directory.trim_end_matches('/');
        let library_text = ron_pretty(&library, LIBRARY_FILE)?;
        bytes += library_text.len() + graphs_text.len();
        self.write_file(
            &format!("{directory}/{LIBRARY_FILE}"),
            library_text.as_bytes(),
        )?;
        self.write_file(
            &format!("{directory}/{GRAPHS_FILE}"),
            graphs_text.as_bytes(),
        )?;
        Ok(MaterialsWritten {
            library,
            sets,
            cached,
            bytes,
        })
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
                let mut baked = ashlar_manifold::bake(building, ladder, &mesher)?;
                let data = if self.cooked_buildings {
                    baked.cull_abutments();
                    baked.write_cooked(&mikktspace_tangents)?
                } else {
                    baked.write()?
                };
                let collision_bytes = CollisionFile::from_baked(&baked)?.write();
                let triangles = baked.triangles();
                let elapsed = started.elapsed();
                if let Some((key, cache)) = key.as_ref().zip(self.cache.as_ref()) {
                    cache.store_building(key, &data, &collision_bytes, &triangles)?;
                }
                (data, collision_bytes, triangles, elapsed, false)
            };
        self.write_file(path, &data)?;
        // Beside the building, so physics reads its proxies without parsing a
        // render file.
        self.write_file(&collision_file::path_for(path), &collision_bytes)?;
        Ok(BuildingWritten {
            triangles,
            bytes: data.len(),
            elapsed,
            cached,
        })
    }

    /// Write an already-meshed [`ashlar::MeshedBuilding`] (such as a diorama
    /// combining solid CSG buildings with [`ashlar::MeshedBuilding::with_props`]
    /// terrain and botanical props) to `path`, relative to the root, along with
    /// its sibling `.collision` file.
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
        let mut baked = ashlar::BakedBuilding::from_meshed(meshed.clone());
        let data = if self.cooked_buildings {
            baked.cull_abutments();
            baked.write_cooked(&mikktspace_tangents)?
        } else {
            baked.write()?
        };
        let collision_bytes = CollisionFile::from_baked(&baked)?.write();
        let triangles = baked.triangles();
        let elapsed = started.elapsed();
        self.write_file(path, &data)?;
        self.write_file(&collision_file::path_for(path), &collision_bytes)?;
        Ok(BuildingWritten {
            triangles,
            bytes: data.len(),
            elapsed,
            cached: false,
        })
    }

    /// Cook `prop` and write it to `path`, relative to the root, as a cooked
    /// version 2 `.ashlar` file.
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
    /// - deduplicated organic/geological props to `<directory>/props/<slug>.ashlar`;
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
        let coord_tag = |v: i32| -> String {
            if v < 0 {
                format!("m{}", i64::from(v).abs())
            } else {
                v.to_string()
            }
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
            let written = self.write_building(&rel_path, bldg, ladder)?;
            bytes += written.bytes;
            structure_paths.insert(key.clone(), rel_path);
        }

        // 3. Cook per-chunk terrain props and rewrite manifest asset paths.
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
            manifest,
            bytes,
        })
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
    /// path.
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
        let mut written = Vec::with_capacity(buildings.len());
        for ((path, _), building) in buildings.iter().zip(&flattened) {
            let building = self
                .write_building(path, building, ladder)
                .map_err(|error| in_building(path, error))?;
            written.push((path.clone(), building));
        }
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
