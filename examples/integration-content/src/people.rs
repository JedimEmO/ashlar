//! The settlement's people, cooked: a body, a head, the garments and a recipe a person,
//! for the game to load.
//!
//! A person is made from a seed and a role by `ashlar-people-cast`, and baked by
//! `ashlar-people-bake` at street detail in three parts. Their body, bare, with the takes
//! they will play retargeted onto its skeleton, is a `.body`. Their head and neck, face,
//! hair and colouring, put on that body, is a `.head`. What they wear is a `.garment` a
//! slot, cut for that body. A `.person` recipe names them. What the game gets is the
//! files and no part of how they were made.
//!
//! The night watchman has the day watchman's body, and the farmhand the woodcutter's: one
//! file for each pair, each of them with a head of his own and in clothes of his own.
//! Those who stand the watch have a second recipe, `@storm`, which is their clothes with
//! the watch's cloak over them; the cloak is cut once for the body they share, and the
//! game puts it on them in a storm.
//!
//! The station's crew are cooked the same way into `station/people`: eight of them on five
//! bodies, each with a head of their own, in the station's uniforms ([`CREW`], [`STATION`]).
//!
//! Making a person needs the body pack, which is built from upstream data by
//! `ashlar-people-packer pack-anny` and is not in the repository. Without it the step
//! cooks no people and says so, and the game runs with an empty street.

use std::{
    collections::BTreeSet,
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use ashlar_people::{
    HairClipMode,
    cooked::{
        BODY_EXTENSION, BODY_VERSION, CookedBody, CookedGarment, CookedHead, GARMENT_EXTENSION,
        GARMENT_VERSION, HEAD_EXTENSION, HEAD_VERSION, PERSON_EXTENSION, PERSON_VERSION,
        PersonRecipe,
    },
    decode_body_pack,
};
use ashlar_people_bake::{
    PeopleDetail, PeopleWorkshop,
    anim::{Motion, Retarget, Take},
};
use ashlar_people_wardrobe::{CloakStyle, MetalKind, WardrobeSpec};

use crate::{
    cast_tables::{Role, cast_person},
    on_cook_threads,
};

/// How many people cook at once on a budget of `threads`: one a thread, and each of
/// their bakes on the thread it runs on, so the cook never runs more than the budget.
fn budget(threads: usize) -> NonZeroUsize {
    NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN)
}

/// Where the people's files go, under the game's assets.
pub const PEOPLE_DIR: &str = "people";

/// Where the copy with block-compressed maps goes, when the step is built with `bc`.
pub const PEOPLE_BC_DIR: &str = "people-bc";

/// Where the body pack and the takes are: the workspace's `assets/people`.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people");

/// Where the heads cooked for close-ups go, under the people's directory: a head each, by
/// the same name as the person's own.
pub const CLOSE_DIR: &str = "close";

/// The villagers who have a head cooked for close-ups: the three in the scene at the
/// bridge.
pub const CLOSE_UPS: [&str; 3] = ["road-guard", "night-guard", "green-elder"];

/// The scenes the game plays, as written in the repository, copied under its assets.
pub const SCENES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scenes");

/// Where the scenes go, under the game's assets.
pub const SCENES_DIR: &str = "scenes";

/// How the name of a person's storm recipe ends, after their own name.
pub const STORM: &str = "@storm";

/// One of the settlement's people.
#[derive(Clone, Copy, Debug)]
pub struct Villager {
    /// The name of their recipe, and what the game knows them by.
    pub name: &'static str,
    /// The seed they are cast from.
    pub seed: u64,
    /// Their role.
    pub role: Role,
    /// The take they walk in.
    pub gait: &'static str,
    /// Takes of their own, beside the walk and the ones everybody has.
    pub work: &'static [&'static str],
    /// The villager whose body they have: their own name, or another's.
    pub body: &'static str,
}

/// The takes every villager is given: what a person does standing, in talk or out of it.
pub const STANDING: [&str; 10] = [
    "idle",
    "talk",
    "listen",
    "look",
    "arms-crossed",
    "hands-on-hips",
    "wave",
    "stand",
    "attend",
    "talk-quiet",
];

/// The gestures every villager is given, each played once: anybody can be cast in a
/// scene.
pub const GESTURES: [&str; 8] = [
    "nod", "point", "shrug", "beckon", "bow", "hand-up", "give", "take",
];

/// The clips that set out from a stand into a walk and bring one to a stand: a villager
/// is given those of their own walk. Four are cut from the take of their walk; `walk`
/// holds no stop in its take and `stroll` no start, and those two are takes of their own,
/// picked from a sweep by how near their pose comes to the loop's first.
pub const WALK_ENDS: [&str; 6] = [
    "walk-start",
    "walk-stop",
    "walk-elegant-start",
    "walk-elegant-stop",
    "stroll-start",
    "stroll-stop",
];

/// Takes shared by both the hamlet and the station: stretching, sitting, and tool pickup/putdown.
pub const COMMON_WORK: [&str; 6] = [
    "stretch", "sit", "sit-down", "get-up", "pick-up", "put-down",
];

/// Hamlet-specific work takes (not cooked onto station crew bodies).
pub const WORK: [&str; 7] = [
    "tend-lamp",
    "draw-water",
    "sweep",
    "hoe",
    "weed",
    "chop",
    "hammer",
];

/// The take everybody runs in, when it rains.
pub const RUN: &str = "jog";

/// The takes of a station's work, which the crew are given beside the village's: typing at
/// a console, working a panel, reading a pad, looking something over above the head,
/// crouching to a panel in the deck, and tending a rack of plants.
pub const STATION_WORK: [&str; 6] = [
    "console",
    "panel",
    "read-pad",
    "inspect-up",
    "crouch-panel",
    "tend-rack",
];

/// Who lives in the settlement. The seeds were picked for a street with some dyed cloth
/// in it: madder, woad, moss and weld beside the undyed.
pub const VILLAGERS: [Villager; 11] = [
    villager("road-farmer", 5, Role::Farmer, "stroll", &[]),
    villager("road-villager", 29, Role::Villager, "walk-elegant", &[]),
    villager("road-merchant", 13, Role::Merchant, "walk", &[]),
    villager("road-traveller", 41, Role::Traveller, "walk", &[]),
    villager("road-guard", 14, Role::Guard, "stroll", &[]),
    villager("green-villager", 36, Role::Villager, "walk-elegant", &[]),
    villager("green-elder", 2, Role::Elder, "stroll", &[]),
    villager("green-farmer", 88, Role::Farmer, "walk", &[]),
    villager("road-baker", 7, Role::Villager, "walk", &[]),
    villager("field-hand", 52, Role::Farmer, "stroll", &[]).on("green-farmer"),
    villager("night-guard", 23, Role::Guard, "walk", &[]).on("road-guard"),
];

