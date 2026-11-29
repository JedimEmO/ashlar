//! `--play-tour DIR`: stills of the game's HUD states, taken headless.
//!
//! The capture driver takes these shots as it takes the slice's own: it
//! places the player, waits for the world and saves the image. What the HUD
//! shows is staged here. The capture calls `Player::place` once a shot, which
//! sets `Player::landing`, so each rising edge of `landing` is the next shot.
//! On that edge [`Staging`] moves on, and from then until the next edge the
//! shot's state is held every frame, after the play layer's own systems and
//! before the HUD reads it: the open panel, what is carried, fatigue, rest,
//! the day, one message line that does not fade, and a break.
//!
//! The target is not staged. The play layer aims at whatever the shot looks
//! at, as it would for a player standing there.
//!
//! Holding the state, not setting it once, is needed because the play layer
//! goes on running: fatigue recovers, rest moves the clock and lets go
//! without `Z` held. Staging also hands the player back its controls, since
//! the label and the view effects are off while the capture holds them.
//! There is no window, so nothing is moved by them.
//!
//! The station's play tour is its own two stills, [`station_stills`]: the
//! airlock held part-way through a cycle, and the dock's console read. Which
//! tour a run takes is the place it walks.
use std::path::{Path, PathBuf};

use ashlar_bevy::prelude::{
    AshlarBreak, AshlarBreakables, AshlarBuilding, AshlarSpawnBeyond, AshlarSpawned,
};
use bevy::{ecs::system::SystemParam, prelude::*};

use super::{
    Broken, Containers, Fatigue, Inventory, ItemId, Panel, PanelKind, PlaySet, Resting, Stock,
    TextId, ThingKey,
    station::Airlock,
    things,
    ui::{Line, Lines},
};
use crate::{
    capture::{Doors, Shot, looking_at},
    colliders::{MouseLook, Player},
    landmarks::{GREEN, station},
    place::Place,
    sky::DayCycle,
};

/// The panel a still opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StagedPanel {
    /// None.
    None,
    /// The container `(structure, instance, part)`, under this name.
    Container {
        /// Its structure's asset stem.
        structure: &'static str,
        /// Its placement in the structure.
        instance: &'static str,
        /// Its element.
        part: &'static str,
        /// The panel's title.
        name: &'static str,
    },
    /// What the player carries.
    Inventory,
    /// A text.
    Read(TextId),
}

/// What a still stages, besides where it stands and the hour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// The open panel.
    pub panel: StagedPanel,
    /// What the player carries.
    pub carried: &'static [(ItemId, u32)],
    /// Fatigue left.
    pub fatigue: f32,
    /// Whether the player rests.
    pub resting: bool,
    /// A message line that stays up for the whole shot.
    pub say: Option<&'static str>,
    /// The day on the clock.
    pub day: u32,
    /// An element to break when the shot starts: structure, instance,
    /// element.
    pub broken: Option<(&'static str, &'static str, &'static str)>,
    /// The station's airlock held this many seconds into a cycle.
    pub airlock: Option<f32>,
}

impl Stage {
    /// Nothing open, nothing carried, fatigue full, day 1.
    const PLAIN: Self = Self {
        panel: StagedPanel::None,
        carried: &[],
        fatigue: 100.0,
        resting: false,
        say: None,
        day: 1,
        broken: None,
        airlock: None,
    };
}

/// The yaw that looks along world `(dx, dz)`.
fn facing(dx: f32, dz: f32) -> f32 {
    (-dx).atan2(-dz)
}

// Where each still stands was measured once against the cooked settlement:
// each collider's world box from the spawned roots' `AshlarColliders` placed
// by their `GlobalTransform`, and each joint's pivot from its
// `GlobalTransform`. The figures each pose is built from are beside it.

