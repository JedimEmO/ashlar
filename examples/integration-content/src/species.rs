//! The species the template's game has: the library's human, an elf and an orc.
//!
//! They are data the game owns, kept in `species.ron` beside this crate's manifest, so a
//! tool can read the same file. `people-studio` reads it by default.

use ashlar_people::SpeciesTable;

/// The path of the game's species table.
pub const SPECIES_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/species.ron");

/// The game's species, read from the copy of `species.ron` built into the crate.
///
/// # Panics
///
/// If the built-in table does not read, which a test holds.
#[must_use]
pub fn species_table() -> SpeciesTable {
    ron::from_str(include_str!("../species.ron")).expect("species.ron reads")
}

#[cfg(test)]
mod tests {
    use ashlar_people::{CharacterSpec, LIBRARY_CONTROLS, SpeciesPart};

    use super::*;

    #[test]
    fn the_table_has_a_human_an_elf_and_an_orc_with_tusks() {
        let table = species_table();
        let keys: Vec<&str> = table.species.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["human", "elf", "orc"]);
        let human = table.get("human").expect("human");
        assert!(human.controls.is_empty() && human.parts.is_empty());
        let orc = table.get("orc").expect("orc");
        assert!(orc.pigment.is_some());
        assert!(matches!(orc.parts.as_slice(), [SpeciesPart::Tusks(_)]));
        assert!(!table.get("elf").expect("elf").beards);
    }

    #[test]
    fn every_neutral_is_inside_its_range_and_every_library_name_is_spelt_right() {
        for species in species_table().species {
            for (name, range) in &species.controls {
                assert!(
                    range.min <= range.neutral && range.neutral <= range.max,
                    "{}: {name}",
                    species.key
                );
                // A name with a library prefix must be one of the library's controls.
                let prefix = name.split('.').next().unwrap_or_default();
                if ["phenotype", "body", "face", "appearance"].contains(&prefix) {
                    assert!(LIBRARY_CONTROLS.contains(&name.as_str()), "{name}");
                }
            }
            let mut spec = CharacterSpec::random(3);
            species.adopt(&mut spec);
            assert_eq!(
                spec.species.as_ref().map(|s| s.key.as_str()),
                Some(species.key.as_str())
            );
        }
    }
}
