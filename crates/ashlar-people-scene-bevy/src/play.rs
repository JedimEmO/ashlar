//! Starting a scene once its people are there, and playing it on them each frame.

use std::collections::BTreeMap;

use ashlar_people_bevy::{
    AshlarPerson, Claims, CloseUp, Leaving, LookAt, Motion, PersonClips, PersonDrive, PersonFace,
    PersonFailed,
};
use ashlar_people_scene::{
    self as scene, Actor, ActorState, ClipFacts, Gaze, Script, Staged, Start,
};
use bevy::prelude::*;

use crate::{
    Asked, Happening, Phase, SceneAsset, SceneCamera, SceneEvent, ScenePlay, SceneStage, SceneView,
    StageOf,
};

/// A scene that plays: its plan, and who it holds.
#[derive(Debug)]
pub(crate) struct Playing {
    /// The scene as planned, again each time a role is lost.
    pub(crate) staged: Staged,
    script: Script,
    actors: BTreeMap<String, Actor>,
    lost: BTreeMap<String, f32>,
    /// The roles the scene holds, and their people.
    held: BTreeMap<String, Entity>,
    /// The scene's clock when its cues were last sent.
    heard: f32,
}

/// The people a scene takes over: their drive, their claims and their clips.
type People<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut PersonDrive,
        &'static mut Claims,
        Option<&'static PersonClips>,
        Has<PersonFailed>,
    ),
>;

/// How somebody stands, as their driver last wrote it.
fn start_of(drive: &PersonDrive) -> Start {
    Start {
        at: drive.at,
        facing: drive.facing,
        seen: drive.seen,
        motion: match &drive.motion {
            Motion::Rest => scene::Motion::Rest,
            Motion::Travel { clip, metres } => scene::Motion::Travel {
                clip: clip.clone(),
                metres: *metres,
            },
            Motion::Play { clip, time } => scene::Motion::Play {
                clip: clip.clone(),
                time: *time,
            },
        },
        look: drive.look.map(|look| Gaze {
            at: look.at,
            near: look.near,
            far: look.far,
        }),
    }
}

/// How far above the bone of the head a person's eyes are, metres.
const EYES_ABOVE_HEAD: f32 = 0.09;

/// How high `person`'s eyes are above their feet: their head's bone, as they stand, and a
/// little above it. A person with no skeleton has the scene's own guess.
fn eyes_of(person: Entity, bodies: &Query<&AshlarPerson>, places: &Query<&GlobalTransform>) -> f32 {
    let Ok(body) = bodies.get(person) else {
        return scene::EYES;
    };
    let head = body
        .bone_entities
        .iter()
        .find(|(name, _)| ashlar_people_bevy::known_bone_name(name) == "head")
        .and_then(|(_, bone)| places.get(*bone).ok());
    match (head, places.get(person)) {
        (Some(head), Ok(root)) => {
            let above = head.translation().y - root.translation().y + EYES_ABOVE_HEAD;
            if (1.0..2.2).contains(&above) {
                above
            } else {
                scene::EYES
            }
        }
        _ => scene::EYES,
    }
}

/// Somebody as a scene casts them: how they stand, their walk, their clips and how high
/// their eyes are. Their walk is the slowest of their looped clips that travel.
fn actor_of(drive: &PersonDrive, clips: &PersonClips, eyes: f32) -> Actor {
    let gait = clips
        .0
        .clips()
        .iter()
        .filter(|clip| clip.looped && clip.speed > 0.2)
        .min_by(|a, b| a.speed.total_cmp(&b.speed))
        .map(|clip| clip.name.clone());
    Actor {
        start: start_of(drive),
        gait,
        clips: clips
            .0
            .clips()
            .iter()
            .map(|clip| {
                (
                    clip.name.clone(),
                    ClipFacts {
                        duration: clip.duration,
                        speed: clip.speed,
                        looped: clip.looped,
                    },
                )
            })
            .collect(),
        eyes,
    }
}

/// Writes `state` as a person's drive.
fn write(drive: &mut PersonDrive, state: &ActorState) {
    let motion = match &state.motion {
        scene::Motion::Rest => Motion::Rest,
        scene::Motion::Travel { clip, metres } => Motion::Travel {
            clip: clip.clone(),
            metres: *metres,
        },
        scene::Motion::Play { clip, time } => Motion::Play {
            clip: clip.clone(),
            time: *time,
        },
    };
    let now = PersonDrive {
        at: state.at,
        facing: state.facing,
        seen: state.seen,
        motion,
        leaving: state.leaving.as_ref().map(|leaving| Leaving {
            clip: leaving.clip.clone(),
            time: leaving.time,
            progress: leaving.progress,
        }),
        look: state.look.map(|gaze| LookAt {
            at: gaze.at,
            near: gaze.near,
            far: gaze.far,
        }),
    };
    if *drive != now {
        *drive = now;
    }
}

