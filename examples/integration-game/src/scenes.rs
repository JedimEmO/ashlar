//! Staged scenes: the watch changing at the settlement's bridge at dusk, and on the
//! station's bridge at the evening handover.
//!
//! The content step copies each scene's script from the repository under `scenes/`.
//! `ashlar-people-scene-bevy` plays it on the residents cast in it, who are taken out of
//! their planned day for it and walk back into it after. This module says which
//! residents play which roles, when a scene is played, where the ground is for it, and
//! shows its lines at the foot of the screen.
//!
//! `G` plays the place's scene, and `Enter` skips a scene that plays. Each plays by itself
//! once a day as the clock passes its hour, 17:36 in the settlement and 18:00 on the
//! station, when the clock is running and nothing is taking stills. `--scene watch` or
//! `--scene bridge-watch` plays one as the game starts, and with `--scene-at SECONDS`
//! holds it at that time for a still; `--no-close-ups` plays it with everybody's own head.

use std::collections::BTreeMap;

use ashlar_people_bevy::{AshlarPerson, PersonNear};
use ashlar_people_life_bevy::{VillageLife, Villager};
use ashlar_people_scene_bevy::{
    Ground, Happening, SceneCamera, SceneEvent, ScenePlay, ScenePlugin, SceneStage, SceneView,
};
use bevy::{platform::time::Instant, prelude::*};

use crate::{
    SliceCamera,
    colliders::{Collisions, Player},
    place::Place,
    sky::DayCycle,
};

/// One of the game's scenes: its script, who plays it and where a still of it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Staging {
    /// What `--scene` calls it.
    pub name: &'static str,
    /// The place it plays in.
    pub place: Place,
    /// Its script, under the game's assets.
    pub file: &'static str,
    /// The hour it plays at.
    pub hour: f32,
    /// Each role, the resident who plays it and what the lines call them.
    pub cast: &'static [(&'static str, &'static str, &'static str)],
    /// Where the player stands while it plays for a still, world `[x, z]`, out of
    /// everybody's way.
    pub stand: [f32; 2],
}

/// The game's scenes: the change of the watch in the settlement, and on the station's
/// bridge. Each plays at its hour in its own place, or when `G` is pressed there.
pub const SCENES: [Staging; 2] = [
    Staging {
        name: "watch",
        place: Place::Settlement,
        file: "scenes/watch.scene.ron",
        hour: 17.6,
        cast: &[
            ("day", "road-guard", "Watchman"),
            ("night", "night-guard", "Night watchman"),
            ("elder", "green-elder", "Elder"),
        ],
        stand: [109.0, 60.5],
    },
    Staging {
        name: "bridge-watch",
        place: Place::Station,
        file: "scenes/bridge_watch.scene.ron",
        hour: 18.0,
        cast: &[
            ("day", "officer", "Day Officer"),
            ("night", "night-officer", "Night Officer"),
            ("engineer", "engineer", "Engineer"),
        ],
        // In the works' corridor, west of the bridge's doorway and off the line through it.
        stand: [26.5, -0.7],
    },
];

/// The scene called `name`.
#[must_use]
pub fn staging(name: &str) -> Option<&'static Staging> {
    SCENES.iter().find(|staging| staging.name == name)
}

/// The scene that plays in `place` at its hour, or when `G` is pressed.
#[must_use]
pub fn default_staging(place: Place) -> Option<&'static Staging> {
    SCENES.iter().find(|staging| staging.place == place)
}

/// A scene asked for on the command line: its name, the time to hold it at, and whether
/// its people are drawn with their heads for close-ups.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SceneAsked {
    /// The scene.
    pub name: String,
    /// Seconds to hold it at, for a still.
    pub at: Option<f32>,
    /// Whether the residents cooked for close-ups are drawn with those heads.
    pub close_ups: bool,
    /// Seconds of the game's own clock to wait, once the residents are there, before it
    /// plays: to time a head for close-ups loading with nothing else loading beside it.
    pub after: Option<f32>,
}

/// The ground a person in a scene stands on is the walker's, as in their day (terrain or
/// station deck). Where no field or deck has loaded it is not known yet.
impl SceneStage for Collisions {
    fn ground(&self, at: Vec2) -> Ground {
        if let Some(earth) = self.0.ground_at(at.x, at.y) {
            return Ground::At(self.0.floor_near(at.x, at.y, earth).unwrap_or(earth));
        }
        crate::people::deck_at(&self.0, at).map_or(Ground::Unknown, Ground::At)
    }

    fn ground_3d(&self, at: Vec3) -> Ground {
        if let Some(earth) = self.0.ground_at(at.x, at.z) {
            return Ground::At(
                self.0
                    .floor_near(at.x, at.z, at.y.max(earth))
                    .unwrap_or(earth),
            );
        }
        crate::people::deck_at(&self.0, at.xz()).map_or(Ground::Unknown, Ground::At)
    }
}

