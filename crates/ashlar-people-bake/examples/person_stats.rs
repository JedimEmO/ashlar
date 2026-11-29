//! Prints what cooked files hold and what each kind of thing weighs.
//!
//! ```text
//! cargo run --release -p ashlar-people-bake --example person_stats -- people/road-guard.person
//! cargo run --release -p ashlar-people-bake --example person_stats -- people/road-guard.body
//! cargo run --release -p ashlar-people-bake --example person_stats -- people/night-guard.head
//! ```
//!
//! A `.person` is counted as the person is drawn: their body, their head and every garment
//! they wear, with the skin under the garments and the cuts of hair not worn left out.
//!
//! What a file weighs on the GPU is estimated as Bevy uploads it: each vertex's position,
//! normal, tangent, texture coordinate, joints and weights, four bytes an index, 48 bytes
//! a vertex for each morph target, and the maps with their levels as they are held.

use std::{env, fs, path::Path, process::ExitCode};

use ashlar_people::{
    BodyRegionMask, HairClipMode,
    cooked::{
        CookedBody, CookedDistant, CookedDrawn, CookedGarment, CookedHead, CookedPart,
        PersonRecipe, Shown,
    },
};

fn megabytes(bytes: usize) -> f64 {
    f64::from(u32::try_from(bytes / 1000).unwrap_or(u32::MAX)) / 1e3
}

fn triangles(drawn: &CookedDrawn, keep: impl Fn(&CookedPart) -> bool) -> usize {
    drawn
        .parts
        .iter()
        .filter(|part| keep(part))
        .map(|part| drawn.meshes[part.mesh as usize].indices.len() / 3)
        .sum()
}

/// What `drawn` takes on the GPU: its meshes, and its maps.
fn on_gpu(drawn: &CookedDrawn) -> (usize, usize) {
    let meshes = drawn
        .meshes
        .iter()
        .map(|mesh| {
            mesh.positions.len() * 12
                + mesh.normals.len() * 12
                + mesh.tangents.len() * 16
                + mesh.uvs.len() * 8
                + mesh.colors.len() * 16
                + mesh.joint_indices.len() * 8
                + mesh.joint_weights.len() * 16
                + mesh.indices.len() * 4
                + mesh.morphs.len() * mesh.positions.len() * 48
        })
        .sum();
    let maps = drawn.images.iter().map(|image| image.data.len()).sum();
    (meshes, maps)
}

