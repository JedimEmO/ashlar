//! The settlement's people, cooked: a file a person, for the game to load.
//!
//! A person is made from a seed and a role by `ashlar-people-cast`, dressed and baked by
//! `ashlar-people-bake` at street detail, and given the takes they will play, each
//! retargeted onto their own skeleton. What the game gets is a `.person` file and no
//! part of how it was made.
//!
//! Making a person needs the body pack, which is built from upstream data by
//! `ashlar-people-packer pack-anny` and is not in the repository. Without it the step
//! cooks no people and says so, and the game runs with an empty street.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ashlar_people::{cooked::COOKED_EXTENSION, decode_body_pack};
use ashlar_people_bake::{
    PeopleDetail, PeopleWorkshop,
    anim::{Motion, Retarget, Take},
};
use ashlar_people_cast::{Person, Role};

/// Where the people's files go, under the game's assets.
pub const PEOPLE_DIR: &str = "people";

/// Where the copy with block-compressed maps goes, when the step is built with `bc`.
pub const PEOPLE_BC_DIR: &str = "people-bc";

/// Where the body pack and the takes are: the workspace's `assets/people`.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people");

/// One of the settlement's people.
#[derive(Clone, Copy, Debug)]
pub struct Villager {
    /// The name of their file, and what the game knows them by.
    pub name: &'static str,
    /// The seed they are cast from.
    pub seed: u64,
    /// Their role.
    pub role: Role,
    /// The takes they are given as clips.
    pub takes: &'static [&'static str],
}

/// Who lives in the settlement. The seeds were picked for a street with some dyed cloth
/// in it: madder, woad, moss and weld beside the undyed.
pub const VILLAGERS: [Villager; 8] = [
    villager("road-farmer", 5, Role::Farmer, &["stroll", "idle"]),
    villager(
        "road-villager",
        29,
        Role::Villager,
        &["walk-elegant", "idle"],
    ),
    villager("road-merchant", 13, Role::Merchant, &["walk", "idle"]),
    villager("road-traveller", 41, Role::Traveller, &["walk", "idle"]),
    villager("road-guard", 14, Role::Guard, &["stroll", "idle"]),
    villager(
        "green-villager",
        36,
        Role::Villager,
        &["talk", "listen", "hands-on-hips", "look"],
    ),
    villager(
        "green-elder",
        2,
        Role::Elder,
        &["listen", "talk", "idle", "wave"],
    ),
    villager(
        "green-farmer",
        88,
        Role::Farmer,
        &["arms-crossed", "look", "idle"],
    ),
];

const fn villager(
    name: &'static str,
    seed: u64,
    role: Role,
    takes: &'static [&'static str],
) -> Villager {
    Villager {
        name,
        seed,
        role,
        takes,
    }
}

/// What a run of [`cook`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CookedPeople {
    /// The files written this run.
    pub written: Vec<PathBuf>,
    /// How many files were already there with the same key and were left alone.
    pub kept: usize,
    /// The bytes of every person's file, written or kept.
    pub bytes: usize,
    /// The bytes of every person's block-compressed file, written or kept; none without `bc`.
    pub bc_bytes: usize,
    /// Why no people were cooked, when none were.
    pub skipped: Option<String>,
}

/// The game's path to a villager's file, relative to its assets.
#[must_use]
pub fn asset_path(name: &str) -> String {
    format!("{PEOPLE_DIR}/{name}.{COOKED_EXTENSION}")
}

