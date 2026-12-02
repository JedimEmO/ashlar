//! Stills of the slice, taken without a window: how an agent or a test looks
//! at it.
//!
//! `--tour <dir>` takes the [`tour`] shots into `<dir>/<name>.png` and
//! exits; `--shot <name> --screenshot <path>` takes one; and `--screenshot
//! <path>` with `--at`, `--yaw`, `--pitch`, `--hour`, `--storm` and `--doors`
//! takes any. Each shot turns on its look, moves the player, stops the day at
//! its hour and sets the weather at once, then waits as the loading screen
//! does (every chunk in range revealed, every root spawned, every worn map
//! loaded) and for no pipeline to be compiling, then for 30 frames, and
//! captures. A shot not ready after 6,000 frames fails the run.
//!
//! `--looks plain,soft,heavy` takes each still once in each look, one still's
//! looks after another, into `<name>@<look>.png`, and then writes
//! `<name>.compare.png` with the looks side by side, left to right in the
//! order given, each at full size.
//!
//! Once a shot is ready the particles are settled: [`AshlarClock::settle`]
//! clears every emitter, runs [`SETTLE_STEPS`] steps at once and holds the
//! clock, so fire, smoke, motes, grain and the fires' flicker are the same on
//! every run.
//!
//! On the frame a shot is ready the capture also moves Bevy's virtual time on
//! to the next whole turn of its wrap period ([`to_next_wrap`]). On the frame
//! after, which is the first to draw at that time, it moves Bevy's
//! `FrameCount` on to the next whole [`FRAME_PHASE`] ([`next_phase`]) and
//! resets the temporal resolve's history, and on a camera with a temporal
//! resolve waits [`RESOLVE_FRAMES`] rather than [`SETTLE`]. The jitter, the
//! haze's dither, the shadow filter's rotation and SSAO's noise all follow
//! the frame count, and the trees' sway follows the shaders' wrapped time, so
//! they run the same sequence before every still. The count goes forward and
//! never back to 0, because Bevy's mesh preprocessing reads a piece's
//! previous transform only on the frame whose count it was written at.
//! `--compare <a> <b>` holds two runs to [`REPEAT_CEILING`]. The clouds drift
//! on the particles' clock, so the settle puts them in one place too. One frame
//! before the rewind every held foot is let go and everybody is posed afresh,
//! whatever their level of detail, so nobody stands as the loading left them.
//! `--diff <accepted> <current>` reports by the same measure ([`diff_stills`])
//! and writes the changed stills beside the accepted ones ([`half`],
//! [`stacked`] and [`side_by_side`]).
//!
//! Three other uses of the same shots, by [`Mode`]: `--flicker <dir>`
//! counts the pixels that change between consecutive frames with the day
//! running and every other clock stopped; `--ghost <dir>` takes the
//! [`ghost_tour`] in motion against the same state held; `--time <dir>`
//! times [`TIMED_FRAMES`] frames of each with the clock running.
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ashlar_bevy::{
    particles::render::SIMULATE_LABEL,
    prelude::{AshlarClock, AshlarJoint},
};
use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    asset::RenderAssetUsages,
    diagnostic::{DiagnosticsStore, FrameCount},
    ecs::system::SystemParam,
    platform::time::Instant,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::{Extent3d, PipelineCache, PipelineDescriptor, TextureDimension},
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

use crate::{
    SliceCamera,
    colliders::Player,
    hud::Loading,
    landmarks::{
        BRIDGE, BRIDGE_DECK, CANDLE_VIEW, CHIMNEY_VIEW, COTTAGE_DOOR, GREEN, HOUSE_DOORS,
        KEEP_GATE, SPAWN, SPAWN_YAW, house_view, station,
    },
    look::Looks,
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
    /// Or the camera here, world `[x, y, z]`, flying free of the walker,
    /// for a view from where nobody can stand, as outside the station. The
    /// feet still land at `at`, so the shot waits for its ground as any
    /// other, and the camera looks along `yaw` and `pitch`.
    pub eye: Option<[f32; 3]>,
    /// The hour the day stops at.
    pub hour: f32,
    /// The full storm, or dry.
    pub storm: bool,
    /// Or this far into a storm, held there; it wins over `storm`.
    pub storm_level: Option<f32>,
    /// How the doors stand, or as the recipes left them.
    pub doors: Option<Doors>,
    /// The look the still is taken in, by name, or the one on.
    pub look: Option<String>,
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
            eye: None,
            hour: 10.0,
            storm: false,
            storm_level: None,
            doors: None,
            look: None,
        }
    }

    /// The tour shot called `name`, the settlement's or the station's.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        tour()
            .into_iter()
            .chain(station_tour())
            .chain(metropolis_tour())
            .find(|shot| shot.name == name)
    }

    /// A shot of `place`'s spawn at 10:00, on its deck where it has one.
    #[must_use]
    pub fn spawn_in(place: crate::place::Place) -> Self {
        let (at, yaw, height) = place.spawn();
        Self {
            at,
            yaw,
            height,
            ..Self::spawn()
        }
    }
}

/// A still taken at the house view called `view` (see
/// [`HOUSE_VIEWS`](crate::landmarks::HOUSE_VIEWS)), named `name`, at `hour`,
/// with every door open. Upstairs, the feet are put above the upper floor and
/// fall onto it.
///
/// # Panics
///
/// No view has that name.
#[must_use]
pub fn at_view(name: &str, view: &str, hour: f32, base: &Shot) -> Shot {
    let (_, at, towards, storey) =
        house_view(view).unwrap_or_else(|| panic!("no house view {view}"));
    Shot {
        name: name.into(),
        at,
        yaw: facing(towards[0] - at[0], towards[1] - at[1]),
        pitch: -0.06,
        drop: if storey == 0 { 0.6 } else { 3.5 },
        hour,
        doors: Some(Doors::Open),
        ..base.clone()
    }
}

/// The stills of the tour, in the order it takes them: the slice's nine,
/// then the houses' (the street, inside each house looking out, outside each
/// looking in by day and by night, a room of each kind, the village by night,
/// the 60 m handover of a lit window by night and by day, and rooms by their
/// own light, and three things up close), then the air's, then the lens's,
/// then the populated settlement's, then the people's. 72 in all.
#[must_use]
pub fn tour() -> Vec<Shot> {
    let mut shots = slice_tour();
    shots.extend(houses_tour());
    shots.extend(air_tour());
    shots.extend(lens_tour());
    shots.extend(populate_tour());
    shots.extend(people_tour());
    shots
}

/// The stills of the settlement's people: the stall and the green in the morning, the
/// watchman on the road in the afternoon, and the smallholder at work in the field.
///
/// The people are where their day has them at the hour of a still, which is the same
/// place each time. Without the body pack the content step cooks nobody, and these
/// are stills of an empty green and an empty road.
#[must_use]
pub fn people_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let towards = |name: &str, at: [f32; 2], to: [f32; 2], hour: f32| Shot {
        name: name.into(),
        at,
        yaw: facing(to[0] - at[0], to[1] - at[1]),
        pitch: (-4.0_f32).to_radians(),
        hour,
        ..base.clone()
    };
    vec![
        // Twenty past nine: the keeper sweeps behind the stall with two who look it
        // over before it, and the elder has a bench.
        towards("people-green", [37.5, 77.5], [30.0, 85.0], 9.3),
        // Half past four: the watchman on his way along the road to the second lamp.
        towards("people-road", [12.5, 62.8], [6.9, 64.3], 16.5),
        // Twenty past nine again, at the field: the smallholder with the rake.
        towards("people-street", [70.6, 70.2], [73.4, 73.3], 9.3),
    ]
}

/// The stills of what lives in the settlement: its yards, its common, its
/// stores and its keep, by day.
///
/// The first five are the views the settlement was judged empty from, before
/// it had yards: the keep's yard from over its wall, behind the baker's
/// house, between the houses, the keep's guard room and the timber cottage's
/// parlour. Then the stone house's yard from its back wall, the cottage's
/// garden from its north-east corner, the common from the south-west, the stone
/// house's store looking down at its floor, and the keep's armoury. The
/// stone house's yard and the cottage's garden are seen from inside their
/// fences, where a shrub stood in front of the views the design asked for,
/// from outside them.
#[must_use]
pub fn populate_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let shot = |name: &str, at: [f32; 2], yaw: f32, pitch: f32, lift: f32, hour: f32| Shot {
        name: name.into(),
        at,
        yaw: yaw.to_radians(),
        pitch: pitch.to_radians(),
        lift,
        hour,
        ..base.clone()
    };
    let towards = |name: &str, at: [f32; 2], to: [f32; 2], hour: f32| Shot {
        name: name.into(),
        at,
        yaw: facing(to[0] - at[0], to[1] - at[1]),
        pitch: -0.08,
        hour,
        ..base.clone()
    };
    vec![
        shot("keep-yard-over", [236.0, 60.0], -135.0, -12.0, 5.0, 14.0),
        shot("baker-back", [14.0, 90.0], 0.0, -4.0, 0.0, 14.0),
        shot("between-houses", [35.0, 70.0], -90.0, -3.0, 0.0, 14.0),
        shot("keep-inside", [243.5, 69.5], -60.0, -10.0, 0.0, 11.0),
        shot("cottage-parlour", [85.0, 101.0], 90.0, -10.0, 0.0, 11.0),
        towards("stone-yard", [60.5, 108.6], [53.0, 103.0], 14.0),
        towards("cottage-garden", [62.8, 82.6], [54.0, 79.5], 14.0),
        towards(
            "green-common",
            [GREEN[0] - 10.0, GREEN[1] - 6.0],
            [GREEN[0], GREEN[1] + 4.0],
            15.0,
        ),
        Shot {
            pitch: -0.3,
            ..at_view("stone-store-full", "stone-store", 10.0, &base)
        },
        Shot {
            doors: Some(Doors::Open),
            ..towards("keep-armoury", KEEP_ARMOURY.0, KEEP_ARMOURY.1, 11.0)
        },
    ]
}

/// The keep's armoury, world `[x, z]`: the feet in its back corner by the
/// chain, and the point looked at between its weapon racks and the shields on
/// its front wall.
pub const KEEP_ARMOURY: ([f32; 2], [f32; 2]) = ([249.55, 63.06], [244.35, 64.96]);

/// The lens's stills: the table's things up close with the room behind and
/// the street through a window with the reveal in front, for depth of field;
/// a dark room toward a bright window and the street toward a dark doorway,
/// for the scripted exposure; the green half way into a storm, for the sun's
/// penumbra; and three lit rooms seen at once by night, for the lamps kept
/// out of each other. The rest of the tour stands for the other effects:
/// `beam` and `sun-patch` for the sun's penumbra, `stone-kitchen-night` for a
/// lamp's, `far-view` for the fringe at the corners, `hearth-night` and
/// `night` for the bloom.
#[must_use]
pub fn lens_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let door = HOUSE_DOORS[0];
    let green = slice_tour()
        .into_iter()
        .find(|shot| shot.name == "green")
        .unwrap_or_else(Shot::spawn);
    vec![
        Shot {
            pitch: -0.4,
            ..at_view("focus-near", "baker-table", 10.0, &base)
        },
        at_view("focus-far", "stone-window-out", 11.0, &base),
        at_view("exposure-window", "cottage-window-out", 11.0, &base),
        Shot {
            name: "exposure-doorway".into(),
            at: [door[0], door[1] - 3.0],
            yaw: facing(0.0, 1.0),
            pitch: -0.05,
            hour: 14.0,
            doors: Some(Doors::Open),
            ..base.clone()
        },
        Shot {
            name: "overcast".into(),
            storm_level: Some(0.5),
            ..green
        },
        rooms_together_night(&base),
    ]
}