/// The station's crew: eight people on five bodies, each with a head of their own. The two
/// officers share a body, as do the engineer and the reactor technician, and the botanist
/// and the medic. The seeds were picked for a crew of different builds, ages and
/// colouring, three men and five women.
pub const CREW: [Villager; 8] = [
    villager("officer", 5, Role::Officer, "walk", &STATION_WORK),
    villager(
        "night-officer",
        9,
        Role::Officer,
        "walk-elegant",
        &STATION_WORK,
    )
    .on("officer"),
    villager("engineer", 16, Role::Engineer, "walk", &STATION_WORK),
    villager(
        "reactor-tech",
        13,
        Role::Technician,
        "stroll",
        &STATION_WORK,
    )
    .on("engineer"),
    villager(
        "botanist",
        12,
        Role::Botanist,
        "walk-elegant",
        &STATION_WORK,
    ),
    villager("medic", 12, Role::Medic, "walk", &STATION_WORK).on("botanist"),
    villager("cook", 14, Role::Cook, "stroll", &STATION_WORK),
    villager("dock-hand", 2, Role::DockHand, "walk", &STATION_WORK),
];

/// The takes of the city's work, which its people are given beside the ones everybody has.
const CITY_WORK: &[&str] = &crate::metropolis::cast::WORK;

/// Who lives in the metropolis: nineteen people on nine bodies, each with a head of their
/// own, ten men and nine women. Two who share a body are of one sex and near one
/// height, and mostly keep different hours. The seeds were picked for a street of
/// different ages and colouring, and for coats and tops that differ.
pub const CITIZENS: [Villager; 19] = [
    villager("clerk", 6, Role::Clerk, "walk", CITY_WORK),
    villager("late-clerk", 17, Role::Clerk, "stroll", CITY_WORK).on("clerk"),
    villager("analyst", 39, Role::Clerk, "walk-elegant", CITY_WORK),
    villager("noodle-vendor", 14, Role::Vendor, "stroll", CITY_WORK),
    villager("tea-vendor", 36, Role::Vendor, "walk", CITY_WORK).on("noodle-vendor"),
    villager("news-vendor", 9, Role::Vendor, "stroll", CITY_WORK),
    villager("courier", 1, Role::Courier, "walk", CITY_WORK),
    villager(
        "night-courier",
        40,
        Role::Courier,
        "walk-elegant",
        CITY_WORK,
    )
    .on("courier"),
    villager("patrol", 0, Role::Patrol, "stroll", CITY_WORK),
    villager("night-patrol", 19, Role::Patrol, "walk", CITY_WORK).on("patrol"),
    villager("tenant", 0, Role::Tenant, "stroll", CITY_WORK),
    villager("neighbour", 23, Role::Tenant, "walk-elegant", CITY_WORK),
    villager("night-owl", 36, Role::Tenant, "walk", CITY_WORK).on("tenant"),
    villager("student", 18, Role::Tenant, "walk", CITY_WORK).on("neighbour"),
    villager("works", 2, Role::Works, "walk", CITY_WORK),
    villager("night-works", 35, Role::Works, "stroll", CITY_WORK).on("works"),
    // Three more keepers on two of the vendors' bodies, so the bar by the spawn, a
    // second stall and a noodle shop are kept in the evening.
    villager("bar-keeper", 20, Role::Vendor, "walk", CITY_WORK).on("noodle-vendor"),
    villager("stall-keeper", 22, Role::Vendor, "walk-elegant", CITY_WORK).on("news-vendor"),
    villager("noodle-cook", 16, Role::Vendor, "stroll", CITY_WORK).on("noodle-vendor"),
];

/// Whom a cook makes and where it writes them.
#[derive(Clone, Copy, Debug)]
pub struct Cast {
    /// Who.
    pub villagers: &'static [Villager],
    /// Where their files go, under the game's assets.
    pub dir: &'static str,
    /// Where the copy with block-compressed maps goes.
    pub bc_dir: &'static str,
}

/// The settlement's people.
pub const HAMLET: Cast = Cast {
    villagers: &VILLAGERS,
    dir: PEOPLE_DIR,
    bc_dir: PEOPLE_BC_DIR,
};

/// The station's crew.
pub const STATION: Cast = Cast {
    villagers: &CREW,
    dir: "station/people",
    bc_dir: "station/people-bc",
};

/// The metropolis's people.
pub const METROPOLIS: Cast = Cast {
    villagers: &CITIZENS,
    dir: "metropolis/people",
    bc_dir: "metropolis/people-bc",
};

const fn villager(
    name: &'static str,
    seed: u64,
    role: Role,
    gait: &'static str,
    work: &'static [&'static str],
) -> Villager {
    Villager {
        name,
        seed,
        role,
        gait,
        work,
        body: name,
    }
}

/// The colours of the watch's cloak: a dark green wool, a brass trim and dark iron.
const WATCH_CLOAK: [f32; 3] = [0.030, 0.052, 0.040];
const WATCH_TRIM: [f32; 3] = [0.40, 0.31, 0.15];
const WATCH_WEAR: f32 = 0.3;

impl Villager {
    /// The same villager on the body of `body`, another villager.
    #[must_use]
    pub const fn on(self, body: &'static str) -> Self {
        Self { body, ..self }
    }

    /// Every take the villager is given as a clip: their walk, the ones everybody has
    /// and any of their own.
    #[must_use]
    pub fn takes(&self) -> Vec<&'static str> {
        let mut takes = vec![self.gait];
        takes.extend(WALK_ENDS.into_iter().filter(|end| {
            [
                format!("{}-start", self.gait),
                format!("{}-stop", self.gait),
            ]
            .contains(&(*end).to_owned())
        }));
        if self.gait != RUN {
            takes.push(RUN);
        }
        takes.extend(STANDING);
        takes.extend(GESTURES);
        takes.extend(COMMON_WORK);
        if !self.role.is_crew() && !self.role.is_city() {
            takes.extend(WORK);
        }
        takes.extend(self.work);
        takes
    }

    /// Whether the villager stands the watch, and so has clothes for a storm.
    #[must_use]
    pub fn on_watch(&self) -> bool {
        self.role == Role::Guard
    }

    /// The villager whose body this one has.
    ///
    /// # Panics
    ///
    /// When no villager has that name: the list is in this crate and a test holds it
    /// together.
    #[must_use]
    pub fn body_of(&self) -> &'static Self {
        VILLAGERS
            .iter()
            .chain(&CREW)
            .chain(&CITIZENS)
            .find(|villager| villager.name == self.body)
            .unwrap_or_else(|| panic!("no villager is called {}", self.body))
    }

    /// What they wear, by the day and in a storm when they stand the watch.
    #[must_use]
    pub fn wardrobe(&self) -> WardrobeSpec {
        cast_person(self.seed, self.role).wardrobe
    }

    /// Every way what they wear clips their hair: by the day, and in a storm when they
    /// stand the watch.
    fn hair_clips(&self, workshop: &PeopleWorkshop) -> Result<Vec<HairClipMode>> {
        let mut clips = vec![
            HairClipMode::Full,
            workshop.hair_clip_mode(&self.wardrobe())?,
        ];
        if self.on_watch() {
            clips.push(workshop.hair_clip_mode(&self.cloaked())?);
        }
        clips.sort_unstable();
        clips.dedup();
        Ok(clips)
    }

    /// Their clothes with a cloak over them, the cloak in their own colours.
    fn cloaked(&self) -> WardrobeSpec {
        WardrobeSpec {
            cloak: CloakStyle::RangerCloak,
            ..self.wardrobe()
        }
    }

    /// Their clothes with the watch's cloak over them. Only the cloak of it is worn: the
    /// colours that make it the watch's are also the trim and the wear of what is under it.
    /// Everybody on one body wears the cloak cut over the coat of the one whose body it is.
    fn watch_cloak(&self) -> WardrobeSpec {
        WardrobeSpec {
            cloak_dye: WATCH_CLOAK,
            trim_color: WATCH_TRIM,
            wear: WATCH_WEAR,
            metal: MetalKind::DarkIron,
            ..self.cloaked()
        }
    }
}

