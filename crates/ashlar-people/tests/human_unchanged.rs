//! A person with no species is made exactly as before species existed.
//!
//! The digests below were taken from `generate_character` on the synthetic pack at the
//! commit before species were added. Every vertex, normal, tangent, weight, shape, bone,
//! socket and collider goes into them by its exact bits, so any change to how a human is
//! made changes a digest.

use ashlar_people::{
    AdultBase, BodyRegionMask, CharacterSpec, GeneratedCharacter, LodLevel, RigProfile,
    build_synthetic_pack, generate_character, generate_character_with_head,
};

/// FNV-1a over the bytes of a string.
fn fnv(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The digest of everything a character is made of but its spec. `Debug` prints each
/// float as the shortest text that reads back to the same bits.
///
/// A mesh's vertex colours came after the digests were taken. They are a pack's own, and
/// the library's humans have none, so the digest is of the text without the empty list
/// and stays the one taken then; a human given colours would change it.
fn digest(character: &GeneratedCharacter) -> u64 {
    let text = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        character.deformed_canonical_positions,
        character.body_mesh,
        character.body_regions,
        character.body_region_ids,
        character.body_material_ids,
        character.aux_meshes,
        character.eyes,
        character.skeleton,
        character.sockets,
        character.colliders,
        character.hidden_regions,
    );
    fnv(&text.replace(", colors: []", ""))
}

fn specs() -> Vec<(&'static str, CharacterSpec)> {
    let mut female = CharacterSpec::random(11);
    AdultBase::Female.apply(&mut female);
    female.body_sculpt.bust_volume = 0.4;
    female.body_sculpt.waist = -0.3;
    let mut hero = CharacterSpec::random(23);
    hero.rig = RigProfile::HeroRig;
    hero.lod = LodLevel::Lod0Hero;
    vec![
        ("default", CharacterSpec::default()),
        ("random 7", CharacterSpec::random(7)),
        ("female 11", female),
        ("hero 23", hero),
    ]
}

#[test]
fn a_person_with_no_species_is_made_as_before() {
    let pack = build_synthetic_pack();
    let mut found = Vec::new();
    for (name, spec) in specs() {
        let character = generate_character(&pack, &spec, BodyRegionMask::NONE)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(
            character.spec, spec,
            "{name}: the spec comes back as it went in"
        );
        found.push((name, digest(&character)));
    }
    let head = CharacterSpec::random(31);
    let body = CharacterSpec::random(37);
    let swapped = generate_character_with_head(&pack, &body, &head, BodyRegionMask::NONE)
        .expect("a head on another body");
    found.push(("head 31 on body 37", digest(&swapped)));

    for ((name, got), (want_name, want)) in found.iter().zip(EXPECTED) {
        assert_eq!(*name, want_name);
        assert_eq!(
            *got, want,
            "{name}: the character is not made as before ({got:#018x})"
        );
    }
}

const EXPECTED: [(&str, u64); 5] = [
    ("default", 0xdeff_8ca4_3ba8_3916),
    ("random 7", 0x3050_dc0d_7612_9a31),
    ("female 11", 0x3a50_5b3d_1dc3_45e5),
    ("hero 23", 0x11c0_5db3_ee59_cccb),
    ("head 31 on body 37", 0x2634_049d_ef21_ecb5),
];

#[test]
fn the_library_human_is_a_person_with_no_species() {
    let pack = build_synthetic_pack();
    for (name, spec) in specs() {
        let plain = generate_character(&pack, &spec, BodyRegionMask::NONE).expect(name);
        let mut human = spec.clone();
        human.species = Some(ashlar_people::Species::human());
        let as_human = generate_character(&pack, &human, BodyRegionMask::NONE).expect(name);
        assert_eq!(digest(&plain), digest(&as_human), "{name}");
        assert_eq!(plain.spec.appearance, as_human.spec.appearance, "{name}");
    }
}
