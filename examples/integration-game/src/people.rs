//! People in the settlement and on the station, and what they do all day.
//!
//! The content step cooks each person to a `.person` recipe, a `.body`, their `.head` and
//! the `.garment` files they wear, and writes the village they live in: its places, the
//! ways between them, and each person's home, work and routine.
//! This module loads both. `ashlar-people-life-bevy` plans every person's day ahead from
//! the village, and each frame puts a person where their plan has them at the hour the
//! sky's clock shows, in the clip that goes with what they are doing.
//!
//! What is this game's, and is here: which files are loaded, a storm that sends people
//! home and puts a cloak on the watch, the street lamps the watchman sees to, how high the ground is under a person,
//! the player as somebody people stop for and look at, a person's capsule for the
//! walker, and what a person says when asked. How much a person far off costs, their
//! shadow included, is the library's levels of detail.
//!
//! The station's crew are loaded the same way from `station/people`, and stand on its
//! deck. The storm, the lamps and the staged scene are the settlement's.
//!
//! Without the files, because the content step had no body pack to make people from,
//! the street is empty and the game says so once.

use ashlar_bevy::prelude::{AshlarBuilding, AshlarThing, MapCopy};
use ashlar_people_bevy::{
    AshlarPeoplePlugin, Dressing, DrivePeople, Outfit, PeopleGround, PeopleGroundPlugin,
    PeopleInteriorLightShare, PeopleLevels, PersonAsset, PersonBuild, PersonDrive, PersonFailed,
    PersonFile, PersonLevel, PersonNear, PersonPart, PersonSpawned, PresenceSettings,
};
use ashlar_people_life_bevy::{
    CarryToolsPlugin, Footing, LifeClock, LifePlugin, LifeSettings, OpenDoorsPlugin, Presence,
    VillageAsset, VillageLife, Villager,
    life::{ActivityId, Life},
};
use bevy::{image::CompressedImageFormatSupport, light::NotShadowCaster, prelude::*};

pub use crate::crowd::Crowd;
use crate::{
    colliders::{Bystanders, Collisions, DECK_ABOVE, DECK_BELOW, Player},
    crowd,
    hud::{self, Loading},
    place::Place,
    sky::{DayCycle, Weather},
    walk::Shape,
};

/// How wide a person of [`PersonBuild::PERSON`]'s build is to the walker: the radius of the
/// capsule that stands for them. One wider or narrower has it as much wider or narrower.
const GIRTH: f32 = 0.26;
/// A person is spawned within this many metres of the camera, and taken away ten metres
/// further: the ground under them is known within about a hundred, and nobody is shown
/// further off.
const NEAR: f32 = 90.0;
/// A person indoors this many seconds is taken away, and spawned again when they come
/// out, which takes a few frames.
const UNSEEN_FOR: f32 = 30.0;

/// People go in when the storm is this far in.
const STORM_IN: f32 = 0.4;
/// And come out again when it has fallen to this.
const STORM_OUT: f32 = 0.15;
/// Who stays out in it: somebody has to stand the watch.
const OUT_IN_ALL_WEATHERS: &str = "watchman";

/// Whether somebody of this `calling` stays out in a storm: the watch, by day and by night.
fn stays_out(calling: &str) -> bool {
    calling.ends_with(OUT_IN_ALL_WEATHERS)
}

/// The village's file, relative to the game's assets.
pub const VILLAGE: &str = "people/hamlet.village.ron";

/// Where a place's people are, relative to the game's assets: their recipes, the copy
/// with BC7 maps, and the village they live in.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Files {
    /// The recipes and what they name.
    pub dir: &'static str,
    /// The same with BC7 maps.
    pub bc_dir: &'static str,
    /// The village's file.
    pub village: &'static str,
}

impl Files {
    /// The files of the people of `place`.
    #[must_use]
    pub const fn of(place: Place) -> Self {
        match place {
            Place::Settlement => Self {
                dir: "people",
                bc_dir: "people-bc",
                village: VILLAGE,
            },
            Place::Station => Self {
                dir: "station/people",
                bc_dir: "station/people-bc",
                village: "station/people/station.village.ron",
            },
            Place::Metropolis => Self {
                dir: "metropolis/people",
                bc_dir: "metropolis/people-bc",
                village: "metropolis/people/metropolis.village.ron",
            },
        }
    }