/// The timber cottage's front door: its leaf hangs from x 83.01 to about
/// 83.99 on the wall plane z 96.39, over a floor at y 2.99.
const FRONT_DOOR: [f32; 2] = [83.5, 96.39];
/// The hall chest: x 82.57..83.53, z 102.79..103.31, its lid at y 3.47,
/// against the hall's back wall.
const HALL_CHEST: [f32; 2] = [83.05, 103.05];
/// The landing shelf: x 84.04..85.46, z 102.98..103.36, on the landing
/// floor at y 6.04.
const LANDING_SHELF: [f32; 2] = [84.75, 103.17];
/// The landing floor's top, metres.
const LANDING_FLOOR: f32 = 6.04;
/// The keep gate's two leaves hang from x 242.82 at z 66.62 and 68.00 and
/// meet at z 67.31; this is a hand's width onto the eastern leaf.
const KEEP_LEAF: [f32; 2] = [242.82, 67.0];
/// Crate-2 in the keep yard: x 237.10..238.20, z 73.11..74.21; crate-1 and
/// crate-3, stacked, just north of it.
const CRATES: [f32; 2] = [237.65, 73.9];
/// The keep gate's lower step, x 241.45..242.25 at z 66.26..68.36.
const KEEP_STEP: [f32; 2] = [241.75, 67.3];

/// The play tour's shots, each with what it stages, in the order they are
/// taken.
#[must_use]
#[allow(clippy::too_many_lines, reason = "nine shots, each a short literal")]
pub fn stills() -> Vec<(Shot, Stage)> {
    let base = Shot {
        name: String::new(),
        hour: 11.0,
        doors: Some(Doors::Shut),
        ..Shot::spawn()
    };
    // The door's eye, 1.6 m in front of its wall.
    let door_eye = [FRONT_DOOR[0], FRONT_DOOR[1] - 1.6];
    // A step short of the chest's front, beside the stair's foot.
    let chest_eye = [HALL_CHEST[0], HALL_CHEST[1] - 1.3];
    // On the landing, in front of the shelf.
    let shelf_eye = [LANDING_SHELF[0], LANDING_SHELF[1] - 1.5];
    // 2.0 m back from the leaves: a step inside the 2.6 m reach.
    let gate_eye = [KEEP_LEAF[0] - 2.0, KEEP_LEAF[1]];
    // In the yard, south-east of the crates and 3.2 m from them.
    let yard_eye = [CRATES[0] + 2.7, CRATES[1] - 1.7];
    let green_eye = [GREEN[0] - 10.0, GREEN[1] - 4.0];
    let base_focus = base.clone();
    vec![
        (
            Shot {
                name: "play-door".into(),
                at: door_eye,
                yaw: facing(0.0, 1.0),
                pitch: -0.12,
                ..base.clone()
            },
            Stage::PLAIN,
        ),
        (
            Shot {
                name: "play-container".into(),
                at: chest_eye,
                yaw: facing(0.0, 1.0),
                pitch: -0.55,
                drop: 0.6,
                ..base.clone()
            },
            Stage {
                panel: StagedPanel::Container {
                    structure: "timber-cottage",
                    instance: "hall_chest",
                    part: "chest_body",
                    name: "Hall chest",
                },
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                name: "play-read".into(),
                at: shelf_eye,
                yaw: facing(0.0, 1.0),
                pitch: -0.1,
                height: Some(LANDING_FLOOR + 0.3),
                ..base.clone()
            },
            Stage {
                panel: StagedPanel::Read("wardens-note"),
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                // Where the chest's still stands, turned to the front door;
                // 3 m in from the door there is a bench to land on.
                name: "play-inventory".into(),
                at: chest_eye,
                yaw: facing(0.0, -1.0),
                pitch: -0.05,
                drop: 0.6,
                ..base.clone()
            },
            Stage {
                panel: StagedPanel::Inventory,
                carried: &[("bread", 1), ("coin", 7), ("keep-key", 1)],
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                name: "play-locked".into(),
                at: gate_eye,
                yaw: facing(1.0, 0.0),
                pitch: 0.0,
                hour: 14.0,
                ..base.clone()
            },
            Stage::PLAIN,
        ),
        (
            Shot {
                name: "play-broken".into(),
                at: yard_eye,
                yaw: facing(CRATES[0] - yard_eye[0], CRATES[1] - yard_eye[1]),
                pitch: -0.3,
                hour: 14.0,
                ..base.clone()
            },
            Stage {
                say: Some("The crate bursts apart."),
                broken: Some(("keep-yard", "crate-2", "body")),
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                name: "play-rest".into(),
                at: KEEP_STEP,
                yaw: facing(-1.0, -0.25),
                pitch: 0.08,
                // The sun sets at 18:00 and is 20° under by 19:30, which is
                // night in this sky, moon and all; 17:45 is its dusk.
                hour: 17.75,
                ..base.clone()
            },
            Stage {
                resting: true,
                fatigue: 55.0,
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                name: "play-night".into(),
                at: green_eye,
                yaw: facing(10.0, 4.0),
                pitch: -0.02,
                hour: 23.0 + 10.0 / 60.0,
                doors: None,
                ..base
            },
            Stage {
                day: 2,
                fatigue: 40.0,
                ..Stage::PLAIN
            },
        ),
        (
            Shot {
                // The hall chest at arm's length, looked down at: the lens
                // holds what the crosshair is on in focus, and the hall behind
                // it goes soft in `soft` and `heavy`.
                name: "play-focus".into(),
                at: [HALL_CHEST[0], HALL_CHEST[1] - 0.95],
                yaw: facing(0.0, 1.0),
                pitch: -0.95,
                drop: 0.6,
                ..base_focus
            },
            Stage::PLAIN,
        ),
    ]
}

