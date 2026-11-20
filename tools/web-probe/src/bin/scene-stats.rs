//! What a scene asks the renderer to draw, per level of detail, from its cooked
//! file: pieces, distinct meshes, triangles, materials and the shader features
//! those materials switch on, with the time and bytes the cook took.
//!
//! `scene-stats <out-dir> [scene...]`
//!
//! Each scene is cooked the way its content step cooks it: a showcase building
//! through `Content::write_building` with the standard level ladder after its
//! overrides are flattened, and a meshed world scene (terrain and props, which
//! the preview meshes live) through `Content::write_meshed_building`, which has
//! one level. The cooked files go to `<out-dir>/buildings/`; the tables are
//! printed as tab-separated lines and written to `<out-dir>/scene-stats.tsv`
//! and `<out-dir>/scene-materials.tsv`.
//!
//! Texture bytes are read from KTX2 headers where the web content step wrote
//! the material (`target/web-probe/assets/materials`), and estimated from the
//! bake resolution otherwise, as four bytes a texel per map plus a third for
//! the mip chain; the column says which.
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context, Result};
use ashlar::{Building, LodPolicy, MaterialLibrary, MeshedBuilding, Side, Surface};
use ashlar_content::{Content, flatten_overrides};
use ashlar_showcase::{self as showcase, Scene, library};

/// The scenes measured when none are named: the web demo's twelve, then the
/// villa, the world scenes and the two rooms of things, which the demo does
/// not carry.
const DEFAULT_SCENES: [&str; 20] = [
    "hero-gallery",
    "metropolis",
    "keep-yard",
    "timber-cottage",
    "stone-bridge",
    "city-block",
    "city-alley",
    "city-landmark",
    "corporate-block",
    "interior",
    "scifi-colony",
    "scifi-outpost",
    "villa",
    "metropolis-large",
    "river-hamlet",
    "river-kingdom",
    "grove",
    "alpine",
    "things-village",
    "things-scifi",
];

/// Cook threads, bounded for this machine.
const THREADS: Option<NonZeroUsize> = NonZeroUsize::new(4);

enum Input {
    Recipe(Building),
    Meshed(MeshedBuilding),
}

fn mesh(building: &Building) -> Result<MeshedBuilding> {
    Ok(ashlar_manifold::mesh_building(
        building,
        &ashlar_manifold::ManifoldMesher::default(),
    )?)
}

/// The scene as the preview's catalog builds it.
fn input(name: &str) -> Result<Input> {
    Ok(match name {
        "grove" => Input::Meshed(showcase::organic::grove()?),
        "alpine" => {
            let villa = showcase::villa::building()?;
            Input::Meshed(mesh(&villa)?.with_props(&showcase::organic::alpine_props()?)?)
        }
        "river-hamlet" => {
            let (building, props) = showcase::hamlet::river_hamlet_parts()?;
            Input::Meshed(mesh(&building)?.with_props(&props)?)
        }
        "river-kingdom" => {
            let (building, props) = showcase::world::river_kingdom_parts()?;
            Input::Meshed(mesh(&building)?.with_props(&props)?)
        }
        _ => {
            let (_, scene, _) = Scene::ALL
                .into_iter()
                .find(|(scene, _, _)| *scene == name)
                .with_context(|| format!("no scene {name:?}"))?;
            Input::Recipe(showcase::building(scene)?)
        }
    })
}

/// GPU bytes and file bytes of the KTX2 files a web material names, from
/// their level index: the sum of each level's uncompressed length is what the
/// texture takes on the GPU.
fn ktx2_bytes(path: &Path) -> Option<(u64, u64)> {
    let bytes = std::fs::read(path).ok()?;
    let u32_at = |at: usize| -> Option<u64> {
        Some(u64::from(u32::from_le_bytes(
            bytes.get(at..at + 4)?.try_into().ok()?,
        )))
    };
    let u64_at = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    let levels = u32_at(40)?;
    let mut gpu = 0;
    for level in 0..usize::try_from(levels.max(1)).ok()? {
        gpu += u64_at(80 + level * 24 + 16)?;
    }
    Some((gpu, bytes.len() as u64))
}

struct Texture {
    gpu: u64,
    file: u64,
    measured: bool,
}

fn texture(
    key: &str,
    library: &MaterialLibrary,
    web: Option<&MaterialLibrary>,
    web_root: &Path,
) -> Texture {
    if let Some(Surface::Files {
        base_color,
        normal,
        orm,
        height,
        emissive,
        ..
    }) = web
        .and_then(|web| web.materials.get(key))
        .map(|definition| &definition.surface)
    {
        let (mut gpu, mut file) = (0, 0);
        for path in [base_color, normal, orm, height, emissive]
            .into_iter()
            .flatten()
        {
            if let Some((g, f)) = ktx2_bytes(&web_root.join(path)) {
                gpu += g;
                file += f;
            }
        }
        return Texture {
            gpu,
            file,
            measured: true,
        };
    }
    let Some(definition) = library.materials.get(key) else {
        return Texture {
            gpu: 0,
            file: 0,
            measured: false,
        };
    };
    let (resolution, maps) = match &definition.surface {
        Surface::Graph(bake)
        | Surface::Files {
            baked_from: Some(bake),
            ..
        } => (bake.resolution, 3),
        _ => (0, 0),
    };
    let texels = u64::from(resolution) * u64::from(resolution);
    Texture {
        gpu: texels * 4 * maps * 4 / 3,
        file: 0,
        measured: false,
    }
}

