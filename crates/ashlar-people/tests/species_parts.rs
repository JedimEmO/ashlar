//! A species shapes the person it is given to: its ranges hold the controls, its pigment
//! colours the skin, and its tusks are grown where the pack's landmarks say.

use std::collections::BTreeMap;

use ashlar_people::{
    BodyRegion, BodyRegionMask, CharacterSpec, ColourRange, ControlRange, LandmarkRule,
    PigmentRange, SPECIES_PART_KEY, Species, SpeciesPart, Tusks, build_synthetic_pack,
    generate_character,
};
use glam::Vec3;

fn tusked() -> Species {
    let mut controls = BTreeMap::new();
    controls.insert(
        "face.jaw_width".to_owned(),
        ControlRange {
            neutral: 0.8,
            min: 0.5,
            max: 1.2,
        },
    );
    Species {
        key: "tusked".into(),
        label: "Tusked".into(),
        controls,
        pigment: Some(PigmentRange {
            color: ColourRange {
                low: [0.2, 0.35, 0.1],
                high: [0.2, 0.35, 0.1],
            },
            share: ControlRange {
                neutral: 0.9,
                min: 0.9,
                max: 0.9,
            },
        }),
        eye_color: None,
        hair_color: None,
        beards: true,
        parts: vec![SpeciesPart::Tusks(Tusks {
            roots: ["root_l".into(), "root_r".into()],
            length_m: 0.025,
            radius_m: 0.005,
            spread_m: 0.006,
            lean_m: 0.004,
            color: [0.6, 0.55, 0.4],
        })],
    }
}

#[test]
fn a_species_holds_its_ranges_colours_the_skin_and_grows_its_tusks() {
    let mut pack = build_synthetic_pack();
    // Two face vertices, one each side of the midline, stand in for the lower canines.
    let face: Vec<u32> = pack
        .mesh
        .quads
        .iter()
        .zip(&pack.mesh.face_regions)
        .filter(|(_, region)| **region == BodyRegion::Face)
        .flat_map(|(quad, _)| *quad)
        .collect();
    let front = |sign: f32| {
        face.iter()
            .copied()
            .filter(|&v| pack.mesh.positions[v as usize].x * sign > 0.005)
            .max_by(|&a, &b| {
                pack.mesh.positions[a as usize]
                    .z
                    .total_cmp(&pack.mesh.positions[b as usize].z)
            })
            .expect("a face vertex on that side")
    };
    let (left, right) = (front(1.0), front(-1.0));
    for (name, vertex) in [("root_l", left), ("root_r", right)] {
        pack.landmarks.insert(
            name.into(),
            LandmarkRule {
                vertices: vec![vertex],
                offset: Vec3::ZERO,
            },
        );
    }

    let human = CharacterSpec::random(4);
    let mut spec = human.clone();
    spec.species = Some(tusked());
    let person = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("generate");
    let plain = generate_character(&pack, &human, BodyRegionMask::NONE).expect("generate");

    let jaw = person.spec.face.jaw_width;
    assert!(
        (0.5..=1.2).contains(&jaw),
        "the jaw is held in range: {jaw}"
    );
    let skin = person.body_mesh.material.fallback.base_color;
    let human_skin = plain.body_mesh.material.fallback.base_color;
    assert!(
        skin[1] / skin[0] > human_skin[1] / human_skin[0] + 0.2,
        "the pigment turns the skin green: {skin:?} against {human_skin:?}"
    );
    assert!(plain.aux_meshes.iter().all(|m| m.name != "tusks"));

    let tusks = person
        .aux_meshes
        .iter()
        .find(|m| m.name == "tusks")
        .expect("the species grows tusks");
    assert!(tusks.material.material.starts_with(SPECIES_PART_KEY));
    assert!(!tusks.indices.is_empty() && tusks.indices.len() % 3 == 0);
    assert!(
        tusks
            .indices
            .iter()
            .all(|&i| (i as usize) < tusks.positions.len())
    );
    assert!(tusks.positions.iter().all(|p| p.is_finite()));
    assert!(
        tusks
            .joint_weights
            .iter()
            .all(|w| (w.iter().sum::<f32>() - 1.0).abs() < 1e-4)
    );
    // One tusk each side, rising from its root.
    let root_l = person.deformed_canonical_positions[left as usize];
    let left_top = tusks
        .positions
        .iter()
        .filter(|p| p.x > 0.0)
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let right_count = tusks.positions.iter().filter(|p| p.x < 0.0).count();
    assert!(left_top > root_l.y + 0.015, "the tusk rises above its root");
    assert!(right_count > 0, "there is a tusk on the right");
    for shape in &tusks.morph_targets {
        assert_eq!(shape.position_deltas.len(), tusks.positions.len());
    }
}

#[test]
fn a_pack_without_the_landmarks_grows_no_tusks() {
    let pack = build_synthetic_pack();
    let spec = CharacterSpec {
        species: Some(tusked()),
        ..CharacterSpec::default()
    };
    let person = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("generate");
    assert!(person.aux_meshes.iter().all(|m| m.name != "tusks"));
}
