//! What a hit is: the table of the slice's named things, the rules that name
//! the rest, and the resolver that turns a ray's hit into a [`Thing`].
//!
//! A structure is named by its asset's file stem, `timber-cottage`, and a
//! thing in it by `(instance, element)` for a collider or `(instance, joint)`
//! for a door. The [`TABLE`] names the slice's own things. Rules name the
//! rest, so a generated house's doors and chests work with no row: a hinge or
//! a slider is a door, a yard's `gate-*` a gate, a hinge called [`LID`] is a
//! chest's lid or a crate's, a `chest_body` is a chest, a notice board is
//! read, the well's [`CRANK`] draws water, and a breakable can be struck. A loose thing, a root carrying
//! [`AshlarThing`], is named by its kind and taken by the rule in
//! [`taking`](super::taking), or read when it is the open journal. A hit on
//! terrain, a prop or anything else unnamed is no thing, but the ray still
//! stopped there, so a wall hides what is behind it.
//!
//! State is keyed by placement, `"<structure>@<x>,<z>/<instance>"`, with the
//! root's position rounded to the metre, so one asset placed twice keeps two
//! of everything.
//!
//! The station's structures, `station-*`, add a few rules
//! ([`station`]): a `door-*` placement is a hatch or a
//! bulkhead, and its frame at hand height works it as its panel does; an
//! airlock door is refused, since its panel cycles it; the breaker's cabinet
//! throws its lever; a loose `locker` is searched; a `console-*` is read; and
//! a loose slate, mug or tray is taken as what it is in a station.
use bevy::{ecs::system::SystemParam, prelude::*};

use ashlar_bevy::prelude::{AshlarBreakables, AshlarBuilding, AshlarJoint, AshlarThing};

use super::{
    Act, Containers, Inventory, ItemId, Locks, Stock, TextId, Thing, ThingKey,
    breaking::STRIKES_DEFAULT,
    station::{
        self, AIRLOCK_PANEL, BREAKER, BREAKER_JOINT, HAND_HEIGHT, KEYCARD, LOCKER, console_text,
        in_station,
    },
    taking::{taken_key, takes},
};
use ashlar_people_life_bevy::Villager;

use crate::{
    people,
    walk::{HitKind, RayHit},
};

/// One named thing: who it is, what it is called and what E does to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The structure's asset file stem.
    pub structure: &'static str,
    /// The placement inside it.
    pub instance: &'static str,
    /// The element for a collider, the joint for a door.
    pub part: &'static str,
    /// What the label calls it.
    pub name: &'static str,
    /// What it is.
    pub kind: RowKind,
}

/// What a named thing is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowKind {
    /// A door; `lock` names the item that opens it.
    Door {
        /// The key, if it is locked.
        lock: Option<ItemId>,
    },
    /// A container with these contents.
    Container(&'static [(ItemId, u32)]),
    /// A book or note.
    Read(TextId),
    /// A breakable with no other use; how many strikes break it.
    Break(u8),
}

/// A door with no lock.
const DOOR: RowKind = RowKind::Door { lock: None };

/// A door the keep's key opens.
const KEEP_LOCK: RowKind = RowKind::Door {
    lock: Some("keep-key"),
};

/// The bridge's bulkhead, which the bridge card opens.
const CARD_LOCK: RowKind = RowKind::Door {
    lock: Some(KEYCARD),
};

/// What a suit locker in the dock holds.
const SUIT_LOCKER: RowKind = RowKind::Container(&[("tool", 1)]);