/// The airlock's cycle panel, on its north wall by the inner door: world
/// `[x, y, z]` of its button, from `integration_content::station::dock`.
pub const AIRLOCK_PANEL: [f32; 3] = [-11.1, 1.4, 1.75];
/// The dock console's middle at the north wall, `console-dock-1`.
pub const DOCK_CONSOLE: [f32; 2] = [-8.5, 3.6];

/// The station's play stills: the airlock part-way through its cycle, seen
/// from beside its panel towards the outer door, the beacon and the vents;
/// and the dock's console, its log open.
#[must_use]
pub fn station_stills() -> Vec<(Shot, Stage)> {
    let base = Shot {
        height: Some(station::DECK),
        doors: None,
        ..Shot::spawn_in(Place::Station)
    };
    let at = |name: &str, feet: [f32; 2], look: [f32; 3]| Shot {
        height: Some(station::DECK),
        doors: None,
        ..looking_at(name, (feet, look), station::DECK, 10.0, &base)
    };
    vec![
        (
            at(
                "station-airlock-cycling",
                [AIRLOCK_PANEL[0] + 0.15, -0.55],
                [-14.0, 1.75, 0.25],
            ),
            Stage {
                // The cycle says its own line as it starts.
                airlock: Some(1.0),
                ..Stage::PLAIN
            },
        ),
        (
            at(
                "station-console-read",
                [DOCK_CONSOLE[0], DOCK_CONSOLE[1] - 1.3],
                [DOCK_CONSOLE[0], 1.0, DOCK_CONSOLE[1]],
            ),
            Stage {
                panel: StagedPanel::Read("dock-log"),
                ..Stage::PLAIN
            },
        ),
    ]
}

/// The play stills of `place`.
#[must_use]
pub fn stills_in(place: Place) -> Vec<(Shot, Stage)> {
    match place {
        Place::Settlement => stills(),
        Place::Station => station_stills(),
        Place::Metropolis => Vec::new(),
    }
}

/// The play tour's shots, in the order they are taken.
#[must_use]
pub fn tour() -> Vec<Shot> {
    tour_in(Place::Settlement)
}

/// The play tour's shots in `place`, in the order they are taken.
#[must_use]
pub fn tour_in(place: Place) -> Vec<Shot> {
    stills_in(place).into_iter().map(|(shot, _)| shot).collect()
}