/// The scene playing, if one is: its entity and the lines' speakers by role.
#[derive(Resource, Default)]
struct Playing {
    scene: Option<Entity>,
    titles: BTreeMap<String, &'static str>,
    /// Whether the player was in the player's hands when it began.
    took_player: bool,
    /// When it began, and who of its cast has not been drawn with a close-up head yet.
    started: Option<(Instant, Vec<(Entity, Entity)>)>,
}

/// The line at the foot of the screen.
#[derive(Component)]
struct Subtitle;

/// The hour the day was at last frame, for the scene that plays by itself.
#[derive(Resource, Default)]
struct LastHour(Option<f32>);

/// Adds the scenes.
pub fn plugin(app: &mut App) {
    app.add_plugins(ScenePlugin::<Collisions>::default())
        .init_resource::<Playing>()
        .init_resource::<LastHour>()
        .add_systems(Startup, spawn_subtitle)
        .add_systems(
            Update,
            (
                mark_camera,
                (call_scene, skip_scene, play_on_film, hold_player)
                    .chain()
                    .before(ashlar_people_bevy::DrivePeople::Write),
                (show_lines, hear, note_close_ups, note_cuts)
                    .after(ashlar_people_bevy::DrivePeople::Write),
            ),
        );
}

/// The game's camera is the one scenes drive. The walker puts it back each frame.
fn mark_camera(mut commands: Commands, cameras: Query<Entity, Added<SliceCamera>>) {
    for camera in &cameras {
        commands
            .entity(camera)
            .insert(SceneCamera { restore: false });
    }
}

fn spawn_subtitle(mut commands: Commands) {
    commands.spawn((
        Subtitle,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(22.0),
            ..default()
        },
        TextColor(Color::srgb(0.96, 0.94, 0.88)),
        TextShadow::default(),
        TextLayout::justify(Justify::Center),
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(42.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Visibility::Hidden,
    ));
}

/// Plays a scene when it is asked for: by `--scene`, by `G`, or by the hour.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn call_scene(
    mut commands: Commands,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    asked: Option<Res<SceneAsked>>,
    day: Option<Res<DayCycle>>,
    place: Res<Place>,
    capturing: Option<Res<crate::capture::Captures>>,
    village: Res<VillageLife>,
    server: Res<AssetServer>,
    people: Query<(Entity, &Name, &PersonNear), With<Villager>>,
    mut playing: ResMut<Playing>,
    mut last: ResMut<LastHour>,
    (time, mut done, mut waited): (Res<Time>, Local<bool>, Local<f32>),
) {
    let hour = day.as_ref().filter(|day| day.running).map(|day| day.hour);
    let was = last.0;
    last.0 = hour;
    if playing.scene.is_some() || village.0.is_none() || people.is_empty() {
        return;
    }
    let pressed = keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::KeyG));
    let watch = default_staging(*place);
    let by_hour = capturing.is_none()
        && watch.is_some_and(|watch| {
            matches!((was, hour), (Some(was), Some(now))
                if was < watch.hour && now >= watch.hour && now - was < 0.1)
        });
    let (staging, at, close_ups) = match (&asked, *done) {
        (Some(asked), false) => {
            *waited += time.delta_secs();
            if asked.after.is_some_and(|after| *waited < after) {
                return;
            }
            *done = true;
            let Some(staging) = self::staging(&asked.name) else {
                warn!("no scene is called {:?}", asked.name);
                return;
            };
            (staging, asked.at, asked.close_ups)
        }
        _ if pressed || by_hour => match watch {
            Some(watch) => (watch, None, true),
            None => return,
        },
        _ => return,
    };
    let mut play = ScenePlay::new(server.load(staging.file));
    let mut titles = BTreeMap::new();
    for (role, resident, title) in staging.cast {
        let Some((person, _, near)) = people
            .iter()
            .find(|(_, name, _)| name.as_str() == *resident)
        else {
            continue;
        };
        play = play.cast(*role, person);
        titles.insert((*role).to_owned(), *title);
        if close_ups {
            // The close-up head sits beside the recipe's own, in the same copy of the maps.
            let copy = near.recipe.path().parent().map_or_else(
                || "people".to_owned(),
                |dir| dir.to_string_lossy().into_owned(),
            );
            let head = format!("{copy}/close/{resident}.head");
            let there = cfg!(target_arch = "wasm32")
                || std::path::Path::new(crate::ASSETS).join(&head).exists();
            if there {
                play = play.close_up(*role, head);
            }
        }
    }
    if let Some(at) = at {
        play.hold_at(at);
    }
    info!("scene: {} at {:.2}", staging.name, at.unwrap_or(0.0));
    playing.scene = Some(commands.spawn(play).id());
    playing.titles = titles;
}

/// `Enter` skips the scene that plays.
fn skip_scene(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    playing: Res<Playing>,
    mut scenes: Query<&mut ScenePlay>,
) {
    let pressed = keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::Enter));
    if let (true, Some(scene)) = (pressed, playing.scene)
        && let Ok(mut play) = scenes.get_mut(scene)
    {
        play.skip();
    }
}

