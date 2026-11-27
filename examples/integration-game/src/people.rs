//! People in the settlement, and what they do all day.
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
//! Without the files, because the content step had no body pack to make people from,
//! the street is empty and the game says so once.

use ashlar_bevy::prelude::{AshlarBuilding, AshlarThing, MapCopy};
use ashlar_people_bevy::{
    AshlarPeoplePlugin, Dressing, DrivePeople, Outfit, PeopleLevels, PersonAsset, PersonDrive,
    PersonFailed, PersonFile, PersonLevel, PersonNear, PersonPart, PersonSpawned, PresenceSettings,
};
use ashlar_people_life_bevy::{
    CarryToolsPlugin, Footing, Grip, LifeClock, LifePlugin, LifeSettings, OpenDoorsPlugin,
    Presence, VillageAsset, VillageLife, Villager,
    life::{Activity, Life},
};
use bevy::{image::CompressedImageFormatSupport, light::NotShadowCaster, prelude::*};

pub use crate::crowd::Crowd;
use crate::{
    colliders::{Bystanders, Collisions, Player},
    crowd,
    hud::{self, Loading},
    sky::{DayCycle, Weather},
    walk::Shape,
};

/// How wide a person is to the walker: the radius of the capsule that stands for them.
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
    fn height(&self, at: Vec2, doing: Activity) -> Option<f32> {
        let earth = self.0.ground_at(at.x, at.y)?;
        // One who sits is on the seat, and the seat is not the floor.
        if doing == Activity::Sit {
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

/// Where on a tool of the kit it is held, in the tool's own frame, and whether it takes
/// two hands.
///
/// A tool lies flat in its file: its handle along `x` with the head at `+x`, the middle
/// of its length at the origin, and the handle's line `z` metres in from the origin's
/// edge, where `z` is half the head's width.
pub(crate) fn held_at(thing: &str) -> Grip {
    let (at, both_hands) = if thing.contains("broom") {
        (Vec3::new(0.05, 0.015, 0.12), true)
    } else if thing.contains("rake") {
        (Vec3::new(0.1, 0.015, 0.25), true)
    } else if thing.contains("axe") {
        (Vec3::new(-0.05, 0.015, 0.06), true)
    } else {
        (Vec3::new(-0.08, 0.015, 0.05), false)
    };
    Grip { at, both_hands }
}

/// Adds the settlement's people.
pub fn plugin(app: &mut App) {
    if !app.world().contains_resource::<PresenceSettings>() {
        app.insert_resource(near(NEAR));
    }
    app.add_plugins((
        AshlarPeoplePlugin,
        crate::scenes::plugin,
        LifePlugin::<Collisions>::new(settings()),
        OpenDoorsPlugin::default(),
        CarryToolsPlugin { grip: held_at },
    ))
    .configure_sets(
        Update,
        DrivePeople::Write.after(crate::colliders::drive_walker),
    )
    .init_resource::<Bystanders>()
    .init_resource::<Hamlet>()
    .init_resource::<LampsTended>()
    .init_resource::<DressedForWeather>()
    .add_systems(Startup, call_village)
    .add_systems(
        Update,
        (
            call_people,
            fall_back_to_plain,
            tend_lamps.before(crate::lights::light_streets),
            shutter_lamps.after(tend_lamps),
            hold_loading
                .after(hud::check_loading)
                .before(crate::colliders::drive_walker),
            (keep_time, notice_the_player, weather, dress_for_weather)
                .chain()
                .after(crate::colliders::drive_walker)
                .before(DrivePeople::Write),
            crowd::drive_crowd.in_set(DrivePeople::Write),
            stand_in_the_way.after(DrivePeople::Apply),
        ),
    );
    app.add_systems(
        PostUpdate,
        count_people.after(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
    );
}

/// Asks for the village's file. Natively the file is there or not, and asking first
/// keeps the asset server from logging a missing one; in a browser a request is the
/// only way to know.
fn call_village(mut hamlet: ResMut<Hamlet>, assets: Res<AssetServer>) {
    if cfg!(not(target_arch = "wasm32"))
        && !std::path::Path::new(crate::ASSETS).join(VILLAGE).exists()
    {
        info!("people: none; the content step wrote no {VILLAGE}");
        hamlet.empty = true;
        return;
    }
    hamlet.file = Some(assets.load(VILLAGE));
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
    (crowd, model): (Option<Res<Crowd>>, Option<Res<crowd::Model>>),
) {
    if village.0.is_some() || hamlet.empty {
        return;
    }
    let Some(file) = hamlet.file.clone() else {
        return;
    };
    let Some(cooked) = villages.get(&file) else {
        if assets.load_state(&file).is_failed() {
            warn!("people: none; {VILLAGE} did not load");
            hamlet.empty = true;
        }
        return;
    };
    let life = match Life::new(cooked.0.clone()) {
        Ok(life) => life,
        Err(error) => {
            warn!("people: none; {VILLAGE}: {error}");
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
                    .join(bc_asset_path(name))
                    .exists()
            }));
    info!(
        "people: {} from {}",
        names.len(),
        if compressed { "people-bc" } else { "people" }
    );
    let path_of = |name: &str| {
        if compressed {
            bc_asset_path(name)
        } else {
            asset_path(name)
        }
    };
    // The crowd, when there is one, is the residents' recipes again, taken in turn; and a
    // model, when there is one, a resident's recipe again where it was asked for.
    let extras = (0..crowd.map_or(0, |crowd| crowd.0))
        .map(|index| (names[index % names.len()].clone(), crowd::place(index)))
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
) {
    for (entity, name, mut near) in &mut failed {
        near.recipe = asset_path(name.as_str()).into();
        let mut person = commands.entity(entity);
        person.remove::<(PersonFailed, PersonFile, BlockCompressedCopy)>();
        if !cfg!(target_arch = "wasm32")
            && std::path::Path::new(crate::ASSETS)
                .join(asset_path(&format!("{name}{STORM}")))
                .exists()
        {
            person.insert(StormClothes::at(asset_path(&format!("{name}{STORM}"))));
        }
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

/// To the walker a person in sight is a capsule from the shins to the shoulders.
fn stand_in_the_way(
    mut bystanders: ResMut<Bystanders>,
    people: Query<(Entity, &Transform, &Visibility), With<Villager>>,
) {
    bystanders.0.clear();
    for (person, transform, visibility) in &people {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let feet = transform.translation;
        bystanders.0.push((
            person.to_bits(),
            Shape::Round {
                a: feet + Vec3::Y * (GIRTH + 0.1),
                b: feet + Vec3::Y * 1.45,
                radius: GIRTH,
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
    let mut lamps = Vec::new();
    for place in 0..life.village().places.len() {
        let Some(spot) = life.village().places[place]
            .spots
            .iter()
            .find(|spot| spot.doing.contains(&Activity::TendLamp))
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
            if let Some((began, _)) = life.last_did(keeper, now, Activity::TendLamp, place) {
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
    fn brooms_rakes_and_axes_take_two_hands_and_a_hammer_one() {
        for tool in [
            "street-0-1-carried-broom-clerk",
            "carried-rake",
            "carried-axe",
        ] {
            assert!(held_at(tool).both_hands, "{tool}");
        }
        assert!(!held_at("street-1-1-carried-hammer").both_hands);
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
}