    /// The path to the recipe of the person called `name`, with BC7 maps or plain.
    #[must_use]
    pub fn recipe(&self, name: &str, compressed: bool) -> String {
        let dir = if compressed { self.bc_dir } else { self.dir };
        format!("{dir}/{name}.person")
    }
}

/// The clip a person runs in.
pub const RUN: &str = "jog";

/// How the settlement's people are driven: the library's table of clips, and the
/// content step's run.
#[must_use]
pub fn settings() -> LifeSettings {
    LifeSettings {
        run: RUN.to_owned(),
        ..LifeSettings::default()
    }
}

/// The game's path to a person's cooked recipe, relative to its assets.
#[must_use]
pub fn asset_path(name: &str) -> String {
    format!("people/{name}.person")
}

/// The path to the copy of a person's recipe whose body, head and garments have BC7 maps, where
/// the content step was built with `bc` and wrote one.
#[must_use]
pub fn bc_asset_path(name: &str) -> String {
    format!("people-bc/{name}.person")
}

/// What the name of a person's recipe for a storm ends in, after their own name.
pub const STORM: &str = "@storm";

/// On somebody who stays out in a storm and has clothes for it: the path of their recipe
/// for one, and the recipe while they are spawned. A watchman far off holds nothing.
#[derive(Component, Clone, Debug)]
struct StormClothes {
    path: String,
    recipe: Option<Handle<PersonAsset>>,
}

impl StormClothes {
    fn at(path: String) -> Self {
        Self { path, recipe: None }
    }
}

/// Whether everybody with clothes for a storm wears what the weather asks.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct DressedForWeather(bool);

/// On a person whose file was asked for with block-compressed maps. If that file does
/// not load, [`fall_back_to_plain`] asks for the plain one.
#[derive(Component, Clone, Copy, Debug)]
struct BlockCompressedCopy;

/// The village's file, and the storm.
#[derive(Resource, Default)]
pub struct Hamlet {
    file: Option<Handle<VillageAsset>>,
    /// Whether the file was looked for and found wanting, so nobody is waited for.
    empty: bool,
    /// Whether a storm has people indoors.
    storm: bool,
}

/// What is said of a person to a player who asks: "The smallholder is hoeing at the
/// field. The well next."
#[must_use]
pub fn said(villager: &Villager) -> String {
    let about = format!("The {} is {}.", villager.calling, villager.about);
    let Some(then) = &villager.then else {
        return about;
    };
    let mut then = then.clone();
    if let Some(first) = then.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!("{about} {then} next.")
}

/// What a label calls a person: "Smallholder".
#[must_use]
pub fn title(villager: &Villager) -> String {
    let mut title = villager.calling.clone();
    if let Some(first) = title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    title
}

/// The ground a person stands on is the walker's: the terrain, or the floor where there
/// is one, a doorstep, a porch, a hall. It is known only near the player, and further
/// off a person is not drawn. A bench is not a floor: one who gets up from it does not
/// step up onto its seat or its legs on their way.
impl Footing for Collisions {
    fn height(&self, at: Vec2, doing: &ActivityId) -> Option<f32> {
        let Some(earth) = self.0.ground_at(at.x, at.y) else {
            return deck_at(&self.0, at);
        };
        // One who sits is on the seat, and the seat is not the floor.
        if doing.is("sit") {
            return Some(earth);
        }
        let bench = |(instance, _): &(String, String)| instance.contains("bench");
        Some(
            self.0
                .floor_near_but(at.x, at.y, earth, &bench)
                .unwrap_or(earth),
        )
    }
}