/// The slice's named things. What is not here is named by the rules in
/// [`Resolver::thing`]: any hinge or slider is a door, any `chest_body` is a
/// chest, and any breakable can be struck.
pub const TABLE: &[Row] = &[
    Row {
        structure: "timber-cottage",
        instance: "doors",
        part: "front-door",
        name: "Cottage door",
        kind: DOOR,
    },
    Row {
        structure: "timber-cottage",
        instance: "doors",
        part: "back-door",
        name: "Back door",
        kind: DOOR,
    },
    Row {
        structure: "timber-cottage",
        instance: "hall_chest",
        part: CHEST,
        name: "Hall chest",
        kind: RowKind::Container(&[("candle", 2), ("twine", 1)]),
    },
    Row {
        structure: "timber-cottage",
        instance: "pantry_chest",
        part: CHEST,
        name: "Pantry chest",
        kind: RowKind::Container(&[("bread", 2), ("apple", 3)]),
    },
    Row {
        structure: "timber-cottage",
        instance: "chamber_chest",
        part: CHEST,
        name: "Chamber chest",
        kind: RowKind::Container(&[("keep-key", 1), ("coin", 7)]),
    },
    Row {
        structure: "timber-cottage",
        instance: "parlour_shelf",
        part: "carcass",
        name: "Parlour shelf",
        kind: RowKind::Read("mill-ledger"),
    },
    Row {
        structure: "timber-cottage",
        instance: "landing_shelf",
        part: "carcass",
        name: "Landing shelf",
        kind: RowKind::Read("wardens-note"),
    },
    Row {
        structure: "keep-yard",
        instance: "gate",
        part: "leaf-west",
        name: "Keep gate",
        kind: KEEP_LOCK,
    },
    Row {
        structure: "keep-yard",
        instance: "gate",
        part: "leaf-east",
        name: "Keep gate",
        kind: KEEP_LOCK,
    },
    Row {
        structure: "keep-yard",
        instance: "postern",
        part: "leaf",
        name: "Postern door",
        kind: KEEP_LOCK,
    },
    Row {
        structure: "keep-yard",
        instance: "yard_gate",
        part: "slide",
        name: "Yard gate",
        kind: DOOR,
    },
    Row {
        structure: "keep-yard",
        instance: "crate-1",
        part: "body",
        name: "Crate",
        kind: RowKind::Container(&[("apple", 4)]),
    },
    Row {
        structure: "keep-yard",
        instance: "crate-2",
        part: "body",
        name: "Crate",
        kind: RowKind::Container(&[("twine", 1), ("whetstone", 1)]),
    },
    Row {
        structure: "keep-yard",
        instance: "crate-3",
        part: "body",
        name: "Crate",
        kind: RowKind::Container(&[("coin", 3)]),
    },
    Row {
        structure: "keep-yard",
        instance: "breach",
        part: "wall",
        name: "Loose wall",
        kind: RowKind::Break(5),
    },
    Row {
        structure: "keep-yard",
        instance: "armoury_chest_a",
        part: CHEST,
        name: "Armoury chest",
        kind: RowKind::Container(&[("whetstone", 2)]),
    },
    Row {
        structure: "keep-yard",
        instance: "armoury_chest_b",
        part: CHEST,
        name: "Armoury chest",
        kind: RowKind::Container(&[]),
    },
    Row {
        structure: "keep-yard",
        instance: "chamber_chest",
        part: CHEST,
        name: "Warden's chest",
        kind: RowKind::Container(&[("coin", 20), ("bread", 1)]),
    },
    Row {
        structure: "keep-yard",
        instance: "solar_shelf",
        part: "carcass",
        name: "Solar shelf",
        kind: RowKind::Read("gate-orders"),
    },
    Row {
        structure: "station-works",
        instance: "door-bulkhead-east",
        part: "leaf-a",
        name: "Bridge bulkhead",
        kind: CARD_LOCK,
    },
    Row {
        structure: "station-works",
        instance: "door-bulkhead-east",
        part: "leaf-b",
        name: "Bridge bulkhead",
        kind: CARD_LOCK,
    },
    Row {
        structure: "station-hab",
        instance: "cabin-1/locker",
        part: LOCKER,
        name: "Engineer's locker",
        kind: RowKind::Container(&[(KEYCARD, 1), ("ration", 1), ("slate", 1)]),
    },
    Row {
        structure: "station-dock",
        instance: "airlock/lockers-n",
        part: LOCKER,
        name: "Suit locker",
        kind: SUIT_LOCKER,
    },
    Row {
        structure: "station-dock",
        instance: "airlock/lockers-s",
        part: LOCKER,
        name: "Suit locker",
        kind: SUIT_LOCKER,
    },
    Row {
        structure: "station-dock",
        instance: "dock/suits",
        part: LOCKER,
        name: "Suit locker",
        kind: SUIT_LOCKER,
    },
];

/// The element every storage chest's body is: the rule that makes any chest
/// searchable with no row of its own.
pub const CHEST: &str = "chest_body";

/// The joint every chest's lid is on: `E` on it opens the lid and searches
/// the chest, on the state key of the body beneath it.
pub const LID: &str = "lid";

/// The tag a family gives a thing that can be read: the open journal.
pub const READABLE: &str = "readable";

/// What the open journal on a study desk reads.
pub const JOURNAL: TextId = "open-journal";

/// The kind of a loose lantern, which is lit rather than taken.
pub const LANTERN: &str = "lantern";

