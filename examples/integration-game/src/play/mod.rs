//! The play layer: what makes the slice a game rather than a walk.
//!
//! Look at a thing and a small label names it; press `E` to use it. Doors open
//! and shut, chests open their lids and are searched into what you carry,
//! books are read off the shelves, loose books, tableware and food are taken
//! off tables, desks and chests, a yard's gate opens, the well draws water, a
//! lantern is lit, the common's notices are read, one lock wants its key,
//! crates and a loose wall break when struck, jumps spend fatigue and rest
//! restores it while the sky turns over.
//!
//! In the station the same rules work its hatches and bulkheads, and
//! [`station`] adds what a station has and a village does not: the airlock
//! that cycles from its panel, the breaker, the bridge's card lock, the
//! lockers that are searched, and the consoles that are read.
//!
//! Everything here is named from ids the cooked files already carry: a
//! structure by its asset's file stem, a thing by `(instance, element)` or
//! `(instance, joint)`, and a loose thing by its own stable id. A table names
//! the slice's own things, and rules name the rest, so any hinge is a door, a
//! hinge called `lid` is a chest's lid, any `chest_body` is a chest with no row
//! of its own, and a loose thing is taken by its kind. State is keyed by
//! placement, `"<structure>@<x>,<z>/<instance>"`, so one structure placed twice
//! keeps two of everything.
//!
//! The walker knows nothing of this. The play layer talks to it through
//! [`WalkerGate`], [`MouseLook`](crate::colliders::MouseLook) and
//! [`Walker::events`](crate::walk::Walker::events). Delete this directory,
//! its `pub mod` line in `lib.rs`, the play block in `main.rs`, and
//! `tests/play.rs` and `tests/hud.rs`, which drive it. The slice still builds
//! and walks, with `E` on the nearest door.
//!
//! The state a save would keep is eight resources: [`Inventory`],
//! [`Containers`], [`Locks`], [`Broken`], [`Fatigue`], the
//! [`DayCycle`](crate::sky::DayCycle), [`Taken`](taking::Taken) and
//! [`Lit`](devices::Lit). The station adds two: where its
//! [`Airlock`](station::Airlock) stands, and the breaker's
//! [`StationPower`](crate::lights::StationPower), which the lever's joint
//! holds as well.
//!
//! There is no sound. [`Say`] is written on every use, for an audio module to
//! hang a sound on later.
use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use crate::{colliders::WalkerGate, doors::UseKeyTaken};

pub mod breaking;
pub mod devices;
pub mod fatigue;
pub mod felling;
pub mod items;
pub mod rest;
pub mod station;
pub mod stills;
pub mod taking;
pub mod target;
pub mod texts;
pub mod things;
pub mod ui;

/// The play layer. `hud` draws the crosshair, the label, the bars and the
/// panels; a headless run that takes the slice's own stills leaves it off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayPlugin {
    /// Whether to draw the game's HUD.
    pub hud: bool,
}

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(UseKeyTaken)
            .init_resource::<Target>()
            .init_resource::<Inventory>()
            .init_resource::<Containers>()
            .init_resource::<Fatigue>()
            .init_resource::<Locks>()
            .init_resource::<Broken>()
            .init_resource::<Panel>()
            .init_resource::<Resting>()
            .add_message::<Say>()
            .add_message::<PanelAction>()
            .configure_sets(
                Update,
                (PlaySet::Aim, PlaySet::Act, PlaySet::Tick, PlaySet::Show)
                    .chain()
                    .after(crate::view::apply_view),
            )
            .add_systems(Update, write_gate.in_set(PlaySet::Tick))
            .add_plugins((
                target::plugin,
                items::plugin,
                fatigue::plugin,
                rest::plugin,
                breaking::plugin,
                taking::plugin,
                devices::plugin,
                station::plugin,
                felling::plugin,
            ));
        if self.hud {
            app.add_plugins(ui::plugin);
        }
    }
}

/// The play layer's systems, in the order they run each frame, after the
/// walker has stepped and the view has moved.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaySet {
    /// What the crosshair is on.
    Aim,
    /// What the keys and the mouse do to it, and to the open panel.
    Act,
    /// What time does: fatigue, rest, locks, shards settling, the gate.
    Tick,
    /// What the HUD shows.
    Show,
}

/// Who a thing is, from the ids in the cooked file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThingKey {
    /// The structure's asset file stem, `timber-cottage`.
    pub structure: String,
    /// The placement inside the structure, `hall_chest`.
    pub instance: String,
    /// The element for a collider, the joint for a door.
    pub part: String,
}

/// What `E` does to a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// A shut door: open it.
    Open,
    /// An open door: shut it.
    Close,
    /// A locked door with no key carried.
    Locked,
    /// A locked door with its key carried: unlock it and open it.
    Unlock,
    /// A container: open its panel.
    Search,
    /// A book or a note: open the reading panel.
    Read(TextId),
    /// A loose thing that can be carried: take it as this item.
    Take(ItemId),
    /// A person: ask what they are about.
    Ask,
}