/// A body and everybody of `cast` who has it.
fn bodies(cast: &Cast) -> Vec<(&'static Villager, Vec<&'static Villager>)> {
    let mut bodies: Vec<(&Villager, Vec<&Villager>)> = Vec::new();
    for villager in cast.villagers {
        let body = villager.body_of();
        if let Some((_, on)) = bodies.iter_mut().find(|(known, _)| known.name == body.name) {
            on.push(villager);
        } else {
            bodies.push((body, vec![villager]));
        }
    }
    bodies
}

/// What a run of [`cook`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CookedPeople {
    /// The files written this run.
    pub written: Vec<PathBuf>,
    /// How many bodies and people's clothes were already there with the same key and
    /// were left alone.
    pub kept: usize,
    /// The bytes of every file of the people, written or kept, each counted once.
    pub bytes: usize,
    /// The bytes of every block-compressed file, written or kept; none without `bc`.
    pub bc_bytes: usize,
    /// Why no people were cooked, when none were.
    pub skipped: Option<String>,
    /// The heads cooked for close-ups: who, their bytes plain and with BC7 maps, and the
    /// seconds the cook of each took, none for one kept.
    pub close_ups: Vec<(&'static str, usize, usize, Option<f32>)>,
    /// Seconds setting up the workshop for close-ups took, when one was needed.
    pub close_workshop: Option<f32>,
}

/// The game's path to a villager's recipe, relative to its assets.
#[must_use]
pub fn asset_path(name: &str) -> String {
    format!("{PEOPLE_DIR}/{name}.{PERSON_EXTENSION}")
}

/// Cooks every villager into `assets`, reading the pack and the takes from `source`, and
/// writes the village they live in beside them, with the street's lamps at `lamps`. Their
/// maps are as large as `maps` says.
///
/// With the `bc` feature every body and garment is written twice: as baked under
/// [`PEOPLE_DIR`], and with BC7 maps under [`PEOPLE_BC_DIR`], a quarter the size on disk
/// and on the GPU. The recipes are the same in both.
///
/// A body whose files are there and were cooked from the same pack, takes, seed, role and
/// detail is left alone, and so are a villager's clothes. The keys do not know about a
/// change to the code that makes people; delete the `people` directory after one.
///
/// # Errors
///
/// When a take does not read, a person does not cook or a file does not write. A missing
/// body pack is not an error: the result says so in `skipped`.
pub fn cook(
    assets: &Path,
    source: &Path,
    threads: usize,
    maps: PeopleMaps,
    lamps: &[[f64; 2]],
) -> Result<CookedPeople> {
    let mut cooked = cook_files(&HAMLET, assets, source, threads, maps)?;
    if cooked.skipped.is_none() {
        write_village(assets, lamps)?;
        cook_close_ups(assets, source, threads, &mut cooked)?;
    }
    write_scenes(assets)?;
    Ok(cooked)
}

/// Copies every scene the repository has into the game's assets, each checked first.
fn write_scenes(assets: &Path) -> Result<()> {
    let directory = assets.join(SCENES_DIR);
    fs::create_dir_all(&directory)?;
    for entry in fs::read_dir(SCENES)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".scene.ron") {
            continue;
        }
        let text = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
        let script = ashlar_people_scene::Script::from_ron(&text)
            .with_context(|| format!("the scene {name}"))?;
        script
            .check()
            .with_context(|| format!("the scene {name}"))?;
        fs::write(directory.join(name), text)?;
    }
    Ok(())
}

/// Cooks the heads of [`CLOSE_UPS`] at [`PeopleDetail::CLOSE_UP`] into [`CLOSE_DIR`],
/// keeping the face's shapes a scene moves and no others, and leaves alone any whose key
/// is the same.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the keys, the cook, the files and the sweep"
)]
fn cook_close_ups(
    assets: &Path,
    source: &Path,
    threads: usize,
    cooked: &mut CookedPeople,
) -> Result<()> {
    let detail = PeopleDetail::CLOSE_UP;
    let shapes = ashlar_people_scene::face::FACE_SHAPES;
    let directory = assets.join(PEOPLE_DIR).join(CLOSE_DIR);
    let bc_directory = cfg!(feature = "bc").then(|| assets.join(PEOPLE_BC_DIR).join(CLOSE_DIR));
    for directory in std::iter::once(&directory).chain(bc_directory.as_ref()) {
        fs::create_dir_all(directory)?;
    }
    let pack_bytes = fs::read(source.join("canonical.bodypack"))?;
    let pack_hash = blake3::hash(&pack_bytes);
    let key_of = |villager: &Villager| {
        let body = villager.body_of();
        blake3::Hasher::new()
            .update(
                format!(
                    "{HEAD_VERSION} {} {:?}",
                    ashlar_people_bake::COOK_REVISION,
                    ashlar_people_bake::DISTANT_LEVELS
                )
                .as_bytes(),
            )
            .update(pack_hash.as_bytes())
            .update(
                format!(
                    "{} {:?} {} {:?} {detail:?} {shapes:?} {:?} {:?}",
                    body.seed,
                    body.role,
                    villager.seed,
                    villager.role,
                    villager.wardrobe().hat,
                    villager.on_watch().then(|| villager.cloaked().hat),
                )
                .as_bytes(),
            )
            .finalize()
            .to_hex()
            .to_string()
    };
    let wanted: Vec<&'static Villager> = CLOSE_UPS
        .iter()
        .filter_map(|name| VILLAGERS.iter().find(|villager| villager.name == *name))
        .collect();
    let file_of = |villager: &Villager| head_file(villager.name);
    let there = |villager: &Villager| {
        let name = file_of(villager);
        directory.join(&name).exists()
            && bc_directory
                .as_ref()
                .is_none_or(|bc| bc.join(&name).exists())
            && fs::read_to_string(directory.join(format!("{name}.key")))
                .is_ok_and(|key| key == key_of(villager))
    };
    let jobs: Vec<&'static Villager> = wanted.iter().copied().filter(|v| !there(v)).collect();
    let mut seconds = std::collections::BTreeMap::new();
    if !jobs.is_empty() {
        let started = std::time::Instant::now();
        let pack = decode_body_pack(&pack_bytes).context("the body pack did not decode")?;
        // Each bake takes one thread: the step's budget is spent on people cooked side by
        // side, never on a bake fanning out inside one of them.
        let workshop = PeopleWorkshop::new(pack, detail)
            .with_threads(NonZeroUsize::MIN)
            .keeping_shapes(&shapes);
        cooked.close_workshop = Some(started.elapsed().as_secs_f32());
        let cook_one = |villager: &'static Villager| -> Result<(File, f32)> {
            let started = std::time::Instant::now();
            let body = cast_person(villager.body_of().seed, villager.body_of().role);
            let person = cast_person(villager.seed, villager.role);
            let head = workshop
                .cook_head(
                    &body.spec,
                    &person.spec,
                    person.hair,
                    &villager.hair_clips(&workshop)?,
                )
                .with_context(|| format!("the close-up head of `{}`", villager.name))?;
            let bc = block_compressed_head(&head)?;
            Ok((
                (file_of(villager), head.to_bytes()?, bc),
                started.elapsed().as_secs_f32(),
            ))
        };
        let done = on_cook_threads("close-up-cook", &jobs, budget(threads), |villager| {
            cook_one(villager)
        })?;
        for (villager, done) in jobs.iter().zip(done) {
            let (file, took) = done?;
            fs::write(directory.join(&file.0), &file.1)?;
            if let (Some(bc_directory), Some(bc)) = (&bc_directory, &file.2) {
                fs::write(bc_directory.join(&file.0), bc)?;
            }
            fs::write(directory.join(format!("{}.key", file.0)), key_of(villager))?;
            cooked.written.push(directory.join(&file.0));
            seconds.insert(villager.name, took);
        }
    }
    // A head for close-ups of somebody no longer on the list is not kept.
    for directory in std::iter::once(&directory).chain(bc_directory.as_ref()) {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            let head = name.strip_suffix(".key").unwrap_or(name);
            if !wanted.iter().any(|villager| file_of(villager) == head) {
                fs::remove_file(&path)?;
            }
        }
    }
    let size =
        |file: &Path| usize::try_from(fs::metadata(file).map_or(0, |m| m.len())).unwrap_or(0);
    for villager in wanted {
        let name = file_of(villager);
        cooked.close_ups.push((
            villager.name,
            size(&directory.join(&name)),
            bc_directory.as_ref().map_or(0, |bc| size(&bc.join(&name))),
            seconds.get(villager.name).copied(),
        ));
    }
    Ok(())
}

