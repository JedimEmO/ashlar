//! The things gallery: every family of a set of things, close, in the reference studio.
//!
//! A game's own families get the same pictures by building a [`ThingGallery`] and calling
//! [`run_things`]. Each [`ThingSheet`] is one building and the stills taken of it, each
//! still at its own angle and distance, under the usual key or a raking one, shaded or in
//! wireframe. Beside the pictures the run writes `index.html`, grouping them by family,
//! and `manifest.tsv`, with each family's triangles at each level of its ladder for its
//! default thing and its worst seed, its pieces and its materials.
use std::{collections::VecDeque, fmt::Write as _};

use anyhow::{Context, Result};
use ashlar::{Building, LodPolicy, MaterialLibrary};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_material::MaterialGraphLibrary;

use crate::{
    Options, Scene,
    references::{Prepared, View, render},
    viewer::{GALLERY_FRAMING, bounds, framing},
};

/// One picture of a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct ThingStill {
    /// The file is `{sheet}-{name}.png`.
    pub name: String,
    /// Radians about `+Y`; zero stands the camera on `-Z` of what it frames.
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    /// Metres from the middle of the sheet's building.
    pub distance: f32,
    /// Light the key from ten degrees above the horizon, across the faces in view.
    pub raking: bool,
    /// Draw the triangles' edges.
    pub wireframe: bool,
}

/// One building and the stills taken of it.
#[derive(Clone, Debug)]
pub struct ThingSheet {
    /// The start of every file name of its stills.
    pub name: String,
    /// What the sheet shows.
    pub title: String,
    /// The family it belongs to, for the index.
    pub family: String,
    /// What is drawn, at level 0.
    pub building: Building,
    /// The pictures.
    pub stills: Vec<ThingStill>,
}

/// What the manifest counts for one family.
#[derive(Clone, Debug)]
pub struct ThingLadder {
    /// The family's id.
    pub family: String,
    /// Its class's levels.
    pub levels: Vec<LodPolicy>,
    /// A building of its default thing.
    pub default: Building,
    /// A building of each seed.
    pub seeds: Vec<(u64, Building)>,
}

/// Everything the gallery draws and counts, and the materials it is drawn in.
pub struct ThingGallery {
    /// The sheets, in the order the index lists them.
    pub sheets: Vec<ThingSheet>,
    /// One per family.
    pub ladders: Vec<ThingLadder>,
    /// The definitions every sheet binds.
    pub materials: MaterialLibrary,
    /// The graphs those name.
    pub graphs: MaterialGraphLibrary,
}