/// Three lit rooms of the stone house seen at once by night: from the west
/// room, looking east into the kitchen under its pendant and through the
/// open door on the left into the room beside it. No house view shows three.
fn rooms_together_night(base: &Shot) -> Shot {
    Shot {
        name: "rooms-together-night".into(),
        at: [52.0, 100.5],
        yaw: facing(1.0, 0.0),
        pitch: -0.05,
        drop: 0.6,
        hour: 22.5,
        doors: Some(Doors::Open),
        ..base.clone()
    }
}

/// Every place's ghost shots: the settlement's, then the station's. A run
/// takes only its own place's ([`ghost_tour_in`]); [`plugin`] drops the
/// others. See [`Mode::Ghost`].
#[must_use]
pub fn ghost_tour() -> Vec<Shot> {
    let mut shots = settlement_ghost_tour();
    shots.extend(station_ghost_tour());
    shots
}

/// The ghost shots taken in `place`.
#[must_use]
pub fn ghost_tour_in(place: crate::place::Place) -> Vec<Shot> {
    match place {
        crate::place::Place::Settlement => settlement_ghost_tour(),
        crate::place::Place::Station => station_ghost_tour(),
        crate::place::Place::Metropolis => Vec::new(),
    }
}

/// The station's ghost shot: the hab's east bulkhead sliding open, both
/// leaves on their drives, seen from where `station-bulkhead` stands, by
/// day in `soft`. The bulkhead is the station's widest moving thing in
/// front of a lit wall, as the cottage door is the settlement's.
#[must_use]
pub fn station_ghost_tour() -> Vec<Shot> {
    let bulkhead = station_tour()
        .into_iter()
        .find(|shot| shot.name == "station-bulkhead")
        .unwrap_or_else(|| Shot::spawn_in(crate::place::Place::Station));
    vec![Shot {
        name: STATION_GHOST_BULKHEAD.into(),
        doors: Some(Doors::Shut),
        look: Some("soft".into()),
        ..bulkhead
    }]
}

/// The name of the station's ghost shot.
pub const STATION_GHOST_BULKHEAD: &str = "station-ghost-bulkhead";

/// The ghost shots whose motion is a door, and the world `[x, z]` of the
/// doorway whose joint swings or slides: the cottage's front door, and the
/// hab's east bulkhead.
pub const GHOST_DOORS: [(&str, [f32; 2]); 2] = [
    ("ghost-door", COTTAGE_DOOR),
    (STATION_GHOST_BULKHEAD, HAB_BULKHEAD),
];

/// World `[x, z]` of the hab's east bulkhead, `door-bulkhead-east`, on the
/// line between the hab and the works.
pub const HAB_BULKHEAD: [f32; 2] = [14.0, 0.0];

/// The settlement's ghost shots: the cottage door swinging open from its
/// doorstep, the green turned past at 90° a second, and the motes in the
/// sunbeam drifting in `soft`.
#[must_use]
pub fn settlement_ghost_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let green = slice_tour()
        .into_iter()
        .find(|shot| shot.name == "green")
        .unwrap_or_else(Shot::spawn);
    let motes = air_tour()
        .into_iter()
        .find(|shot| shot.name == "motes")
        .unwrap_or_else(Shot::spawn);
    vec![
        Shot {
            name: "ghost-door".into(),
            at: [COTTAGE_DOOR[0], COTTAGE_DOOR[1] - 2.0],
            yaw: facing(0.0, 1.0),
            pitch: -0.05,
            hour: 11.0,
            doors: Some(Doors::Shut),
            ..base
        },
        Shot {
            name: "ghost-turn".into(),
            ..green
        },
        Shot {
            name: "ghost-motes".into(),
            look: Some("soft".into()),
            ..motes
        },
    ]
}

/// What moves in a ghost shot.
#[derive(Clone, Copy, Debug, PartialEq)]
enum GhostMotion {
    /// The joint nearest this world `[x, z]` opens on its drive, with every
    /// other leaf of the same doorway: one of [`GHOST_DOORS`].
    Door([f32; 2]),
    /// The camera turns at [`GHOST_TURN`].
    Turn,
    /// The particles' clock runs.
    Clock,
}

/// What moves in the ghost shot called `name`.
fn ghost_motion(name: &str) -> GhostMotion {
    if let Some((_, door)) = GHOST_DOORS.iter().find(|(shot, _)| *shot == name) {
        GhostMotion::Door(*door)
    } else if name.contains("turn") {
        GhostMotion::Turn
    } else {
        GhostMotion::Clock
    }
}

/// How fast `ghost-turn` turns, radians a second: 90° a second.
pub const GHOST_TURN: f32 = std::f32::consts::FRAC_PI_2;

/// The air's stills: the sun's beam through a window and the motes in it,
/// a hearth's fire by night, a candle, and chimney smoke from the green by
/// day and in a storm.
#[must_use]
pub fn air_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let patch = at_view("beam", "sun-patch", 10.0, &base);
    let chimney = Shot {
        doors: None,
        ..looking_at("chimney", CHIMNEY_VIEW, CHIMNEY_FLOOR, 15.0, &base)
    };
    vec![
        Shot {
            pitch: -0.10,
            ..patch.clone()
        },
        Shot {
            // Turned toward the shaded wall beside the window the beam comes
            // through and down along the shaft, so the beam crosses the view
            // in front of the wall and the motes in it stand against shade.
            name: "motes".into(),
            yaw: patch.yaw + MOTES_TURN,
            pitch: -0.22,
            ..patch
        },
        at_view("hearth-fire", "hearth", 21.0, &base),
        looking_at("candle", CANDLE_VIEW, CANDLE_FLOOR, 22.5, &base),
        chimney.clone(),
        Shot {
            name: "chimney-storm".into(),
            storm: true,
            ..chimney
        },
    ]
}

/// How far the `motes` still turns from the `beam` still, radians, about
/// `+Y`.
pub const MOTES_TURN: f32 = -0.3;

/// A still named `name` from `view`'s feet looking at its point, standing
/// on a floor at height `floor`, at `hour`, with every door open. The eye is
/// taken to stand [`EYE`] over the floor, near enough for a view a few metres
/// off. Feet more than 1 m over the green are put above an upper floor.
#[must_use]
pub fn looking_at(
    name: &str,
    (feet, point): ([f32; 2], [f32; 3]),
    floor: f32,
    hour: f32,
    base: &Shot,
) -> Shot {
    let (dx, dz) = (point[0] - feet[0], point[2] - feet[1]);
    Shot {
        name: name.into(),
        at: feet,
        yaw: facing(dx, dz),
        pitch: (point[1] - floor - EYE).atan2(dx.hypot(dz)),
        drop: if floor > CHIMNEY_FLOOR + 1.0 {
            3.5
        } else {
            0.6
        },
        hour,
        doors: Some(Doors::Open),
        ..base.clone()
    }
}

/// The yaw and pitch that look from `eye` at `point`, both world `[x, y, z]`.
#[must_use]
pub fn aim(eye: [f32; 3], point: [f32; 3]) -> (f32, f32) {
    let (dx, dy, dz) = (point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]);
    (facing(dx, dz), dy.atan2(dx.hypot(dz)))
}

/// A still named `name` from a free camera at `eye` looking at `point`, both
/// world `[x, y, z]`, at `hour`, the feet standing at `base`'s `at` on its
/// deck: a view from outside, where no walker can stand.
#[must_use]
pub fn from_eye(name: &str, (eye, point): ([f32; 3], [f32; 3]), hour: f32, base: &Shot) -> Shot {
    let (yaw, pitch) = aim(eye, point);
    Shot {
        name: name.into(),
        yaw,
        pitch,
        eye: Some(eye),
        hour,
        ..base.clone()
    }
}

/// The eye's height over the feet, roughly, for [`looking_at`].
pub const EYE: f32 = 1.6;
/// The ground under [`CHIMNEY_VIEW`]'s feet.
pub const CHIMNEY_FLOOR: f32 = 3.24;
/// The stone house's upper floor, under [`CANDLE_VIEW`]'s feet.
pub const CANDLE_FLOOR: f32 = 5.24;

/// The close views of things and how far each looks down, radians: from a
/// standing eye to a mattress, a desk and a table a metre or so away.
pub const THING_VIEWS: [(&str, f32); 3] = [
    ("stone-bed", -0.5),
    ("brick-desk", -0.75),
    ("baker-table", -0.5),
];

/// The houses' stills.
#[must_use]
pub fn houses_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let mut shots = vec![Shot {
        // On the road west of the houses, looking east along it: the brick
        // house on the right, the farmhouse on the left, the cottage and the
        // stone house beyond the green.
        name: "houses-street".into(),
        at: [-2.0, 63.5],
        yaw: facing(1.0, 0.02),
        pitch: -0.02,
        hour: 15.0,
        ..base.clone()
    }];
    let door = HOUSE_DOORS[0];
    shots.push(Shot {
        name: "baker-door".into(),
        at: [door[0], door[1] - 3.0],
        yaw: facing(0.0, 1.0),
        pitch: -0.05,
        hour: 11.0,
        doors: Some(Doors::Open),
        ..base.clone()
    });
    for house in ["baker", "stone", "cottage", "brick"] {
        let out = format!("{house}-window-out");
        let inside = format!("{house}-window-in");
        shots.push(at_view(&out, &out, 11.0, &base));
        shots.push(at_view(&format!("{inside}-day"), &inside, 14.0, &base));
        shots.push(at_view(&format!("{inside}-night"), &inside, 22.5, &base));
    }
    for (view, hour) in [
        ("stone-kitchen", 10.0),
        ("stone-bedroom", 10.0),
        ("stone-bath", 10.0),
        ("stone-store", 10.0),
        ("cottage-living", 15.0),
        ("brick-stair", 16.0),
        ("brick-study", 10.0),
        ("baker-bath", 10.0),
        ("adobe-inside", 11.0),
        ("adobe-in-night", 22.5),
    ] {
        shots.push(at_view(view, view, hour, &base));
    }
    // The things up close, looking down at them as you would standing there:
    // the pillows and the turned-down blanket a metre off, the open journal
    // on the study desk, the settings on the baker's table.
    for (view, pitch) in THING_VIEWS {
        shots.push(Shot {
            pitch,
            ..at_view(view, view, 10.0, &base)
        });
    }
    // A room by its own lamp at night, from inside.
    shots.push(at_view("stone-bedroom-night", "stone-bedroom", 22.5, &base));
    shots.push(Shot {
        // On the green south-west of its lamp, looking north-east across it.
        name: "village-night".into(),
        at: [GREEN[0] - 6.0, GREEN[1] - 8.0],
        yaw: facing(1.0, 0.8),
        pitch: 0.02,
        hour: 23.0,
        ..base.clone()
    });
    // South of the brick house's back wall, looking at it: its lit windows
    // just inside the 60 m handover to the far pane, and just past it. The
    // farmhouse stands behind it, hidden from the south.
    let back = HOUSE_DOORS[3][1] - 1.2 - 8.1;
    for metres in [58.0, 62.0] {
        shots.push(Shot {
            name: format!("handover-{metres:.0}"),
            at: [HOUSE_DOORS[3][0], back - metres],
            yaw: facing(0.0, 1.0),
            pitch: 0.02,
            hour: 22.5,
            ..base.clone()
        });
    }
    // The same by day, when the far pane must not glow.
    for metres in [58.0, 62.0] {
        shots.push(Shot {
            name: format!("handover-{metres:.0}-day"),
            at: [HOUSE_DOORS[3][0], back - metres],
            yaw: facing(0.0, 1.0),
            pitch: 0.02,
            hour: 14.0,
            ..base.clone()
        });
    }
    shots.extend(light_tour(&base));
    shots
}

