//! Stills of the slice, taken without a window: how an agent or a test looks
//! at it.
//!
//! `--tour <dir>` takes the nine [`tour`] shots into `<dir>/<name>.png` and
//! exits; `--shot <name> --screenshot <path>` takes one; and `--screenshot
//! <path>` with `--at`, `--yaw`, `--pitch`, `--hour`, `--storm` and `--doors`
//! takes any. Each shot moves the player, stops the day at its hour and sets
//! the weather at once, then waits as the loading screen does (every chunk in
//! range revealed, every root spawned, every worn map loaded) and for no
//! pipeline to be compiling, then for 30 frames, and captures. A shot not
//! ready after 6,000 frames fails the run.
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ashlar_bevy::prelude::AshlarJoint;
use bevy::{
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::{PipelineCache, PipelineDescriptor},
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

use crate::{
    colliders::Player,
    hud::Loading,
    landmarks::{BRIDGE, BRIDGE_DECK, COTTAGE_DOOR, GREEN, KEEP_GATE, SPAWN, SPAWN_YAW},
    sky::{DayCycle, Weather},
};

/// How every hinge and slider stands for a shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doors {
    /// At its open limit.
    Open,
    /// At zero, where it was authored.
    Shut,
}

/// Where a still is taken from, and in what light.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// Its name, and the file's in a tour.
    pub name: String,
    /// World `[x, z]` of the player's feet.
    pub at: [f32; 2],
    /// Radians about `+Y`; zero looks along `-Z`.
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    /// The feet are put this high above the terrain, and fall to whatever is
    /// under them.
    pub drop: f32,
    /// Or at this height, for a deck above the terrain.
    pub height: Option<f32>,
    /// The camera this far above the eye.
    pub lift: f32,
    /// The hour the day stops at.
    pub hour: f32,
    /// The full storm, or dry.
    pub storm: bool,
    /// How the doors stand, or as the recipes left them.
    pub doors: Option<Doors>,
}

/// The yaw that looks along world `(dx, dz)`.
fn facing(dx: f32, dz: f32) -> f32 {
    (-dx).atan2(-dz)
}

impl Shot {
    /// A shot of the spawn at 10:00, which `--at` and the rest change.
    #[must_use]
    pub fn spawn() -> Self {
        Self {
            name: "spawn".into(),
            at: SPAWN,
            yaw: SPAWN_YAW,
            pitch: -0.04,
            drop: 0.5,
            height: None,
            lift: 0.0,
            hour: 10.0,
            storm: false,
            doors: None,
        }
    }

    /// The tour shot called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        tour().into_iter().find(|shot| shot.name == name)
    }
}

/// The nine stills of the tour, in the order it takes them.
#[must_use]
pub fn tour() -> Vec<Shot> {
    let spawn = Shot::spawn();
    let green = Shot {
        name: "green".into(),
        // West of the green and a little south, looking east across it past
        // the lamp: two of its cottages, and the timber cottage beyond.
        at: [GREEN[0] - 18.0, GREEN[1] - 6.0],
        yaw: facing(18.0, 6.0),
        pitch: -0.1,
        hour: 15.0,
        ..spawn.clone()
    };
    // The front door faces -Z; its wall is 2.74 m north of the doorstep.
    let wall = COTTAGE_DOOR[1] + 2.74;
    vec![
        spawn.clone(),
        green.clone(),
        Shot {
            name: "cottage-door".into(),
            at: [COTTAGE_DOOR[0], COTTAGE_DOOR[1] - 3.5],
            yaw: facing(0.0, 1.0),
            pitch: -0.05,
            hour: 11.0,
            doors: Some(Doors::Open),
            ..spawn.clone()
        },
        Shot {
            name: "cottage-inside".into(),
            at: [COTTAGE_DOOR[0], wall + 2.4],
            yaw: facing(0.0, -1.0),
            pitch: -0.08,
            drop: 0.6,
            hour: 11.0,
            doors: Some(Doors::Shut),
            ..spawn.clone()
        },
        Shot {
            // On the deck west of the crown, looking along it and up the
            // river: the deck, a parapet, the water and the reeds.
            name: "bridge".into(),
            at: [BRIDGE[0] - 7.0, BRIDGE[1]],
            yaw: facing(1.0, 0.8),
            pitch: -0.2,
            height: Some(BRIDGE_DECK + 1.0),
            hour: 12.0,
            ..spawn.clone()
        },
        Shot {
            name: "keep-gate".into(),
            at: [KEEP_GATE[0] - 8.0, KEEP_GATE[1]],
            yaw: facing(1.0, 0.0),
            pitch: 0.05,
            hour: 14.0,
            doors: Some(Doors::Shut),
            ..spawn.clone()
        },
        Shot {
            // Over the keep's doorstep, high enough to see past the crest
            // between the keep and the river.
            name: "far-view".into(),
            at: KEEP_GATE,
            yaw: facing(-1.0, 0.0),
            pitch: -0.05,
            lift: 12.0,
            hour: 16.0,
            ..spawn.clone()
        },
        Shot {
            name: "night".into(),
            hour: 23.0,
            ..spawn
        },
        Shot {
            name: "storm".into(),
            storm: true,
            ..green
        },
    ]
}

/// The image a headless app draws into, 1280 × 800.
#[derive(Resource, Clone)]
pub struct RenderTo(pub Handle<Image>);

