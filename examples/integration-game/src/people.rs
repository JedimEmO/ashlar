//! People in the settlement, and what they do all day.
//!
//! The content step cooks each person to a `.person` file and writes the village they
//! live in: its places, the ways between them, and each person's home, work and routine.
//! This module loads both. `ashlar_people_bevy::life` plans every person's day ahead
//! from the village, and each frame a person is put where their plan has them at the
//! hour the sky's clock shows, in the clip that goes with what they are doing.
//!
//! So where a person is, is a function of the day and the hour. The clock can be moved
//! an hour and everybody is where they would have been, and a still taken at one hour
//! shows the same street every time. The one thing that is not in the plan is the
//! player: a walker stops for a player who stands in their way, and makes the time up.
//!
//! Without the files, because the content step had no body pack to make people from,
//! the street is empty and the game says so once.

use std::f32::consts::TAU;

use ashlar_bevy::prelude::{AshlarBuilding, AshlarClock, AshlarJoint, AshlarThing, MapCopy};
use ashlar_people_bevy::{
    AnimatePeople, AshlarPeoplePlugin, AshlarPerson, Leaving, PersonAnimation, PersonClips,
    PersonFailed, PersonFile, PersonSpawned, SocketId, VillageAsset,
    life::{Activity, Life, Moment, SAY, Voice},
};
use bevy::{image::CompressedImageFormatSupport, light::NotShadowCaster, prelude::*};

use crate::{
    colliders::{Bystanders, Collisions, Player},
    hud::{self, Loading},
    sky::{DayCycle, Weather},
    walk::Shape,
};

/// How wide a person is to the walker: the radius of the capsule that stands for them.
const GIRTH: f32 = 0.26;
/// Within this many metres a person looks at the player.
const NOTICE_NEAR: f32 = 2.0;
/// Beyond this many they do not. In between, the look comes on by degrees.
const NOTICE_FAR: f32 = 3.2;
/// How far a head turns to either side, radians.
const HEAD_TURN: f32 = 1.05;
/// How far it tips up or down, radians.
const HEAD_TIP: f32 = 0.35;
/// Past this many metres from the player a person casts no shadow. The sun's cascades
/// reach 150 m, and at this distance a person's shadow is a few texels of them.
const SHADOW_FAR: f32 = 45.0;
/// And within this many they cast one again. The gap keeps a person at the edge from
/// changing every frame.
const SHADOW_NEAR: f32 = 40.0;
/// The height of a person's eyes above their feet, near enough, metres.
const EYES: f32 = 1.55;

/// Seconds over which a person changes from one clip to the next.
const FADE: f32 = 0.45;

/// A walker stops for a player this near the ground just ahead of them, metres.
const WAY_CLEAR: f32 = 0.85;
/// How far ahead of their feet that ground is.
const WAY_AHEAD: f32 = 0.7;
/// How much faster than their pace a walker who is behind their day walks.
const HURRY: f32 = 0.15;
/// How many seconds of a stay a person who is behind gives up each second.
const CUT_SHORT: f32 = 3.0;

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

/// The clips a person can be in for what they are doing, the likeliest first. A person
/// plays the first they were cooked with, and stands idle when they have none.
#[must_use]
pub const fn clips_for(doing: Activity, voice: Voice) -> &'static [&'static str] {
    match (doing, voice) {
        (Activity::Chat | Activity::Sell | Activity::Browse, Voice::Speaking) => &["talk"],
        (Activity::Chat | Activity::Sell | Activity::Browse, Voice::Listening) => &["listen"],
        (Activity::Sell, Voice::Alone) => &["hands-on-hips", "idle"],
        (Activity::Chat | Activity::Browse | Activity::Watch, _) => &["look", "idle"],
        (Activity::Rest | Activity::Guard, _) => &["arms-crossed", "idle"],
        (Activity::DrawWater, _) => &["draw-water", "hands-on-hips"],
        (Activity::Hoe, _) => &["hoe", "hands-on-hips"],
        (Activity::Weed, _) => &["weed", "look"],
        (Activity::Sweep, _) => &["sweep", "look"],
        (Activity::Chop, _) => &["chop", "hands-on-hips"],
        (Activity::Hammer, _) => &["hammer", "hands-on-hips"],
        (Activity::Stretch, _) => &["stretch", "hands-on-hips"],
        (Activity::TendLamp, _) => &["tend-lamp", "look"],
        (Activity::Sit, _) => &["sit", "arms-crossed", "idle"],
        _ => &["idle"],
    }
}