/// The aspect of the camera a scene frames for.
fn aspect_of(cameras: &Query<&Camera, With<SceneCamera>>) -> f32 {
    cameras
        .iter()
        .find_map(Camera::logical_viewport_size)
        .filter(|size| size.y > 0.0)
        .map_or(16.0 / 9.0, |size| size.x / size.y)
}

/// Starts each scene waiting whose script has loaded and whose people have come.
#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "one pass over a scene's roles: who is cast, who has come, who is put at their \
              entrance, and the plan"
)]
pub(crate) fn start_scenes<S: SceneStage>(
    time: Res<Time>,
    stage: Option<Res<S>>,
    scripts: Res<Assets<SceneAsset>>,
    server: Res<AssetServer>,
    mut plays: Query<(Entity, &mut ScenePlay)>,
    mut people: People,
    (bodies, places): (Query<&AshlarPerson>, Query<&GlobalTransform>),
    mut events: MessageWriter<SceneEvent>,
    mut commands: Commands,
) {
    let Some(stage) = stage else {
        return;
    };
    for (entity, mut play) in &mut plays {
        let Phase::Waiting(waited) = play.phase else {
            continue;
        };
        let mut fail = |play: &mut ScenePlay, why: String, people: &mut People| {
            for person in play.cast.values() {
                if let Ok((_, mut claims, ..)) = people.get_mut(*person) {
                    claims.release(&play.claim);
                }
            }
            warn!("a scene could not be played: {why}");
            events.write(SceneEvent {
                scene: entity,
                what: Happening::Failed(why),
            });
            play.phase = Phase::Over;
        };
        let Some(script) = scripts.get(&play.script).map(|asset| asset.0.clone()) else {
            if server.load_state(&play.script).is_failed() {
                fail(&mut play, "its file did not load".to_owned(), &mut people);
            }
            continue;
        };
        if play.asked == Some(Asked::Stop) {
            fail(
                &mut play,
                "it was stopped before it began".to_owned(),
                &mut people,
            );
            continue;
        }
        let waited = waited + time.delta_secs();
        let given_up = waited >= ScenePlay::WAIT;
        let mut ready = true;
        let mut cast = BTreeMap::new();
        let mut missing = None;
        for role in &script.roles {
            let person = play.cast.get(&role.name).copied();
            let found = person.and_then(|person| people.get_mut(person).ok());
            let Some((mut drive, mut claims, clips, failed)) = found else {
                if !role.optional {
                    missing = Some(format!("nobody is cast as `{}`", role.name));
                }
                continue;
            };
            if failed {
                if !role.optional {
                    missing = Some(format!("`{}` did not load", role.name));
                }
                continue;
            }
            match clips {
                Some(clips) => {
                    let eyes =
                        person.map_or(scene::EYES, |person| eyes_of(person, &bodies, &places));
                    debug!("a scene casts {} with their eyes {eyes:.2} m up", role.name);
                    cast.insert(role.name.clone(), (person, actor_of(&drive, clips, eyes)));
                }
                None if given_up => {
                    if !role.optional {
                        missing = Some(format!("`{}` was not spawned in time", role.name));
                    }
                }
                None => {
                    ready = false;
                    // Put at their entrance, somebody far off is spawned there.
                    let enter = role
                        .enter
                        .as_deref()
                        .and_then(|enter| script.marks.get(enter));
                    if let Some(enter) = enter {
                        claims.claim(play.claim.clone(), play.priority);
                        // Seen there, they are spawned there; but not before the ground
                        // they stand on is known, or they would be drawn at a height
                        // nobody knows.
                        let at = Vec2::from(enter.at);
                        let height = stage.ground(at).height(drive.at.y);
                        drive.at = Vec3::new(at.x, height.unwrap_or(drive.at.y), at.y);
                        drive.seen = height.is_some();
                    }
                }
            }
        }
        if let Some(why) = missing {
            fail(&mut play, why, &mut people);
            continue;
        }
        if !ready {
            play.phase = Phase::Waiting(waited);
            continue;
        }
        let actors: BTreeMap<String, Actor> = cast
            .iter()
            .map(|(role, (_, actor))| (role.clone(), actor.clone()))
            .collect();
        let staged = match Staged::plan(&script, &actors, &BTreeMap::new(), &StageOf(&*stage)) {
            Ok(staged) => staged,
            Err(error) => {
                fail(&mut play, error.to_string(), &mut people);
                continue;
            }
        };
        for warning in staged.warnings() {
            warn!("a scene makes do: {warning}");
        }
        let mut held = BTreeMap::new();
        for (role, (person, _)) in cast {
            let Some(person) = person else {
                continue;
            };
            if let Ok((_, mut claims, ..)) = people.get_mut(person) {
                claims.claim(play.claim.clone(), play.priority);
            }
            if let Some(path) = play.close_ups.get(&role) {
                commands
                    .entity(person)
                    .insert(CloseUp(server.load(path.clone())));
            }
            held.insert(role, person);
        }
        play.phase = Phase::Playing(Box::new(Playing {
            staged,
            script,
            actors,
            lost: BTreeMap::new(),
            held,
            heard: -1.0,
        }));
        events.write(SceneEvent {
            scene: entity,
            what: Happening::Started,
        });
    }
}