/// The rooms by their own light: two rooms by night, a floor the morning
/// sun falls on, a hearth, and the stair's light looked up at.
fn light_tour(base: &Shot) -> Vec<Shot> {
    vec![
        at_view("stone-kitchen-night", "stone-kitchen", 22.5, base),
        at_view("cottage-living-night", "cottage-living", 22.5, base),
        Shot {
            pitch: -0.35,
            ..at_view("sun-patch", "sun-patch", 10.0, base)
        },
        at_view("hearth-night", "hearth", 21.0, base),
        Shot {
            pitch: 0.25,
            ..at_view("brick-stair-night", "brick-stair", 22.5, base)
        },
    ]
}

/// The slice's own nine stills, in the order the tour takes them.
#[must_use]
pub fn slice_tour() -> Vec<Shot> {
    let spawn = Shot::spawn();
    let green = Shot {
        name: "green".into(),
        // South-west of the green, looking north-east across it past the
        // lamp: its cottage, the stone house behind and the ochre cottage to
        // the right.
        at: [GREEN[0] - 8.0, GREEN[1] - 12.0],
        yaw: facing(20.0, 15.0),
        pitch: -0.06,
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

/// The station's stills, [`station::SHOTS`] in that order: each from the
/// walker's eye on the deck, looking at its point, at its hour, with its
/// doors; then [`station::CREW_SHOTS`], and then [`station::OUTSIDE_SHOTS`],
/// each from a free camera outside the hull with the feet at the spawn and
/// the doors as the recipes left them. `--place station --tour <dir>` takes
/// them; [`tour`] does not list them, so the settlement's tour is unchanged.
#[must_use]
pub fn station_tour() -> Vec<Shot> {
    let base = Shot::spawn();
    let mut shots: Vec<Shot> = station::SHOTS
        .iter()
        .chain(&station::CREW_SHOTS)
        .map(|&(name, at, look, hour, doors)| Shot {
            height: Some(station::DECK),
            doors: match doors {
                station::Doors::Recipe => None,
                station::Doors::Shut => Some(Doors::Shut),
                station::Doors::Open => Some(Doors::Open),
            },
            ..looking_at(name, (at, look), station::DECK, hour, &base)
        })
        .collect();
    let outside = Shot {
        at: station::SPAWN,
        height: Some(station::DECK),
        doors: None,
        ..base
    };
    shots.extend(
        station::OUTSIDE_SHOTS
            .iter()
            .map(|&(name, eye, look, hour)| from_eye(name, (eye, look), hour, &outside)),
    );
    shots
}

/// The metropolis's stills, [`crate::landmarks::metropolis::SHOTS`] in that order: each from
/// the walker's eye, looking at its point, at its hour, in the rain or dry,
/// the lobbies' doors as the recipes left them, shut, or open.
/// `--place metropolis --tour <dir>` takes them.
#[must_use]
pub fn metropolis_tour() -> Vec<Shot> {
    use crate::landmarks::metropolis;
    let base = Shot::spawn();
    metropolis::SHOTS
        .iter()
        .map(|&(name, at, look, hour, storm, open)| Shot {
            height: Some(metropolis::KERB),
            doors: open.then_some(Doors::Open),
            storm,
            ..looking_at(name, (at, look), metropolis::KERB, hour, &base)
        })
        .collect()
}

/// The image a headless app draws into, 1280 × 800.
#[derive(Resource, Clone)]
pub struct RenderTo(pub Handle<Image>);

/// Whether the render world had no render pipeline left to compile on its
/// last frame, nor the particles' simulation. A piece whose pipeline is still
/// compiling is not drawn, and a settle waits for the simulation.
///
/// Other compute pipelines are not waited for. SSAO's and the environment-map
/// filter's compile after the first frame, and nothing a still waits on is
/// drawn by them.
#[derive(Resource, Clone, Default)]
pub struct PipelinesReady(pub Arc<AtomicBool>);

fn note_pipelines(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    let waiting = cache.waiting_pipelines().any(|id| {
        cache
            .pipelines()
            .nth(id)
            .is_some_and(|pipeline| match &pipeline.descriptor {
                PipelineDescriptor::RenderPipelineDescriptor(_)
                | PipelineDescriptor::MeshPipelineDescriptor(_) => true,
                PipelineDescriptor::ComputePipelineDescriptor(compute) => {
                    compute.label.as_deref() == Some(SIMULATE_LABEL)
                }
            })
    });
    ready.0.store(!waiting, Ordering::Relaxed);
}

/// What each shot is taken for.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// A still each, into its path.
    #[default]
    Still,
    /// Consecutive frames with the day running. Once the shot has settled,
    /// `Time<Virtual>` is paused, so trees, water and every other clock stop,
    /// and the day moves on by one frame ([`frame_of_day`]) every frame: for
    /// [`FLICKER_WARM`] frames, and then for [`FLICKER_STILLS`] consecutive
    /// frames that are taken. That is what the eye sees, and what a
    /// temporal resolve is judged on: two stills held apart would each be
    /// resolved and settled, and hide what the resolve lets through.
    ///
    /// Each neighbouring pair's pixels whose summed |ΔRGB| is over
    /// [`FLICKER_THRESHOLD`] are counted, windows included, and the most any
    /// pair changed is the shot's, judged by [`judge_flicker`]. A changed
    /// pixel inside one of the shot's [`SHADE_BOXES`], where no sun can land,
    /// fails it whatever the count. The worst pair's difference times six is
    /// written to `<name>.flicker.png`, a line `flicker <name> <pixels>` is
    /// printed and appended to `flicker.txt` beside it with every pair's
    /// count and the shade's, and the first two frames are kept as
    /// `<name>.png` and `<name>.b.png`.
    ///
    /// The check is counted in `plain` ([`crate::Options::start_look`]),
    /// where the ceilings were measured: `soft`'s haze lays light over the
    /// shadow's dots and hides part of the flicker. A pair that steps the
    /// whole frame is a pass missing for a frame, as bloom was while the film
    /// pass was not ordered after it.
    Flicker {
        /// The most changed pixels a pair may have; each shot's
        /// [`flicker_ceiling`] when `None`.
        ceiling: Option<usize>,
    },
    /// [`TIMED_FRAMES`] frames of each shot, after it settles, with the clock
    /// running: the median and 95th-percentile frame and each diagnostic
    /// span's median GPU time, a line of JSON a shot appended to `out`.
    Time {
        /// The `time.jsonl` written to.
        out: PathBuf,
        /// Whether the air was on, written into each line.
        air: bool,
        /// The run's `--lens`, written into each line.
        lens: String,
    },
    /// A frame in motion against the same state held and settled. Once the
    /// shot has settled, what it is about moves: the door swings open on its
    /// drive, the camera turns at [`GHOST_TURN`], or the particles' clock
    /// runs. The moving frame is taken when the door passes half open, a
    /// quarter of a second into the turn, or half a second into the clock.
    /// Then every clock is stopped where it is, the resolve's history is
    /// reset, and [`RESOLVE_FRAMES`] later the held frame is taken. The
    /// pixels whose summed |ΔRGB| is over [`GHOST_THRESHOLD`] are what the
    /// motion smeared, judged against [`ghost_ceiling`]. The frames are
    /// written to `<name>.png` and `<name>.held.png`, the difference to
    /// `<name>.ghost.png`, and a line `ghost <name> <pixels>` to `ghost.txt`.
    Ghost {
        /// The most changed pixels a shot may have; each shot's
        /// [`ghost_ceiling`] when `None`.
        ceiling: Option<usize>,
    },
    /// The shot run on at a fixed step once it has settled, with the day and
    /// the particles running, and every few frames written: see
    /// [`crate::film`].
    Film,
}

/// Frames a camera with a temporal resolve settles for before a still: eight
/// cycles of its eight-point jitter, enough for the history to converge.
pub const RESOLVE_FRAMES: u32 = 64;

/// Frames the day runs in a flicker check before the first counted frame, so
/// a temporal resolve has the moving day in its history.
pub const FLICKER_WARM: u32 = 64;

/// Per checked shot, where no sun can land, in pixels at 1280 × 800:
/// `[left, top, right, bottom)`. The far wall left of x = 300, below the left
/// window, and the floor in front of it, clear of the window's glass. The sun
/// comes in through the right-hand wall; a light leaking through a seam at
/// the top of that wall landed here as three round blobs in a line.
pub const SHADE_BOXES: [(&str, &[[u32; 4]]); 2] = [
    ("beam", &[[110, 440, 300, 600], [0, 560, 300, 760]]),
    ("sun-patch", &[[120, 290, 300, 440], [0, 400, 300, 600]]),
];

/// A pixel a ghost frame smeared: its summed |ΔRGB| against the held frame
/// is over this, 20 of 255 a channel.
pub const GHOST_THRESHOLD: u32 = 60;

/// Each ghost shot's ceiling: its first passing measurement plus a quarter.
/// Measured 2026-11-21 under the full lens in `soft`: the door 1,139 (then
/// 1,099 and 1,099), the turn 2,290 (2,284, 2,289), the motes 208 (208,
/// 208). A moving frame drawn with its history thrown away counts about
/// 12,000, 6,300 and 2,800.
///
/// The station's bulkhead is held to the cottage door's ceiling: two leaves
/// sliding 0.85 m in front of a lit corridor smear no more than one door
/// swinging in front of a lit street.
pub const GHOST_CEILINGS: [(&str, usize); 4] = [
    ("ghost-door", 1_425),
    ("ghost-turn", 2_865),
    ("ghost-motes", 260),
    (STATION_GHOST_BULKHEAD, 1_425),
];

/// The ceiling of the ghost shot called `name`: its own in
/// [`GHOST_CEILINGS`], otherwise none.
#[must_use]
pub fn ghost_ceiling(name: &str) -> usize {
    GHOST_CEILINGS
        .iter()
        .find(|(shot, _)| *shot == name)
        .map_or(usize::MAX, |(_, ceiling)| *ceiling)
}

/// The shade boxes of the shot called `name`, empty for a shot with none.
#[must_use]
pub fn shade_boxes(name: &str) -> &'static [[u32; 4]] {
    SHADE_BOXES
        .iter()
        .find(|(shot, _)| *shot == name)
        .map_or(&[], |(_, boxes)| boxes)
}

/// Steps the particles are settled for before a still: six seconds.
pub const SETTLE_STEPS: u32 = 360;

/// The frames `--time` times a shot for.
pub const TIMED_FRAMES: usize = 300;

/// A changed pixel in a flicker pair: its summed |ΔRGB| is over this, more
/// than 10 of 255 a channel.
pub const FLICKER_THRESHOLD: u32 = 30;

