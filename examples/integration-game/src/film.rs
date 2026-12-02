//! Films: a shot run on at a fixed step, every few frames written, so what moves can be
//! looked at frame by frame.
//!
//! A still shows where people stand and what clips into what. It cannot show a pop, a
//! foot that slides or a frame where somebody is drawn in no pose at all: those are
//! between frames. `--film <dir>` takes the shot a still would, waits for it as a still
//! does, and then runs the game on at a fixed step of `--film-step` seconds (a sixtieth
//! by default) with the day running, writing every `--film-every`th frame (6 by default)
//! for `--film-for` seconds (3 by default) into `<dir>/f<frame>.png`. The frames are the
//! game's own sequence, so a crossfade, a turn or a change of clothes is filmed as it
//! plays and not as separate launches held at each time. A scene held with `--scene-at`
//! plays on from that time when the film starts.
//!
//! `--film-storm 1` brings a storm in as the film starts and `--film-storm 0` sends one
//! away; `--storm-level L` holds the shot's storm that far in until then.
//!
//! `--film-dolly VX,VY,VZ` moves the camera at that speed, world metres a second, from
//! where the shot put it, for a level of detail met at a walking pace.
//!
//! `--film-player T,X,Z` puts the player at world `[X, Z]` `T` seconds into the film,
//! to stand in a walker's way and then step out of it.
//!
//! `--film-walk VX,VZ` walks the player at that speed, world metres a second, from
//! where the shot put it, for as long as the film runs: a wake behind somebody wading.
//!
//! `--film-feet free` leaves everybody's feet where their clips have them, unheld, to
//! set a film beside the same one with them held.
//!
//! `--film-before N` writes the first `N` frames the game draws, before the film starts,
//! into `<dir>/b<frame>.png`, counted from the first as `before.txt` counts them: what
//! somebody looked like while the shot was loading.
//!
//! `--log <dir>` with a still, or any shot that is not a film, writes the film's log of
//! every frame into `<dir>/before.txt`, so what differs between two runs of a still can
//! be read beside what they drew.
//!
//! `--film-follow NAME@DX,DY,DZ[,LOOK]` keeps the camera at that offset from the
//! person called `NAME`, in world axes, looking at their feet `LOOK` metres up (0.9 by
//! default), so the ground moves under them and a foot that slides can be seen against
//! it.
//!
//! Each frame of the film writes a line into `<dir>/film.txt` with where the camera is,
//! and one for every person spawned: their name, where their feet are, which way they
//! face, the clip they are in and how far, the clip they are leaving and how far that has
//! gone, their level of detail, whether they are posed and whether they are drawn, how far
//! their head is turned to look at something, where their drive puts their feet and
//! whether it has them seen, where their ankles and the balls of their feet are, left
//! then right, and where their hips and the grips of their right and left hands are. A
//! line a frame for every tool of somebody's work says where the point it is held at is
//! and which way its handle runs. The frames before the film starts are logged into
//! `<dir>/before.txt`, counted from the first.

use std::{fmt::Write as _, io::Write as _, path::PathBuf};

use ashlar_people_bevy::{PersonAnimation, PersonLevel, Posed};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    transform::TransformSystems,
};

use crate::SliceCamera;

/// What `--film` takes. See the module's documentation.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Film {
    /// Seconds filmed.
    pub seconds: f32,
    /// Every how many frames one is written.
    pub every: u32,
    /// Seconds a frame.
    pub step: f32,
    /// Who the camera follows, if anybody.
    pub follow: Option<Follow>,
    /// A storm brought in, or sent away, as the film starts.
    pub storm: Option<bool>,
    /// How fast the camera moves while the film runs, world metres a second.
    pub dolly: Option<Vec3>,
    /// Seconds into the film the player steps to world `[x, z]`, out of a walker's way.
    pub player: Option<(f32, [f32; 2])>,
    /// How fast the player walks while the film runs, world `[x, z]` metres a second.
    pub walk: Option<[f32; 2]>,
    /// Whether the feet are left where the clips have them, for a film to set beside one
    /// with them held.
    pub free_feet: bool,
    /// The film's directory, where the frames before it starts are logged too.
    pub dir: Option<PathBuf>,
    /// How many of the frames before it starts are written.
    pub before: u32,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            seconds: 3.0,
            every: 6,
            step: 1.0 / 60.0,
            follow: None,
            storm: None,
            dolly: None,
            player: None,
            walk: None,
            free_feet: false,
            dir: None,
            before: 0,
        }
    }
}

/// A person the camera keeps to.
#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    /// Their name.
    pub name: String,
    /// Where the camera is from their feet, world axes, metres.
    pub offset: Vec3,
    /// How high above their feet it looks, metres.
    pub look: f32,
}

impl Follow {
    /// `NAME@DX,DY,DZ[,LOOK]`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (name, numbers) = text.split_once('@')?;
        let numbers: Vec<f32> = numbers
            .split(',')
            .map(|v| v.trim().parse().ok())
            .collect::<Option<_>>()?;
        let (offset, look) = match numbers.as_slice() {
            [x, y, z] => (Vec3::new(*x, *y, *z), 0.9),
            [x, y, z, look] => (Vec3::new(*x, *y, *z), *look),
            _ => return None,
        };
        Some(Self {
            name: name.to_owned(),
            offset,
            look,
        })
    }
}