fn weigh(drawn: &CookedDrawn) {
    let (gpu_meshes, gpu_maps) = on_gpu(drawn);
    let mesh_bytes: usize = drawn
        .meshes
        .iter()
        .map(|mesh| {
            mesh.positions.len() * 12
                + mesh.normals.len() * 12
                + mesh.tangents.len() * 16
                + mesh.uvs.len() * 8
                + mesh.joint_indices.len() * 8
                + mesh.joint_weights.len() * 16
                + mesh.indices.len() * 4
                + mesh
                    .morphs
                    .iter()
                    .map(|m| m.positions.len() * 24)
                    .sum::<usize>()
        })
        .sum();
    let image_bytes: usize = drawn.images.iter().map(|image| image.data.len()).sum();
    let mut sizes: Vec<u32> = drawn.images.iter().map(|image| image.width).collect();
    sizes.sort_unstable();
    println!(
        "  {} parts, {} triangles; in memory: meshes {:.2} MB, {} maps {:.2} MB (sides {sizes:?}); \
         on the GPU about {:.2} MB of meshes and {:.2} MB of maps",
        drawn.parts.len(),
        triangles(drawn, |_| true),
        megabytes(mesh_bytes),
        drawn.images.len(),
        megabytes(image_bytes),
        megabytes(gpu_meshes),
        megabytes(gpu_maps),
    );
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn stats(path: &Path) -> Result<(), String> {
    let bytes = read(path)?;
    let name = path.display();
    match path.extension().and_then(|e| e.to_str()) {
        Some("body") => {
            let body = CookedBody::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))?;
            println!(
                "{name}: {:.2} MB on disk; {} bones, {} clips",
                megabytes(bytes.len()),
                body.bones.len(),
                body.clips.len()
            );
            weigh(&body.drawn);
        }
        Some("head") => {
            let head = CookedHead::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))?;
            println!(
                "{name}: {:.2} MB on disk; {} face shapes",
                megabytes(bytes.len()),
                head.morph_names.len()
            );
            weigh(&head.drawn);
        }
        Some("garment") => {
            let garment = CookedGarment::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))?;
            println!(
                "{name}: {:.2} MB on disk; the {}, covering {:#x}, hair {:?}",
                megabytes(bytes.len()),
                garment.slot,
                garment.covers.0,
                garment.hair
            );
            weigh(&garment.drawn);
        }
        _ => {
            let recipe = PersonRecipe::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))?;
            let beside = path.parent().unwrap_or(Path::new("."));
            let body_bytes = read(&beside.join(&recipe.body))?;
            let body = CookedBody::from_bytes(&body_bytes).map_err(|e| format!("{e}"))?;
            let head_file = recipe
                .head
                .clone()
                .ok_or_else(|| format!("{name}: a character cooked whole has no head to weigh"))?;
            let head_bytes = read(&beside.join(&head_file))?;
            let head = CookedHead::from_bytes(&head_bytes).map_err(|e| format!("{e}"))?;
            let mut covers = BodyRegionMask::NONE;
            let mut hair = HairClipMode::Full;
            let mut worn = 0;
            let mut worn_parts = 0;
            let mut disk = body_bytes.len() + head_bytes.len();
            let mut distant: Vec<CookedDistant> = body.distant.clone();
            distant.extend(head.distant.iter().cloned());
            for garment in &recipe.garments {
                let garment_bytes = read(&beside.join(garment))?;
                disk += garment_bytes.len();
                let garment =
                    CookedGarment::from_bytes(&garment_bytes).map_err(|e| format!("{e}"))?;
                covers = covers.union(garment.covers);
                hair = hair.combine(garment.hair);
                worn += triangles(&garment.drawn, |_| true);
                worn_parts += garment.drawn.parts.len();
                distant.extend(garment.distant);
            }
            let cut = head
                .drawn
                .parts
                .iter()
                .filter_map(|part| match part.shown {
                    Shown::Hair(clip) if clip >= hair => Some(clip),
                    _ => None,
                })
                .min();
            let shown = |part: &CookedPart| match part.shown {
                Shown::Always => true,
                Shown::Uncovered(regions) => covers.0 & regions.0 != regions.0,
                Shown::Hair(clip) => Some(clip) == cut,
            };
            let drawn = triangles(&body.drawn, shown);
            let headed = triangles(&head.drawn, shown);
            let parts = body.drawn.parts.iter().filter(|part| shown(part)).count()
                + head.drawn.parts.iter().filter(|part| shown(part)).count()
                + worn_parts;
            println!(
                "{name}: {}, {} and {} garments, {:.2} MB on disk with them; {parts} parts and \
                 {} triangles drawn, {drawn} of the body, {headed} of the head and {worn} worn",
                recipe.body,
                head_file,
                recipe.garments.len(),
                megabytes(disk),
                drawn + headed + worn
            );
            print_distant(&distant, covers, cut);
        }
    }
    Ok(())
}

/// What a recipe's mid and far meshes come to: the pieces its outfit shows, merged.
fn print_distant(distant: &[CookedDistant], covers: BodyRegionMask, cut: Option<HairClipMode>) {
    let shown_far = |piece: &&CookedDistant| match piece.shown {
        Shown::Always => true,
        Shown::Uncovered(regions) => covers.0 & regions.0 != regions.0,
        Shown::Hair(clip) => Some(clip) == cut,
    };
    for (level, name) in ["mid", "far"].into_iter().enumerate() {
        let (triangles, vertices) = distant
            .iter()
            .filter(shown_far)
            .filter_map(|piece| piece.levels.get(level))
            .fold((0, 0), |(t, v), mesh| {
                (t + mesh.indices.len() / 3, v + mesh.positions.len())
            });
        println!(
            "  {name} level: one mesh of {triangles} triangles and {vertices} vertices, \
             merged from {} pieces",
            distant.iter().filter(shown_far).count()
        );
    }
}

fn main() -> ExitCode {
    for path in env::args().skip(1) {
        if let Err(error) = stats(Path::new(&path)) {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