/// Writes the village's file: the hamlet, with every villager walking and running at the
/// speeds their own takes travel at on their body, and setting out and stopping as their
/// own clips of those go, read from its cooked file.
/// How each of `cast` walks, read from their cooked body: their walk's and their run's
/// speed, how far one loop of the walk takes them, and how it sets out and stops where they
/// have clips of that.
type Walks = Vec<(
    &'static str,
    [f32; 2],
    f32,
    Option<ashlar_people_life::Gather>,
    Option<ashlar_people_life::Gather>,
)>;

fn walks_of(assets: &Path, cast: &Cast) -> Result<Walks> {
    let mut walks = Vec::new();
    for villager in cast.villagers {
        let file = assets.join(cast.dir).join(body_file(villager.body));
        let bytes = fs::read(&file).with_context(|| file.display().to_string())?;
        let body = CookedBody::from_bytes(&bytes).with_context(|| file.display().to_string())?;
        let speed_of = |take: &str| {
            body.clips
                .iter()
                .find(|clip| clip.name == take)
                .map(|clip| clip.speed)
                .with_context(|| format!("{} has no clip `{take}`", villager.name))
        };
        let pace = [speed_of(villager.gait)?, speed_of(RUN)?];
        let clip = |name: &str| body.clips.iter().find(|clip| clip.name == name);
        let gather = |end: &str| {
            clip(&format!("{}-{end}", villager.gait))
                .filter(|clip| !clip.travel.is_empty())
                .map(|clip| ashlar_people_life::Gather {
                    seconds: clip.duration,
                    metres: clip.travel.clone(),
                })
        };
        let stride = clip(villager.gait).map_or(0.0, |clip| clip.duration * clip.speed);
        walks.push((villager.name, pace, stride, gather("start"), gather("stop")));
    }
    Ok(walks)
}

/// Puts each resident's walk, as [`walks_of`] read it, into `village`.
fn walk_residents(village: &mut ashlar_people_life::Village, walks: &Walks) {
    for resident in &mut village.residents {
        if let Some((_, _, stride, start, stop)) =
            walks.iter().find(|(name, ..)| *name == resident.name)
        {
            resident.stride = *stride;
            resident.setting_out.clone_from(start);
            resident.stopping.clone_from(stop);
        }
    }
}

/// Cooks the station's crew into `assets`, as [`cook`] cooks the hamlet's, and writes the
/// station's village beside them, its places and ways read from `sections`.
///
/// # Errors
///
/// As [`cook`], or a village that does not hold together.
pub fn cook_station(
    assets: &Path,
    source: &Path,
    threads: usize,
    maps: PeopleMaps,
    sections: &[crate::station::Section],
) -> Result<CookedPeople> {
    let cooked = cook_files(&STATION, assets, source, threads, maps)?;
    if cooked.skipped.is_none() {
        let walks = walks_of(assets, &STATION)?;
        let mut village = crate::station::village::village(
            sections,
            |name| {
                walks
                    .iter()
                    .find(|(known, ..)| *known == name)
                    .map_or([1.2, 0.0], |(_, pace, ..)| *pace)
            },
            |name| {
                CREW.iter()
                    .find(|villager| villager.name == name)
                    .map_or(0, |villager| villager.seed)
            },
        )?;
        walk_residents(&mut village, &walks);
        ashlar_people_life::Life::new(village.clone()).context("the station's village")?;
        let text = ron::ser::to_string_pretty(&village, ron::ser::PrettyConfig::default())
            .context("the village did not write")?;
        fs::write(assets.join(crate::station::village::VILLAGE_FILE), text)?;
    }
    write_scenes(assets)?;
    Ok(cooked)
}

/// Cooks the metropolis's people into `assets`, as [`cook`] cooks the hamlet's, and writes
/// the city's village beside them, its places read from `blocks`.
///
/// # Errors
///
/// As [`cook`], or a village that does not hold together.
pub fn cook_metropolis(
    assets: &Path,
    source: &Path,
    threads: usize,
    maps: PeopleMaps,
    blocks: &[ashlar_showcase::city::DistrictBlock],
) -> Result<CookedPeople> {
    let cooked = cook_files(&METROPOLIS, assets, source, threads, maps)?;
    if cooked.skipped.is_none() {
        let walks = walks_of(assets, &METROPOLIS)?;
        let mut village = crate::metropolis::village::village(blocks, |name| {
            walks
                .iter()
                .find(|(known, ..)| *known == name)
                .map_or([1.2, 0.0], |(_, pace, ..)| *pace)
        })?;
        walk_residents(&mut village, &walks);
        ashlar_people_life::Life::new(village.clone()).context("the metropolis's village")?;
        let text = ron::ser::to_string_pretty(&village, ron::ser::PrettyConfig::default())
            .context("the village did not write")?;
        fs::write(assets.join(crate::metropolis::village::VILLAGE_FILE), text)?;
    }
    Ok(cooked)
}