/// The joint a well's windlass turns on.
pub const CRANK: &str = "crank";

/// What a notice board's placement id holds, and what it reads.
pub const NOTICE_BOARD: &str = "notice-board";

/// The notices on the common's board.
pub const NOTICES: TextId = "notices";

/// What a container the table does not list may hold: it takes up to three
/// picks of these, seeded by its state key.
pub const LOOT: &[(ItemId, u32)] = &[
    ("candle", 1),
    ("twine", 1),
    ("apple", 1),
    ("bread", 1),
    ("coin", 2),
];

/// What a station locker the table does not list may hold, as [`LOOT`].
pub const STATION_LOOT: &[(ItemId, u32)] = &[
    ("ration", 1),
    ("cartridge", 1),
    ("slate", 1),
    ("fuse", 2),
    ("mug", 1),
];

/// What a loose thing of a station's is as an item, by its kind: a slate or
/// a cartridge is a `book` to the furnisher, a mug a `cup`, a tray a `plate`.
#[must_use]
pub fn station_takes(kind: &str, id: &str) -> Option<ItemId> {
    match kind {
        "book" if id.contains("cartridge") => Some("cartridge"),
        "book" => Some("slate"),
        "cup" => Some("mug"),
        "plate" => Some("tray"),
        "tool" => Some("tool"),
        _ => None,
    }
}

/// The row for `key`, if the table names it.
#[must_use]
pub fn row(key: &ThingKey) -> Option<&'static Row> {
    TABLE.iter().find(|row| {
        row.structure == key.structure && row.instance == key.instance && row.part == key.part
    })
}

/// How many strikes break `key`: its row's count, or [`STRIKES_DEFAULT`].
#[must_use]
pub fn strikes(key: &ThingKey) -> u8 {
    match row(key).map(|row| row.kind) {
        Some(RowKind::Break(count)) => count.max(1),
        _ => STRIKES_DEFAULT,
    }
}

/// The item that opens `key`'s lock, if it has one.
#[must_use]
pub fn lock(key: &ThingKey) -> Option<ItemId> {
    match row(key).map(|row| row.kind) {
        Some(RowKind::Door { lock }) => lock,
        _ => None,
    }
}

/// Where a root stands, for state keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The structure's asset file stem, or the root's `Name`.
    pub structure: String,
    /// `"<structure>@<x>,<z>"`, the root's position rounded to whole metres.
    pub at: String,
}

impl Placement {
    /// The state key of `instance` in this placement.
    #[must_use]
    pub fn state(&self, instance: &str) -> String {
        format!("{}/{instance}", self.at)
    }
}

/// What names a root: its transform, its asset and its name.
#[derive(SystemParam)]
pub struct Placements<'w, 's> {
    /// Every building root.
    pub roots: Query<
        'w,
        's,
        (
            &'static GlobalTransform,
            Option<&'static AshlarBuilding>,
            Option<&'static Name>,
        ),
    >,
    /// For a root's asset path.
    pub server: Option<Res<'w, AssetServer>>,
}

impl Placements<'_, '_> {
    /// Who `root` is and where it stands: the stem of its asset's path, or
    /// its `Name` when it has no path, which is what tests use.
    #[must_use]
    pub fn of(&self, root: Entity) -> Option<Placement> {
        let (transform, building, name) = self.roots.get(root).ok()?;
        let from_path = building.and_then(|building| {
            let path = self.server.as_ref()?.get_path(building.building.id())?;
            let stem = path.path().file_stem()?.to_str()?;
            // `timber-cottage.ashlar` has the stem `timber-cottage`; a double
            // extension keeps only its first part.
            Some(stem.split('.').next().unwrap_or(stem).to_owned())
        });
        let structure = from_path.or_else(|| name.map(|name| name.as_str().to_owned()))?;
        Some(Placement {
            at: placement_key(&structure, transform.translation()),
            structure,
        })
    }
}

/// `"<structure>@<x>,<z>"`, with `x` and `z` rounded to whole metres.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "a settlement's coordinates are a few hundred metres"
)]
pub fn placement_key(structure: &str, at: Vec3) -> String {
    let (x, z) = (at.x.round() as i64, at.z.round() as i64);
    format!("{structure}@{x},{z}")
}

