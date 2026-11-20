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
//! every run. Trees sway by Bevy's own time, so an outdoor still with trees in
//! it is not.
//!
//! Two other uses of the same shots, by [`Mode`]: `--flicker <dir>` takes
//! each shot twice, one frame of the day apart with every other clock
//! stopped, and counts the pixels that changed; `--time <dir>` times
//! [`TIMED_FRAMES`] frames of each with the clock running.
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::PathBuf,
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
    asset::RenderAssetUsages,
    diagnostic::DiagnosticsStore,
    platform::time::Instant,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::{Extent3d, PipelineCache, PipelineDescriptor, TextureDimension},
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

use crate::{
    colliders::Player,
    hud::Loading,
    landmarks::{
        BRIDGE, BRIDGE_DECK, CANDLE_VIEW, CHIMNEY_VIEW, COTTAGE_DOOR, GREEN, HOUSE_DOORS,
        KEEP_GATE, SPAWN, SPAWN_YAW, house_view,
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
    /// The hour the day stops at.
    pub hour: f32,
    /// The full storm, or dry.
    pub storm: bool,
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
            hour: 10.0,
            storm: false,
            doors: None,
            look: None,
        }
    }

    /// The tour shot called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        tour().into_iter().find(|shot| shot.name == name)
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
/// own light, and three things up close), then the air's. 53 in all.
#[must_use]
pub fn tour() -> Vec<Shot> {
    let mut shots = slice_tour();
    shots.extend(houses_tour());
    shots.extend(air_tour());
    shots
}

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
                PipelineDescriptor::RenderPipelineDescriptor(_) => true,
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
    /// Flicker pairs. Once the shot has settled, `Time<Virtual>` is paused,
    /// so trees, water and every other clock stop, and [`FLICKER_STILLS`]
    /// stills are taken [`SETTLE`] frames apart, the day moving on by exactly
    /// one frame ([`frame_of_day`]) and back between them. Each neighbouring
    /// pair's pixels whose summed |ΔRGB| is over [`FLICKER_THRESHOLD`] are
    /// counted, windows included, and the most any pair changed is the
    /// shot's, judged by [`judge_flicker`]. The worst pair's difference times
    /// six is written to `<name>.flicker.png`, a line `flicker <name>
    /// <pixels>` is printed and appended to `flicker.txt` beside it with
    /// every pair's count, and the first two stills are kept as `<name>.png`
    /// and `<name>.b.png`. The run fails if any shot is over its ceiling or
    /// a pair stepped the whole frame.
    ///
    /// The check is counted in `plain` ([`crate::Options::start_look`]),
    /// where the ceilings were measured: `soft`'s haze lays light over the
    /// shadow's dots and hides part of the flicker. A pair that steps the
    /// whole frame with every clock stopped is a pass missing for a frame,
    /// as bloom was while the film pass was not ordered after it.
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
    },
}

/// Steps the particles are settled for before a still: six seconds.
pub const SETTLE_STEPS: u32 = 360;

/// The frames `--time` times a shot for.
pub const TIMED_FRAMES: usize = 300;

/// A changed pixel in a flicker pair: its summed |ΔRGB| is over this, more
/// than 10 of 255 a channel.
pub const FLICKER_THRESHOLD: u32 = 30;

/// The most changed pixels a flicker pair of a shot with no ceiling of its
/// own may have: the largest of [`FLICKER_CEILINGS`].
pub const FLICKER_CEILING: usize = 1_200;

/// Each checked shot's ceiling, counted in `plain` with the air on: what the
/// chosen cascades measure plus a quarter, under what the old ones (3
/// cascades, the first to 16 m) measure. `sun-patch`: 960 against 2,076.
/// `beam`: 681 against 1,008.
pub const FLICKER_CEILINGS: [(&str, usize); 2] = [("sun-patch", 1_200), ("beam", 850)];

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

/// Frames a flicker pair waits with every clock stopped before still A.
pub const FLICKER_WAIT: u32 = 30;

/// The stills a flicker check takes of a shot, the day moving a frame on and
/// back between them: four pairs.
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
        if sum > FLICKER_THRESHOLD {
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
    /// A flicker pair's stills, as they come back.
    held: Vec<Image>,
    /// The frame count of `settled` when a flicker still was last taken or
    /// its hour last moved.
    still_at: u32,
    /// Each shot's flicker check, by name.
    flickers: Vec<(String, Result<usize, FlickerFault>)>,
    /// A timing's frames, milliseconds, and when the last frame ended.
    timed: Vec<f64>,
    last: Option<Instant>,
    /// A timing's GPU spans, milliseconds a frame, by path.
    spans: BTreeMap<String, Vec<f64>>,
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
            held: Vec::new(),
            still_at: 0,
            flickers: Vec::new(),
            timed: Vec::new(),
            last: None,
            spans: BTreeMap::new(),
        }
    }

    /// On to the next shot.
    fn advance(&mut self) {
        self.next += 1;
        self.placed = false;
        self.taking = false;
        self.held.clear();

        self.timed.clear();
        self.last = None;
        self.spans.clear();
    }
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

/// Registers the captures and the render world's pipeline check.
pub fn plugin(shots: Vec<(Shot, PathBuf)>) -> impl Fn(&mut App) {
    move |app: &mut App| {
        let ready = PipelinesReady::default();
        app.insert_resource(Captures::new(shots.clone()))
            .insert_resource(ready.clone())
            .init_resource::<DoorsHeld>()
            .init_resource::<Mode>()
            .add_systems(Update, hold_doors)
            .add_systems(Last, capture);
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .insert_resource(ready)
                .add_systems(Render, note_pipelines.in_set(RenderSystems::Cleanup));
        }
    }
}