fn write_village(assets: &Path, lamps: &[[f64; 2]]) -> Result<()> {
    let walks = walks_of(assets, &HAMLET)?;
    let paces: Vec<(&str, [f32; 2])> = walks
        .iter()
        .map(|(name, pace, ..)| (*name, *pace))
        .collect();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the settlement is a few hundred metres across"
    )]
    let lamps: Vec<[f32; 2]> = lamps.iter().map(|lamp| lamp.map(|v| v as f32)).collect();
    let mut village = crate::village::village(
        |name| {
            paces
                .iter()
                .find(|(known, _)| *known == name)
                .map_or([1.2, 0.0], |(_, pace)| *pace)
        },
        &lamps,
    );
    walk_residents(&mut village, &walks);
    // Checked here, so a village that does not hold together stops the step and not the game.
    ashlar_people_life::Life::new(village.clone()).context("the hamlet's village")?;
    let text = ron::ser::to_string_pretty(&village, ron::ser::PrettyConfig::default())
        .context("the village did not write")?;
    fs::write(assets.join(crate::village::VILLAGE_FILE), text)?;
    Ok(())
}

/// The name of the file of the body `owner` has.
fn body_file(owner: &str) -> String {
    format!("{owner}.{BODY_EXTENSION}")
}

/// The name of the file of the head `owner` has.
fn head_file(owner: &str) -> String {
    format!("{owner}.{HEAD_EXTENSION}")
}

/// The name of a garment's file: the body it fits, its slot, and the start of a hash of
/// the wardrobe it was cut in. The name says nothing of the detail it was cooked at, so a
/// recipe names the same files in a directory cooked closer up.
fn garment_file(body: &str, garment: &CookedGarment, cut_in: &WardrobeSpec) -> String {
    let hash = blake3::hash(format!("{cut_in:?}").as_bytes()).to_hex();
    format!("{body}.{}.{}.{GARMENT_EXTENSION}", garment.slot, &hash[..8])
}

/// How large the people's maps are cooked.
///
/// A person's files are almost all maps, and block compression is all the squeezing they
/// take: no host compresses them further on the wire. So the size of a download is set
/// here. At [`PeopleMaps::Half`] every map has half the side and a quarter of the bytes,
/// which is what the site's cook asks for, since a visitor waits for every byte.
/// `integration-content --people-maps half` picks it.
///
/// The heads cooked for a scene's close-ups keep their own detail either way: they are
/// asked for only when a scene plays, and a face that fills the frame is what they are for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PeopleMaps {
    /// [`PeopleDetail::STREET`] as it is written: skin at 1024, garments at 256.
    #[default]
    Full,
    /// Every map at half the side: skin at 512, garments at 128.
    Half,
}

impl PeopleMaps {
    /// `"full"` or `"half"`; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "full" => Some(Self::Full),
            "half" => Some(Self::Half),
            _ => None,
        }
    }

    /// The name [`PeopleMaps::parse`] reads back.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Half => "half",
        }
    }

    /// The detail everybody in a place is cooked at.
    #[must_use]
    pub const fn detail(self) -> PeopleDetail {
        let street = PeopleDetail::STREET;
        match self {
            Self::Full => street,
            Self::Half => PeopleDetail {
                skin: street.skin / 2,
                eye: street.eye / 2,
                hair: street.hair / 2,
                cards: street.cards / 2,
                garments: street.garments / 2,
                ..street
            },
        }
    }
}

/// One file to write: its name, its bytes, and its bytes with BC7 maps when there are
/// such.
type File = (String, Vec<u8>, Option<Vec<u8>>);

/// What cooking one body, one villager's head or one villager's clothes comes to.
enum Cooked {
    Body {
        owner: &'static str,
        fit: u64,
        file: File,
    },
    Head {
        villager: &'static Villager,
        fits: u64,
        file: File,
    },
    Clothes {
        villager: &'static Villager,
        fits: u64,
        files: Vec<File>,
    },
}