/// The film being taken: its directory and the frame being run, from 0 on the first frame
/// run at the fixed step. `None` before it starts and after it ends.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Filming {
    /// Where its frames go.
    pub dir: Option<PathBuf>,
    /// The frame it is at.
    pub frame: Option<u32>,
}

/// The film's systems: the camera that follows, and the film's log.
pub fn plugin(app: &mut App) {
    app.init_resource::<Filming>()
        .add_systems(Update, (step_aside, free_feet))
        .add_systems(
            PostUpdate,
            (
                follow.before(TransformSystems::Propagate),
                log.after(TransformSystems::Propagate)
                    .after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
                write_before,
            ),
        );
}

/// Takes the lock off everybody's feet, for a film with `--film-feet free`.
fn free_feet(
    film: Option<Res<Film>>,
    mut commands: Commands,
    people: Query<Entity, Added<ashlar_people_bevy::PersonFeet>>,
) {
    if film.is_none_or(|film| !film.free_feet) {
        return;
    }
    for person in &people {
        commands
            .entity(person)
            .remove::<ashlar_people_bevy::PersonFeet>();
    }
}

/// Puts the player where the film says, when it says.
fn step_aside(
    film: Option<Res<Film>>,
    filming: Res<Filming>,
    mut players: Query<&mut crate::colliders::Player>,
) {
    let (Some(film), Some(frame)) = (film, filming.frame) else {
        return;
    };
    if let Some([vx, vz]) = film.walk {
        // A walk: the feet go on by a step's worth each frame and say how
        // fast they go, so what watches the walker sees it walking.
        for mut player in &mut players {
            player.walker.feet.x += vx * film.step;
            player.walker.feet.z += vz * film.step;
            player.walker.velocity.x = vx;
            player.walker.velocity.z = vz;
        }
    }
    let Some((at, [x, z])) = film.player else {
        return;
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few thousand frames"
    )]
    let when = (at / film.step).round() as u32;
    if frame != when {
        return;
    }
    for mut player in &mut players {
        let (yaw, pitch) = (player.walker.yaw, player.walker.pitch);
        player.place([x, z], yaw, pitch, 0.5);
    }
}

/// Keeps the camera at its offset from the person it follows, or moves it by the dolly.
fn follow(
    film: Option<Res<Film>>,
    filming: Res<Filming>,
    people: Query<(&Name, &Transform), Without<SliceCamera>>,
    mut cameras: Query<&mut Transform, With<SliceCamera>>,
    mut from: Local<Option<Transform>>,
) {
    let Some(film) = film else {
        return;
    };
    if let Some(dolly) = film.dolly {
        let Some(frame) = filming.frame else {
            *from = None;
            return;
        };
        for mut camera in &mut cameras {
            let start = *from.get_or_insert(*camera);
            #[expect(clippy::cast_precision_loss, reason = "a few thousand frames")]
            let moved = dolly * film.step * frame as f32;
            *camera = Transform {
                translation: start.translation + moved,
                ..start
            };
        }
        return;
    }
    let Some(follow) = film.follow.as_ref() else {
        return;
    };
    let feet = people
        .iter()
        .find(|(name, _)| name.as_str() == follow.name)
        .map(|(_, transform)| transform.translation);
    let Some(feet) = feet else {
        return;
    };
    let eye = feet + follow.offset;
    let target = feet + Vec3::Y * follow.look;
    for mut camera in &mut cameras {
        *camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    }
}

/// Writes each of the first [`Film::before`] frames before the film starts, counted as
/// the log counts them.
fn write_before(
    mut commands: Commands,
    filming: Res<Filming>,
    film: Option<Res<Film>>,
    target: Option<Res<crate::capture::RenderTo>>,
    mut before: Local<u32>,
) {
    let Some(film) = film else {
        return;
    };
    let Some(dir) = film.dir.clone().filter(|_| filming.dir.is_none()) else {
        return;
    };
    *before += 1;
    if *before > film.before {
        return;
    }
    let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(save_to_disk(dir.join(format!("b{:05}.png", *before))));
}