/// The most changed pixels a flicker pair of a shot with no ceiling of its
/// own may have: the largest of the settlement's [`FLICKER_CEILINGS`].
pub const FLICKER_CEILING: usize = 123;

/// Each checked shot's ceiling, counted on consecutive frames in `plain`
/// with the air and the lens on: the worst of eight runs plus a quarter.
/// `sun-patch`: 88 (the others 54 to 86), against 406 to 464 with `--lens
/// none` and 822 before the seam was closed. `beam`: 98 (the others 46 to
/// 56), against 162 to 313 and 708. `soft` counted at most 28 on both.
///
/// The runs differ because the trees through the window sway on Bevy's
/// clock until the check stops it, for however long the shot took to load,
/// and their shadows pop differently from the far cascade's coarse texels.
///
/// The station's sun never moves and no room sees it, so what changes in a
/// station pair is what the temporal resolve lets through. Counted
/// 2026-11-22, three runs alike: `station-corridor` 116 and
/// `station-viewport` 5, both held at 150. The viewport counted 191 while
/// the solar wing 48 m out had a 14 cm frame, one sunlit row the resolve
/// lit and dropped by turns, and a lattice of a few centimetres on the
/// truss beside it; the frame is 24 cm now, and the exterior's far level
/// drops the lattice.
pub const FLICKER_CEILINGS: [(&str, usize); 4] = [
    ("sun-patch", 110),
    ("beam", 123),
    ("station-corridor", 150),
    ("station-viewport", 150),
];

/// A flicker pair that changes more pixels than this did not catch the
/// sun's shadow moving: the whole frame stepped between its stills. It is
/// reported as an error and fails the run, whatever the ceiling.
pub const FLICKER_STEP: usize = 5_000;

/// The ceiling of the shot called `name`: its own in [`FLICKER_CEILINGS`],
/// otherwise [`FLICKER_CEILING`].
#[must_use]
pub fn flicker_ceiling(name: &str) -> usize {
    FLICKER_CEILINGS
        .iter()
        .find(|(shot, _)| *shot == name)
        .map_or(FLICKER_CEILING, |(_, ceiling)| *ceiling)
}

/// Why a shot failed its flicker check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlickerFault {
    /// No pair could be compared: the stills differ in size or format.
    NoPairs,
    /// A pair changed more than [`FLICKER_STEP`]: the whole frame stepped.
    Step(usize),
    /// The most a pair changed is over the ceiling.
    Over(usize),
    /// A pair changed this many pixels where no sun can land.
    Shade(usize),
}

/// A shot's flicker from its pairs' counts: the most any pair changed, or
/// why it fails. A step of the whole frame is a fault of its own, not a
/// pair to drop: dropping it hid the steps the `soft` look makes.
///
/// # Errors
///
/// [`FlickerFault`]: no pairs, a step, or a count over `ceiling`.
pub fn judge_flicker(counts: &[usize], ceiling: usize) -> Result<usize, FlickerFault> {
    let most = counts.iter().copied().max().ok_or(FlickerFault::NoPairs)?;
    if most > FLICKER_STEP {
        Err(FlickerFault::Step(most))
    } else if most > ceiling {
        Err(FlickerFault::Over(most))
    } else {
        Ok(most)
    }
}

/// The consecutive frames a flicker check takes of a shot: four pairs.
pub const FLICKER_STILLS: usize = 5;

/// The hours one frame of a sixtieth of a second moves a day of
/// `minutes_per_day`.
#[must_use]
pub fn frame_of_day(minutes_per_day: f32) -> f32 {
    24.0 / (60.0 * minutes_per_day * 60.0)
}

/// The pixels of two stills whose summed |ΔRGB| is over
/// [`FLICKER_THRESHOLD`], and the difference times six as a grey image:
/// `None` unless both are one size and a four-byte format.
#[must_use]
pub fn flicker(a: &Image, b: &Image) -> Option<(usize, Image)> {
    difference(a, b, FLICKER_THRESHOLD)
}

/// The pixels of two stills whose colour differs at all: `None` unless both
/// are one size and a four-byte format.
#[must_use]
pub fn changed(a: &Image, b: &Image) -> Option<usize> {
    difference(a, b, 0).map(|(count, _)| count)
}

/// How two runs of one still differ: the pixels whose colour differs at all,
/// and the most any pixel's summed |ΔRGB| moved. What [`compare_dirs`]
/// reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repeat {
    /// Pixels whose colour differs at all.
    pub pixels: usize,
    /// The largest summed |ΔRGB| of any pixel, 0 to 765.
    pub most: u32,
}

impl Repeat {
    /// Whether this is within `ceiling` on both counts.
    #[must_use]
    pub fn within(&self, ceiling: Repeat) -> bool {
        self.pixels <= ceiling.pixels && self.most <= ceiling.most
    }
}

/// The most two runs of one still may differ by under the temporal resolve.
///
/// Measured on 2026-11-21 over sixteen pairs of runs of the five
/// `lens-repeat` stills in `soft`: at most 297 pixels of the 1,024,000, the
/// most in `focus-near`, while `cottage-living-night` and
/// `stone-kitchen-night` came out within 2 pixels. Almost every changed pixel
/// is off by one level; the largest summed difference was 14, on a single
/// pixel at the edge of a table leg, and otherwise 5. The changed pixels are
/// spread over the frame a few at a time; a frame-by-frame record shows 2 to
/// 7 of them differ on every frame from the first, and the resolve keeps a
/// little of each. Without the lens a still repeats exactly and its frames
/// differ by at most one pixel. Before the frame count stopped going back to
/// 0 the stills differed by up to 36,000 pixels and a summed 99, so this
/// ceiling catches that with room. It is the worst measured plus about a
/// third for the pixels, and 24 summed, 8 levels a channel, for the most.
pub const REPEAT_CEILING: Repeat = Repeat {
    pixels: 400,
    most: 24,
};

/// How two stills differ, as [`Repeat`]: `None` unless both are one size and
/// a four-byte format.
#[must_use]
pub fn repeat(a: &Image, b: &Image) -> Option<Repeat> {
    let (first, second) = (a.data.as_deref()?, b.data.as_deref()?);
    if a.texture_descriptor.size != b.texture_descriptor.size
        || a.texture_descriptor.format != b.texture_descriptor.format
        || first.len() != second.len()
    {
        return None;
    }
    let mut found = Repeat { pixels: 0, most: 0 };
    for (p, q) in first
        .as_chunks::<4>()
        .0
        .iter()
        .zip(second.as_chunks::<4>().0)
    {
        let sum: u32 = (0..3).map(|k| u32::from(p[k].abs_diff(q[k]))).sum();
        if sum > 0 {
            found.pixels += 1;
            found.most = found.most.max(sum);
        }
    }
    Some(found)
}

/// The pixels of a moving frame whose summed |ΔRGB| against the same state
/// held is over [`GHOST_THRESHOLD`], and the difference times six as a grey
/// image: `None` unless both are one size and a four-byte format.
#[must_use]
pub fn ghost(moving: &Image, held: &Image) -> Option<(usize, Image)> {
    difference(moving, held, GHOST_THRESHOLD)
}

/// The changed pixels inside `boxes` of a difference image [`flicker`] made:
/// those whose grey is over [`FLICKER_THRESHOLD`] times six. A pixel in two
/// boxes counts once.
#[must_use]
pub fn shade_count(difference: &Image, boxes: &[[u32; 4]]) -> usize {
    let Some(data) = difference.data.as_deref() else {
        return 0;
    };
    let (width, height) = (difference.width(), difference.height());
    let mut count = 0;
    for y in 0..height {
        for x in 0..width {
            let inside = boxes
                .iter()
                .any(|b| x >= b[0] && x < b[2] && y >= b[1] && y < b[3]);
            let at = (y as usize * width as usize + x as usize) * 4;
            if inside
                && data
                    .get(at)
                    .is_some_and(|&grey| u32::from(grey) > FLICKER_THRESHOLD * 6)
            {
                count += 1;
            }
        }
    }
    count
}

/// The pixels of two stills whose summed |ΔRGB| is over `threshold`, and the
/// difference times six as a grey image.
fn difference(a: &Image, b: &Image, threshold: u32) -> Option<(usize, Image)> {
    let (first, second) = (a.data.as_deref()?, b.data.as_deref()?);
    if a.texture_descriptor.size != b.texture_descriptor.size
        || a.texture_descriptor.format != b.texture_descriptor.format
        || first.len() != second.len()
        || first.len() != a.width() as usize * a.height() as usize * 4
    {
        return None;
    }
    let mut changed = 0;
    let mut difference = Vec::with_capacity(first.len());
    for (p, q) in first
        .as_chunks::<4>()
        .0
        .iter()
        .zip(second.as_chunks::<4>().0)
    {
        let sum: u32 = (0..3).map(|k| u32::from(p[k].abs_diff(q[k]))).sum();
        if sum > threshold {
            changed += 1;
        }
        let grey = u8::try_from((sum * 6).min(255)).unwrap_or(u8::MAX);
        difference.extend_from_slice(&[grey, grey, grey, 255]);
    }
    Some((
        changed,
        Image::new(
            a.texture_descriptor.size,
            TextureDimension::D2,
            difference,
            a.texture_descriptor.format,
            RenderAssetUsages::default(),
        ),
    ))
}

/// The median and the 95th percentile of `values`, sorted in place.
fn median_and_p95(values: &mut [f64]) -> (f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    values.sort_by(f64::total_cmp);
    let at = |share: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "an index into a few hundred frames"
        )]
        let index = ((values.len() - 1) as f64 * share).round() as usize;
        values[index]
    };
    (at(0.5), at(0.95))
}

/// How the doors stand now, which [`hold_doors`] keeps them at.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorsHeld(pub Option<Doors>);

/// Put every hinge and slider where [`DoorsHeld`] says, at once. In the
/// station only a joint that closes a doorway is a door: a locker's hinge
/// stands as its thing was asked, so a shot through an open hatch does not
/// open every locker in the cabin too.
pub fn hold_doors(
    held: Res<DoorsHeld>,
    mut joints: Query<&mut AshlarJoint>,
    place: Option<Res<crate::place::Place>>,
) {
    let Some(doors) = held.0 else {
        return;
    };
    let station = place.is_some_and(|place| *place == crate::place::Place::Station);
    for mut joint in &mut joints {
        if station && joint.closes.is_empty() {
            continue;
        }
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
    /// How far the clocks have been moved since the shot was ready.
    moved: Moved,
    /// A flicker check's or a ghost's frames, by number, as they come back.
    numbered: Vec<Option<Image>>,
    /// The count of `settled` a flicker check or a ghost started at.
    measure_from: Option<u32>,
    /// The count of `settled` a ghost's resolve was reset at, the frame
    /// after its motion was stopped.
    held_at: Option<u32>,
    /// The joints a ghost's door swings or slides on, the one its motion is
    /// judged by first.
    joints: Vec<Entity>,
    /// Each shot's flicker check, by name.
    flickers: Vec<(String, Result<usize, FlickerFault>)>,
    /// Each ghost shot's name, count and ceiling.
    ghosts: Vec<(String, usize, usize)>,
    /// A timing's frames, milliseconds, and when the last frame ended.
    timed: Vec<f64>,
    last: Option<Instant>,
    /// How many people had been spawned when the timing began.
    came: usize,
    /// A timing's GPU spans, milliseconds a frame, by path.
    spans: BTreeMap<String, Vec<f64>>,
    /// A film's frames asked for, and how many of them are written.
    film_asked: usize,
    film_saved: Arc<std::sync::atomic::AtomicUsize>,
}

impl Captures {
    /// Forget a measurement in hand, to start it again.
    fn forget(&mut self) {
        self.moved = Moved::Not;
        self.numbered.clear();
        self.measure_from = None;
        self.held_at = None;
        self.joints.clear();
    }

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
            moved: Moved::Not,
            numbered: Vec::new(),
            measure_from: None,
            held_at: None,
            joints: Vec::new(),
            flickers: Vec::new(),
            ghosts: Vec::new(),
            timed: Vec::new(),
            last: None,
            came: 0,
            spans: BTreeMap::new(),
            film_asked: 0,
            film_saved: Arc::default(),
        }
    }

    /// On to the next shot.
    fn advance(&mut self) {
        self.next += 1;
        self.placed = false;
        self.taking = false;
        self.forget();

        self.timed.clear();
        self.last = None;
        self.spans.clear();
    }
}