/// The place this run walks, from its own `--place` argument: the play
/// tour's list is made before the app is, so it cannot read [`Place`].
fn run_place() -> Place {
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--place" {
            return arguments
                .next()
                .and_then(|name| Place::parse(&name))
                .unwrap_or_default();
        }
    }
    Place::from_build()
}

/// The play tour's shots for the place this run walks, each with its file
/// in `directory`, as [`capture::plugin`](crate::capture::plugin) takes
/// them.
#[must_use]
pub fn captures(directory: &Path) -> Vec<(Shot, PathBuf)> {
    captures_in(directory, run_place())
}

/// The play tour's shots in `place`, each with its file in `directory`.
#[must_use]
pub fn captures_in(directory: &Path, place: Place) -> Vec<(Shot, PathBuf)> {
    tour_in(place)
        .into_iter()
        .map(|shot| {
            let path = directory.join(format!("{}.png", shot.name));
            (shot, path)
        })
        .collect()
}

/// Which still is in hand.
#[derive(Resource, Clone, Debug)]
pub struct Staging {
    /// The still being staged, by its place in [`stills`]; `None` before
    /// the first placement.
    pub index: Option<usize>,
    /// Whether the player was waiting to land last frame.
    landing: bool,
    /// Whether this still's break has been made.
    broke: bool,
    /// The stills.
    stills: Vec<(Shot, Stage)>,
}

impl Default for Staging {
    fn default() -> Self {
        Self {
            index: None,
            landing: false,
            broke: false,
            stills: stills(),
        }
    }
}

impl Staging {
    /// Before the first placement of `place`'s play tour.
    #[must_use]
    pub fn of(place: Place) -> Self {
        Self {
            stills: stills_in(place),
            ..Self::default()
        }
    }

    /// The still in hand.
    #[must_use]
    pub fn current(&self) -> Option<&(Shot, Stage)> {
        self.index.and_then(|index| self.stills.get(index))
    }
}

/// Registers the staging: the edge before the walker steps, so a placement
/// is seen before the ground under it ends the landing, and the hold after
/// the play layer has ticked and before the HUD shows.
pub fn plugin(app: &mut App) {
    let place = app
        .world()
        .get_resource::<Place>()
        .copied()
        .unwrap_or_default();
    app.insert_resource(Staging::of(place))
        .init_resource::<Lines>()
        .add_systems(PreUpdate, next_still)
        .add_systems(
            Update,
            hold_still.after(PlaySet::Tick).before(PlaySet::Show),
        );
}

/// Move to the next still on each rising edge of a player's landing, and
/// clear the message lines the last one left.
pub fn next_still(
    mut staging: ResMut<Staging>,
    players: Query<&Player>,
    lines: Option<ResMut<Lines>>,
) {
    let landing = players.iter().any(|player| player.landing.is_some());
    if landing && !staging.landing {
        staging.index = Some(staging.index.map_or(0, |index| index + 1));
        staging.broke = false;
        if let Some(mut lines) = lines {
            lines.0.clear();
        }
    }
    staging.landing = landing;
}

/// The play layer's state a still sets.
#[derive(SystemParam)]
pub struct PlayState<'w> {
    panel: ResMut<'w, Panel>,
    inventory: ResMut<'w, Inventory>,
    containers: ResMut<'w, Containers>,
    fatigue: ResMut<'w, Fatigue>,
    resting: ResMut<'w, Resting>,
    day: ResMut<'w, DayCycle>,
    lines: ResMut<'w, Lines>,
    broken: ResMut<'w, Broken>,
    airlock: Option<ResMut<'w, Airlock>>,
}

/// The spawned near roots, by their structure's stem, and their placement.
#[derive(SystemParam)]
pub struct Structures<'w, 's> {
    #[allow(clippy::type_complexity, reason = "a Bevy query")]
    roots: Query<
        'w,
        's,
        (
            Entity,
            &'static AshlarBuilding,
            &'static GlobalTransform,
            Option<&'static AshlarBreakables>,
        ),
        (With<AshlarSpawned>, Without<AshlarSpawnBeyond>),
    >,
    server: Option<Res<'w, AssetServer>>,
}