/// The ground a person's foot stands on, for their feet: the floor near the height they
/// stand at, a step, a doorstep, the deck, or the terrain with its slope. A bench is not a
/// floor here either, and a table over a foot is not met: the floor is looked for from a
/// little over a step above where the person stands.
impl PeopleGround for Collisions {
    fn ground(&self, at: Vec3) -> Option<(f32, Vec3)> {
        let bench = |(instance, _): &(String, String)| instance.contains("bench");
        let floor = self.0.floor_near_but(at.x, at.z, at.y - 0.85, &bench)?;
        let earth = |x: f32, z: f32| self.0.ground_at(x, z);
        let normal = match earth(at.x, at.z) {
            Some(ground) if (ground - floor).abs() < 0.01 => {
                const D: f32 = 0.05;
                let across =
                    |a: Option<f32>, b: Option<f32>| a.unwrap_or(ground) - b.unwrap_or(ground);
                let dx = across(earth(at.x + D, at.z), earth(at.x - D, at.z));
                let dz = across(earth(at.x, at.z + D), earth(at.x, at.z - D));
                Vec3::new(-dx, 2.0 * D, -dz).normalize_or(Vec3::Y)
            }
            _ => Vec3::Y,
        };
        Some((floor, normal))
    }
}

/// The floor of a place with no ground under it, at `at`: the deck, or the top of what is
/// laid on it there, a grating, within a few centimetres of it; `None` where nothing of the
/// place has come in under the feet yet.
pub(crate) fn deck_at(world: &crate::walk::CollisionWorld, at: Vec2) -> Option<f32> {
    let deck = world.deck()?;
    if !world.anything_below(at.x, deck + DECK_ABOVE, at.y, DECK_ABOVE + DECK_BELOW) {
        return None;
    }
    let rise = world.deck_rise();
    Some(
        world
            .floor_near(at.x, at.y, deck + rise)
            .filter(|top| (deck - DECK_ABOVE..=deck + rise + DECK_ABOVE).contains(top))
            .unwrap_or(deck),
    )
}

/// Whether a door is one people open as they come to it: not the airlock's, which is only
/// ever cycled from its panel.
fn passed_through(id: &str) -> bool {
    !id.contains("door-airlock-")
}

/// How much of the rooms' bounce the place's people take. Everybody on the station is
/// indoors, in the light its rooms' walls have. The settlement's people are out of doors,
/// where the sky's ambient lights them, and indoors out of sight, so they take none.
fn interior_share(place: Place) -> PeopleInteriorLightShare {
    match place {
        Place::Station => PeopleInteriorLightShare(1.0),
        Place::Settlement | Place::Metropolis => PeopleInteriorLightShare(0.0),
    }
}