/// The game's path to a person's cooked file, relative to its assets.
#[must_use]
pub fn asset_path(name: &str) -> String {
    format!("people/{name}.person")
}

/// The path to the copy of a person's file whose maps are BC7, where the content step
/// was built with `bc` and wrote one.
#[must_use]
pub fn bc_asset_path(name: &str) -> String {
    format!("people-bc/{name}.person")
}

/// On a person whose file was asked for with block-compressed maps. If that file does
/// not load, [`fall_back_to_plain`] asks for the plain one.
#[derive(Component, Clone, Copy, Debug)]
struct BlockCompressedCopy;

/// The village and the days of its people.
#[derive(Resource, Default)]
pub struct Hamlet {
    file: Option<Handle<VillageAsset>>,
    /// The village's life, once its file has loaded and checked.
    pub life: Option<Life>,
    /// Whether the file was looked for and found wanting, so nobody is waited for.
    empty: bool,
    /// Whether a storm has people indoors.
    storm: bool,
}

impl Hamlet {
    /// Seconds since the first midnight at the hour the sky's clock shows.
    #[must_use]
    pub fn now(&self, day: &DayCycle) -> Option<f64> {
        self.life
            .as_ref()
            .map(|life| life.time_of(day.day, day.hour))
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
    mut hamlet: ResMut<Hamlet>,
    mut tended: ResMut<LampsTended>,
) {
    let (Some(day), Some(life)) = (day, hamlet.life.as_mut()) else {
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

/// A person of the settlement, on their root entity.
#[derive(Component, Clone, Debug)]
pub struct Resident {
    /// Which of the village's residents they are.
    pub index: usize,
    /// The clip they walk in, once they have been spawned: the one that travels.
    gait: Option<String>,
    /// The clip they run in, if they have one.
    run: Option<String>,
    /// Seconds they are behind their day, for having stopped for the player.
    behind: f32,
    /// How far they have gone from walking to standing still in the player's way, 0 to 1.
    stopped: f32,
    /// Whether they are far enough off that their shadow has been taken away.
    shadowless: bool,
    /// What they are, in a word: "smallholder".
    pub calling: String,
    /// What they are about, in words, for whoever asks.
    pub about: String,
    /// Where they go next, in words, when they go anywhere.
    pub then: Option<String>,
    /// What they are doing where they can be seen, and at which place.
    doing: Option<(Activity, u16)>,
}

impl Resident {
    /// The village's resident number `index`, a `calling` by trade, with no clips yet and
    /// nothing known of their day.
    #[must_use]
    pub const fn new(index: usize, calling: String) -> Self {
        Self {
            index,
            gait: None,
            run: None,
            behind: 0.0,
            stopped: 0.0,
            shadowless: false,
            calling,
            about: String::new(),
            then: None,
            doing: None,
        }
    }

    /// What is said of them to a player who asks: "The smallholder is hoeing at the
    /// field. The well next."
    #[must_use]
    pub fn said(&self) -> String {
        let about = format!("The {} is {}.", self.calling, self.about);
        let Some(then) = &self.then else {
            return about;
        };
        let mut then = then.clone();
        if let Some(first) = then.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        format!("{about} {then} next.")
    }

    /// What a label calls them: "Smallholder".
    #[must_use]
    pub fn title(&self) -> String {
        let mut title = self.calling.clone();
        if let Some(first) = title.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        title
    }
}

/// On a part whose shadow was taken away for distance, so it can be given back.
#[derive(Component, Clone, Copy, Debug)]
struct ShadowTaken;

/// Adds the settlement's people.
pub fn plugin(app: &mut App) {
    app.add_plugins(AshlarPeoplePlugin)
        .init_resource::<Bystanders>()
        .init_resource::<Hamlet>()
        .init_resource::<LampsTended>()
        .add_systems(Startup, call_village)
        .add_systems(
            Update,
            (
                call_people,
                fall_back_to_plain,
                learn_gait,
                tend_lamps.before(crate::lights::light_streets),
                shutter_lamps.after(tend_lamps),
                hold_loading
                    .after(hud::check_loading)
                    .before(crate::colliders::drive_walker),
                live.after(crate::colliders::drive_walker),
                far_shadows.after(live),
                hold_doors.after(live),
                carry_tools.after(live).after(AnimatePeople),
            ),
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
    villages: Res<Assets<VillageAsset>>,
    assets: Res<AssetServer>,
    support: Option<Res<CompressedImageFormatSupport>>,
) {
    if hamlet.life.is_some() || hamlet.empty {
        return;
    }
    let Some(file) = hamlet.file.clone() else {
        return;
    };
    let Some(village) = villages.get(&file) else {
        if assets.load_state(&file).is_failed() {
            warn!("people: none; {VILLAGE} did not load");
            hamlet.empty = true;
        }
        return;
    };
    let life = match Life::new(village.0.clone()) {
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
    for (index, (name, calling)) in names.into_iter().zip(callings).enumerate() {
        let path = if compressed {
            bc_asset_path(&name)
        } else {
            asset_path(&name)
        };
        let mut person = commands.spawn((
            Name::new(name),
            PersonFile(assets.load(path)),
            Transform::from_xyz(0.0, -1000.0, 0.0),
            Visibility::Hidden,
            Resident::new(index, calling),
        ));
        if compressed {
            person.insert(BlockCompressedCopy);
        }
    }
    hamlet.life = Some(life);
}

/// Asks for the plain file of a person whose block-compressed one did not load.
fn fall_back_to_plain(
    mut commands: Commands,
    failed: Query<(Entity, &Name), (With<PersonFailed>, With<BlockCompressedCopy>)>,
    assets: Res<AssetServer>,
) {
    for (entity, name) in &failed {
        commands
            .entity(entity)
            .remove::<(PersonFailed, BlockCompressedCopy)>()
            .insert(PersonFile(assets.load(asset_path(name.as_str()))));
    }
}

/// The clip a person runs in.
pub const RUN: &str = "jog";

/// How much faster than their walk somebody goes before they are running.
const RUNNING: f32 = 1.25;

/// Notes, of a person just spawned, which of their clips is their walk, the one that
/// travels, and whether they have one to run in.
fn learn_gait(mut people: Query<(&PersonClips, &mut Resident), Added<PersonClips>>) {
    for (clips, mut resident) in &mut people {
        let travels = |name: &str| {
            clips
                .0
                .clips()
                .iter()
                .find(|clip| clip.looped && clip.speed > 0.2 && (clip.name == RUN) == (name == RUN))
                .map(|clip| clip.name.clone())
        };
        resident.run = travels(RUN);
        // One whose only clip that travels is the run walks in it.
        resident.gait = travels("").or_else(|| resident.run.clone());
    }
}

/// The loading screen waits for the village and its people as it waits for the chunks.
fn hold_loading(
    hamlet: Res<Hamlet>,
    waiting: Query<
        (),
        (
            With<Resident>,
            Without<PersonSpawned>,
            Without<PersonFailed>,
        ),
    >,
    mut loading: ResMut<Loading>,
) {
    let village = hamlet.life.is_none() && !hamlet.empty;
    if loading.ready && (village || !waiting.is_empty()) {
        loading.ready = false;
    }
}

/// Takes the shadow from a person far from the player and gives it back when they are
/// near again. A part the cook left without a shadow is not touched.
fn far_shadows(
    mut commands: Commands,
    players: Query<&Player>,
    mut people: Query<(Entity, &Transform, &mut Resident), With<PersonSpawned>>,
    children: Query<&Children>,
    parts: Query<(Has<NotShadowCaster>, Has<ShadowTaken>), With<Mesh3d>>,
) {
    let Some(player) = players.iter().next() else {
        return;
    };
    for (person, transform, mut resident) in &mut people {
        let distance = transform.translation.distance(player.walker.feet);
        let far = if resident.shadowless {
            distance > SHADOW_NEAR
        } else {
            distance > SHADOW_FAR
        };
        if far == resident.shadowless {
            continue;
        }
        resident.shadowless = far;
        for part in children.iter_descendants(person) {
            match parts.get(part) {
                Ok((false, _)) if far => {
                    commands.entity(part).insert((NotShadowCaster, ShadowTaken));
                }
                Ok((_, true)) if !far => {
                    commands
                        .entity(part)
                        .remove::<(NotShadowCaster, ShadowTaken)>();
                }
                _ => {}
            }
        }
    }
}

/// How a person at `feet`, facing by `facing`, turns their head towards `eyes`: to
/// their left and downward, in radians. Nothing when the eyes are far off or behind.
fn look(feet: Vec3, facing: Quat, eyes: Vec3) -> Vec2 {
    let to = facing.inverse() * (eyes - (feet + Vec3::Y * EYES));
    let distance = to.length();
    if distance < 0.2 {
        return Vec2::ZERO;
    }
    let near = ((NOTICE_FAR - distance) / (NOTICE_FAR - NOTICE_NEAR)).clamp(0.0, 1.0);
    // A person faces `+Z`, and their left is `+X`.
    let aside = to.x.atan2(to.z);
    // Past what a neck turns, the look lets go by degrees and is gone at a right angle
    // and a little.
    let reach = ((1.75 - aside.abs()) / (1.75 - HEAD_TURN)).clamp(0.0, 1.0);
    let weight = near * near * (3.0 - 2.0 * near) * reach;
    let down = -(to.y / distance).asin();
    Vec2::new(
        aside.clamp(-HEAD_TURN, HEAD_TURN),
        down.clamp(-HEAD_TIP, HEAD_TIP),
    ) * weight
}

/// On a tool in somebody's hand: where it lay, in its building's frame.
#[derive(Component, Clone, Copy, Debug)]
struct Lay(Transform);

/// Where on a tool it is held, in the tool's own frame, and whether it takes two hands.
///
/// A tool lies flat in its file: its handle along `x` with the head at `+x`, the middle
/// of its length at the origin, and the handle's line `z` metres in from the origin's
/// edge, where `z` is half the head's width.
fn held_at(thing: &str) -> (Vec3, bool) {
    if thing.contains("broom") {
        (Vec3::new(0.05, 0.015, 0.12), true)
    } else if thing.contains("rake") {
        (Vec3::new(0.1, 0.015, 0.25), true)
    } else if thing.contains("axe") {
        (Vec3::new(-0.05, 0.015, 0.06), true)
    } else {
        (Vec3::new(-0.08, 0.015, 0.05), false)
    }
}

/// A tool in the hands, in the world. A tool that takes two hands runs through both:
/// its handle is the line from the left hand to the right, the head past the right. One
/// that takes one hand sits as the right hand's grip is turned.
fn in_hands(thing: &str, right: &GlobalTransform, left: Vec3) -> Transform {
    let (held, both) = held_at(thing);
    let rotation = if both {
        let along = (right.translation() - left).normalize_or(Vec3::X);
        // Its flat side keeps as near to up as the handle allows.
        let up = (Vec3::Y - along * along.y).normalize_or(Vec3::Z);
        Quat::from_mat3(&Mat3::from_cols(along, up, along.cross(up)))
    } else {
        right.rotation()
    };
    Transform {
        translation: right.translation() - rotation * held,
        rotation,
        scale: Vec3::ONE,
    }
}

/// Puts the tool of a person's work in their right hand while they are at it, and back
/// where it lay when they are done.
///
/// A place's tool is one thing in the world, which lies there. Whoever is doing its work
/// has it; a second person at the same work goes without.
fn carry_tools(
    mut commands: Commands,
    hamlet: Res<Hamlet>,
    people: Query<(&Resident, &AshlarPerson, &Visibility), With<PersonSpawned>>,
    mut world: ParamSet<(
        TransformHelper,
        Query<(Entity, &AshlarThing, &mut Transform, &ChildOf, Option<&Lay>)>,
    )>,
) {
    let Some(life) = hamlet.life.as_ref() else {
        return;
    };
    let mut held: Vec<(&str, [Entity; 2])> = Vec::new();
    for (resident, person, visibility) in &people {
        let Some((doing, place)) = resident.doing else {
            continue;
        };
        if *visibility == Visibility::Hidden {
            continue;
        }
        let (Some(right), Some(left)) = (
            person.socket_entities.get(&SocketId::HandGripR),
            person.socket_entities.get(&SocketId::HandGripL),
        ) else {
            continue;
        };
        let tool = life.village().places[usize::from(place)]
            .tools
            .iter()
            .find(|tool| tool.doing == doing);
        if let Some(tool) = tool
            && !held.iter().any(|(thing, _)| *thing == tool.thing)
        {
            held.push((&tool.thing, [*right, *left]));
        }
    }
    // Which tools there are, then where each hand is, then the tools moved: the hands
    // are read from every transform, the tools' among them.
    let tools: Vec<(Entity, Entity, Option<[Entity; 2]>, bool)> = world
        .p1()
        .iter()
        .filter(|(_, thing, ..)| thing.id.contains("carried-"))
        .map(|(entity, thing, _, parent, lay)| {
            let hand = held
                .iter()
                .find(|(id, _)| *id == thing.id)
                .map(|(_, hands)| *hands);
            (entity, parent.parent(), hand, lay.is_some())
        })
        .collect();
    let mut moved: Vec<(Entity, GlobalTransform, Vec3, GlobalTransform)> = Vec::new();
    for &(entity, building, hands, _) in &tools {
        let Some([right, left]) = hands else {
            continue;
        };
        let helper = world.p0();
        let (Ok(right), Ok(left), Ok(building)) = (
            helper.compute_global_transform(right),
            helper.compute_global_transform(left),
            helper.compute_global_transform(building),
        ) else {
            continue;
        };
        moved.push((entity, right, left.translation(), building));
    }
    let mut things = world.p1();
    for (entity, _, hand, lying) in tools {
        let Ok((_, thing, mut transform, _, lay)) = things.get_mut(entity) else {
            continue;
        };
        if hand.is_none() {
            if let Some(lay) = lay {
                *transform = lay.0;
                commands.entity(entity).remove::<Lay>();
            }
            continue;
        }
        let Some((_, right, left, building)) = moved.iter().find(|(tool, ..)| *tool == entity)
        else {
            continue;
        };
        if !lying {
            commands.entity(entity).insert(Lay(*transform));
        }
        let world = GlobalTransform::from(in_hands(&thing.id, right, *left));
        *transform = world.reparented_to(building);
    }
}

/// On a door or a gate a person has opened, so it is shut after them and one the player
/// left open is not.
#[derive(Component, Clone, Copy, Debug)]
struct HeldOpen;

/// A door or a gate opens for a person who walks up to within this many metres of its
/// pivot.
const DOOR_OPENS: f32 = 2.3;
/// And is shut again when nobody is within this many.
const DOOR_SHUTS: f32 = 3.0;

/// Opens the doors and gates people walk up to, and shuts them after them.
fn hold_doors(
    mut commands: Commands,
    people: Query<(&Transform, &Visibility, &PersonAnimation), With<Resident>>,
    mut joints: Query<(Entity, &mut AshlarJoint, &GlobalTransform, Has<HeldOpen>)>,
) {
    let about: Vec<Vec3> = people
        .iter()
        .filter(|(_, visibility, _)| **visibility != Visibility::Hidden)
        .map(|(transform, ..)| transform.translation)
        .collect();
    for (entity, mut joint, at, held) in &mut joints {
        // A door shuts a doorway, and a gate says what it is. A chest's lid and a
        // shutter are hinges too, and nobody opens those in passing.
        let name = joint
            .id
            .rsplit_once('/')
            .map_or(joint.id.as_str(), |(_, name)| name);
        if !joint.kind.shuts() || (joint.closes.is_empty() && !name.starts_with("gate")) {
            continue;
        }
        let pivot = at.translation();
        let nearest = about
            .iter()
            .filter(|feet| (feet.y - pivot.y).abs() < 3.0)
            .map(|feet| feet.xz().distance(pivot.xz()))
            .fold(f32::INFINITY, f32::min);
        #[allow(clippy::float_cmp, reason = "a shut target is exactly zero")]
        let shut = joint.target == 0.0;
        if shut && nearest < DOOR_OPENS {
            joint.open();
            commands.entity(entity).insert(HeldOpen);
        } else if held && nearest > DOOR_SHUTS {
            joint.close();
            commands.entity(entity).remove::<HeldOpen>();
        }
    }
}

/// The first of `wanted` the person has a clip for, or `idle`.
fn first_held(clips: &PersonClips, wanted: &[&'static str]) -> &'static str {
    wanted
        .iter()
        .copied()
        .find(|name| clips.0.get(name).is_some())
        .unwrap_or("idle")
}

/// The clip a person is in at a moment of their day: their walk, or the first clip they
/// have for what they are doing.
fn clip_at(moment: &Moment, clips: &PersonClips, gait: Option<&str>) -> String {
    if moment.doing == Activity::Walk {
        return gait.unwrap_or("idle").to_owned();
    }
    first_held(clips, clips_for(moment.doing, moment.voice)).to_owned()
}

/// Whether the player stands in the way of a walker at `at` heading by `heading`.
fn in_the_way(at: Vec2, heading: Vec2, player: Vec3) -> bool {
    let ahead = at + heading * WAY_AHEAD;
    Vec2::new(player.x, player.z).distance(ahead) < WAY_CLEAR
}

/// Puts every person where their day has them and in the clip that goes with it.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over a person: their moment, their place, their clip and what it fades from"
)]
fn live(
    (time, clock, day, weather): (
        Res<Time>,
        Option<Res<AshlarClock>>,
        Option<Res<DayCycle>>,
        Option<Res<Weather>>,
    ),
    ground: Option<Res<Collisions>>,
    players: Query<&Player>,
    mut hamlet: ResMut<Hamlet>,
    mut bystanders: ResMut<Bystanders>,
    mut people: Query<
        (
            Entity,
            &mut Resident,
            &PersonClips,
            &mut Transform,
            &mut PersonAnimation,
            &mut Visibility,
        ),
        With<PersonSpawned>,
    >,
) {
    bystanders.0.clear();
    let Some(day) = day else {
        return;
    };
    let Some(now) = hamlet.now(&day) else {
        return;
    };
    // A storm sends people home, and they come out when it has passed. Between the two
    // levels nothing changes, so a storm that wavers does not have them in and out.
    let level = weather.map_or(0.0, |weather| weather.level);
    if level >= STORM_IN {
        hamlet.storm = true;
    } else if level <= STORM_OUT {
        hamlet.storm = false;
    }
    let storm = hamlet.storm;
    let Some(life) = hamlet.life.as_mut() else {
        return;
    };
    // A stander's clip runs on the particles' clock, which a still settles to the same
    // step each time, and which runs on when the day is stopped.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let seconds = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    // A day that is stopped, or that a key has just moved, is not one to catch up in.
    let passing = if day.running { time.delta_secs() } else { 0.0 };
    let player = players.iter().next();
    let eyes = player.map(|player| player.walker.feet + Vec3::Y * player.settings.height);
    for (person, mut resident, clips, mut transform, mut animation, mut visibility) in &mut people {
        let mine = now - f64::from(resident.behind);
        let sent = life.sent_home(resident.index);
        if storm && !sent && !stays_out(&resident.calling) {
            life.send_home(resident.index, mine);
        } else if !storm && sent {
            life.call_back(resident.index, mine);
        }
        let moment = life.moment(resident.index, mine);
        let walking = moment.doing == Activity::Walk;
        let blocked = walking
            && player
                .is_some_and(|player| in_the_way(moment.at, moment.facing, player.walker.feet));
        if blocked {
            // Their own time stands still, and so do they.
            resident.behind += passing;
        } else if resident.behind > 0.0 {
            let gain = if walking { HURRY } else { CUT_SHORT };
            resident.behind = (resident.behind - gain * passing).max(0.0);
        }
        let toward = if blocked { 1.0 } else { 0.0 };
        let step = time.delta_secs() / FADE;
        resident.stopped += (toward - resident.stopped).clamp(-step, step);

        // The ground is known only near the player. Further off a person is not drawn,
        // and nor is one who is indoors or away.
        // They stand on the floor where there is one: a doorstep, a porch, a hall.
        let height = ground.as_ref().filter(|_| moment.seen).and_then(|world| {
            let (x, z) = (moment.at.x, moment.at.y);
            let earth = world.0.ground_at(x, z)?;
            // One who sits is on the seat, and the seat is not the floor.
            if moment.doing == Activity::Sit {
                return Some(earth);
            }
            Some(world.0.floor_near(x, z, earth).unwrap_or(earth))
        });
        let Some(height) = height else {
            visibility.set_if_neq(Visibility::Hidden);
            resident.doing = None;
            continue;
        };
        // One who has stopped for the player has not put their tool down, and one who
        // is walking has not taken one up.
        let doing = (!walking).then_some((moment.doing, moment.place));
        if resident.doing != doing {
            resident.doing = doing;
        }
        visibility.set_if_neq(Visibility::Inherited);
        transform.translation = Vec3::new(moment.at.x, height, moment.at.y);
        // A person faces `+Z` in their own space.
        transform.rotation =
            Quat::from_rotation_y(moment.facing.x.atan2(moment.facing.y).rem_euclid(TAU));
        animation.look = eyes.map_or(Vec2::ZERO, |eyes| {
            look(transform.translation, transform.rotation, eyes)
        });
        // To the walker a person is a capsule from the shins to the shoulders.
        let feet = transform.translation;
        bystanders.0.push((
            person.to_bits(),
            Shape::Round {
                a: feet + Vec3::Y * (GIRTH + 0.1),
                b: feet + Vec3::Y * 1.45,
                radius: GIRTH,
            },
        ));

        // One going faster than they walk is running, if they have a clip for it.
        let running = moment.pace > life.village().residents[resident.index].pace * RUNNING;
        let gait = if running {
            resident.run.clone().or_else(|| resident.gait.clone())
        } else {
            resident.gait.clone()
        };
        let clip = clip_at(&moment, clips, gait.as_deref());
        // A walk is as far into its clip as the walker is into their walk, so the feet
        // hold the ground; anything else runs on the clock.
        let into = if walking { moment.into } else { seconds };
        let mut leaving = None;
        if moment.into < FADE
            && let Some((before, lasted)) = moment.before
        {
            // The step before runs on past its end while this one comes in.
            let old = if before == Activity::Walk {
                gait.clone().unwrap_or_else(|| "idle".to_owned())
            } else {
                first_held(clips, clips_for(before, Voice::Alone)).to_owned()
            };
            let time = if before == Activity::Walk {
                lasted + moment.into
            } else {
                seconds
            };
            leaving = Some(Leaving {
                clip: old,
                time,
                progress: moment.into / FADE,
            });
        } else if moment.voice != Voice::Alone {
            // In company the turn to speak passes from one to another.
            #[allow(clippy::cast_possible_truncation, reason = "seconds into a turn")]
            let said = mine.rem_euclid(SAY) as f32;
            if said < FADE {
                let before = life.moment(resident.index, mine - f64::from(said) - 0.01);
                let old = clip_at(&before, clips, gait.as_deref());
                if old != clip {
                    leaving = Some(Leaving {
                        clip: old,
                        time: seconds,
                        progress: said / FADE,
                    });
                }
            }
        }
        let (clip, into, leaving) = if resident.stopped > 0.0 && walking {
            // Stopped for the player: the stand comes in over the walk, and goes out
            // again when the way is clear.
            if blocked || resident.stopped >= 1.0 {
                (
                    "idle".to_owned(),
                    seconds,
                    (resident.stopped < 1.0).then(|| Leaving {
                        clip,
                        time: into,
                        progress: resident.stopped,
                    }),
                )
            } else {
                (
                    clip,
                    into,
                    Some(Leaving {
                        clip: "idle".to_owned(),
                        time: seconds,
                        progress: 1.0 - resident.stopped,
                    }),
                )
            }
        } else {
            (clip, into, leaving)
        };
        if animation.clip.as_deref() != Some(clip.as_str()) {
            animation.clip = Some(clip);
        }
        animation.playing = false;
        animation.time = into;
        animation.leaving = leaving;

        let about = life.about(resident.index, mine);
        if resident.about != about {
            resident.about = about;
            let home = life.village().residents[resident.index].home;
            resident.then = life.then(resident.index, mine).map(|place| {
                if place == home {
                    "home".to_owned()
                } else {
                    life.village().places[usize::from(place)].name.clone()
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_looks_at_a_player_before_them_and_not_at_one_behind() {
        let feet = Vec3::ZERO;
        let facing = Quat::IDENTITY;
        let before = look(feet, facing, Vec3::new(0.6, EYES, 1.5));
        assert!(before.x > 0.2, "to their left: {before}");
        let behind = look(feet, facing, Vec3::new(0.0, EYES, -1.5));
        assert!(
            behind.length() < 1e-3,
            "nobody turns their head right round"
        );
        let far = look(feet, facing, Vec3::new(0.0, EYES, 9.0));
        assert_eq!(far, Vec2::ZERO);
    }

    #[test]
    fn a_walker_stops_for_a_player_ahead_and_not_for_one_beside_or_behind() {
        let (at, heading) = (Vec2::new(10.0, 5.0), Vec2::X);
        assert!(in_the_way(at, heading, Vec3::new(11.0, 0.0, 5.0)));
        assert!(!in_the_way(at, heading, Vec3::new(10.0, 0.0, 6.6)));
        assert!(!in_the_way(at, heading, Vec3::new(8.8, 0.0, 5.0)));
    }

    #[test]
    fn everything_a_person_does_has_a_clip_to_fall_back_on_that_everybody_has() {
        let everybody = [
            "idle",
            "talk",
            "listen",
            "look",
            "arms-crossed",
            "hands-on-hips",
            "wave",
        ];
        for doing in [
            Activity::Idle,
            Activity::Chat,
            Activity::Watch,
            Activity::Rest,
            Activity::DrawWater,
            Activity::Hoe,
            Activity::Weed,
            Activity::Sweep,
            Activity::Chop,
            Activity::Sell,
            Activity::Browse,
            Activity::Guard,
            Activity::Sit,
            Activity::Stretch,
            Activity::Hammer,
        ] {
            for voice in [Voice::Alone, Voice::Speaking, Voice::Listening] {
                let last = clips_for(doing, voice).last().expect("never empty");
                assert!(everybody.contains(last), "{doing:?} ends on {last}");
            }
        }
    }

    #[test]
    fn a_tool_for_two_hands_runs_through_both_with_its_head_past_the_right() {
        let right = GlobalTransform::from_xyz(0.3, 1.0, 0.2);
        let left = Vec3::new(-0.1, 1.3, 0.1);
        let broom = in_hands("street-0-1-carried-broom-clerk", &right, left);
        let (held, _) = held_at("carried-broom");
        // The point it is held at is in the right hand.
        let grip = broom.transform_point(held);
        assert!(grip.distance(right.translation()) < 1e-4);
        // The left hand is on the handle's line, on the side away from the head.
        let handle = broom.rotation * Vec3::X;
        let to_left = left - right.translation();
        assert!(
            to_left.cross(handle).length() < 1e-4,
            "the left hand is off the handle"
        );
        assert!(to_left.dot(handle) < 0.0, "the head is past the right hand");

        // A hammer takes one hand, and turns as the hand does.
        let turned = GlobalTransform::from(
            Transform::from_xyz(0.0, 1.0, 0.0).with_rotation(Quat::from_rotation_y(1.0)),
        );
        let hammer = in_hands("street-1-1-carried-hammer", &turned, left);
        assert!(hammer.rotation.angle_between(Quat::from_rotation_y(1.0)) < 1e-4);
    }

    #[test]
    fn the_paths_to_a_persons_two_files_differ_only_in_their_directory() {
        assert_eq!(asset_path("road-farmer"), "people/road-farmer.person");
        assert_eq!(bc_asset_path("road-farmer"), "people-bc/road-farmer.person");
    }
}