/// How far a capture has moved the clocks since its shot was ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moved {
    /// Not at all.
    Not,
    /// The shaders' clock is at a whole turn of its wrap.
    Clock,
    /// And, from the frame after, the frame count is at a whole phase and
    /// the resolve's history was thrown away.
    Phase,
}

/// One side-by-side still: the stills, left to right, and its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compare {
    /// Where the side-by-side still goes.
    pub path: PathBuf,
    /// The stills it puts side by side, left to right.
    pub stills: Vec<PathBuf>,
}

/// The side-by-side stills to write, and the stills held for them until each
/// has all of its own.
#[derive(Resource, Debug, Default)]
pub struct Compares {
    plan: Vec<Compare>,
    held: HashMap<PathBuf, Image>,
}

impl Compares {
    /// Write each of `plan` once its stills are taken.
    #[must_use]
    pub fn new(plan: Vec<Compare>) -> Self {
        Self {
            plan,
            held: HashMap::new(),
        }
    }

    /// Hold `image`, the still taken into `path`, if a compare wants it, and
    /// write every compare that now has all its stills.
    fn hold(&mut self, path: &PathBuf, image: &Image) {
        if !self
            .plan
            .iter()
            .any(|compare| compare.stills.contains(path))
        {
            return;
        }
        self.held.insert(path.clone(), image.clone());
        let (done, waiting): (Vec<Compare>, Vec<Compare>) = std::mem::take(&mut self.plan)
            .into_iter()
            .partition(|compare| {
                compare
                    .stills
                    .iter()
                    .all(|still| self.held.contains_key(still))
            });
        self.plan = waiting;
        for compare in done {
            let images: Vec<&Image> = compare
                .stills
                .iter()
                .filter_map(|still| self.held.get(still))
                .collect();
            if let Some(Ok(joined)) = side_by_side(&images).map(Image::try_into_dynamic) {
                match joined.to_rgb8().save(&compare.path) {
                    Ok(()) => info!("compare saved to {}", compare.path.display()),
                    Err(error) => error!("cannot save {}: {error}", compare.path.display()),
                }
            } else {
                error!(
                    "the stills of {} differ in size or format",
                    compare.path.display()
                );
            }
            for still in &compare.stills {
                self.held.remove(still);
            }
        }
    }
}

/// `images` side by side, left to right, each at full size: `None` when
/// there are none, or they are not all one size and one four-byte format.
#[must_use]
pub fn side_by_side(images: &[&Image]) -> Option<Image> {
    let first = images.first()?;
    let format = first.texture_descriptor.format;
    let (width, height) = (first.width() as usize, first.height() as usize);
    let row = width * 4;
    let mut rows: Vec<&[u8]> = Vec::with_capacity(images.len());
    for image in images {
        let data = image.data.as_deref()?;
        if image.texture_descriptor.format != format
            || image.width() as usize != width
            || image.height() as usize != height
            || data.len() != row * height
        {
            return None;
        }
        rows.push(data);
    }
    let mut joined = Vec::with_capacity(row * height * images.len());
    for y in 0..height {
        for data in &rows {
            joined.extend_from_slice(&data[y * row..(y + 1) * row]);
        }
    }
    Some(Image::new(
        Extent3d {
            width: u32::try_from(width * images.len()).ok()?,
            height: first.height(),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        joined,
        format,
        RenderAssetUsages::default(),
    ))
}

/// `shots` less the ghost shots of another place than `place`: a run of
/// [`ghost_tour`] takes only [`ghost_tour_in`] its own place. Every other
/// shot is kept, wherever it stands.
#[must_use]
pub fn in_place(shots: Vec<(Shot, PathBuf)>, place: crate::place::Place) -> Vec<(Shot, PathBuf)> {
    let own: Vec<String> = ghost_tour_in(place)
        .into_iter()
        .map(|shot| shot.name)
        .collect();
    let foreign: Vec<String> = ghost_tour()
        .into_iter()
        .map(|shot| shot.name)
        .filter(|name| !own.contains(name))
        .collect();
    shots
        .into_iter()
        .filter(|(shot, _)| !foreign.contains(&shot.name))
        .collect()
}

/// The shots the station takes with the works' breaker thrown: the power to
/// the works and the hab off, and the breaker's lever held at its limit.
pub const POWER_OFF_SHOTS: [&str; 1] = ["station-power-off"];

/// The breaker's joint, as the cooked file names it: the placement
/// `breaker-works` and its hinge `breaker`.
pub const BREAKER: &str = "breaker-works/breaker";

/// How the station's power stands for the shot called `name`: off in the
/// works and the hab for [`POWER_OFF_SHOTS`], on everywhere otherwise. Every
/// station shot sets it, so a shot after the power-off one has its light
/// back.
#[must_use]
pub fn station_power(name: &str) -> crate::lights::StationPower {
    if POWER_OFF_SHOTS.contains(&name) {
        crate::lights::StationPower {
            works: false,
            hab: false,
        }
    } else {
        crate::lights::StationPower::default()
    }
}

/// Whether the joint `id` is the works' breaker, with or without a path in
/// front.
#[must_use]
pub fn is_breaker(id: &str) -> bool {
    id == BREAKER || id.ends_with(&format!("/{BREAKER}"))
}

/// Where a station shot puts `joint` before it is taken, or `None` to leave
/// it: the breaker at its open limit for [`POWER_OFF_SHOTS`] and at 0, on,
/// for every other shot; with the recipe's doors (`shot.doors` `None`), a
/// joint that closes a doorway at `recipe`, where it spawned. Lockers and
/// lids close no doorway and are left as they stand.
#[must_use]
pub fn station_joint_at(shot: &Shot, joint: &AshlarJoint, recipe: Option<f32>) -> Option<f32> {
    if is_breaker(&joint.id) {
        let thrown = !station_power(&shot.name).works;
        return Some(match (thrown, joint.limits()) {
            (true, Some([low, high])) if low.abs() > high.abs() => low,
            (true, Some([_, high])) => high,
            _ => 0.0,
        });
    }
    if shot.doors.is_none() && !joint.closes.is_empty() {
        recipe
    } else {
        None
    }
}

/// Where each joint stood when it spawned: as its recipe left it. A station
/// shot whose doors are the recipe's puts every door back there, so it shows
/// the same whichever shot came before it.
#[derive(Resource, Clone, Debug, Default)]
pub struct RecipeJoints(pub HashMap<Entity, f32>);

/// Note each joint's position on the frame it spawns.
pub fn note_recipe_joints(
    mut recipe: ResMut<RecipeJoints>,
    joints: Query<(Entity, &AshlarJoint), Added<AshlarJoint>>,
) {
    for (entity, joint) in &joints {
        recipe.0.insert(entity, joint.position);
    }
}

/// What a station shot sets before it is taken: the power, and the doors.
#[derive(SystemParam)]
struct StationShot<'w> {
    place: Option<Res<'w, crate::place::Place>>,
    power: Option<ResMut<'w, crate::lights::StationPower>>,
    recipe: Res<'w, RecipeJoints>,
}

impl StationShot<'_> {
    /// Set the power [`station_power`] says for `shot`, hold the breaker
    /// where that power puts it, and with the recipe's doors put every
    /// joint that closes a doorway back where it spawned. Nothing outside
    /// the station.
    fn stage(
        &mut self,
        shot: &Shot,
        joints: &mut Query<(Entity, &'static mut AshlarJoint, &'static GlobalTransform)>,
    ) {
        if self.place.as_deref() != Some(&crate::place::Place::Station) {
            return;
        }
        let power = station_power(&shot.name);
        if let Some(now) = self.power.as_mut()
            && **now != power
        {
            **now = power;
        }
        for (entity, mut joint, _) in joints.iter_mut() {
            let wanted = station_joint_at(shot, &joint, self.recipe.0.get(&entity).copied());
            if let Some(at) = wanted
                && (joint.position.to_bits() != at.to_bits()
                    || joint.target.to_bits() != at.to_bits())
            {
                joint.position = at;
                joint.target = at;
            }
        }
    }
}

/// Puts [`PipelinesReady`] in the app and has the render world write it every
/// frame, once however often it is asked. Answers the flag where there is a
/// render world to write it, and `None` where there is none.
///
/// The resource is there either way, since the capture reads it and a test
/// with no renderer sets it by hand. Without a render world nothing else
/// ever sets it, so a caller that would wait on it for good waits only on
/// what this answers, as the loading screen does.
///
/// A still waits on it, and so does the loading screen. With the driver's
/// shader cache warm the last pipeline is created about as the last file
/// loads. With it cold, as on a first run after a shader changes, a place
/// whose content step placed strata was still creating its dozen more
/// pipelines some five seconds later.
pub fn watch_pipelines(app: &mut App) -> Option<PipelinesReady> {
    let rendered = app.get_sub_app(RenderApp).is_some();
    if let Some(ready) = app.world().get_resource::<PipelinesReady>() {
        return rendered.then(|| ready.clone());
    }
    let ready = PipelinesReady::default();
    app.insert_resource(ready.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .insert_resource(ready.clone())
            .add_systems(Render, note_pipelines.in_set(RenderSystems::Cleanup));
    }
    rendered.then_some(ready)
}

/// Registers the captures and the render world's pipeline check. The
/// place's resource is in the app by now, as [`crate::SlicePlugin`] put it
/// there, and the shots of another place's ghost tour are dropped
/// ([`in_place`]).
pub fn plugin(shots: Vec<(Shot, PathBuf)>) -> impl Fn(&mut App) {
    move |app: &mut App| {
        watch_pipelines(app);
        let place = app
            .world()
            .get_resource::<crate::place::Place>()
            .copied()
            .unwrap_or_default();
        app.insert_resource(Captures::new(in_place(shots.clone(), place)))
            .init_resource::<DoorsHeld>()
            .init_resource::<Mode>()
            .init_resource::<RecipeJoints>()
            .add_systems(Update, (note_recipe_joints, hold_doors).chain())
            .add_systems(Last, capture.after(bevy::diagnostic::update_frame_count));
    }
}

/// The clocks a capture stops and starts.
#[derive(SystemParam)]
struct Clocks<'w> {
    clock: Option<ResMut<'w, AshlarClock>>,
    time: ResMut<'w, Time<Virtual>>,
    diagnostics: Option<Res<'w, DiagnosticsStore>>,
    people: Option<Res<'w, crate::people::PeopleDrawn>>,
    film: Option<Res<'w, crate::film::Film>>,
    filming: Option<ResMut<'w, crate::film::Filming>>,
    strategy: ResMut<'w, bevy::time::TimeUpdateStrategy>,
}