impl Structures<'_, '_> {
    /// The root of the structure whose asset is `<stem>.ashlar`, and the
    /// state key of its `instance`.
    fn find(
        &self,
        stem: &str,
        instance: &str,
    ) -> Option<(Entity, String, Option<&AshlarBreakables>)> {
        let server = self.server.as_ref()?;
        self.roots
            .iter()
            .find_map(|(entity, building, at, breakables)| {
                let path = server.get_path(building.building.id())?;
                let file = path.path().file_stem()?.to_str()?;
                (file == stem)
                    .then(|| (entity, state(stem, at.translation(), instance), breakables))
            })
    }
}

/// The placement's state key, `"<structure>@<x>,<z>/<instance>"`, as the
/// play layer writes it.
fn state(structure: &str, at: Vec3, instance: &str) -> String {
    format!("{}/{instance}", things::placement_key(structure, at))
}

/// Hold the still's state: the player in control with the cursor captured,
/// the panel, what is carried, fatigue, rest, the clock, the line and the
/// break.
pub fn hold_still(
    mut staging: ResMut<Staging>,
    mut players: Query<&mut Player>,
    look: Option<ResMut<MouseLook>>,
    mut play: PlayState,
    structures: Structures,
    breaks: Option<ResMut<Messages<AshlarBreak>>>,
) {
    let Some((shot, stage)) = staging.current().cloned() else {
        return;
    };
    for mut player in &mut players {
        if !player.controlled {
            player.controlled = true;
        }
    }
    if let Some(mut look) = look
        && !look.captured
    {
        look.captured = true;
    }
    let panel = match stage.panel {
        StagedPanel::None => None,
        StagedPanel::Inventory => Some(PanelKind::Inventory),
        StagedPanel::Read(id) => Some(PanelKind::Read(id)),
        StagedPanel::Container {
            structure,
            instance,
            part,
            name,
        } => {
            let placed = structures.find(structure, instance).map_or_else(
                || format!("{structure}@?/{instance}"),
                |(_, placed, _)| placed,
            );
            if !play.containers.0.contains_key(&placed) {
                let key = ThingKey {
                    structure: structure.to_owned(),
                    instance: instance.to_owned(),
                    part: part.to_owned(),
                };
                let stock = things::contents(&placed, &key);
                play.containers.0.insert(placed.clone(), stock);
            }
            Some(PanelKind::Container {
                state: placed,
                name: name.to_owned(),
            })
        }
    };
    play.panel.set_if_neq(Panel(panel));
    let mut carried = Stock::default();
    for &(id, count) in stage.carried {
        carried.add(id, count);
    }
    if play.inventory.0 != carried {
        play.inventory.0 = carried;
    }
    play.fatigue.set_if_neq(Fatigue {
        value: stage.fatigue,
    });
    play.resting.set_if_neq(Resting(stage.resting));
    if let Some(mut airlock) = play.airlock
        && airlock.hold != stage.airlock
    {
        airlock.hold = stage.airlock;
    }
    let day = DayCycle {
        hour: shot.hour,
        day: stage.day,
        running: false,
        ..*play.day
    };
    play.day.set_if_neq(day);
    if let Some(say) = stage.say
        && !play.lines.0.iter().any(|line| line.text == say)
    {
        play.lines.push(Line {
            life: f32::INFINITY,
            ..Line::new(say)
        });
    }
    if let Some((structure, instance, element)) = stage.broken
        && !staging.broke
        && let Some((root, state, breakables)) = structures.find(structure, instance)
    {
        let whole = format!("{instance}/{element}");
        if breakables.is_some_and(|b| b.intact.contains(&whole))
            && let Some(mut breaks) = breaks
        {
            breaks.write(AshlarBreak {
                building: root,
                element: whole,
            });
            play.broken.0.insert(format!("{state}/{element}"));
        }
        staging.broke = true;
    }
}