/// What the resolver reads to name a hit: joints, roots, and the state that
/// decides a door's lock and a chest's emptiness.
#[derive(SystemParam)]
pub struct Resolver<'w, 's> {
    /// Every joint, with its parent root.
    pub joints: Query<'w, 's, (&'static AshlarJoint, &'static ChildOf)>,
    /// Every joint by its entity, for a station door's panel.
    pub joint_entities: Query<'w, 's, (Entity, &'static AshlarJoint, &'static ChildOf)>,
    /// Who each root is.
    pub placements: Placements<'w, 's>,
    /// Each root's breakables.
    pub breakables: Query<'w, 's, &'static AshlarBreakables>,
    /// What is carried, for a lock's key.
    pub inventory: Option<Res<'w, Inventory>>,
    /// Which locks are open.
    pub locks: Option<Res<'w, Locks>>,
    /// What searched containers still hold.
    pub containers: Option<Res<'w, Containers>>,
    /// Every loose thing's root, with its building.
    pub things: Query<'w, 's, (&'static AshlarThing, &'static ChildOf)>,
    /// Every transform, for a loose thing's key.
    pub transforms: Query<'w, 's, (&'static Transform, Option<&'static ChildOf>)>,
    /// The settlement's people.
    pub residents: Query<'w, 's, (&'static Name, &'static Villager)>,
}

impl Resolver<'_, '_> {
    /// The thing a hit met, with the entity `E` acts on: the joint for a door,
    /// the root otherwise.
    #[must_use]
    pub fn thing(&self, hit: &RayHit) -> Option<(Thing, Entity)> {
        let entity = Entity::try_from_bits(hit.owner)?;
        if self.things.contains(entity) {
            return self.loose(entity).map(|thing| (thing, entity));
        }
        if let Ok((name, resident)) = self.residents.get(entity) {
            // A person is nobody's thing: their key is their own name.
            let thing = Thing {
                key: ThingKey {
                    structure: "people".to_owned(),
                    instance: name.to_string(),
                    part: resident.calling.clone(),
                },
                state: format!("people/{name}"),
                name: people::title(resident),
                act: Some(Act::Ask),
                strike: false,
                empty: false,
            };
            return Some((thing, entity));
        }
        match (hit.kind, hit.element.as_ref()) {
            (HitKind::Moving, _) => self.door(entity).map(|thing| (thing, entity)),
            (HitKind::Static, Some((instance, element))) => self
                .station_static(entity, instance, element, hit.point)
                .or_else(|| {
                    self.static_thing(entity, instance, element)
                        .map(|thing| (thing, entity))
                }),
            _ => None,
        }
    }

    /// A loose thing's root as a thing: taken by its kind, or read when it
    /// is readable. Its key is its building's placement and its own id.
    fn loose(&self, root: Entity) -> Option<Thing> {
        let (thing, parent) = self.things.get(root).ok()?;
        let building = parent.parent();
        let placement = self.placements.of(building)?;
        let state = taken_key(building, &thing.id, &self.placements, &self.transforms)?;
        let readable = thing.tags.iter().any(|tag| tag == READABLE);
        let station = in_station(&placement.structure);
        if station && thing.kind == LOCKER {
            return Some(self.locker(&placement.structure, &thing.id, state));
        }
        let (name, act) = if readable {
            ("Open journal".to_owned(), Some(Act::Read(JOURNAL)))
        } else if let Some(text) = console_text(&thing.id) {
            (humanize(&thing.kind), Some(Act::Read(text)))
        } else if station {
            (
                humanize(&thing.kind),
                station_takes(&thing.kind, &thing.id).map(Act::Take),
            )
        } else if thing.kind == LANTERN {
            // Lit or put out where it stands, by `devices`, not carried.
            ("Lantern".to_owned(), None)
        } else {
            (humanize(&thing.kind), takes(&thing.kind).map(Act::Take))
        };
        Some(Thing {
            key: ThingKey {
                structure: placement.structure,
                instance: thing.id.clone(),
                part: thing.kind.clone(),
            },
            state,
            name,
            act,
            strike: false,
            empty: false,
        })
    }

    /// A station locker bank as a container, searched on its own state key.
    fn locker(&self, structure: &str, id: &str, state: String) -> Thing {
        let key = ThingKey {
            structure: structure.to_owned(),
            instance: id.to_owned(),
            part: LOCKER.to_owned(),
        };
        let name = row(&key).map_or_else(|| "Locker".to_owned(), |row| row.name.to_owned());
        let empty = self.empty(&state, &key);
        Thing {
            key,
            state,
            name,
            act: Some(Act::Search),
            strike: false,
            empty,
        }
    }