/// Something to cook: a body and who has it, a villager's head, or their clothes.
#[derive(Clone, Copy)]
enum Job<'a> {
    Body(&'static Villager, &'a [&'static Villager]),
    Head(&'static Villager),
    Clothes(&'static Villager),
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass over the keys, the cook and the files"
)]
fn cook_files(
    cast: &Cast,
    assets: &Path,
    source: &Path,
    threads: usize,
    maps: PeopleMaps,
) -> Result<CookedPeople> {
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
    let directory = assets.join(cast.dir);
    fs::create_dir_all(&directory)?;
    let bc_directory = cfg!(feature = "bc").then(|| assets.join(cast.bc_dir));
    if let Some(bc_directory) = &bc_directory {
        fs::create_dir_all(bc_directory)?;
    } else {
        // A block-compressed copy left by an earlier `--features bc` run would be loaded
        // in place of the plain people this run writes (mirroring `map_outputs` in `main.rs`).
        let stale_bc = assets.join(cast.bc_dir);
        if stale_bc.exists() {
            fs::remove_dir_all(&stale_bc)?;
        }
    }
    let detail = maps.detail();
    let takes = read_takes(cast, source)?;
    let pack_hash = blake3::hash(&pack_bytes);
    // The cook's revision and the levels past street detail are in every key, so a change
    // to what the cook writes or to how far the levels are cut down cooks everybody again.
    let versions = format!(
        "{BODY_VERSION} {HEAD_VERSION} {GARMENT_VERSION} {PERSON_VERSION} {} {:?}",
        ashlar_people_bake::COOK_REVISION,
        ashlar_people_bake::DISTANT_LEVELS
    );

    let bodies = bodies(cast);
    let body_takes = |on: &[&Villager]| -> Vec<&'static str> {
        let mut names: Vec<&str> = on.iter().flat_map(|villager| villager.takes()).collect();
        names.sort_unstable();
        names.dedup();
        names
    };
    let body_key = |owner: &Villager, on: &[&Villager]| {
        let mut hasher = blake3::Hasher::new();
        hasher
            .update(versions.as_bytes())
            .update(pack_hash.as_bytes())
            .update(format!("{} {:?} {detail:?}", owner.seed, owner.role).as_bytes());
        for (name, _, _, hash) in &takes {
            if body_takes(on).contains(name) {
                hasher.update(name.as_bytes()).update(hash.as_bytes());
            }
        }
        hasher.finalize().to_hex().to_string()
    };
    let head_key = |villager: &Villager| {
        let body = villager.body_of();
        let mut hasher = blake3::Hasher::new();
        // The hair is cut for what they wear on their head.
        hasher
            .update(versions.as_bytes())
            .update(pack_hash.as_bytes())
            .update(
                format!(
                    "{} {:?} {} {:?} {detail:?} {:?} {:?}",
                    body.seed,
                    body.role,
                    villager.seed,
                    villager.role,
                    villager.wardrobe().hat,
                    villager.on_watch().then(|| villager.cloaked().hat),
                )
                .as_bytes(),
            );
        hasher.finalize().to_hex().to_string()
    };
    let clothes_key = |villager: &Villager| {
        let body = villager.body_of();
        let mut hasher = blake3::Hasher::new();
        hasher
            .update(versions.as_bytes())
            .update(pack_hash.as_bytes())
            .update(
                format!(
                    "{} {:?} {} {:?} {detail:?} {:?} {:?}",
                    body.seed,
                    body.role,
                    villager.seed,
                    villager.role,
                    villager.on_watch().then(|| body.watch_cloak()),
                    villager.wardrobe(),
                )
                .as_bytes(),
            );
        hasher.finalize().to_hex().to_string()
    };
    let size = |file: &Path| -> Result<usize> {
        Ok(usize::try_from(fs::metadata(file)?.len()).unwrap_or(usize::MAX))
    };
    let there = |name: &str| {
        directory.join(name).exists()
            && bc_directory
                .as_ref()
                .is_none_or(|bc| bc.join(name).exists())
    };
    let recipes_of = |villager: &Villager| {
        let mut names = vec![format!("{}.{PERSON_EXTENSION}", villager.name)];
        if villager.on_watch() {
            names.push(format!("{}{STORM}.{PERSON_EXTENSION}", villager.name));
        }
        names
    };
    // The garments a villager's recipes name, when every recipe is there and reads.
    let worn_by = |villager: &Villager| -> Option<Vec<String>> {
        let mut worn = Vec::new();
        for recipe in recipes_of(villager) {
            let bytes = fs::read(directory.join(recipe)).ok()?;
            worn.extend(PersonRecipe::from_bytes(&bytes).ok()?.garments);
        }
        Some(worn)
    };

    let mut result = CookedPeople::default();
    let mut jobs = Vec::new();
    for (owner, on) in &bodies {
        let name = body_file(owner.name);
        let key_file = directory.join(format!("{name}.key"));
        if there(&name)
            && fs::read_to_string(&key_file).is_ok_and(|found| found == body_key(owner, on))
        {
            result.kept += 1;
        } else {
            jobs.push(Job::Body(owner, on.as_slice()));
        }
    }
    for villager in cast.villagers {
        let name = head_file(villager.name);
        let key_file = directory.join(format!("{name}.key"));
        if there(&name)
            && fs::read_to_string(&key_file).is_ok_and(|found| found == head_key(villager))
        {
            result.kept += 1;
        } else {
            jobs.push(Job::Head(villager));
        }
    }
    for villager in cast.villagers {
        let key_file = directory.join(format!("{}.key", villager.name));
        let kept = fs::read_to_string(&key_file).is_ok_and(|found| found == clothes_key(villager))
            && recipes_of(villager).iter().all(|recipe| there(recipe))
            && worn_by(villager).is_some_and(|worn| worn.iter().all(|garment| there(garment)));
        if kept {
            result.kept += 1;
        } else {
            jobs.push(Job::Clothes(villager));
        }
    }

    if !jobs.is_empty() {
        let pack = decode_body_pack(&pack_bytes).context("the body pack did not decode")?;
        // Each bake takes one thread: the step's budget is spent on people cooked side by
        // side, never on a bake fanning out inside one of them.
        let workshop = PeopleWorkshop::new(pack, detail).with_threads(NonZeroUsize::MIN);
        let cook_one = |job: Job| -> Result<Cooked> {
            match job {
                Job::Body(owner, on) => {
                    let person = cast_person(owner.seed, owner.role);
                    let wanted = body_takes(on);
                    let given: Vec<(Retarget, &Motion)> = takes
                        .iter()
                        .filter(|(name, ..)| wanted.contains(name))
                        .map(|(_, how, motion, _)| (how.clone(), motion))
                        .collect();
                    let body = workshop
                        .cook_body(&person.spec, &given)
                        .with_context(|| format!("the body of `{}`", owner.name))?;
                    let bc = block_compressed_body(&body)?;
                    Ok(Cooked::Body {
                        owner: owner.name,
                        fit: body.fit(),
                        file: (body_file(owner.name), body.to_bytes()?, bc),
                    })
                }
                Job::Head(villager) => {
                    let body = cast_person(villager.body_of().seed, villager.body_of().role);
                    let person = cast_person(villager.seed, villager.role);
                    let head = workshop
                        .cook_head(
                            &body.spec,
                            &person.spec,
                            person.hair,
                            &villager.hair_clips(&workshop)?,
                        )
                        .with_context(|| format!("the head of `{}`", villager.name))?;
                    let bc = block_compressed_head(&head)?;
                    Ok(Cooked::Head {
                        villager,
                        fits: head.fits,
                        file: (head_file(villager.name), head.to_bytes()?, bc),
                    })
                }
                Job::Clothes(villager) => {
                    let body = villager.body_of();
                    let spec = cast_person(body.seed, body.role).spec;
                    // Each garment with the wardrobe it was cut in, which names its file.
                    let cook = |wardrobe: WardrobeSpec,
                                keep: &dyn Fn(&CookedGarment) -> bool|
                     -> Result<Vec<(CookedGarment, WardrobeSpec)>> {
                        Ok(workshop
                            .cook_garments(&spec, &wardrobe)
                            .with_context(|| format!("the clothes of `{}`", villager.name))?
                            .into_iter()
                            .filter(|garment| keep(garment))
                            .map(|garment| (garment, wardrobe.clone()))
                            .collect())
                    };
                    let mut outfits = vec![(
                        villager.name.to_owned(),
                        cook(villager.wardrobe(), &|_| true)?,
                    )];
                    if villager.on_watch() {
                        // Their clothes as cut under a cloak, and the watch's cloak, cut once
                        // for the body over the coat of the one whose body it is.
                        let mut storm = cook(villager.cloaked(), &|g| g.slot != "cloak")?;
                        storm.extend(cook(body.watch_cloak(), &|g| g.slot == "cloak")?);
                        outfits.push((format!("{}{STORM}", villager.name), storm));
                    }
                    let mut files: Vec<File> = Vec::new();
                    let mut cut: Vec<(CookedGarment, String)> = Vec::new();
                    let mut fits = None;
                    for (name, garments) in outfits {
                        let mut recipe = PersonRecipe {
                            body: body_file(body.name),
                            head: Some(head_file(villager.name)),
                            garments: Vec::new(),
                        };
                        for (garment, cut_in) in garments {
                            if fits.is_some_and(|fits| fits != garment.fits) {
                                bail!("the clothes of `{}` fit two bodies", villager.name);
                            }
                            fits = Some(garment.fits);
                            // A garment cut the same under a cloak and without one is one file.
                            if let Some((_, file)) = cut.iter().find(|(known, _)| *known == garment)
                            {
                                recipe.garments.push(file.clone());
                                continue;
                            }
                            let file = garment_file(body.name, &garment, &cut_in);
                            recipe.garments.push(file.clone());
                            let bc = block_compressed_garment(&garment)?;
                            files.push((file.clone(), garment.to_bytes()?, bc));
                            cut.push((garment, file));
                        }
                        let bytes = recipe.to_bytes()?;
                        files.push((
                            format!("{name}.{PERSON_EXTENSION}"),
                            bytes.clone(),
                            bc_directory.is_some().then_some(bytes),
                        ));
                    }
                    Ok(Cooked::Clothes {
                        villager,
                        fits: fits.unwrap_or_default(),
                        files,
                    })
                }
            }
        };
        let cooked = on_cook_threads("people-cook", &jobs, budget(threads), |job| cook_one(*job))?;
        let mut fits_of = std::collections::BTreeMap::new();
        let mut clothes = Vec::new();
        let mut heads = Vec::new();
        for cooked in cooked {
            match cooked? {
                Cooked::Body { owner, fit, file } => {
                    write_file(&directory, bc_directory.as_deref(), &file, &mut result)?;
                    let key = bodies
                        .iter()
                        .find(|(known, _)| known.name == owner)
                        .map(|(owner, on)| body_key(owner, on))
                        .unwrap_or_default();
                    fs::write(directory.join(format!("{}.key", file.0)), key)?;
                    fits_of.insert(owner, fit);
                }
                Cooked::Head {
                    villager,
                    fits,
                    file,
                } => heads.push((villager, fits, vec![file], head_key(villager), "head")),
                Cooked::Clothes {
                    villager,
                    fits,
                    files,
                } => clothes.push((villager, fits, files, clothes_key(villager), "clothes")),
            }
        }
        for (villager, fits, files, key, what) in heads.into_iter().chain(clothes) {
            let fit = if let Some(fit) = fits_of.get(villager.body) {
                *fit
            } else {
                let file = directory.join(body_file(villager.body));
                CookedBody::from_bytes(&fs::read(&file)?)
                    .with_context(|| file.display().to_string())?
                    .fit()
            };
            if fit != fits {
                bail!(
                    "the {what} of `{}` fit another body than `{}`",
                    villager.name,
                    villager.body
                );
            }
            for file in &files {
                write_file(&directory, bc_directory.as_deref(), file, &mut result)?;
            }
            let key_file = if what == "head" {
                format!("{}.key", head_file(villager.name))
            } else {
                format!("{}.key", villager.name)
            };
            fs::write(directory.join(key_file), key)?;
        }
    }

    // Every file the recipes name, each counted once, and none that no recipe names.
    let mut named = BTreeSet::new();
    for villager in cast.villagers {
        named.extend(recipes_of(villager));
        named.insert(body_file(villager.body));
        named.insert(head_file(villager.name));
        named.extend(worn_by(villager).context("a recipe did not read back")?);
    }
    for name in &named {
        result.bytes += size(&directory.join(name))?;
        if let Some(bc) = &bc_directory {
            result.bc_bytes += size(&bc.join(name))?;
        }
    }
    for directory in std::iter::once(&directory).chain(bc_directory.as_ref()) {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            let stale = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| stale(name, &named, cast));
            if stale {
                fs::remove_file(&path)?;
            }
        }
    }
    Ok(result)
}