/// One family's counts at one level for one building: triangles, pieces and materials.
fn count(building: &Building, level: &LodPolicy) -> Result<(usize, usize, usize)> {
    let Some(simplified) = building.simplified(level)? else {
        return Ok((0, 0, 0));
    };
    let meshed = mesh_building(&simplified, &ManifoldMesher::default())?;
    let pieces: Vec<_> = meshed.pieces().collect();
    let triangles = pieces.iter().map(|piece| piece.mesh.triangle_count()).sum();
    let materials = pieces
        .iter()
        .map(|piece| piece.binding.material.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    Ok((triangles, pieces.len(), materials))
}

/// The manifest: per family and level, the default's triangles, the worst seed and its
/// triangles, and the default's pieces and materials.
fn manifest(ladders: &[ThingLadder]) -> Result<String> {
    let mut tsv = String::from(
        "family\tlevel\tuntil\tdefault_triangles\tworst_seed\tworst_triangles\tpieces\tmaterials\n",
    );
    for ladder in ladders {
        for (k, level) in ladder.levels.iter().enumerate() {
            let (triangles, pieces, materials) = count(&ladder.default, level)
                .with_context(|| format!("counting {} at level {k}", ladder.family))?;
            let mut worst = (0, 0);
            for (seed, building) in &ladder.seeds {
                let (seen, ..) = count(building, level)?;
                if seen > worst.1 {
                    worst = (*seed, seen);
                }
            }
            writeln!(
                tsv,
                "{}\t{k}\t{}\t{triangles}\t{}\t{}\t{pieces}\t{materials}",
                ladder.family,
                level.until.unwrap_or(f32::INFINITY),
                worst.0,
                worst.1
            )?;
        }
    }
    Ok(tsv)
}

/// The index: one section per family, its stills in sheet order.
fn index(sheets: &[ThingSheet]) -> Result<String> {
    let mut html = String::from(
        "<!doctype html><meta charset='utf-8'><title>Things</title><style>body{background:#151a21;color:#ddd;font:16px system-ui;margin:32px}section{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px}img{width:100%}figure{margin:0}h2{margin-top:48px}h3{margin:20px 0 8px;font-weight:400;color:#aab}a{color:inherit}</style><h1>Things</h1><p>Every reference family in the reference studio, 800×600: the default thing turned round at arm's length and once under a raking key, twelve seeds, each state, and the levels of its class shaded and in wireframe. Counts per level are in <a href='manifest.tsv'>manifest.tsv</a>. Click any image for full resolution.</p>",
    );
    let mut family = "";
    for sheet in sheets {
        if sheet.family != family {
            if !family.is_empty() {
                html.push_str("</section>");
            }
            family = &sheet.family;
            write!(html, "<h2>{family}</h2><section>")?;
        }
        for still in &sheet.stills {
            let file = format!("{}-{}.png", sheet.name, still.name);
            write!(
                html,
                "<figure><a href='{file}'><img src='{file}'></a><figcaption>{} ({})</figcaption></figure>",
                still.name, sheet.title
            )?;
        }
    }
    if !family.is_empty() {
        html.push_str("</section>");
    }
    Ok(html)
}

/// Render the things gallery into `options.things`.
///
/// # Errors
///
/// A sheet that does not mesh or whose materials do not preflight, a file that cannot be
/// written, or a capture that fails.
pub fn run_things(gallery: ThingGallery, options: &Options) -> Result<()> {
    let output = options
        .things
        .as_ref()
        .context("the things gallery needs --things <DIR>")?;
    std::fs::create_dir_all(output).context("creating the things directory")?;
    let mut gallery = gallery;
    if options.things_only.is_empty() {
        std::fs::write(output.join("manifest.tsv"), manifest(&gallery.ladders)?)?;
        std::fs::write(output.join("index.html"), index(&gallery.sheets)?)?;
    } else {
        for sheet in &mut gallery.sheets {
            let name = sheet.name.clone();
            sheet.stills.retain(|still| {
                let file = format!("{name}-{}", still.name);
                options
                    .things_only
                    .iter()
                    .any(|piece| file.contains(piece.as_str()))
            });
        }
        gallery.sheets.retain(|sheet| !sheet.stills.is_empty());
        anyhow::ensure!(
            !gallery.sheets.is_empty(),
            "no sheet of the things gallery is named like {:?}",
            options.things_only
        );
    }
    let queue = prepare(&gallery, options)?;
    render(queue, output, options)
}

fn prepare(gallery: &ThingGallery, options: &Options) -> Result<VecDeque<Prepared>> {
    let mut queue = VecDeque::new();
    for sheet in &gallery.sheets {
        let building = sheet.building.clone();
        let materials = gallery.materials.clone();
        let graphs = gallery.graphs.clone();
        let scene = Scene::new(sheet.name.clone(), move || Ok(building.clone()))
            .materials(move || materials.clone())
            .graphs(move || graphs.clone());
        let mesh = scene
            .build_meshed(&ManifoldMesher::default())
            .with_context(|| format!("meshing {} ({})", sheet.name, sheet.title))?;
        bounds(&mesh)?;
        let (center, framed) = framing(&mesh, GALLERY_FRAMING)?;
        let (graphs, _) = scene.load_graphs(&options.asset_root)?;
        let mut definitions = crate::Definitions(scene.load_materials(
            &options.asset_root,
            &mesh.building,
            &graphs,
        )?);
        crate::viewer::by_day(&mut definitions);
        let views = sheet
            .stills
            .iter()
            .map(|still| View {
                name: still.name.clone(),
                yaw: still.yaw,
                pitch: still.pitch,
                distance: Some(still.distance),
                raking: still.raking,
                wireframe: still.wireframe,
            })
            .collect::<Vec<_>>();
        queue.push_back(Prepared {
            name: sheet.name.clone(),
            display: sheet.title.clone(),
            mesh,
            center,
            distance: sheet.stills.first().map_or(framed, |still| still.distance),
            definitions,
            graphs: crate::Graphs(graphs),
            views,
        });
    }
    Ok(queue)
}