    /// A static hit the station's rules name, with the entity `E` acts on:
    /// the cycle panel, the breaker's lever by its cabinet, or a door by its
    /// panel or its frame at hand height. `None` leaves it to the other
    /// rules.
    fn station_static(
        &self,
        root: Entity,
        instance: &str,
        element: &str,
        point: Vec3,
    ) -> Option<(Thing, Entity)> {
        let placement = self.placements.of(root)?;
        if !in_station(&placement.structure) {
            return None;
        }
        if instance == AIRLOCK_PANEL {
            return Some((station::panel_thing(&placement), root));
        }
        let joint = if instance == BREAKER {
            format!("{BREAKER}/{BREAKER_JOINT}")
        } else if instance.starts_with("door-") {
            let deck = self
                .placements
                .roots
                .get(root)
                .map_or(0.0, |(at, ..)| at.translation().y);
            let height = point.y - deck;
            let at_hand = (HAND_HEIGHT[0]..=HAND_HEIGHT[1]).contains(&height);
            if element != "panel" && !at_hand {
                return None;
            }
            format!("{instance}/")
        } else {
            return None;
        };
        let found = self
            .joint_entities
            .iter()
            .filter(|(_, each, parent)| {
                parent.parent() == root
                    && each.kind.shuts()
                    && if joint.ends_with('/') {
                        each.id.starts_with(&joint)
                    } else {
                        each.id == joint
                    }
            })
            .min_by(|a, b| a.1.id.cmp(&b.1.id))
            .map(|(entity, ..)| entity)?;
        self.door(found).map(|thing| (thing, found))
    }

    /// Whether the container `key` at `state` is known to hold nothing.
    fn empty(&self, state: &str, key: &ThingKey) -> bool {
        self.containers
            .as_ref()
            .and_then(|containers| containers.0.get(state))
            .map_or_else(|| contents(state, key).is_empty(), Stock::is_empty)
    }

    /// A joint as a door, if it shuts, or as a chest when it is a lid.
    fn door(&self, entity: Entity) -> Option<Thing> {
        let (joint, parent) = self.joints.get(entity).ok()?;
        if !joint.kind.shuts() {
            return None;
        }
        // A door of a loose locker: the locker it is part of.
        if let Ok((thing, building)) = self.things.get(parent.parent())
            && thing.kind == LOCKER
        {
            let placement = self.placements.of(building.parent())?;
            let state = taken_key(
                building.parent(),
                &thing.id,
                &self.placements,
                &self.transforms,
            )?;
            return in_station(&placement.structure)
                .then(|| self.locker(&placement.structure, &thing.id, state));
        }
        let placement = self.placements.of(parent.parent())?;
        let (instance, part) = joint.id.rsplit_once('/').unwrap_or(("", joint.id.as_str()));
        if part == LID {
            // The chest beneath: its body's key, so the lid and the body
            // search one container.
            let key = ThingKey {
                structure: placement.structure.clone(),
                instance: instance.to_owned(),
                part: CHEST.to_owned(),
            };
            let state = placement.state(instance);
            let name = row(&key).map_or_else(
                || {
                    if instance.contains("crate") {
                        "Crate".to_owned()
                    } else {
                        "Chest".to_owned()
                    }
                },
                |row| row.name.to_owned(),
            );
            let empty = self.empty(&state, &key);
            return Some(Thing {
                key,
                state,
                name,
                act: Some(Act::Search),
                strike: false,
                empty,
            });
        }
        let key = ThingKey {
            structure: placement.structure.clone(),
            instance: instance.to_owned(),
            part: part.to_owned(),
        };
        let state = placement.state(instance);
        let station = in_station(&placement.structure);
        let name = row(&key).map_or_else(
            || {
                station
                    .then(|| station::door_name(instance, part))
                    .flatten()
                    .map_or_else(|| door_name(instance, part), str::to_owned)
            },
            |row| row.name.to_owned(),
        );
        if station && station::airlock_door(&joint.id).is_some() {
            // Its panel cycles it; `E` on the leaf is refused there.
            return Some(Thing {
                key,
                state,
                name,
                act: None,
                strike: false,
                empty: false,
            });
        }
        #[allow(clippy::float_cmp, reason = "a shut target is exactly zero")]
        let shut = joint.target == 0.0;
        let act = self.door_act(&key, &state, shut);
        Some(Thing {
            key,
            state,
            name,
            act: Some(act),
            strike: false,
            empty: false,
        })
    }

