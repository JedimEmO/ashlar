//! Prints what a cooked person holds and what each kind of thing weighs.
//!
//! ```text
//! cargo run --release -p ashlar-people-bake --example person_stats -- some.person
//! ```

use std::{env, fs, process::ExitCode};

use ashlar_people::cooked::CookedPerson;

fn megabytes(bytes: usize) -> f64 {
    f64::from(u32::try_from(bytes / 1000).unwrap_or(u32::MAX)) / 1e3
}

fn main() -> ExitCode {
    for path in env::args().skip(1) {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("{path}: {error}");
                return ExitCode::FAILURE;
            }
        };
        let person = match CookedPerson::from_bytes(&bytes) {
            Ok(person) => person,
            Err(error) => {
                eprintln!("{path}: {error}");
                return ExitCode::FAILURE;
            }
        };
        let triangles: usize = person
            .parts
            .iter()
            .map(|part| person.meshes[part.mesh as usize].indices.len() / 3)
            .sum();
        let mesh_bytes: usize = person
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
        let image_bytes: usize = person.images.iter().map(|image| image.data.len()).sum();
        let clip_bytes: usize = person
            .clips
            .iter()
            .map(|clip| clip.rotations.len() * 16 + clip.pelvis_offsets.len() * 12)
            .sum();
        println!(
            "{path}: {:.2} MB on disk; {} parts, {} triangles, {} bones",
            megabytes(bytes.len()),
            person.parts.len(),
            triangles,
            person.bones.len()
        );
        println!(
            "  in memory: meshes {:.2} MB, {} maps {:.2} MB, {} clips {:.2} MB",
            megabytes(mesh_bytes),
            person.images.len(),
            megabytes(image_bytes),
            person.clips.len(),
            megabytes(clip_bytes)
        );
        let mut sizes: Vec<String> = person
            .images
            .iter()
            .map(|image| format!("{}", image.width))
            .collect();
        sizes.sort();
        println!("  map sides: {}", sizes.join(" "));
    }
    ExitCode::SUCCESS
}