/// What a capture rewinds and moves: the frame count, the temporal
/// resolve's history and the joints a ghost swings.
#[derive(SystemParam)]
struct Rewind<'w, 's> {
    frame_count: ResMut<'w, FrameCount>,
    resolves: Query<'w, 's, &'static mut TemporalAntiAliasing, With<SliceCamera>>,
    joints: Query<'w, 's, (Entity, &'static mut AshlarJoint, &'static GlobalTransform)>,
    /// The building root each joint hangs under.
    roots: Query<'w, 's, &'static ChildOf, With<AshlarJoint>>,
    /// The feet people hold down, which are held from where they were put down.
    feet: Query<'w, 's, &'static mut ashlar_people_bevy::PersonFeet>,
    /// Everybody spawned, who are posed afresh before a still.
    people: Query<'w, 's, Entity, With<ashlar_people_bevy::AshlarPerson>>,
}

impl Rewind<'_, '_> {
    /// Whether the camera has a temporal resolve.
    fn temporal(&self) -> bool {
        !self.resolves.is_empty()
    }

    /// Throw the resolve's history away.
    fn reset(&mut self) {
        for mut resolve in &mut self.resolves {
            resolve.reset = true;
        }
    }

    /// Move the frame count on to the next whole [`FRAME_PHASE`] and throw
    /// the resolve's history away.
    fn rewind(&mut self) {
        self.frame_count.0 = next_phase(self.frame_count.0);
        self.reset();
    }

    /// Let go of every held foot, and have everybody posed in the next frame whatever
    /// their level. A held foot is where it was put down, and somebody far off was last
    /// posed on a frame their place in the spawning picked, both of which depend on the
    /// frames the loading took; so every foot is put down again and every pose made again
    /// from the same frames, the clocks held, before the resolve's history restarts.
    fn let_go(&mut self, commands: &mut Commands) {
        for mut feet in &mut self.feet {
            feet.lock.reset();
        }
        for person in &self.people {
            commands
                .entity(person)
                .try_insert(ashlar_people_bevy::Unposed);
        }
    }
}

/// The period the frame count is moved on to a whole turn of before a still:
/// a multiple of every pattern that follows Bevy's frame count, TAA's jitter
/// (8), the haze's dither (8) and the interleaved-gradient and blue noise of
/// the shadows, SSAO and the fog (64).
pub const FRAME_PHASE: u32 = 1024;

/// The first whole [`FRAME_PHASE`] after `count`, never `count` itself.
///
/// Forward and never back to 0: Bevy's mesh preprocessing takes a piece's
/// previous transform only on a frame whose count equals the count the piece
/// was last written at, so a count that comes round again reads a previous
/// transform from a buffer that is gone, and the resolve takes a stray motion
/// vector into its history.
#[must_use]
pub fn next_phase(count: u32) -> u32 {
    (count / FRAME_PHASE)
        .saturating_add(1)
        .saturating_mul(FRAME_PHASE)
}

/// Move `time` on to the next whole turn of its wrap period, where the
/// shaders' `globals.time` reads 0 again. The trees sway by it, and a shot is ready after however many frames its loading took, so
/// without this a window onto a tree shows the tree somewhere else on every
/// run. Forward, never back: a clock that ran backwards would hand anything
/// that keeps a timestamp a negative interval.
pub fn to_next_wrap(time: &mut Time<Virtual>) {
    let period = time.wrap_period();
    let turns = time.elapsed().as_nanos() / period.as_nanos() + 1;
    let Ok(turns) = u32::try_from(turns) else {
        return;
    };
    time.advance_to(period * turns);
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs; one shot's whole course"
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
    mut looks: Option<ResMut<Looks>>,
    mut exit: MessageWriter<AppExit>,
    mode: Res<Mode>,
    mut clocks: Clocks,
    mut rewind: Rewind,
    mut station: StationShot,
) {
    if captures.taking {
        return;
    }
    let Some((shot, path)) = captures.shots.get(captures.next).cloned() else {
        let failed: Vec<&(String, Result<usize, FlickerFault>)> = captures
            .flickers
            .iter()
            .filter(|(_, judged)| judged.is_err())
            .collect();
        let smeared: Vec<&(String, usize, usize)> = captures
            .ghosts
            .iter()
            .filter(|(_, count, ceiling)| count > ceiling)
            .collect();
        if !failed.is_empty() || !smeared.is_empty() {
            if !failed.is_empty() {
                error!("flicker check failed: {failed:?}");
            }
            if !smeared.is_empty() {
                error!("ghost check failed (name, pixels, ceiling): {smeared:?}");
            }
            exit.write(AppExit::error());
            return;
        }
        exit.write(AppExit::Success);
        return;
    };
    if !captures.placed {
        let mut placed = false;
        for mut player in &mut players {
            player.place(shot.at, shot.yaw, shot.pitch, shot.drop);
            player.lift = shot.lift;
            player.land_at = shot.height;
            if let Some(eye) = shot.eye {
                player.flying = true;
                player.flight = Vec3::from_array(eye);
            }
            player.controlled = false;
            placed = true;
        }
        if !placed {
            return;
        }
        // The look first: a new tonemapper compiles new pipelines, which the
        // wait below sees.
        if let (Some(name), Some(looks)) = (&shot.look, looks.as_mut())
            && looks.look().name != name
            && !looks.select(name)
        {
            error!("no look called {name:?}; the looks are {:?}", looks.names());
            exit.write(AppExit::error());
            return;
        }
        *day = DayCycle {
            hour: shot.hour,
            running: false,
            ..*day
        };
        *weather = match shot.storm_level {
            Some(level) => {
                let mut part = Weather::settled(level >= 0.5);
                part.level = level;
                part
            }
            None => Weather::settled(shot.storm),
        };
        doors.0 = shot.doors;
        station.stage(&shot, &mut rewind.joints);
        captures.placed = true;
        captures.frames = 0;
        captures.settled = 0;
        captures.forget();
        return;
    }
    captures.frames += 1;
    // A film once started runs on whatever comes into view or loads.
    let filming = *mode == Mode::Film && captures.measure_from.is_some();
    // A storm part of the way in is held there; the weather would otherwise
    // go on coming in. A film lets it.
    if let Some(level) = shot.storm_level
        && (weather.level - level).abs() > 1e-4
        && !filming
    {
        weather.level = level;
    }
    let standing = players
        .iter()
        .all(|player| player.landing.is_none() && player.walker.grounded);
    let compiled = pipelines.0.load(Ordering::Relaxed);
    if captures.frames > GIVE_UP && !filming {
        let feet: Vec<Vec3> = players.iter().map(|p| p.walker.feet).collect();
        error!(
            "gave up on shot {} after {GIVE_UP} frames: {:?}, standing {standing} at {feet:?}, \
             pipelines compiled {compiled}",
            shot.name, *loading
        );
        exit.write(AppExit::error());
        return;
    }
    if !(filming || (loading.ready && standing && compiled)) {
        if captures.measure_from.is_some() {
            // A measurement interrupted: start it again at the shot's hour.
            day.hour = shot.hour;
            clocks.time.unpause();
            if shot.doors.is_some() {
                doors.0 = shot.doors;
            }
        }
        captures.settled = 0;
        captures.forget();
        return;
    }
    // Ready: settle the particles once, and count the frames after it ran.
    if captures.settled == 0
        && let Some(clock) = clocks.clock.as_mut()
    {
        clock.settle(SETTLE_STEPS);
    }
    if clocks
        .clock
        .as_ref()
        .is_some_and(|clock| clock.is_settling())
    {
        captures.settled = 1;
        return;
    }
    if captures.moved == Moved::Not {
        // The first frame ready and settled: the shaders' clock moves on to a
        // whole turn here, and the frame drawn now still reads the time from
        // before the move, so the resolve starts on the next frame.
        to_next_wrap(&mut clocks.time);
        // Every held foot is let go, and everybody posed afresh, a frame before the
        // resolve's history is thrown away, so nobody moves from a place or a pose the
        // loading left them in once the history restarts.
        rewind.let_go(&mut commands);
        captures.moved = Moved::Clock;
        return;
    }
    if captures.moved == Moved::Clock {
        // From here every frame-driven pattern runs the same sequence before
        // every still: the frame count at a whole phase, the shaders' time at
        // one frame past a whole turn, and the resolve's history empty.
        rewind.rewind();
        captures.moved = Moved::Phase;
        captures.settled = 0;
    }
    captures.settled += 1;
    let wait = if rewind.temporal() {
        RESOLVE_FRAMES
    } else {
        SETTLE
    };
    if captures.settled < wait {
        return;
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    match &*mode {
        Mode::Still => {}
        Mode::Flicker { ceiling } => {
            let ceiling = ceiling.unwrap_or_else(|| flicker_ceiling(&shot.name));
            flicker_moving(
                &mut commands,
                &mut captures,
                &mut day,
                &mut clocks,
                target.as_deref(),
                (&shot, &path, ceiling),
            );
            return;
        }
        Mode::Ghost { ceiling } => {
            let ceiling = ceiling.unwrap_or_else(|| ghost_ceiling(&shot.name));
            ghost_shot(
                &mut commands,
                &mut captures,
                (&mut clocks, &mut rewind, &mut doors),
                &mut players,
                target.as_deref(),
                (&shot, &path, ceiling),
            );
            return;
        }
        Mode::Time { out, air, lens } => {
            time_shot(&mut captures, &mut clocks, (&shot, out, *air, lens));
            return;
        }
        Mode::Film => {
            film_shot(
                &mut commands,
                &mut captures,
                (&mut clocks, &mut day, &mut weather),
                target.as_deref(),
                &path,
            );
            return;
        }
    }
    captures.taking = true;
    if let Some(player) = players.iter().next() {
        info!(
            "shot {}{}: feet {:.2}, after {} frames",
            shot.name,
            shot.look
                .as_deref()
                .map_or_else(String::new, |look| format!("@{look}")),
            player.walker.feet,
            captures.frames
        );
    }
    let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(save_to_disk(path.clone()))
        .observe(
            move |taken: On<ScreenshotCaptured>, compares: Option<ResMut<Compares>>| {
                if let Some(mut compares) = compares {
                    compares.hold(&path, &taken.image);
                }
            },
        )
        .observe(
            |_: On<ScreenshotCaptured>, mut captures: ResMut<Captures>| {
                captures.advance();
            },
        );
}

/// A screenshot of the frame being drawn, whose image comes back into
/// [`Captures::numbered`] at `number`.
fn screenshot_numbered(
    commands: &mut Commands,
    target: Option<&RenderTo>,
    number: usize,
) -> Entity {
    let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(
            move |taken: On<ScreenshotCaptured>, mut captures: ResMut<Captures>| {
                if let Some(slot) = captures.numbered.get_mut(number) {
                    *slot = Some(taken.image.clone());
                }
            },
        )
        .id()
}

/// The name a measured shot is reported under: `<name>` or `<name>@<look>`.
fn reported(shot: &Shot) -> String {
    shot.look
        .as_ref()
        .map_or_else(|| shot.name.clone(), |look| format!("{}@{look}", shot.name))
}

/// Save `image` to `out`, saying so if it cannot.
fn save(image: Image, out: &Path) {
    if let Ok(image) = image.try_into_dynamic()
        && let Err(error) = image.to_rgb8().save(out)
    {
        error!("cannot save {}: {error}", out.display());
    }
}

/// Append `line` to the file `list`.
fn append(list: &Path, line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(list)
    {
        let _ = writeln!(file, "{line}");
    }
}

/// One frame of a settled shot's film; see [`Mode::Film`]. The frames go
/// beside `path`, into its directory, as `f<frame>.png`.
fn film_shot(
    commands: &mut Commands,
    captures: &mut Captures,
    (clocks, day, weather): (&mut Clocks, &mut DayCycle, &mut Weather),
    target: Option<&RenderTo>,
    path: &Path,
) {
    let plan = clocks.film.as_deref().cloned().unwrap_or_default();
    let dir = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let Some(from) = captures.measure_from else {
        // The first frame after the settle: run the clocks at the film's step.
        *clocks.strategy = bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f32(plan.step),
        );
        if let Some(clock) = clocks.clock.as_mut() {
            clock.run();
        }
        day.running = true;
        if let Some(storm) = plan.storm {
            weather.storm = storm;
        }
        let _ = std::fs::remove_file(dir.join("film.txt"));
        captures.measure_from = Some(captures.settled);
        captures.film_asked = 0;
        captures.film_saved.store(0, Ordering::Relaxed);
        if let Some(filming) = clocks.filming.as_mut() {
            filming.dir = Some(dir);
            filming.frame = Some(0);
        }
        return;
    };
    let frame = captures.settled - from - 1;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few thousand frames"
    )]
    let frames = (plan.seconds / plan.step).round() as u32;
    if frame <= frames {
        // The frame the film's log writes next is the one after this.
        if let Some(filming) = clocks.filming.as_mut() {
            filming.frame = Some(frame + 1);
        }
        if frame.is_multiple_of(plan.every.max(1)) {
            let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
                Screenshot::image(target.0.clone())
            });
            let saved = captures.film_saved.clone();
            commands
                .spawn(screenshot)
                .observe(save_to_disk(dir.join(format!("f{frame:05}.png"))))
                .observe(move |_: On<ScreenshotCaptured>| {
                    saved.fetch_add(1, Ordering::Relaxed);
                });
            captures.film_asked += 1;
        }
        return;
    }
    if let Some(filming) = clocks.filming.as_mut() {
        filming.frame = None;
    }
    if captures.film_saved.load(Ordering::Relaxed) < captures.film_asked {
        return;
    }
    info!(
        "film: {} frames of {frames} into {}",
        captures.film_asked,
        path.parent()
            .map_or_else(String::new, |dir| dir.display().to_string())
    );
    captures.advance();
}