fn surface_kind(surface: &Surface) -> &'static str {
    match surface {
        Surface::Plain => "plain",
        Surface::Files { .. } => "files",
        Surface::Graph(_) => "graph",
        Surface::Shader { .. } => "shader",
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one pass over the scenes, writing both tables"
)]
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(
        args.next()
            .context("usage: scene-stats <out-dir> [scene...]")?,
    );
    let mut scenes: Vec<String> = args.collect();
    if scenes.is_empty() {
        scenes = DEFAULT_SCENES.iter().map(|s| (*s).to_owned()).collect();
    }
    std::fs::create_dir_all(&out)?;
    let content = Content::new(&out).threads(THREADS);
    let web_root = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/web-probe/assets"
    ));
    // The demo loads the block-compressed copy on an adapter with BC.
    let web_library: Option<MaterialLibrary> = ["materials-bc", "materials"]
        .into_iter()
        .find_map(|copy| {
            std::fs::read_to_string(web_root.join(copy).join("library.materials.ron")).ok()
        })
        .and_then(|text| ron::from_str(&text).ok());
    let library = library::materials();

    let mut levels_tsv = String::from(
        "scene\tlevel\tuntil_m\tpieces\tinterior_pieces\tdistinct_meshes\tgroups\tunique_triangles\tinstanced_triangles\tmaterials\n",
    );
    let mut scene_tsv = String::from(
        "scene\tbuild_s\tcook_s\tcooked_bytes\tlevels\tmaterials\textension\tstochastic\tparallax\tsplat\tgraph\tfiles\tplain\ttexture_gpu_bytes\ttexture_file_bytes\ttexture_source\n",
    );
    for name in &scenes {
        let started = Instant::now();
        let input = input(name).with_context(|| format!("building {name}"))?;
        let built = started.elapsed();
        let path = format!("buildings/{name}.ashlar");
        let started = Instant::now();
        let (written, library) = match &input {
            Input::Recipe(recipe) => {
                let (flattened, grown) = flatten_overrides(std::slice::from_ref(recipe), &library)?;
                (
                    content.write_building(&path, &flattened[0], &LodPolicy::ladder())?,
                    grown,
                )
            }
            Input::Meshed(meshed) => (
                content.write_meshed_building(&path, meshed)?,
                library.clone(),
            ),
        };
        let cooked_time = started.elapsed();
        let bytes = std::fs::read(out.join(&path))?;
        let cooked = ashlar::CookedBuilding::read(&bytes)?;
        let mut bound = BTreeSet::new();
        for level in 0..cooked.levels.len() {
            let mut pieces = 0usize;
            let mut interior = 0usize;
            let mut meshes = BTreeSet::new();
            let mut materials = BTreeSet::new();
            let mut instanced = 0usize;
            for piece in cooked.pieces(level) {
                pieces += 1;
                if piece.side == Side::Interior {
                    interior += 1;
                }
                meshes.insert(piece.mesh);
                materials.insert(piece.binding.material.clone());
                instanced += cooked
                    .meshes
                    .get(piece.mesh as usize)
                    .map_or(0, |mesh| mesh.indices.len() / 3);
            }
            let unique: usize = meshes
                .iter()
                .filter_map(|mesh| cooked.meshes.get(*mesh as usize))
                .map(|mesh| mesh.indices.len() / 3)
                .sum();
            let until = cooked.levels[level]
                .until
                .map_or_else(|| "inf".to_owned(), |until| format!("{until:.0}"));
            writeln!(
                levels_tsv,
                "{name}\t{level}\t{until}\t{pieces}\t{interior}\t{}\t{}\t{unique}\t{instanced}\t{}",
                meshes.len(),
                cooked.levels[level].groups.len(),
                materials.len()
            )?;
            bound.extend(materials);
        }
        let definitions: Vec<_> = bound
            .iter()
            .filter_map(|key| library.materials.get(key).map(|d| (key, d)))
            .collect();
        let count = |f: &dyn Fn(&ashlar::MaterialDefinition) -> bool| {
            definitions.iter().filter(|(_, d)| f(d)).count()
        };
        let (mut gpu, mut file, mut measured, mut estimated) = (0, 0, 0, 0);
        for key in &bound {
            let t = texture(key, &library, web_library.as_ref(), &web_root);
            gpu += t.gpu;
            file += t.file;
            if t.measured {
                measured += 1;
            } else {
                estimated += 1;
            }
        }
        writeln!(
            scene_tsv,
            "{name}\t{:.1}\t{:.1}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{gpu}\t{file}\tktx2:{measured} est:{estimated}",
            built.as_secs_f64(),
            cooked_time.as_secs_f64(),
            written.bytes,
            cooked.levels.len(),
            bound.len(),
            count(&|d| d.uses_surface_extension()),
            count(&|d| d.anti_tiling.as_ref().is_some_and(|a| a.stochastic)),
            count(&|d| d.parallax_depth > 0.0),
            count(&|d| d.terrain_splat.is_some()),
            count(&|d| surface_kind(&d.surface) == "graph"),
            count(&|d| surface_kind(&d.surface) == "files"),
            count(&|d| surface_kind(&d.surface) == "plain"),
        )?;
        eprintln!("{name}: built {built:.1?}, cooked {cooked_time:.1?}");
        std::fs::write(out.join("scene-stats.tsv"), &levels_tsv)?;
        std::fs::write(out.join("scene-materials.tsv"), &scene_tsv)?;
    }
    print!("{levels_tsv}\n{scene_tsv}");
    Ok(())
}
