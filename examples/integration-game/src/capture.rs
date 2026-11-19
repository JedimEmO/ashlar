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
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ashlar_bevy::prelude::AshlarJoint;
use bevy::{
    asset::RenderAssetUsages,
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
        BRIDGE, BRIDGE_DECK, COTTAGE_DOOR, GREEN, HOUSE_DOORS, KEEP_GATE, SPAWN, SPAWN_YAW,
        house_view,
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
/// own light). 44 in all.
#[must_use]
pub fn tour() -> Vec<Shot> {
    let mut shots = slice_tour();
    shots.extend(houses_tour());
    shots
}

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
    mut looks: Option<ResMut<Looks>>,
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
                captures.next += 1;
                captures.placed = false;
                captures.taking = false;
            },
        );
}