/// Adds the place's people.
pub fn plugin(app: &mut App) {
    if !app.world().contains_resource::<PresenceSettings>() {
        app.insert_resource(near(NEAR));
    }
    let place = app
        .world()
        .get_resource::<Place>()
        .copied()
        .unwrap_or_default();
    app.insert_resource(Files::of(place));
    // Staged scenes work on both the settlement and the orbital station.
    app.add_plugins(crate::scenes::plugin);
    app.insert_resource(interior_share(place));
    app.add_plugins((
        AshlarPeoplePlugin,
        PeopleGroundPlugin::<Collisions>::default(),
        LifePlugin::<Collisions>::new(settings()),
        OpenDoorsPlugin {
            passes: passed_through,
            ..OpenDoorsPlugin::default()
        },
        CarryToolsPlugin::default(),
    ))
    .configure_sets(
        Update,
        DrivePeople::Write.after(crate::colliders::drive_walker),
    )
    .init_resource::<Bystanders>()
    .init_resource::<Hamlet>()
    .init_resource::<LampsTended>()
    .insert_resource(DressedForWeather(place != Place::Settlement))
    .add_systems(Startup, call_village)
    .add_systems(
        Update,
        (
            call_people,
            fall_back_to_plain,
            ask_for_those_at_hand_first.after(hold_loading),
            hold_loading
                .after(hud::check_loading)
                .before(crate::colliders::drive_walker),
            (keep_time, notice_the_player)
                .chain()
                .after(crate::colliders::drive_walker)
                .before(DrivePeople::Write),
            crowd::drive_crowd.in_set(DrivePeople::Write),
            stand_in_the_way.after(DrivePeople::Apply),
        ),
    );
    // Storm shelter, watch cloaks, and street lamps are settlement-only systems.
    if place == Place::Settlement {
        app.add_systems(
            Update,
            (
                tend_lamps.before(crate::lights::light_streets),
                shutter_lamps.after(tend_lamps),
                (weather, dress_for_weather)
                    .chain()
                    .after(notice_the_player)
                    .before(DrivePeople::Write),
            ),
        );
    }
    app.add_systems(
        PostUpdate,
        count_people.after(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
    );
}

/// Asks for the village's file. Natively the file is there or not, and asking first
/// keeps the asset server from logging a missing one; in a browser a request is the
/// only way to know.
fn call_village(mut hamlet: ResMut<Hamlet>, assets: Res<AssetServer>, files: Res<Files>) {
    let village = files.village;
    if cfg!(not(target_arch = "wasm32"))
        && !std::path::Path::new(crate::ASSETS).join(village).exists()
    {
        info!("people: none; the content step wrote no {village}");
        hamlet.empty = true;
        return;
    }
    hamlet.file = Some(assets.load(village));
}

/// Once the village has loaded, plans its life and asks for every resident's file. Each
/// person stays out of sight until their day places them.
///
/// An adapter that samples BC gets the copy with BC7 maps, a quarter the size on disk
/// and on the GPU, where the content step wrote one.
fn call_people(
    mut commands: Commands,
    mut hamlet: ResMut<Hamlet>,
    mut village: ResMut<VillageLife>,
    villages: Res<Assets<VillageAsset>>,
    assets: Res<AssetServer>,
    support: Option<Res<CompressedImageFormatSupport>>,
    (crowd, model, files, place): (
        Option<Res<Crowd>>,
        Option<Res<crowd::Model>>,
        Res<Files>,
        Res<Place>,
    ),
) {
    if village.0.is_some() || hamlet.empty {
        return;
    }
    let Some(file) = hamlet.file.clone() else {
        return;
    };
    let Some(cooked) = villages.get(&file) else {
        if assets.load_state(&file).is_failed() {
            warn!("people: none; {} did not load", files.village);
            hamlet.empty = true;
        }
        return;
    };
    let mut cooked_village = cooked.0.clone();
    if *place == Place::Metropolis {
        crate::city::second_wait_spots(&mut cooked_village);
    }
    let life = match Life::new(cooked_village) {
        Ok(life) => life,
        Err(error) => {
            warn!("people: none; {}: {error}", files.village);
            hamlet.empty = true;
            return;
        }
    };
    let (names, callings): (Vec<String>, Vec<String>) = life
        .village()
        .residents
        .iter()
        .map(|resident| (resident.name.clone(), resident.calling.clone()))
        .unzip();
    let compressed = MapCopy::BlockCompressed.samplable(support.as_deref())
        && (cfg!(target_arch = "wasm32")
            || names.iter().all(|name| {
                std::path::Path::new(crate::ASSETS)
                    .join(files.recipe(name, true))
                    .exists()
            }));
    info!(
        "people: {} from {}",
        names.len(),
        if compressed { files.bc_dir } else { files.dir }
    );
    let path_of = |name: &str| files.recipe(name, compressed);
    // The crowd, when there is one, is the residents' recipes again, taken in turn; and a
    // model, when there is one, a resident's recipe again where it was asked for.
    let extras = (0..crowd.map_or(0, |crowd| crowd.0))
        .map(|index| {
            (
                names[index % names.len()].clone(),
                crowd::place_in(index, *place),
            )
        })
        .chain(model.map(|model| (model.name.clone(), model.extra())));
    for (name, extra) in extras {
        let name = &name;
        let mut person = commands.spawn((
            Name::new(name.clone()),
            PersonNear::new(path_of(name)),
            Transform::from_xyz(0.0, -1000.0, 0.0),
            Visibility::Hidden,
            extra,
            PersonDrive::default(),
        ));
        if compressed {
            person.insert(BlockCompressedCopy);
        }
    }
    for (index, (name, calling)) in names.into_iter().zip(callings).enumerate() {
        let path = path_of(&name);
        let storm = format!("{}{STORM}.person", path.trim_end_matches(".person"));
        let has_storm_clothes = stays_out(&calling)
            && (cfg!(target_arch = "wasm32")
                || std::path::Path::new(crate::ASSETS).join(&storm).exists());
        let mut person = commands.spawn((
            Name::new(name),
            PersonNear::new(path),
            Transform::from_xyz(0.0, -1000.0, 0.0),
            Visibility::Hidden,
            Villager::new(index, calling),
        ));
        if compressed {
            person.insert(BlockCompressedCopy);
        }
        if has_storm_clothes {
            person.insert(StormClothes::at(storm));
        }
    }
    village.0 = Some(life);
}

/// Asks for the plain file of a person whose block-compressed one did not load.
fn fall_back_to_plain(
    mut commands: Commands,
    mut failed: Query<
        (Entity, &Name, &mut PersonNear),
        (With<PersonFailed>, With<BlockCompressedCopy>),
    >,
    files: Res<Files>,
) {
    for (entity, name, mut near) in &mut failed {
        near.recipe = files.recipe(name.as_str(), false).into();
        let mut person = commands.entity(entity);
        person.remove::<(PersonFailed, PersonFile, BlockCompressedCopy)>();
        let storm = files.recipe(&format!("{name}{STORM}"), false);
        if !cfg!(target_arch = "wasm32")
            && std::path::Path::new(crate::ASSETS).join(&storm).exists()
        {
            person.insert(StormClothes::at(storm));
        }
    }
}

/// While a browser's place is still coming in, people are asked for only within
/// [`Tier::people_waited_for`](crate::tier::Tier::people_waited_for) of the camera, so
/// the files of those far off do not share the connection with the place itself. Once
/// the loading screen has gone the distance is the run's own again, and the rest are
/// asked for and walk in as they arrive. The desktop's tier asks for everybody from the
/// start.
fn ask_for_those_at_hand_first(
    loading: Res<Loading>,
    tier: Option<Res<crate::tier::Tier>>,
    mut settings: ResMut<PresenceSettings>,
    mut own: Local<Option<PresenceSettings>>,
    mut done: Local<bool>,
) {
    let Some(within) = tier.and_then(|tier| tier.people_waited_for()) else {
        return;
    };
    if *done {
        return;
    }
    if loading.ready {
        if let Some(own) = own.take() {
            *settings = own;
        }
        *done = true;
    } else if own.is_none() && settings.within > within {
        *own = Some(settings.clone());
        *settings = PresenceSettings {
            within,
            beyond: within + 10.0,
            ..settings.clone()
        };
    }
}

/// The loading screen waits for the village and its people as it waits for the chunks,
/// and for the watch to be dressed for the weather.
fn hold_loading(
    hamlet: Res<Hamlet>,
    village: Res<VillageLife>,
    waiting: Query<&PersonNear, (Without<PersonSpawned>, Without<PersonFailed>)>,
    dressing: Query<(), (With<Villager>, With<Dressing>)>,
    dressed: Res<DressedForWeather>,
    mut loading: ResMut<Loading>,
) {
    let planning = village.0.is_none() && !hamlet.empty;
    let changing = !dressing.is_empty() || !dressed.0;
    // Those near are waited for; those far off are not spawned at all.
    let coming = waiting.iter().any(PersonNear::is_near);
    if loading.ready && (planning || coming || changing) {
        loading.ready = false;
    }
}

/// The village's clock is the sky's.
fn keep_time(day: Option<Res<DayCycle>>, mut clock: ResMut<LifeClock>) {
    let now = LifeClock {
        now: day.as_ref().map(|day| (day.day, day.hour)),
        running: day.as_ref().is_some_and(|day| day.running),
    };
    if *clock != now {
        *clock = now;
    }
}

/// A walker stops for the player, and a head turns to the player's eyes.
fn notice_the_player(players: Query<&Player>, mut presence: ResMut<Presence>) {
    let player = players.iter().next();
    let now = Presence {
        feet: player
            .map(|player| player.walker.feet)
            .into_iter()
            .collect(),
        eyes: player.map(|player| player.walker.feet + Vec3::Y * player.settings.height),
    };
    if *presence != now {
        *presence = now;
    }
}

/// A storm sends people home, and they come out when it has passed; those far off and not
/// spawned as well, so they are where the storm would have them when they come near. Between the two
/// levels nothing changes, so a storm that wavers does not have them in and out.
fn weather(
    weather: Option<Res<Weather>>,
    clock: Res<LifeClock>,
    mut hamlet: ResMut<Hamlet>,
    mut village: ResMut<VillageLife>,
    people: Query<&Villager>,
) {
    let (Some((day, hour)), Some(life)) = (clock.now, village.0.as_mut()) else {
        return;
    };
    let level = weather.map_or(0.0, |weather| weather.level);
    if level >= STORM_IN {
        hamlet.storm = true;
    } else if level <= STORM_OUT {
        hamlet.storm = false;
    }
    let now = life.time_of(day, hour);
    for villager in &people {
        let mine = villager.time(now);
        let sent = life.sent_home(villager.index);
        if hamlet.storm && !sent && !stays_out(&villager.calling) {
            life.send_home(villager.index, mine);
        } else if !hamlet.storm && sent {
            life.call_back(villager.index, mine);
        }
    }
}

/// Those who stay out in a storm put on the watch's cloak while it lasts, and take it
/// off when it has passed: their outfit is their storm recipe's garments, or their own.
/// The garments under the cloak that are the same in both stay on.
fn dress_for_weather(
    hamlet: Res<Hamlet>,
    recipes: Res<Assets<PersonAsset>>,
    server: Res<AssetServer>,
    mut people: Query<(
        &PersonNear,
        Option<&PersonFile>,
        &mut StormClothes,
        Option<&mut Outfit>,
        Has<PersonSpawned>,
        Has<PersonFailed>,
    )>,
    mut dressed: ResMut<DressedForWeather>,
) {
    let mut all = true;
    for (near, file, mut storm, outfit, spawned, failed) in &mut people {
        // The storm recipe is held while they are spawned, and not while they are away.
        if !spawned {
            if storm.recipe.is_some() {
                storm.recipe = None;
            }
            all &= !near.is_near() || failed;
            continue;
        }
        let path = storm.path.clone();
        let recipe = storm
            .recipe
            .get_or_insert_with(|| server.load(path))
            .clone();
        let (Some(file), Some(mut outfit)) = (file, outfit) else {
            continue;
        };
        let wanted = if hamlet.storm { &recipe } else { &file.0 };
        let Some(recipe) = recipes.get(wanted) else {
            // A storm recipe that did not load leaves them as they are.
            all &= server.load_state(wanted).is_failed();
            continue;
        };
        if outfit.0 != recipe.garments {
            outfit.0.clone_from(&recipe.garments);
        }
    }
    if dressed.0 != all {
        dressed.0 = all;
    }
}

/// People spawned within `within` metres of the camera and taken away ten metres further.
#[must_use]
pub fn near(within: f32) -> PresenceSettings {
    PresenceSettings {
        within,
        beyond: within + 10.0,
        unseen_for: UNSEEN_FOR,
        ..PresenceSettings::default()
    }
}

/// Levels that draw everybody at `level` whatever their distance, for a look at one.
#[must_use]
pub fn only_at(level: PersonLevel) -> PeopleLevels {
    // A person a pixel high is past every end; one ever so many pixels high is short of it.
    let (near, far) = (1.0, 1.0e9);
    let made = PeopleLevels::default();
    match level {
        PersonLevel::Street => PeopleLevels {
            street: near,
            mid: near,
            ..made
        },
        PersonLevel::Mid => PeopleLevels {
            street: far,
            mid: near,
            ..made
        },
        PersonLevel::Far => PeopleLevels {
            street: far,
            mid: far,
            ..made
        },
    }
}

/// What the people drew lately, for a run that times them: counted every
/// [`PeopleDrawn::EVERY`] frames, so the count costs the frame next to nothing.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeopleDrawn {
    /// People spawned.
    pub people: usize,
    /// Their meshes visible to some view, the camera's or a shadow's: each is a draw in
    /// the prepass and the main pass when the camera sees it, and one in each shadow
    /// cascade it falls in.
    pub meshes: usize,
    /// How many of those cast a shadow.
    pub casters: usize,
    /// The triangles of those meshes.
    pub triangles: usize,
    /// How many people have been spawned since the run began, coming back near included.
    pub came: usize,
    /// Frames since the last count.
    frames: u32,
}