/// A thing the crosshair can be on.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// Who it is.
    pub key: ThingKey,
    /// The placement's state key: `"<structure>@<x>,<z>/<instance>"`.
    pub state: String,
    /// What the label calls it.
    pub name: String,
    /// What `E` does, if anything.
    pub act: Option<Act>,
    /// Whether a strike breaks it.
    pub strike: bool,
    /// Whether a container is known to be empty, for "(empty)".
    pub empty: bool,
}

/// The thing under the crosshair, within reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Aimed {
    /// What it is.
    pub thing: Thing,
    /// The joint for a door or a lid, the loose thing's own root for a loose
    /// thing, the building root otherwise.
    pub entity: Entity,
    /// Metres from the eye.
    pub distance: f32,
    /// Where the crosshair's ray met it, world metres.
    pub point: Vec3,
}

/// What the crosshair is on this frame.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Target(pub Option<Aimed>);

/// An item's id: `bread`, `keep-key`.
pub type ItemId = &'static str;

/// A text's id: `wardens-note`.
pub type TextId = &'static str;

/// Something that can be carried.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    /// Its id.
    pub id: ItemId,
    /// One of it, with its article: "a heel of bread".
    pub name: &'static str,
    /// More than one, with no number: "heels of bread".
    pub plural: &'static str,
    /// Fatigue one restores when eaten; zero for what cannot be eaten.
    pub eat: f32,
}

/// Everything that can be carried.
pub const ITEMS: &[Item] = &[
    Item {
        id: "bread",
        name: "a heel of bread",
        plural: "heels of bread",
        eat: 25.0,
    },
    Item {
        id: "apple",
        name: "a wrinkled apple",
        plural: "wrinkled apples",
        eat: 10.0,
    },
    Item {
        id: "candle",
        name: "a tallow candle",
        plural: "tallow candles",
        eat: 0.0,
    },
    Item {
        id: "twine",
        name: "a hank of twine",
        plural: "hanks of twine",
        eat: 0.0,
    },
    Item {
        id: "coin",
        name: "a copper bit",
        plural: "copper bits",
        eat: 0.0,
    },
    Item {
        id: "whetstone",
        name: "a whetstone",
        plural: "whetstones",
        eat: 0.0,
    },
    Item {
        id: "book",
        name: "a worn book",
        plural: "worn books",
        eat: 0.0,
    },
    Item {
        id: "cup",
        name: "an earthenware cup",
        plural: "earthenware cups",
        eat: 0.0,
    },
    Item {
        id: "bowl",
        name: "an earthenware bowl",
        plural: "earthenware bowls",
        eat: 0.0,
    },
    Item {
        id: "plate",
        name: "an earthenware plate",
        plural: "earthenware plates",
        eat: 0.0,
    },
    Item {
        id: "jug",
        name: "a stoneware jug",
        plural: "stoneware jugs",
        eat: 0.0,
    },
    Item {
        id: "tankard",
        name: "a pewter tankard",
        plural: "pewter tankards",
        eat: 0.0,
    },
    Item {
        id: "loaf",
        name: "a loaf",
        plural: "loaves",
        eat: 30.0,
    },
    Item {
        id: "cheese",
        name: "a cheese",
        plural: "cheeses",
        eat: 20.0,
    },
    Item {
        id: "bottle",
        name: "a bottle",
        plural: "bottles",
        eat: 0.0,
    },
    Item {
        id: "crock",
        name: "a stoneware crock",
        plural: "stoneware crocks",
        eat: 0.0,
    },
    Item {
        id: "kettle",
        name: "a copper kettle",
        plural: "copper kettles",
        eat: 0.0,
    },
    Item {
        id: "bucket",
        name: "a wooden bucket",
        plural: "wooden buckets",
        eat: 0.0,
    },
    Item {
        id: "water",
        name: "a bucket of water",
        plural: "buckets of water",
        eat: 0.0,
    },
    Item {
        id: "candlestick",
        name: "a pewter candlestick",
        plural: "pewter candlesticks",
        eat: 0.0,
    },
    Item {
        id: "keep-key",
        name: "the keep's iron key",
        plural: "iron keys to the keep",
        eat: 0.0,
    },
    Item {
        id: "keycard-bridge",
        name: "the bridge keycard",
        plural: "bridge keycards",
        eat: 0.0,
    },
    Item {
        id: "ration",
        name: "a ration pack",
        plural: "ration packs",
        eat: 20.0,
    },
    Item {
        id: "slate",
        name: "a data slate",
        plural: "data slates",
        eat: 0.0,
    },
    Item {
        id: "cartridge",
        name: "a data cartridge",
        plural: "data cartridges",
        eat: 0.0,
    },
    Item {
        id: "mug",
        name: "a polymer mug",
        plural: "polymer mugs",
        eat: 0.0,
    },
    Item {
        id: "tray",
        name: "a meal tray",
        plural: "meal trays",
        eat: 0.0,
    },
    Item {
        id: "tool",
        name: "a hand tool",
        plural: "hand tools",
        eat: 0.0,
    },
    Item {
        id: "fuse",
        name: "a spare fuse",
        plural: "spare fuses",
        eat: 0.0,
    },
];