/// The clocks a capture stops and starts.
#[derive(bevy::ecs::system::SystemParam)]
struct Clocks<'w> {
    clock: Option<ResMut<'w, AshlarClock>>,
    time: ResMut<'w, Time<Virtual>>,
    diagnostics: Option<Res<'w, DiagnosticsStore>>,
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
) {
    if captures.taking {
        return;
    }
    let Some((shot, path)) = captures.shots.get(captures.next).cloned() else {
        if let Mode::Flicker { .. } = *mode {
            let failed: Vec<&(String, Result<usize, FlickerFault>)> = captures
                .flickers
                .iter()
                .filter(|(_, judged)| judged.is_err())
                .collect();
            if !failed.is_empty() {
                error!("flicker check failed: {failed:?}");
                exit.write(AppExit::error());
                return;
            }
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
        if captures.settled > 0 && !captures.held.is_empty() {
            // A flicker pair interrupted: start it again at the shot's hour.
            day.hour = shot.hour;
            clocks.time.unpause();
        }
        captures.settled = 0;
        captures.held.clear();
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
    captures.settled += 1;
    if captures.settled < SETTLE {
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
            flicker_pair(
                &mut commands,
                &mut captures,
                &mut day,
                &mut clocks,
                target.as_deref(),
                (&shot, &path, ceiling),
            );
            return;
        }
        Mode::Time { out, air } => {
            time_shot(&mut captures, &mut clocks, (&shot, out, *air));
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
/// [`Captures::held`].
fn screenshot_held(commands: &mut Commands, target: Option<&RenderTo>) -> Entity {
    let screenshot = target.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(
            |taken: On<ScreenshotCaptured>, mut captures: ResMut<Captures>| {
                captures.held.push(taken.image.clone());
                captures.taking = false;
            },
        )
        .id()
}

/// One frame of a settled shot's flicker pairs; see [`Mode::Flicker`].
fn flicker_pair(
    commands: &mut Commands,
    captures: &mut Captures,
    day: &mut DayCycle,
    clocks: &mut Clocks,
    target: Option<&RenderTo>,
    (shot, path, ceiling): (&Shot, &PathBuf, usize),
) {
    if captures.settled == SETTLE {
        // Stop every clock, then let the frame draw with them stopped.
        clocks.time.pause();
        if let Some(clock) = clocks.clock.as_mut() {
            clock.hold();
        }
        captures.still_at = captures.settled;
        return;
    }
    let k = captures.held.len();
    if k < FLICKER_STILLS {
        // Still `k` is taken at the shot's hour when `k` is even and a frame
        // of the day later when it is odd.
        let hour = if k % 2 == 1 {
            shot.hour + frame_of_day(day.minutes_per_day)
        } else {
            shot.hour
        };
        if day.hour.to_bits() != hour.to_bits() {
            day.hour = hour;
            captures.still_at = captures.settled;
            return;
        }
        let wait = if k == 0 { FLICKER_WAIT } else { SETTLE };
        if captures.settled - captures.still_at >= wait {
            captures.taking = true;
            captures.still_at = captures.settled;
            let still = screenshot_held(commands, target);
            let save = match k {
                0 => Some(path.clone()),
                1 => Some(path.with_extension("b.png")),
                _ => None,
            };
            if let Some(save) = save {
                commands.entity(still).observe(save_to_disk(save));
            }
        }
        return;
    }
    let name = shot
        .look
        .as_ref()
        .map_or_else(|| shot.name.clone(), |look| format!("{}@{look}", shot.name));
    let pairs: Vec<(usize, Image)> = captures
        .held
        .windows(2)
        .filter_map(|pair| flicker(&pair[0], &pair[1]))
        .collect();
    let counts: Vec<usize> = pairs.iter().map(|(count, _)| *count).collect();
    let judged = judge_flicker(&counts, ceiling);
    if let Some((count, difference)) = pairs.into_iter().max_by_key(|(count, _)| *count) {
        let line = format!("flicker {name} {count}");
        println!("{line}");
        info!("{line}, of the pairs {counts:?}, ceiling {ceiling}");
        match judged {
            Err(FlickerFault::Step(_)) => error!(
                "a flicker pair of {name} changed {count} pixels, over {FLICKER_STEP}: the \
                 whole frame stepped between its stills, which is not the sun's shadow"
            ),
            Err(FlickerFault::Over(_)) => {
                error!("flicker {name} {count} is over its ceiling of {ceiling}");
            }
            _ => {}
        }
        let out = path.with_extension("flicker.png");
        if let Ok(image) = difference.try_into_dynamic()
            && let Err(error) = image.to_rgb8().save(&out)
        {
            error!("cannot save {}: {error}", out.display());
        }
        let list = path.with_file_name("flicker.txt");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&list)
        {
            let _ = writeln!(file, "{line} {counts:?}");
        }
    } else {
        error!("the flicker stills of {name} differ in size or format");
    }
    captures.flickers.push((name, judged));
    day.hour = shot.hour;
    clocks.time.unpause();
    captures.advance();
}

/// One frame of a settled shot's timing; see [`Mode::Time`].
fn time_shot(
    captures: &mut Captures,
    clocks: &mut Clocks,
    (shot, out, air): (&Shot, &PathBuf, bool),
) {
    let now = Instant::now();
    if captures.last.is_none() {
        // The first frame after the settle: let the clock run.
        if let Some(clock) = clocks.clock.as_mut() {
            clock.run();
        }
        captures.last = Some(now);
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
    let line = format!(
        "{{\"shot\":\"{}\",\"look\":\"{}\",\"air\":{air},\"frames\":{},\"median_ms\":{median:.3},\
         \"p95_ms\":{p95:.3},\"gpu_ms\":{{{}}}}}",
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