impl PeopleDrawn {
    /// How many frames apart the counts are.
    pub const EVERY: u32 = 30;
}

/// Counts what the people draw, when a run times them and asked for the count.
fn count_people(
    drawn: Option<ResMut<PeopleDrawn>>,
    came: Query<(), Added<PersonSpawned>>,
    people: Query<Entity, With<PersonSpawned>>,
    children: Query<&Children>,
    parts: Query<(&PersonPart, &ViewVisibility, Has<NotShadowCaster>)>,
) {
    let Some(mut drawn) = drawn else {
        return;
    };
    drawn.came += came.iter().count();
    drawn.frames += 1;
    if drawn.frames < PeopleDrawn::EVERY {
        return;
    }
    let mut count = PeopleDrawn {
        came: drawn.came,
        ..PeopleDrawn::default()
    };
    for person in &people {
        count.people += 1;
        for part in children.iter_descendants(person) {
            let Ok((drawn, seen, shadowless)) = parts.get(part) else {
                continue;
            };
            if !seen.get() {
                continue;
            }
            count.meshes += 1;
            count.casters += usize::from(!shadowless);
            count.triangles += drawn.triangles as usize;
        }
    }
    *drawn = count;
}

/// To the walker a person in sight (villager or crowd extra) is a capsule from the shins to
/// the shoulders, a tenth of a metre under their eyes, as wide as their build.
#[allow(clippy::type_complexity)]
fn stand_in_the_way(
    mut bystanders: ResMut<Bystanders>,
    people: Query<
        (Entity, &Transform, &Visibility, Option<&PersonBuild>),
        Or<(With<Villager>, With<crate::crowd::Extra>)>,
    >,
) {
    bystanders.0.clear();
    for (person, transform, visibility, build) in &people {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let build = PersonBuild::or_person(build);
        let girth = (GIRTH + build.half_width - PersonBuild::PERSON.half_width).max(0.05);
        let feet = transform.translation;
        bystanders.0.push((
            person.to_bits(),
            Shape::Round {
                a: feet + Vec3::Y * (girth + 0.1),
                b: feet + Vec3::Y * (build.eyes - 0.1).max(girth + 0.1),
                radius: girth,
            },
        ));
    }
}