/// The item `id`.
#[must_use]
pub fn item(id: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|item| item.id == id)
}

/// "a tallow candle", "3 tallow candles"; an unknown id is its own name.
#[must_use]
pub fn named(id: ItemId, count: u32) -> String {
    match (item(id), count) {
        (Some(item), 1) => item.name.to_owned(),
        (Some(item), count) => format!("{count} {}", item.plural),
        (None, 1) => id.to_owned(),
        (None, count) => format!("{count} {id}"),
    }
}

/// Items and their counts, in the order they arrived.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stock(pub Vec<(ItemId, u32)>);

impl Stock {
    /// `count` more of `id`, after the rest when it is new.
    pub fn add(&mut self, id: ItemId, count: u32) {
        if count == 0 {
            return;
        }
        match self.0.iter_mut().find(|(each, _)| *each == id) {
            Some((_, held)) => *held = held.saturating_add(count),
            None => self.0.push((id, count)),
        }
    }

    /// Takes up to `count`; answers how many were taken.
    pub fn take(&mut self, id: ItemId, count: u32) -> u32 {
        let Some(at) = self.0.iter().position(|(each, _)| *each == id) else {
            return 0;
        };
        let taken = count.min(self.0[at].1);
        self.0[at].1 -= taken;
        if self.0[at].1 == 0 {
            self.0.remove(at);
        }
        taken
    }

    /// How many of `id` there are.
    #[must_use]
    pub fn count(&self, id: &str) -> u32 {
        self.0
            .iter()
            .filter(|(each, _)| *each == id)
            .map(|(_, count)| *count)
            .sum()
    }

    /// Whether there is nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|(_, count)| *count == 0)
    }

    /// Everything, leaving nothing.
    pub fn drain(&mut self) -> Vec<(ItemId, u32)> {
        std::mem::take(&mut self.0)
    }
}

/// What the player carries.
#[derive(Resource, Clone, Debug, Default)]
pub struct Inventory(pub Stock);

/// What each container holds, by state key; a container is filled on its
/// first search.
#[derive(Resource, Clone, Debug, Default)]
pub struct Containers(pub HashMap<String, Stock>);

/// How rested the player is, `0..=FATIGUE_MAX`; jumps spend it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Fatigue {
    /// What is left.
    pub value: f32,
}

impl Default for Fatigue {
    fn default() -> Self {
        Self { value: FATIGUE_MAX }
    }
}

/// A full fatigue bar.
pub const FATIGUE_MAX: f32 = 100.0;

/// What one jump spends.
pub const JUMP_COST: f32 = 12.0;

/// The locks that have been opened, by state key.
#[derive(Resource, Clone, Debug, Default)]
pub struct Locks {
    /// State keys of unlocked doors.
    pub unlocked: HashSet<String>,
}

/// State keys of placements whose element broke, with the element: `"<state>/<element>"`.
#[derive(Resource, Clone, Debug, Default)]
pub struct Broken(pub HashSet<String>);

/// Which panel is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelKind {
    /// A container being searched.
    Container {
        /// Its state key.
        state: String,
        /// Its name, for the title.
        name: String,
    },
    /// What the player carries.
    Inventory,
    /// A text being read.
    Read(TextId),
}

/// The open panel, if any. A panel frees the mouse and freezes the walker.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Panel(pub Option<PanelKind>);

/// Whether the player is resting.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resting(pub bool);

/// A line for the message area.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Say(pub String);

/// A click or key in a panel.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum PanelAction {
    /// Take one of this from the open container.
    Take(ItemId),
    /// Take everything from the open container.
    TakeAll,
    /// Eat one of this from the inventory.
    Eat(ItemId),
    /// Close the panel.
    Close,
}

/// The walker's gate from the game's state: frozen while a panel is open or
/// the player rests, and no jump with less than [`JUMP_COST`] fatigue left.
pub fn write_gate(
    panel: Res<Panel>,
    resting: Res<Resting>,
    fatigue: Res<Fatigue>,
    mut gate: ResMut<WalkerGate>,
) {
    gate.set_if_neq(WalkerGate {
        frozen: panel.0.is_some() || resting.0,
        jump: fatigue.value >= JUMP_COST,
    });
}