/// Whether `name` is a file of the people's this step wrote and no recipe names any more:
/// a body, a head, a garment or a recipe nobody has, or the key of one; or the key of the
/// clothes of somebody who no longer lives here.
fn stale(name: &str, named: &BTreeSet<String>, cast: &Cast) -> bool {
    let cooked = [
        BODY_EXTENSION,
        HEAD_EXTENSION,
        GARMENT_EXTENSION,
        PERSON_EXTENSION,
    ];
    let of_kind = |name: &str| {
        Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| cooked.contains(&extension))
    };
    if let Some(keyed) = name.strip_suffix(".key") {
        if of_kind(keyed) {
            return !named.contains(keyed);
        }
        return !cast.villagers.iter().any(|villager| villager.name == keyed);
    }
    of_kind(name) && !named.contains(name)
}

/// Writes a file under the people's directory, and its block-compressed copy beside it.
fn write_file(
    directory: &Path,
    bc_directory: Option<&Path>,
    (name, bytes, bc): &File,
    result: &mut CookedPeople,
) -> Result<()> {
    let file = directory.join(name);
    fs::write(&file, bytes)?;
    if let (Some(bc_directory), Some(bc)) = (bc_directory, bc) {
        fs::write(bc_directory.join(name), bc)?;
    }
    result.written.push(file);
    Ok(())
}

/// A take as the cook wants it: its name, how it is retargeted, its motion, and a hash of
/// the two files it was read from.
type ReadTake = (&'static str, Retarget, Motion, blake3::Hash);

/// Reads every take a villager of `cast` is given, each once.
fn read_takes(cast: &Cast, source: &Path) -> Result<Vec<ReadTake>> {
    let mut names: Vec<&str> = cast.villagers.iter().flat_map(Villager::takes).collect();
    names.sort_unstable();
    names.dedup();
    let mut takes = Vec::new();
    let mut follows = Vec::new();
    for name in names {
        let sidecar = fs::read(source.join(format!("motion/{name}.json")))
            .with_context(|| format!("the sidecar of the take `{name}`"))?;
        let take: Take = serde_json::from_slice(&sidecar)
            .with_context(|| format!("the sidecar of the take `{name}`"))?;
        let cut_from = take.from.as_deref().unwrap_or(name);
        let npz = fs::read(source.join(format!("motion/{cut_from}.npz")))
            .with_context(|| format!("the take `{cut_from}`"))?;
        let motion =
            Motion::from_npz(&npz).with_context(|| format!("the take `{name}` did not read"))?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(&sidecar).update(&npz);
        takes.push((name, Retarget::from(&take), motion, hasher.finalize()));
        follows.push(take.follows);
    }
    // A take that follows another is placed by where that one ends, once that one is
    // placed, and is cooked again whenever it changes.
    let mut placed: Vec<bool> = follows.iter().map(Option::is_none).collect();
    while placed.contains(&false) {
        let mut moved = false;
        for index in 0..takes.len() {
            let Some(after) = follows[index].as_deref().filter(|_| !placed[index]) else {
                continue;
            };
            let Some(other) = takes.iter().position(|(name, ..)| *name == after) else {
                bail!(
                    "the take `{}` follows `{after}`, which nobody is given",
                    takes[index].0
                );
            };
            if !placed[other] {
                continue;
            }
            let (_, after_how, after_motion, after_hash) = &takes[other];
            let shift = ashlar_people_bake::anim::following(
                &takes[index].2,
                &takes[index].1,
                after_motion,
                after_how,
            )
            .with_context(|| format!("the take `{after}` keeps no frames"))?;
            let after_hash = *after_hash;
            let (_, how, _, hash) = &mut takes[index];
            how.shift = shift;
            *hash = blake3::Hasher::new()
                .update(hash.as_bytes())
                .update(after_hash.as_bytes())
                .finalize();
            placed[index] = true;
            moved = true;
        }
        anyhow::ensure!(moved, "the takes follow one another round in a ring");
    }
    Ok(takes)
}

/// The body's file with BC7 maps, in a build that has the encoder.
#[cfg(feature = "bc")]
fn block_compressed_body(body: &CookedBody) -> Result<Option<Vec<u8>>> {
    let drawn = ashlar_people_bake::block_compressed(&body.drawn, NonZeroUsize::MIN)?;
    Ok(Some(
        CookedBody {
            drawn,
            ..body.clone()
        }
        .to_bytes()?,
    ))
}

/// The head's file with BC7 maps, in a build that has the encoder.
#[cfg(feature = "bc")]
fn block_compressed_head(head: &CookedHead) -> Result<Option<Vec<u8>>> {
    let drawn = ashlar_people_bake::block_compressed(&head.drawn, NonZeroUsize::MIN)?;
    Ok(Some(
        CookedHead {
            drawn,
            ..head.clone()
        }
        .to_bytes()?,
    ))
}

/// The garment's file with BC7 maps, in a build that has the encoder.
#[cfg(feature = "bc")]
fn block_compressed_garment(garment: &CookedGarment) -> Result<Option<Vec<u8>>> {
    let drawn = ashlar_people_bake::block_compressed(&garment.drawn, NonZeroUsize::MIN)?;
    Ok(Some(
        CookedGarment {
            drawn,
            ..garment.clone()
        }
        .to_bytes()?,
    ))
}

/// No encoder in this build, so no second copy.
#[cfg(not(feature = "bc"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature as the build with the encoder, where writing can fail"
)]
fn block_compressed_body(_body: &CookedBody) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