/// The street lamps somebody sees to, each where it stands as world `[x, z]` and whether
/// it is lit: seen to last in the evening, and not since.
///
/// A lamp nobody has seen to yet is not here, and is lit by the hour as every lamp was
/// before anybody lived here.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct LampsTended(pub Vec<(Vec2, bool)>);

/// Seconds from somebody's coming to a lamp to its being lit or put out.
const LAMP_REACHED: f64 = 2.5;

/// How far a lamp's post stands from the spot it is seen to from, metres.
const LAMP_REACH: f32 = 0.7;

/// Works out which lamps are lit from when each was last seen to.
fn tend_lamps(
    day: Option<Res<DayCycle>>,
    mut village: ResMut<VillageLife>,
    mut tended: ResMut<LampsTended>,
) {
    let (Some(day), Some(life)) = (day, village.0.as_mut()) else {
        return;
    };
    let now = life.time_of(day.day, day.hour);
    let tend_lamp = ActivityId::from("tend_lamp");
    let mut lamps = Vec::new();
    for place in 0..life.village().places.len() {
        let Some(spot) = life.village().places[place]
            .spots
            .iter()
            .find(|spot| spot.doing.contains(&tend_lamp))
            .cloned()
        else {
            continue;
        };
        let Ok(place) = u16::try_from(place) else {
            continue;
        };
        // Whoever has the lamp among their work sees to it.
        let keepers: Vec<usize> = (0..life.village().residents.len())
            .filter(|&resident| life.village().residents[resident].work.contains(&place))
            .collect();
        let mut last: Option<f64> = None;
        for keeper in keepers {
            if let Some((began, _)) = life.last_did(keeper, now, &tend_lamp, place) {
                last = Some(last.map_or(began, |last| last.max(began)));
            }
        }
        if let Some(began) = last {
            let post = Vec2::from(spot.at) + Vec2::from(spot.facing) * LAMP_REACH;
            // Seen to in the evening it is lit, and in the morning put out; and it
            // changes when the hand has had the time to get up to it.
            let evening = life.hour_at(began) >= 12.0;
            let reached = now >= began + LAMP_REACHED;
            lamps.push((post, evening == reached));
        }
    }
    if tended.0 != lamps {
        tended.0 = lamps;
    }
}