/// Lets everybody a scene holds go, where its drive last put them.
fn let_go(
    playing: &mut Playing,
    claim: &str,
    people: &mut Query<(&mut PersonDrive, &mut Claims, Option<&mut PersonFace>)>,
    commands: &mut Commands,
) {
    for (_, person) in std::mem::take(&mut playing.held) {
        if let Ok((_, mut claims, _)) = people.get_mut(person) {
            claims.release(claim);
            commands
                .entity(person)
                .try_remove::<(CloseUp, PersonFace)>();
        }
    }
}

/// Plays each scene a frame on, and ends the ones that are over.
#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "one frame of a scene: what was asked of it, who it lost, where everybody is, \
              its cues and its end"
)]
pub(crate) fn play_scenes<S: SceneStage>(
    time: Res<Time>,
    stage: Option<Res<S>>,
    mut plays: Query<(Entity, &mut ScenePlay)>,
    mut people: Query<(&mut PersonDrive, &mut Claims, Option<&mut PersonFace>)>,
    cameras: Query<&Camera, With<SceneCamera>>,
    mut view: ResMut<SceneView>,
    mut events: MessageWriter<SceneEvent>,
    mut commands: Commands,
) {
    let Some(stage) = stage else {
        return;
    };
    let stage = StageOf(&*stage);
    let aspect = aspect_of(&cameras);
    let mut seen = None;
    for (entity, mut play) in &mut plays {
        let play = &mut *play;
        let Phase::Playing(playing) = &mut play.phase else {
            continue;
        };
        let mut say = |what: Happening| {
            events.write(SceneEvent {
                scene: entity,
                what,
            });
        };
        if play.asked == Some(Asked::Stop) {
            play.asked = None;
            let_go(playing, &play.claim, &mut people, &mut commands);
            say(Happening::Stopped);
            play.phase = Phase::Over;
            continue;
        }
        if !play.paused {
            play.clock += time.delta_secs();
        }
        if play.asked == Some(Asked::Skip) {
            play.asked = None;
            play.clock = playing.staged.length();
            play.paused = false;
            playing.heard = play.clock;
            say(Happening::Skipped);
        }

        // Anybody something stronger has taken, or who is gone, is lost to the scene.
        let lost: Vec<String> = playing
            .held
            .iter()
            .filter(|(_, person)| {
                !people
                    .get(**person)
                    .is_ok_and(|(_, claims, _)| claims.holds(&play.claim))
            })
            .map(|(role, _)| role.clone())
            .collect();
        let mut stopped = false;
        for role in lost {
            let Some(person) = playing.held.remove(&role) else {
                continue;
            };
            if let Ok((_, mut claims, _)) = people.get_mut(person) {
                claims.release(&play.claim);
                commands
                    .entity(person)
                    .try_remove::<(CloseUp, PersonFace)>();
            }
            say(Happening::Lost(role.clone()));
            if playing.script.role(&role).is_some_and(|role| role.optional) {
                playing.lost.insert(role, play.clock);
                match Staged::plan(&playing.script, &playing.actors, &playing.lost, &stage) {
                    Ok(staged) => playing.staged = staged,
                    Err(_) => stopped = true,
                }
            } else {
                stopped = true;
            }
        }
        if stopped {
            let_go(playing, &play.claim, &mut people, &mut commands);
            say(Happening::Stopped);
            play.phase = Phase::Over;
            continue;
        }

        let moment = playing.staged.moment(play.clock, &stage, aspect);
        for (role, person) in &playing.held {
            let (Some(now), Ok((mut drive, _, face))) =
                (moment.actors.get(role), people.get_mut(*person))
            else {
                continue;
            };
            write(&mut drive, now);
            let laid = PersonFace(now.face.clone());
            match face {
                Some(mut face) => {
                    if *face != laid {
                        *face = laid;
                    }
                }
                None => {
                    commands.entity(*person).insert(laid);
                }
            }
        }
        if moment.camera.is_some() {
            seen = moment.camera;
        }
        if play.clock < playing.heard {
            playing.heard = play.clock;
        }
        for (_, cue) in playing.staged.cues(playing.heard, play.clock) {
            say(Happening::Cue(cue.clone()));
        }
        playing.heard = play.clock;
        if play.clock >= playing.staged.length() {
            let_go(playing, &play.claim, &mut people, &mut commands);
            say(Happening::Ended);
            play.phase = Phase::Over;
            seen = None;
        }
    }
    if view.0 != seen {
        view.0 = seen;
    }
}