/// No encoder in this build, so no second copy.
#[cfg(not(feature = "bc"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature as the build with the encoder, where writing can fail"
)]
fn block_compressed_head(_head: &CookedHead) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

/// No encoder in this build, so no second copy.
#[cfg(not(feature = "bc"))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the same signature as the build with the encoder, where writing can fail"
)]
fn block_compressed_garment(_garment: &CookedGarment) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_has_a_body_and_two_pairs_share_one() {
        for villager in &VILLAGERS {
            assert_eq!(
                villager.body_of().body,
                villager.body_of().name,
                "a body of their own"
            );
        }
        let shared: Vec<_> = bodies(&HAMLET)
            .into_iter()
            .filter(|(_, on)| on.len() > 1)
            .map(|(owner, on)| (owner.name, on.iter().map(|v| v.name).collect::<Vec<_>>()))
            .collect();
        assert_eq!(
            shared,
            [
                ("road-guard", vec!["road-guard", "night-guard"]),
                ("green-farmer", vec!["green-farmer", "field-hand"]),
            ]
        );
        for (_, on) in bodies(&HAMLET).into_iter().chain(bodies(&STATION)) {
            assert!(
                on.iter()
                    .all(|villager| villager.on_watch() == on[0].on_watch())
            );
        }
    }

    #[test]
    fn every_villager_has_a_name_of_their_own_and_a_stand_to_fall_back_on() {
        let mut names: Vec<&str> = VILLAGERS.iter().chain(&CREW).map(|v| v.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), VILLAGERS.len() + CREW.len());
        for villager in VILLAGERS.iter().chain(&CREW) {
            assert!(
                villager.takes().contains(&"idle"),
                "{} cannot stand",
                villager.name
            );
        }
    }

    #[test]
    fn every_take_a_villager_is_given_is_in_the_repository() {
        for villager in VILLAGERS.iter().chain(&CREW) {
            for take in villager.takes() {
                let sidecar = Path::new(SOURCE).join(format!("motion/{take}.json"));
                let read: Take =
                    serde_json::from_slice(&fs::read(&sidecar).unwrap_or_else(|_| {
                        panic!("{} wants {}", villager.name, sidecar.display())
                    }))
                    .expect("a sidecar");
                let cut_from = read.from.as_deref().unwrap_or(take);
                let path = Path::new(SOURCE).join(format!("motion/{cut_from}.npz"));
                assert!(path.exists(), "{} wants {}", villager.name, path.display());
            }
        }
    }

    #[test]
    fn a_file_no_recipe_names_is_stale_and_so_is_its_key() {
        let named: BTreeSet<String> = ["road-guard.body", "night-guard.head", "night-guard.person"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert!(
            stale("night-guard.body", &named, &HAMLET),
            "he moved to his brother's"
        );
        assert!(stale("night-guard.body.key", &named, &HAMLET));
        assert!(!stale("road-guard.body", &named, &HAMLET));
        assert!(!stale("road-guard.body.key", &named, &HAMLET));
        assert!(!stale("night-guard.head.key", &named, &HAMLET));
        assert!(
            !stale("night-guard.key", &named, &HAMLET),
            "his clothes' key"
        );
        assert!(stale("nobody.key", &named, &HAMLET));
        assert!(stale("road-guard.torso.0a1b2c3d.garment", &named, &HAMLET));
        assert!(
            !stale("hamlet.village.ron", &named, &HAMLET),
            "not a person's"
        );
    }

    #[test]
    fn half_maps_are_half_the_side_and_nothing_else_changes() {
        let (full, half) = (PeopleMaps::Full.detail(), PeopleMaps::Half.detail());
        assert_eq!(full, PeopleDetail::STREET);
        assert_eq!(
            [half.skin, half.eye, half.hair, half.cards, half.garments],
            [512, 128, 128, 256, 128]
        );
        assert_eq!(
            PeopleDetail {
                skin: full.skin,
                eye: full.eye,
                hair: full.hair,
                cards: full.cards,
                garments: full.garments,
                ..half
            },
            full
        );
        for maps in [PeopleMaps::Full, PeopleMaps::Half] {
            assert_eq!(PeopleMaps::parse(maps.name()), Some(maps));
        }
        assert_eq!(PeopleMaps::parse("quarter"), None);
    }

    #[test]
    fn without_the_body_pack_no_people_are_cooked_and_the_step_says_why() {
        let nowhere = std::env::temp_dir().join("ashlar-no-such-people-source");
        let assets = std::env::temp_dir().join("ashlar-no-such-people-assets");
        let cooked = cook(&assets, &nowhere, 1, PeopleMaps::Full, &[])
            .expect("a missing pack is not an error");
        assert_eq!(cooked.written, Vec::<PathBuf>::new());
        assert!(cooked.skipped.is_some_and(|why| why.contains("pack-anny")));
    }

    #[cfg(not(feature = "bc"))]
    #[test]
    fn plain_cook_removes_stale_bc_directory() {
        let root =
            std::env::temp_dir().join(format!("ashlar-people-stale-bc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bc_dir = root.join(PEOPLE_BC_DIR);
        fs::create_dir_all(&bc_dir).expect("create stale bc dir");
        fs::write(bc_dir.join("stale.person"), b"\x00\xffstale").expect("write stale file");

        let pack_path = Path::new(SOURCE).join("canonical.bodypack");
        if pack_path.exists() {
            // Test with an empty cast so it completes instantaneously without cooking villagers.
            let empty_cast = Cast {
                villagers: &[],
                dir: PEOPLE_DIR,
                bc_dir: PEOPLE_BC_DIR,
            };
            cook_files(&empty_cast, &root, Path::new(SOURCE), 1, PeopleMaps::Full)
                .expect("cook empty cast");
            assert!(
                !bc_dir.exists(),
                "stale people-bc directory must be removed when `bc` feature is off"
            );
        }
        let _ = fs::remove_dir_all(&root);
    }
}