/// A line a person a frame, into `film.txt`.
#[allow(clippy::type_complexity, reason = "a Bevy query")]
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn log(
    filming: Res<Filming>,
    film: Option<Res<Film>>,
    time: Res<Time>,
    mut before: Local<u32>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    people: Query<(
        &Name,
        &GlobalTransform,
        Option<&PersonAnimation>,
        Option<&PersonLevel>,
        Option<&Posed>,
        Option<&InheritedVisibility>,
        Option<&ashlar_people_bevy::AshlarPerson>,
        Option<&ashlar_people_bevy::PersonDrive>,
    )>,
    joints: Query<&GlobalTransform>,
    tools: Query<(&ashlar_bevy::prelude::AshlarThing, &GlobalTransform)>,
    village: Option<Res<ashlar_people_life_bevy::VillageLife>>,
) {
    // Before the film starts its frames are counted from the first, into `before.txt`.
    let (dir, frame, log_file) = match (&filming.dir, filming.frame) {
        (Some(dir), Some(frame)) => (dir.clone(), frame, "film.txt"),
        _ => match film.as_ref().and_then(|film| film.dir.clone()) {
            Some(dir) if filming.dir.is_none() => {
                *before += 1;
                (dir, *before, "before.txt")
            }
            _ => return,
        },
    };
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let (eye, ahead) = (camera.translation(), camera.forward());
    let mut lines = format!(
        "{frame} {:.4} camera {:.3} {:.3} {:.3} looking {:.3} {:.3} {:.3}\n",
        time.elapsed_secs(),
        eye.x,
        eye.y,
        eye.z,
        ahead.x,
        ahead.y,
        ahead.z
    );
    for (name, place, animation, level, posed, shown, person, drive) in &people {
        let Some(animation) = animation else {
            continue;
        };
        let feet = place.translation();
        let (_, rotation, _) = place.to_scale_rotation_translation();
        let facing = rotation * Vec3::Z;
        let leaving = animation
            .leaving
            .as_ref()
            .map_or_else(String::new, |leaving| {
                format!(
                    " leaving {} {:.3} {:.3}",
                    leaving.clip, leaving.time, leaving.progress
                )
            });
        let soles = body_of(person, &joints);
        let _ = writeln!(
            lines,
            "{frame} {:.4} {name} feet {:.3} {:.3} {:.3} facing {:.3} {:.3} clip {} {:.3}{leaving} \
             level {:?} posed {} shown {} look {:.3} {:.3} driven {:.3} {:.3} {:.3} {} soles{soles}",
            time.elapsed_secs(),
            feet.x,
            feet.y,
            feet.z,
            facing.x,
            facing.z,
            animation.clip.as_deref().unwrap_or("-"),
            animation.time,
            level.copied().unwrap_or_default(),
            posed.is_none_or(|posed| posed.0),
            shown.is_none_or(|shown| shown.get()),
            animation.look.x,
            animation.look.y,
            drive.map_or(f32::NAN, |drive| drive.at.x),
            drive.map_or(f32::NAN, |drive| drive.at.y),
            drive.map_or(f32::NAN, |drive| drive.at.z),
            drive.is_some_and(|drive| drive.seen),
        );
    }
    if let Some(village) = village {
        log_tools(&mut lines, frame, time.elapsed_secs(), &tools, &village);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(log_file))
    {
        let _ = file.write_all(lines.as_bytes());
    }
}

/// A line a tool of somebody's work, into the film's log: the point it is held at, and
/// which way its handle runs.
fn log_tools(
    lines: &mut String,
    frame: u32,
    seconds: f32,
    tools: &Query<(&ashlar_bevy::prelude::AshlarThing, &GlobalTransform)>,
    village: &ashlar_people_life_bevy::VillageLife,
) {
    for (thing, place) in tools {
        let Some(grip) = village.0.as_ref().and_then(|life| {
            life.village()
                .places
                .iter()
                .flat_map(|place| &place.tools)
                .find(|tool| tool.thing == thing.id)
        }) else {
            continue;
        };
        let at = place.transform_point(Vec3::from_array(grip.grip));
        let handle = place.rotation() * Vec3::X;
        let _ = writeln!(
            lines,
            "{frame} {:.4} tool {} grip {:.4} {:.4} {:.4} handle {:.4} {:.4} {:.4} both {}",
            seconds, thing.id, at.x, at.y, at.z, handle.x, handle.y, handle.z, grip.both_hands,
        );
    }
}

/// Where a person's ankles and the balls of their feet are, left then right, then their
/// hips and the grips of their right hand and their left, as the film's log writes them.
fn body_of(
    person: Option<&ashlar_people_bevy::AshlarPerson>,
    joints: &Query<&GlobalTransform>,
) -> String {
    let place = |joint: Option<&Entity>| {
        joint
            .and_then(|joint| joints.get(*joint).ok())
            .map_or(Vec3::NAN, GlobalTransform::translation)
    };
    let bone = |names: &[&str]| {
        place(person.and_then(|person| {
            names
                .iter()
                .find_map(|name| person.bone_entities.get(*name))
        }))
    };
    let mut soles = String::new();
    for name in ["foot_l", "ball_l", "foot_r", "ball_r"] {
        let at = bone(&[name]);
        let _ = write!(soles, " {:.4} {:.4} {:.4}", at.x, at.y, at.z);
    }
    let hips = bone(&["pelvis", "hips"]);
    let _ = write!(soles, " hips {:.4} {:.4} {:.4}", hips.x, hips.y, hips.z);
    let _ = write!(soles, " hands");
    for socket in [
        ashlar_people_bevy::SocketId::HandGripR,
        ashlar_people_bevy::SocketId::HandGripL,
    ] {
        let at = place(person.and_then(|person| person.socket_entities.get(&socket)));
        let _ = write!(soles, " {:.4} {:.4} {:.4}", at.x, at.y, at.z);
    }
    soles
}