/// Cooks every villager into `assets`, reading the pack and the takes from `source`.
///
/// With the `bc` feature every person is written twice: as baked under [`PEOPLE_DIR`], and
/// with BC7 maps under [`PEOPLE_BC_DIR`], a quarter the size on disk and on the GPU.
///
/// A person whose files are there and were cooked from the same pack, takes, seed, role and
/// detail is left alone. The key does not know about a change to the code that makes
/// people; delete the `people` directory after one.
///
/// # Errors
///
/// When a take does not read, a person does not cook or a file does not write. A missing
/// body pack is not an error: the result says so in `skipped`.
pub fn cook(assets: &Path, source: &Path, threads: usize) -> Result<CookedPeople> {
    let pack_path = source.join("canonical.bodypack");
    let Ok(pack_bytes) = fs::read(&pack_path) else {
        return Ok(CookedPeople {
            skipped: Some(format!(
                "{} is not there; `ashlar-people-packer pack-anny` builds it",
                pack_path.display()
            )),
            ..CookedPeople::default()
        });
    };
    let directory = assets.join(PEOPLE_DIR);
    fs::create_dir_all(&directory)?;
    let bc_directory = cfg!(feature = "bc").then(|| assets.join(PEOPLE_BC_DIR));
    if let Some(bc_directory) = &bc_directory {
        fs::create_dir_all(bc_directory)?;
    }
    let detail = PeopleDetail::STREET;

    let takes = read_takes(source)?;

    let key_of = |villager: &Villager| {
        let mut hasher = blake3::Hasher::new();
        hasher
            .update(&ashlar_people::cooked::COOKED_VERSION.to_le_bytes())
            .update(blake3::hash(&pack_bytes).as_bytes())
            .update(format!("{} {:?} {detail:?}", villager.seed, villager.role).as_bytes());
        for (name, _, _, hash) in &takes {
            if villager.takes.contains(name) {
                hasher.update(name.as_bytes()).update(hash.as_bytes());
            }
        }
        hasher.finalize().to_hex().to_string()
    };

    let mut result = CookedPeople::default();
    let mut stale = Vec::new();
    for villager in &VILLAGERS {
        let file = directory.join(format!("{}.{COOKED_EXTENSION}", villager.name));
        let key_file = directory.join(format!("{}.key", villager.name));
        let bc_file = bc_directory
            .as_ref()
            .map(|bc| bc.join(format!("{}.{COOKED_EXTENSION}", villager.name)));
        let key = key_of(villager);
        let size = |file: &Path| -> Result<usize> {
            Ok(usize::try_from(fs::metadata(file)?.len()).unwrap_or(usize::MAX))
        };
        if file.exists()
            && bc_file.as_ref().is_none_or(|bc| bc.exists())
            && fs::read_to_string(&key_file).is_ok_and(|found| found == key)
        {
            result.kept += 1;
            result.bytes += size(&file)?;
            if let Some(bc_file) = &bc_file {
                result.bc_bytes += size(bc_file)?;
            }
        } else {
            stale.push((*villager, file, bc_file, key_file, key));
        }
    }
    if stale.is_empty() {
        return Ok(result);
    }

    let pack = decode_body_pack(&pack_bytes).context("the body pack did not decode")?;
    let workshop = PeopleWorkshop::new(pack, detail);
    let cook_one = |villager: &Villager| -> Result<(Vec<u8>, Option<Vec<u8>>)> {
        let person = Person::cast(villager.seed, villager.role);
        let given: Vec<(Retarget, &Motion)> = takes
            .iter()
            .filter(|(name, ..)| villager.takes.contains(name))
            .map(|(_, how, motion, _)| (how.clone(), motion))
            .collect();
        let cooked = workshop
            .cook(&person.spec, person.hair, &person.wardrobe, &given)
            .with_context(|| format!("the villager `{}`", villager.name))?;
        Ok((cooked.to_bytes()?, block_compressed_bytes(&cooked)?))
    };
    let mut cooked: Vec<Option<Result<(Vec<u8>, Option<Vec<u8>>)>>> =
        stale.iter().map(|_| None).collect();
    let per_thread = stale.len().div_ceil(threads.max(1));
    std::thread::scope(|scope| {
        for (people, slots) in stale.chunks(per_thread).zip(cooked.chunks_mut(per_thread)) {
            let cook_one = &cook_one;
            scope.spawn(move || {
                for ((villager, ..), slot) in people.iter().zip(slots) {
                    *slot = Some(cook_one(villager));
                }
            });
        }
    });
    for ((_, file, bc_file, key_file, key), bytes) in stale.into_iter().zip(cooked) {
        let (bytes, bc_bytes) = bytes.context("a cooking thread stopped early")??;
        fs::write(&file, &bytes)?;
        if let (Some(bc_file), Some(bc_bytes)) = (bc_file, bc_bytes) {
            fs::write(bc_file, &bc_bytes)?;
            result.bc_bytes += bc_bytes.len();
        }
        fs::write(&key_file, key)?;
        result.bytes += bytes.len();
        result.written.push(file);
    }
    Ok(result)
}

/// A take as the cook wants it: its name, how it is retargeted, its motion, and a hash of
/// the two files it was read from.
type ReadTake = (&'static str, Retarget, Motion, blake3::Hash);

/// Reads every take a villager is given, each once.
fn read_takes(source: &Path) -> Result<Vec<ReadTake>> {
    let mut names: Vec<&str> = VILLAGERS
        .iter()
        .flat_map(|v| v.takes.iter().copied())
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut takes = Vec::new();
    for name in names {
        let sidecar = fs::read(source.join(format!("motion/{name}.json")))
            .with_context(|| format!("the sidecar of the take `{name}`"))?;
        let npz = fs::read(source.join(format!("motion/{name}.npz")))
            .with_context(|| format!("the take `{name}`"))?;
        let take: Take = serde_json::from_slice(&sidecar)
            .with_context(|| format!("the sidecar of the take `{name}`"))?;
        let motion =
            Motion::from_npz(&npz).with_context(|| format!("the take `{name}` did not read"))?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(&sidecar).update(&npz);
        takes.push((name, Retarget::from(&take), motion, hasher.finalize()));
    }
    Ok(takes)
}

/// The person's file with BC7 maps, in a build that has the encoder.
#[cfg(feature = "bc")]
fn block_compressed_bytes(cooked: &ashlar_people::cooked::CookedPerson) -> Result<Option<Vec<u8>>> {
    Ok(Some(
        ashlar_people_bake::block_compressed(cooked).to_bytes()?,
    ))
}

/// No encoder in this build, so no second copy.
#[cfg(not(feature = "bc"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature as the build with the encoder, where writing can fail"
)]
fn block_compressed_bytes(
    _cooked: &ashlar_people::cooked::CookedPerson,
) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_villager_has_a_name_of_their_own_and_a_stand_to_fall_back_on() {
        let mut names: Vec<&str> = VILLAGERS.iter().map(|v| v.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), VILLAGERS.len());
        for villager in &VILLAGERS {
            assert!(!villager.takes.is_empty(), "{} has no clips", villager.name);
        }
    }

    #[test]
    fn every_take_a_villager_is_given_is_in_the_repository() {
        for villager in &VILLAGERS {
            for take in villager.takes {
                for extension in ["npz", "json"] {
                    let path = Path::new(SOURCE).join(format!("motion/{take}.{extension}"));
                    assert!(path.exists(), "{} wants {}", villager.name, path.display());
                }
            }
        }
    }

    #[test]
    fn without_the_body_pack_no_people_are_cooked_and_the_step_says_why() {
        let nowhere = std::env::temp_dir().join("ashlar-no-such-people-source");
        let assets = std::env::temp_dir().join("ashlar-no-such-people-assets");
        let cooked = cook(&assets, &nowhere, 1).expect("a missing pack is not an error");
        assert_eq!(cooked.written, Vec::<PathBuf>::new());
        assert!(cooked.skipped.is_some_and(|why| why.contains("pack-anny")));
    }
}