    /// What `E` does to the door `key` at `state`: its lock first, then
    /// open or shut.
    fn door_act(&self, key: &ThingKey, state: &str, shut: bool) -> Act {
        let unlocked = self
            .locks
            .as_ref()
            .is_some_and(|locks| locks.unlocked.contains(state));
        match lock(key) {
            Some(item) if !unlocked => {
                let carried = self
                    .inventory
                    .as_ref()
                    .is_some_and(|inventory| inventory.0.count(item) > 0);
                if !carried {
                    Act::Locked
                } else if item.starts_with("keycard-") {
                    // A card reader opens for the card carried; the station
                    // writes the lock open as `E` is pressed.
                    if shut { Act::Open } else { Act::Close }
                } else {
                    Act::Unlock
                }
            }
            _ if shut => Act::Open,
            _ => Act::Close,
        }
    }

    /// A building proxy as a thing, by the table and then the rules.
    fn static_thing(&self, root: Entity, instance: &str, element: &str) -> Option<Thing> {
        let placement = self.placements.of(root)?;
        let key = ThingKey {
            structure: placement.structure.clone(),
            instance: instance.to_owned(),
            part: element.to_owned(),
        };
        let state = placement.state(instance);
        let strike = self
            .breakables
            .get(root)
            .is_ok_and(|breakables| breakables.intact.contains(&format!("{instance}/{element}")));
        let (name, act) = match row(&key).map(|row| (row.name, row.kind)) {
            Some((_, RowKind::Door { .. })) => return None,
            Some((name, RowKind::Container(_))) => (name.to_owned(), Some(Act::Search)),
            Some((name, RowKind::Read(text))) => (name.to_owned(), Some(Act::Read(text))),
            Some((name, RowKind::Break(_))) => (name.to_owned(), None),
            None if element == CHEST => ("Chest".to_owned(), Some(Act::Search)),
            None if instance.contains(NOTICE_BOARD) => {
                ("Notice board".to_owned(), Some(Act::Read(NOTICES)))
            }
            None if console_text(instance).is_some() => {
                ("Console".to_owned(), console_text(instance).map(Act::Read))
            }
            None if strike => (humanize(instance), None),
            None => {
                debug!("nothing names {}/{instance}/{element}", placement.structure);
                return None;
            }
        };
        let empty = act == Some(Act::Search) && self.empty(&state, &key);
        Some(Thing {
            key,
            state,
            name,
            act,
            strike,
            empty,
        })
    }
}

/// A door the table does not name, by its joint and its placement: a yard's
/// `gate-*` is a gate, a cupboard's `door-left` and `door-right` a cupboard,
/// the well's crank the well, and any other its joint's id when that says
/// what it is, "Door" otherwise.
fn door_name(instance: &str, part: &str) -> String {
    if part.starts_with("gate-") {
        "Gate".to_owned()
    } else if instance.contains("cupboard") && part.starts_with("door-") {
        "Cupboard".to_owned()
    } else if part == CRANK {
        "Well".to_owned()
    } else if part.contains("door") || part.contains("gate") {
        humanize(part)
    } else {
        "Door".to_owned()
    }
}

/// What a container holds before its first search: its row's contents, or
/// for a container the table does not list, up to three picks of [`LOOT`]
/// seeded by its state key, so a given chest always holds the same things.
#[must_use]
pub fn contents(state: &str, key: &ThingKey) -> Stock {
    let mut stock = Stock::default();
    if let Some(row) = row(key) {
        if let RowKind::Container(items) = row.kind {
            for &(id, count) in items {
                stock.add(id, count);
            }
        }
        return stock;
    }
    let loot = if in_station(&key.structure) {
        STATION_LOOT
    } else {
        LOOT
    };
    let mut seed = fnv(state.as_bytes());
    let picks = seed % 4;
    for _ in 0..picks {
        seed = fnv(&seed.to_le_bytes());
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the remainder is less than the table's length"
        )]
        let (id, count) = loot[(seed % loot.len() as u64) as usize];
        stock.add(id, count);
    }
    stock
}

/// An id as a name: `crate-2` is "Crate", `armoury_chest` is "Armoury chest".
#[must_use]
pub fn humanize(id: &str) -> String {
    let words: Vec<&str> = id
        .split(['-', '_', ' '])
        .filter(|word| !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let mut name = words.join(" ");
    if let Some(first) = name.get(..1) {
        name.replace_range(..1, &first.to_uppercase());
    }
    name
}

/// FNV-1a, 64 bits: a hash that is the same on every build, unlike the
/// standard library's.
#[must_use]
pub fn fnv(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