/// One frame of a settled shot's flicker check; see [`Mode::Flicker`].
fn flicker_moving(
    commands: &mut Commands,
    captures: &mut Captures,
    day: &mut DayCycle,
    clocks: &mut Clocks,
    target: Option<&RenderTo>,
    (shot, path, ceiling): (&Shot, &PathBuf, usize),
) {
    let Some(from) = captures.measure_from else {
        // Stop every clock but the day's, which this moves by hand.
        clocks.time.pause();
        if let Some(clock) = clocks.clock.as_mut() {
            clock.hold();
        }
        captures.measure_from = Some(captures.settled);
        captures.numbered = vec![None; FLICKER_STILLS];
        day.hour = shot.hour;
        return;
    };
    let frame = captures.settled - from;
    #[expect(clippy::cast_possible_truncation, reason = "five frames")]
    let last = FLICKER_WARM + FLICKER_STILLS as u32;
    if frame <= last {
        #[expect(clippy::cast_precision_loss, reason = "a few dozen frames")]
        let moved = frame as f32 * frame_of_day(day.minutes_per_day);
        day.hour = shot.hour + moved;
    }
    if frame > FLICKER_WARM && frame <= last {
        let number = (frame - FLICKER_WARM - 1) as usize;
        let still = screenshot_numbered(commands, target, number);
        let save = match number {
            0 => Some(path.clone()),
            1 => Some(path.with_extension("b.png")),
            _ => None,
        };
        if let Some(save) = save {
            commands.entity(still).observe(save_to_disk(save));
        }
        return;
    }
    if frame <= last || captures.numbered.iter().any(Option::is_none) {
        return;
    }
    let name = reported(shot);
    let frames: Vec<Image> = captures.numbered.drain(..).flatten().collect();
    let pairs: Vec<(usize, Image)> = frames
        .windows(2)
        .filter_map(|pair| flicker(&pair[0], &pair[1]))
        .collect();
    let counts: Vec<usize> = pairs.iter().map(|(count, _)| *count).collect();
    // Shade boxes are in pixels at 1280 × 800; another size has none.
    let boxes = match frames.first() {
        Some(frame) if frame.width() == 1280 && frame.height() == 800 => shade_boxes(&shot.name),
        _ => &[],
    };
    let shade = pairs
        .iter()
        .map(|(_, difference)| shade_count(difference, boxes))
        .max()
        .unwrap_or(0);
    let judged = match judge_flicker(&counts, ceiling) {
        Ok(_) if shade > 0 => Err(FlickerFault::Shade(shade)),
        judged => judged,
    };
    if let Some((count, difference)) = pairs.into_iter().max_by_key(|(count, _)| *count) {
        let line = format!("flicker {name} {count}");
        println!("{line}");
        info!("{line}, of the pairs {counts:?}, shade {shade}, ceiling {ceiling}");
        match judged {
            Err(FlickerFault::Step(_)) => error!(
                "a flicker pair of {name} changed {count} pixels, over {FLICKER_STEP}: the \
                 whole frame stepped between its stills, which is not the sun's shadow"
            ),
            Err(FlickerFault::Over(_)) => {
                error!("flicker {name} {count} is over its ceiling of {ceiling}");
            }
            Err(FlickerFault::Shade(_)) => {
                error!("flicker {name}: {shade} pixels changed where no sun can land");
            }
            _ => {}
        }
        save(difference, &path.with_extension("flicker.png"));
        append(
            &path.with_file_name("flicker.txt"),
            &format!("{line} {counts:?} shade {shade}"),
        );
    } else {
        error!("the flicker frames of {name} differ in size or format");
    }
    captures.flickers.push((name, judged));
    day.hour = shot.hour;
    clocks.time.unpause();
    captures.advance();
}

/// Whether a ghost shot's motion has gone far enough for its moving frame:
/// the door half open, a quarter of a second of turn, or half a second of the
/// clock. `frame` is frames since the motion started.
fn ghost_moved(motion: GhostMotion, frame: u32, joint: Option<&AshlarJoint>) -> bool {
    match motion {
        GhostMotion::Door(_) => joint.is_some_and(|joint| {
            joint.limits().is_some_and(|[low, high]| {
                let open = if low.abs() > high.abs() { low } else { high };
                open.abs() > 0.0 && joint.position.abs() >= 0.5 * open.abs()
            })
        }),
        GhostMotion::Turn => frame >= 15,
        GhostMotion::Clock => frame >= 30,
    }
}

/// How far from the leaf nearest a ghost's doorway another leaf of the same
/// doorway may stand, metres: a bulkhead's two leaves stand 0.82 m apart.
pub const LEAF_REACH: f32 = 2.0;

/// The leaves a door ghost opens, as indices into `joints` (each a joint's
/// world position, its building's root and the joint): the one with limits
/// nearest `at` on the plan first, then every other with limits under the
/// same root that closes the same doorways within [`LEAF_REACH`] of it. A
/// joint's `closes` indexes its own building's portals, so a neighbour's
/// leaf with the same index is another doorway. A joint that closes no
/// doorway, as the cottage's door in a recipe with no portal, brings no
/// other leaf.
#[must_use]
pub fn door_leaves_of<R: PartialEq>(
    joints: &[(Vec3, R, &AshlarJoint)],
    at: [f32; 2],
) -> Vec<usize> {
    let door = Vec3::new(at[0], 0.0, at[1]);
    let flat = |p: Vec3| Vec3::new(p.x, 0.0, p.z);
    let Some(first) = joints
        .iter()
        .enumerate()
        .filter(|(_, (_, _, joint))| joint.limits().is_some())
        .min_by(|(_, (a, ..)), (_, (b, ..))| {
            flat(*a).distance(door).total_cmp(&flat(*b).distance(door))
        })
        .map(|(index, _)| index)
    else {
        return Vec::new();
    };
    let (near, root, leaf) = &joints[first];
    let mut out = vec![first];
    if leaf.closes.is_empty() {
        return out;
    }
    out.extend(
        joints
            .iter()
            .enumerate()
            .filter(|&(index, (p, under, joint))| {
                index != first
                    && under == root
                    && joint.limits().is_some()
                    && joint.closes == leaf.closes
                    && flat(*p).distance(flat(*near)) <= LEAF_REACH
            })
            .map(|(index, _)| index),
    );
    out
}

/// [`door_leaves_of`] over the world's joints, as entities.
fn door_leaves(
    joints: &Query<(Entity, &'static mut AshlarJoint, &'static GlobalTransform)>,
    roots: &Query<&'static ChildOf, With<AshlarJoint>>,
    at: [f32; 2],
) -> Vec<Entity> {
    let all: Vec<(Entity, Vec3, &AshlarJoint)> = joints
        .iter()
        .map(|(entity, joint, transform)| (entity, transform.translation(), joint))
        .collect();
    let placed: Vec<(Vec3, Option<Entity>, &AshlarJoint)> = all
        .iter()
        .map(|(entity, p, j)| (*p, roots.get(*entity).ok().map(ChildOf::parent), *j))
        .collect();
    door_leaves_of(&placed, at)
        .into_iter()
        .map(|index| all[index].0)
        .collect()
}

/// The frames a ghost's motion may take to get there before the shot fails.
const GHOST_GIVE_UP: u32 = 600;