/// What a street lamp post is, as its file's metadata names it.
const LAMP_POST: &str = "lamp-post";

/// How a street lamp's dark file ends; its lit one ends without the `@out`.
pub const LAMP_OUT: &str = "@out.ashlar";

/// A lamp post's file with its lantern dark, or lit.
fn lamp_file(path: &str, out: bool) -> String {
    let lit = path.replace(LAMP_OUT, ".ashlar");
    if out {
        lit.replace(".ashlar", LAMP_OUT)
    } else {
        lit
    }
}

/// Puts a street lamp on its dark file while the one who sees to it has put it out, and
/// back on its lit one when they have lit it. A lamp nobody sees to stays as it was cooked.
///
/// The post is spawned again on the other file, as a lantern the player lights is.
#[allow(
    clippy::type_complexity,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn shutter_lamps(
    tended: Res<LampsTended>,
    server: Option<Res<AssetServer>>,
    posts: Query<(
        Entity,
        &AshlarBuilding,
        &Transform,
        &AshlarThing,
        &ChildOf,
        Option<&ashlar_bevy::anti_tiling::AshlarInstanceOverrides>,
    )>,
    roots: Query<&GlobalTransform>,
    mut commands: Commands,
) {
    let Some(server) = server else {
        return;
    };
    for (entity, building, transform, thing, parent, look) in &posts {
        if thing.kind != LAMP_POST {
            continue;
        }
        // Where it stands comes from its structure's root: a post spawned this frame
        // has no place in the world of its own yet.
        let Ok(root) = roots.get(parent.parent()) else {
            continue;
        };
        let at = root.transform_point(transform.translation).xz();
        let Some((_, lit)) = tended
            .0
            .iter()
            .find(|(post, _)| post.distance(at) < crate::lights::TENDED_WITHIN)
        else {
            continue;
        };
        let Some(path) = server.get_path(building.building.id()) else {
            continue;
        };
        let path = path.path().to_string_lossy().into_owned();
        let want = lamp_file(&path, !lit);
        if want == path {
            continue;
        }
        let mut post = commands.spawn((
            AshlarBuilding {
                building: server.load(want),
                materials: building.materials.clone(),
            },
            *transform,
            thing.clone(),
            Name::new(thing.id.clone()),
            ChildOf(parent.parent()),
        ));
        if let Some(look) = look {
            post.insert(*look);
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_to_a_persons_two_files_differ_only_in_their_directory() {
        assert_eq!(asset_path("road-farmer"), "people/road-farmer.person");
        assert_eq!(bc_asset_path("road-farmer"), "people-bc/road-farmer.person");
        assert_eq!(
            asset_path(&format!("night-guard{STORM}")),
            "people/night-guard@storm.person"
        );
    }

    #[test]
    fn a_person_who_is_asked_says_what_they_are_about_and_where_next() {
        let mut villager = Villager::new(0, "smallholder".to_owned());
        villager.about = "hoeing at the field".to_owned();
        assert_eq!(said(&villager), "The smallholder is hoeing at the field.");
        villager.then = Some("the well".to_owned());
        assert_eq!(
            said(&villager),
            "The smallholder is hoeing at the field. The well next."
        );
        assert_eq!(title(&villager), "Smallholder");
    }

    #[test]
    fn only_the_stations_people_take_the_rooms_bounce() {
        assert_eq!(
            interior_share(Place::Station),
            PeopleInteriorLightShare(1.0)
        );
        assert_eq!(
            interior_share(Place::Settlement),
            PeopleInteriorLightShare(0.0)
        );
    }
}