/// Whether the render world had no render pipeline left to compile on its
/// last frame. A piece whose pipeline is still compiling is not drawn.
///
/// Compute pipelines are not waited for. On a device held to WebGL2's limits
/// Bevy still queues one whose shader it never loads, which would wait for
/// ever, and nothing the slice draws needs a compute pass.
#[derive(Resource, Clone, Default)]
pub struct PipelinesReady(pub Arc<AtomicBool>);

fn note_pipelines(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    let waiting = cache.waiting_pipelines().any(|id| {
        cache.pipelines().nth(id).is_some_and(|pipeline| {
            matches!(
                pipeline.descriptor,
                PipelineDescriptor::RenderPipelineDescriptor(_)
            )
        })
    });
    ready.0.store(!waiting, Ordering::Relaxed);
}

/// How the doors stand now, which [`hold_doors`] keeps them at.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorsHeld(pub Option<Doors>);

/// Put every hinge and slider where [`DoorsHeld`] says, at once.
pub fn hold_doors(held: Res<DoorsHeld>, mut joints: Query<&mut AshlarJoint>) {
    let Some(doors) = held.0 else {
        return;
    };
    for mut joint in &mut joints {
        let Some([low, high]) = joint.limits() else {
            continue;
        };
        let wanted = match doors {
            Doors::Open if low.abs() > high.abs() => low,
            Doors::Open => high,
            Doors::Shut => 0.0,
        };
        if joint.position.to_bits() != wanted.to_bits()
            || joint.target.to_bits() != wanted.to_bits()
        {
            joint.target = wanted;
            joint.position = wanted;
        }
    }
}

/// Frames to let a ready view settle before the capture: shadows, exposure
/// and a texture uploaded on the frame before all take a frame or two.
pub const SETTLE: u32 = 30;

/// Frames a shot may wait to be ready before the run fails.
pub const GIVE_UP: u32 = 6000;

/// The shots still to take, and how the one in hand is getting on.
#[derive(Resource, Debug)]
pub struct Captures {
    shots: Vec<(Shot, PathBuf)>,
    next: usize,
    /// Whether the shot in hand has been set up.
    placed: bool,
    /// Frames since it was set up, and since it was ready.
    frames: u32,
    settled: u32,
    /// A screenshot is on its way.
    taking: bool,
}

impl Captures {
    /// Take `shots`, each into its path.
    #[must_use]
    pub fn new(shots: Vec<(Shot, PathBuf)>) -> Self {
        Self {
            shots,
            next: 0,
            placed: false,
            frames: 0,
            settled: 0,
            taking: false,
        }
    }
}

/// Registers the captures and the render world's pipeline check.
pub fn plugin(shots: Vec<(Shot, PathBuf)>) -> impl Fn(&mut App) {
    move |app: &mut App| {
        let ready = PipelinesReady::default();
        app.insert_resource(Captures::new(shots.clone()))
            .insert_resource(ready.clone())
            .init_resource::<DoorsHeld>()
            .add_systems(Update, hold_doors)
            .add_systems(Last, capture);
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .insert_resource(ready)
                .add_systems(Render, note_pipelines.in_set(RenderSystems::Cleanup));
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn capture(
    mut commands: Commands,
    mut captures: ResMut<Captures>,
    loading: Res<Loading>,
    pipelines: Res<PipelinesReady>,
    target: Option<Res<RenderTo>>,
    mut players: Query<&mut Player>,
    mut day: ResMut<DayCycle>,
    mut weather: ResMut<Weather>,
    mut doors: ResMut<DoorsHeld>,
    mut exit: MessageWriter<AppExit>,
) {
    if captures.taking {
        return;
    }
    let Some((shot, path)) = captures.shots.get(captures.next).cloned() else {
        exit.write(AppExit::Success);
        return;
    };
    if !captures.placed {
        let mut placed = false;
        for mut player in &mut players {
            player.place(shot.at, shot.yaw, shot.pitch, shot.drop);
            player.lift = shot.lift;
            player.land_at = shot.height;
            player.controlled = false;
            placed = true;
        }
        if !placed {
            return;
        }
        *day = DayCycle {
            hour: shot.hour,
            running: false,
            ..*day
        };
        *weather = Weather::settled(shot.storm);
        doors.0 = shot.doors;
        captures.placed = true;
        captures.frames = 0;
        captures.settled = 0;
        return;
    }
    captures.frames += 1;
    let standing = players
        .iter()
        .all(|player| player.landing.is_none() && player.walker.grounded);
    let compiled = pipelines.0.load(Ordering::Relaxed);
    if captures.frames > GIVE_UP {
        let feet: Vec<Vec3> = players.iter().map(|p| p.walker.feet).collect();
        error!(
            "gave up on shot {} after {GIVE_UP} frames: {:?}, standing {standing} at {feet:?}, \
             pipelines compiled {compiled}",
            shot.name, *loading
        );
        exit.write(AppExit::error());
        return;
    }
    if !(loading.ready && standing && compiled) {
        captures.settled = 0;
        return;
    }
    captures.settled += 1;
    if captures.settled < SETTLE {
        return;
    }
    captures.taking = true;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Some(player) = players.iter().next() {
        info!(
            "shot {}: feet {:.2}, after {} frames",
            shot.name, player.walker.feet, captures.frames
        );
    }
    let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(save_to_disk(path))
        .observe(
            |_: On<ScreenshotCaptured>, mut captures: ResMut<Captures>| {
                captures.next += 1;
                captures.placed = false;
                captures.taking = false;
            },
        );
}