/// One frame of a settled ghost shot; see [`Mode::Ghost`].
#[allow(clippy::too_many_lines, reason = "one ghost shot's whole course")]
fn ghost_shot(
    commands: &mut Commands,
    captures: &mut Captures,
    (clocks, rewind, doors): (&mut Clocks, &mut Rewind, &mut DoorsHeld),
    players: &mut Query<&mut Player>,
    target: Option<&RenderTo>,
    (shot, path, ceiling): (&Shot, &PathBuf, usize),
) {
    let motion = ghost_motion(&shot.name);
    let Some(from) = captures.measure_from else {
        captures.measure_from = Some(captures.settled);
        captures.numbered = vec![None; 2];
        match motion {
            GhostMotion::Door(at) => {
                // The joint nearest the doorway opens on its own drive, and
                // with it every other leaf of that doorway.
                doors.0 = None;
                captures.joints = door_leaves(&rewind.joints, &rewind.roots, at);
                for &entity in &captures.joints {
                    if let Ok((_, mut joint, _)) = rewind.joints.get_mut(entity) {
                        joint.open();
                    }
                }
            }
            GhostMotion::Clock => {
                if let Some(clock) = clocks.clock.as_mut() {
                    clock.run();
                }
            }
            GhostMotion::Turn => {}
        }
        return;
    };
    let name = reported(shot);
    let Some(held_at) = captures.held_at else {
        let frame = captures.settled - from;
        let joint = captures
            .joints
            .first()
            .and_then(|&entity| rewind.joints.get(entity).ok())
            .map(|(_, joint, _)| joint.clone());
        if frame > GHOST_GIVE_UP {
            error!("ghost {name}: its motion did not get there in {GHOST_GIVE_UP} frames");
            captures.ghosts.push((name, usize::MAX, ceiling));
            clocks.time.unpause();
            captures.advance();
            return;
        }
        if !ghost_moved(motion, frame, joint.as_ref()) {
            if motion == GhostMotion::Turn {
                for mut player in players.iter_mut() {
                    player.walker.yaw += GHOST_TURN / 60.0;
                }
            }
            return;
        }
        // The moving frame, then everything held where it is.
        let moving = screenshot_numbered(commands, target, 0);
        commands.entity(moving).observe(save_to_disk(path.clone()));
        clocks.time.pause();
        if let Some(clock) = clocks.clock.as_mut() {
            clock.hold();
        }
        for &entity in &captures.joints {
            if let Ok((_, mut joint, _)) = rewind.joints.get_mut(entity) {
                let at = joint.position;
                joint.target = at;
            }
        }
        // The history is thrown away on the next frame: a reset written now
        // would reach this frame's own render, and the moving frame would be
        // drawn with none.
        captures.held_at = Some(captures.settled + 1);
        return;
    };
    if captures.settled == held_at {
        rewind.reset();
        return;
    }
    if captures.settled - held_at == RESOLVE_FRAMES {
        let held = screenshot_numbered(commands, target, 1);
        commands
            .entity(held)
            .observe(save_to_disk(path.with_extension("held.png")));
        return;
    }
    if captures.settled - held_at < RESOLVE_FRAMES || captures.numbered.iter().any(Option::is_none)
    {
        return;
    }
    let frames: Vec<Image> = captures.numbered.drain(..).flatten().collect();
    let count = if let Some((count, difference)) = ghost(&frames[0], &frames[1]) {
        save(difference, &path.with_extension("ghost.png"));
        count
    } else {
        error!("the ghost frames of {name} differ in size or format");
        usize::MAX
    };
    let line = format!("ghost {name} {count}");
    println!("{line}");
    info!("{line}, ceiling {ceiling}");
    if count > ceiling {
        error!("ghost {name} {count} is over its ceiling of {ceiling}");
    }
    append(&path.with_file_name("ghost.txt"), &line);
    captures.ghosts.push((name, count, ceiling));
    clocks.time.unpause();
    captures.advance();
}

/// Every PNG in `a` or `b` against the one of the same name in the other,
/// exactly: each name with how the two differ ([`Repeat`]), `None` where one
/// of the two has no such file or the two differ in size. Sorted by name. A
/// run that wrote fewer stills differs by the ones it left out.
///
/// # Errors
///
/// A directory or a file cannot be read.
pub fn compare_dirs(a: &Path, b: &Path) -> Result<Vec<(String, Option<Repeat>)>, String> {
    let (in_a, in_b) = (pngs(a)?, pngs(b)?);
    let mut out = Vec::with_capacity(in_a.len().max(in_b.len()));
    for name in in_a.union(&in_b) {
        if !(in_a.contains(name) && in_b.contains(name)) {
            out.push((name.clone(), None));
            continue;
        }
        let (first, second) = (load_still(&a.join(name))?, load_still(&b.join(name))?);
        out.push((name.clone(), repeat(&first, &second)));
    }
    Ok(out)
}

/// A still read back from its PNG, four bytes a pixel.
///
/// # Errors
///
/// The file cannot be read or is not an image.
pub fn load_still(path: &Path) -> Result<Image, String> {
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::default(),
        RenderAssetUsages::default(),
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// The names of the stills in `dir`: every PNG but a side-by-side one a run
/// or a diff wrote (`*.compare.png`, `*.before-after.png`).
fn pngs(dir: &Path) -> Result<std::collections::BTreeSet<String>, String> {
    Ok(std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
                && !name.ends_with(".compare.png")
                && !name.ends_with(".before-after.png")
        })
        .collect())
}

/// How a set of stills differs from the set accepted before it, by file
/// name: what [`diff_stills`] answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StillsDiff {
    /// The stills that differ past [`REPEAT_CEILING`], with how much: first
    /// those with a pixel moved past its summed 24, then the [`faint`] ones,
    /// each most changed pixels first.
    pub changed: Vec<(String, Repeat)>,
    /// The stills within it.
    pub same: Vec<String>,
    /// Accepted, and not in the new set.
    pub missing: Vec<String>,
    /// In the new set, and never accepted.
    pub new: Vec<String>,
    /// In both, at two sizes, so not compared.
    pub resized: Vec<String>,
}

/// Every still of `current` against the one of the same name in
/// `accepted`, by [`repeat`], the measure `--compare` holds two runs to:
/// past [`REPEAT_CEILING`] a still has changed, within it the two are the
/// same still taken twice. `only`, when not empty, keeps the stills whose
/// names, less `.png`, it lists.
///
/// # Errors
///
/// A directory or a still cannot be read.
pub fn diff_stills(accepted: &Path, current: &Path, only: &[String]) -> Result<StillsDiff, String> {
    let kept = |names: std::collections::BTreeSet<String>| -> std::collections::BTreeSet<String> {
        names
            .into_iter()
            .filter(|name| {
                only.is_empty()
                    || only
                        .iter()
                        .any(|shot| name.strip_suffix(".png") == Some(shot.as_str()))
            })
            .collect()
    };
    let (before, after) = (kept(pngs(accepted)?), kept(pngs(current)?));
    let mut diff = StillsDiff {
        missing: before.difference(&after).cloned().collect(),
        new: after.difference(&before).cloned().collect(),
        ..StillsDiff::default()
    };
    for name in before.intersection(&after) {
        let (a, b) = (
            load_still(&accepted.join(name))?,
            load_still(&current.join(name))?,
        );
        match repeat(&a, &b) {
            Some(found) if found.within(REPEAT_CEILING) => diff.same.push(name.clone()),
            Some(found) => diff.changed.push((name.clone(), found)),
            None => diff.resized.push(name.clone()),
        }
    }
    diff.changed.sort_by(|(a, x), (b, y)| {
        faint(x)
            .cmp(&faint(y))
            .then(y.pixels.cmp(&x.pixels))
            .then(y.most.cmp(&x.most))
            .then(a.cmp(b))
    });
    Ok(diff)
}

/// Whether a still changed past [`REPEAT_CEILING`] by its count of pixels
/// alone, no pixel moving more than the ceiling's summed 24: what drifting
/// cloud, smoke and the resolve's noise do to a whole tour taken again, where
/// a thing moved or gone moves some pixel by far more. [`diff_stills`] puts
/// these after the rest.
#[must_use]
pub fn faint(found: &Repeat) -> bool {
    found.most <= REPEAT_CEILING.most
}

/// `image` at half its width and height, each pixel the mean of four: `None`
/// unless it is four bytes a pixel.
#[must_use]
pub fn half(image: &Image) -> Option<Image> {
    let data = image.data.as_deref()?;
    let (width, height) = (image.width() as usize, image.height() as usize);
    if data.len() != width * height * 4 || width < 2 || height < 2 {
        return None;
    }
    let (w, h) = (width / 2, height / 2);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            for k in 0..4 {
                let at = |dx: usize, dy: usize| {
                    u32::from(data[((2 * y + dy) * width + 2 * x + dx) * 4 + k])
                };
                let mean = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4;
                out.push(u8::try_from(mean).unwrap_or(u8::MAX));
            }
        }
    }
    Some(Image::new(
        Extent3d {
            width: u32::try_from(w).ok()?,
            height: u32::try_from(h).ok()?,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        out,
        image.texture_descriptor.format,
        RenderAssetUsages::default(),
    ))
}

/// `images` one above another, top to bottom: `None` when there are none,
/// or they are not all one width and one four-byte format.
#[must_use]
pub fn stacked(images: &[&Image]) -> Option<Image> {
    let first = images.first()?;
    let format = first.texture_descriptor.format;
    let width = first.width();
    let mut joined = Vec::new();
    let mut height = 0;
    for image in images {
        let data = image.data.as_deref()?;
        if image.texture_descriptor.format != format
            || image.width() != width
            || data.len() != width as usize * image.height() as usize * 4
        {
            return None;
        }
        joined.extend_from_slice(data);
        height += image.height();
    }
    Some(Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        joined,
        format,
        RenderAssetUsages::default(),
    ))
}

/// Write `image` to `path` as an RGB PNG.
///
/// # Errors
///
/// The image is not four bytes a pixel or the file does not write.
pub fn write_still(image: Image, path: &Path) -> Result<(), String> {
    let image = image
        .try_into_dynamic()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    image
        .to_rgb8()
        .save(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// One frame of a settled shot's timing; see [`Mode::Time`].
fn time_shot(
    captures: &mut Captures,
    clocks: &mut Clocks,
    (shot, out, air, lens): (&Shot, &PathBuf, bool, &str),
) {
    let now = Instant::now();
    if captures.last.is_none() {
        // The first frame after the settle: let the clock run.
        if let Some(clock) = clocks.clock.as_mut() {
            clock.run();
        }
        captures.last = Some(now);
        captures.came = clocks.people.as_deref().map_or(0, |drawn| drawn.came);
        return;
    }
    if let Some(last) = captures.last.replace(now) {
        captures.timed.push((now - last).as_secs_f64() * 1000.0);
    }
    if let Some(store) = clocks.diagnostics.as_ref() {
        for diagnostic in store.iter() {
            let path = diagnostic.path().as_str();
            let Some(span) = path
                .strip_prefix("render/")
                .and_then(|rest| rest.strip_suffix("/elapsed_gpu"))
            else {
                continue;
            };
            if let Some(value) = diagnostic.measurement().map(|m| m.value) {
                captures
                    .spans
                    .entry(span.to_owned())
                    .or_default()
                    .push(value);
            }
        }
    }
    if captures.timed.len() < TIMED_FRAMES {
        return;
    }
    let (median, p95) = median_and_p95(&mut captures.timed);
    let spans: Vec<String> = captures
        .spans
        .iter_mut()
        .map(|(span, values)| {
            let (median, _) = median_and_p95(values);
            format!("\"{span}\":{median:.4}")
        })
        .collect();
    let worst = captures.timed.iter().copied().fold(0.0, f64::max);
    let people = clocks.people.as_deref().map_or_else(String::new, |drawn| {
        format!(
            ",\"people\":{},\"people_meshes\":{},\"people_casters\":{},\"people_triangles\":{},\
             \"people_came\":{}",
            drawn.people,
            drawn.meshes,
            drawn.casters,
            drawn.triangles,
            drawn.came - captures.came
        )
    });
    let line = format!(
        "{{\"shot\":\"{}\",\"look\":\"{}\",\"air\":{air},\"lens\":\"{lens}\",\"frames\":{},\
         \"median_ms\":{median:.3},\"p95_ms\":{p95:.3},\"worst_ms\":{worst:.3}{people},\"gpu_ms\":{{{}}}}}",
        shot.name,
        shot.look.as_deref().unwrap_or(""),
        captures.timed.len(),
        spans.join(",")
    );
    println!("{line}");
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out)
    {
        Ok(mut file) => {
            let _ = writeln!(file, "{line}");
        }
        Err(error) => error!("cannot write {}: {error}", out.display()),
    }
    captures.advance();
}