/// A scene held at a time for a film plays on from it when the film starts.
fn play_on_film(
    filming: Option<Res<crate::film::Filming>>,
    playing: Res<Playing>,
    mut scenes: Query<&mut ScenePlay>,
) {
    let Some(filming) = filming else {
        return;
    };
    if !filming.is_changed() || filming.frame != Some(0) {
        return;
    }
    if let Some(mut play) = playing.scene.and_then(|scene| scenes.get_mut(scene).ok())
        && play.paused()
    {
        play.resume();
    }
}

/// The player stands still while the scene has the camera, and is the player's again
/// after. A player a still has taken out of the player's hands is left as it is.
fn hold_player(
    view: Res<SceneView>,
    mut playing: ResMut<Playing>,
    mut players: Query<&mut Player>,
) {
    for mut player in &mut players {
        if view.0.is_some() && player.controlled && !playing.took_player {
            player.controlled = false;
            playing.took_player = true;
        } else if view.0.is_none() && playing.took_player {
            player.controlled = true;
            playing.took_player = false;
        }
    }
}

/// The lines being said, at the foot of the screen.
fn show_lines(
    playing: Res<Playing>,
    scenes: Query<&ScenePlay>,
    mut subtitles: Query<(&mut Text, &mut Visibility), With<Subtitle>>,
) {
    let said: Vec<String> = playing
        .scene
        .and_then(|scene| scenes.get(scene).ok())
        .and_then(|play| {
            let staged = play.staged()?;
            Some(
                staged
                    .said(play.time())
                    .map(|(role, line)| {
                        let title = playing.titles.get(role).copied().unwrap_or("");
                        format!("{title}: {line}")
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    for (mut text, mut visibility) in &mut subtitles {
        let line = said.join("\n");
        if text.0 != line {
            text.0 = line;
        }
        visibility.set_if_neq(if said.is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

/// Says where the camera stands at each cut, for a run that places a camera by hand to
/// compare with.
fn note_cuts(view: Res<SceneView>, mut last: Local<Option<usize>>) {
    let shot = view.0.map(|view| view.shot);
    if shot == *last {
        return;
    }
    *last = shot;
    if let Some(view) = view.0 {
        let look = view.target - view.eye;
        info!(
            "scene: shot {} from {:.2} looking at {:.2}: yaw {:.1}, pitch {:.1}",
            view.shot,
            view.eye,
            view.target,
            (-look.x).atan2(-look.z).to_degrees(),
            look.y.atan2(look.xz().length()).to_degrees()
        );
    }
}

/// Says what happens in a scene, and lets the game play another once one is over.
fn hear(
    mut commands: Commands,
    mut events: MessageReader<SceneEvent>,
    mut playing: ResMut<Playing>,
    scenes: Query<&ScenePlay>,
    people: Query<&AshlarPerson>,
) {
    for event in events.read() {
        match &event.what {
            Happening::Started => {
                let cast = scenes
                    .get(event.scene)
                    .map(|play| {
                        play.close_ups
                            .keys()
                            .filter_map(|role| play.cast.get(role))
                            .filter_map(|person| {
                                people
                                    .get(*person)
                                    .ok()
                                    .map(|seen| (*person, seen.body_entity))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                playing.started = Some((Instant::now(), cast));
                if let Some(staged) = scenes.get(event.scene).ok().and_then(ScenePlay::staged) {
                    let shots: Vec<String> = staged
                        .shots()
                        .map(|(start, end, index)| format!("{index}: {start:.2} to {end:.2}"))
                        .collect();
                    info!(
                        "scene: started, {:.2} s long; shots {}",
                        staged.length(),
                        shots.join(", ")
                    );
                }
            }
            Happening::Cue(cue) => debug!("scene: {cue:?}"),
            Happening::Ended | Happening::Stopped | Happening::Failed(_) => {
                info!("scene: {:?}", event.what);
                if playing.scene == Some(event.scene) {
                    playing.scene = None;
                    playing.started = None;
                    commands.entity(event.scene).despawn();
                }
            }
            other => info!("scene: {other:?}"),
        }
    }
}

/// Says how long after the scene began each of its people was drawn with their head for
/// close-ups: the head's load and its spawn.
fn note_close_ups(
    mut playing: ResMut<Playing>,
    people: Query<(&Name, &AshlarPerson, Option<&ashlar_people_bevy::CloseUp>)>,
    server: Res<AssetServer>,
    mut loaded: Local<Vec<Entity>>,
) {
    let Some((began, waiting)) = playing.started.as_mut() else {
        loaded.clear();
        return;
    };
    for (person, _) in waiting.iter() {
        let Ok((name, _, Some(close))) = people.get(*person) else {
            continue;
        };
        if !loaded.contains(person) && server.is_loaded_with_dependencies(&close.0) {
            loaded.push(*person);
            info!(
                "scene: the head for close-ups of {name} loaded {:.0} ms after it began",
                began.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
    waiting.retain(|(person, face)| {
        let Ok((name, seen, _)) = people.get(*person) else {
            return false;
        };
        if seen.body_entity == *face {
            return true;
        }
        info!(
            "scene: {name} drawn with the head for close-ups {:.0} ms after it began",
            began.elapsed().as_secs_f64() * 1000.0
        );
        false
    });
}
