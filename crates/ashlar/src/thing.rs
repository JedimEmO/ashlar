//! Things: props with a family, a stable id and a place, as a recipe and a cooked file carry
//! them.
//!
//! A building places a thing one of two ways. A merged thing is an ordinary part and instance
//! of the building, unioned into its storey's group like furniture. A loose thing is a
//! [`ThingRef`]: an id, the path of the thing's own cooked file, a pose, a room and a look.
//! Every building that places the same variant of a book names the same file, so a renderer
//! loads it once and draws every copy from one mesh and one material.
//!
//! What a thing *is* travels as [`ThingMeta`]: its family, kind, tags, class and state. The
//! library carries it and never reads it. Whether a book can be taken, read or burned is the
//! game's to decide from those words.
//!
//! A part's [`Socket`](crate::Socket) may carry a [`SocketSurface`], the rectangle things can
//! sit on. The cooked file lists every placed socket with a surface as a [`CookedSocket`], so
//! a game can put a thing down on a shelf it has never seen the recipe of.
//!
//! ```
//! use ashlar::{Building, Element, Geometry, Instance, Part, Pose, ThingRef};
//! let building = Building::builder("example:hut")
//!     .part(Part::builder("example:floor")
//!         .element(Element::new("slab", Geometry::cuboid([4.0, 0.2, 4.0]), "stone"))
//!         .build()?)
//!     .instance(Instance::new("floor", "example:floor"))
//!     .material("stone", "library:rubble")
//!     .thing(ThingRef::new("table/top/cup#0", "things/village-cup/0a1b.ashlar",
//!         Pose::at([1.0, 0.2, 1.0]), "cup", "small", 20.0))
//!     .build()?;
//! assert_eq!(building.things().len(), 1);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Building, LodPolicy, Pose, Room, ValidationError, name, require};

/// What a thing is, as its cooked file and its references carry it. The library keeps it
/// and never reads it: "takeable", "readable" and "container" are a game's words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThingMeta {
    /// The family that made it: `village:book`.
    pub family: String,
    /// What it is: `book`, `chest`, `bed`, `cup`.
    pub kind: String,
    /// Free tags: `paper`, `container`, `seat`, `tableware`.
    pub tags: Vec<String>,
    /// Its class id: `furniture`, `small`, `tiny`.
    pub class: String,
    /// Bounds in its own frame, min then max.
    pub bounds: [[f64; 3]; 2],
    /// Socket ids that hold other things (`inside`, `lid-top`, `shelf-2`).
    pub holds: Vec<String>,
    /// The state it was made in: `state = open`, `bedding = made`.
    pub state: BTreeMap<String, String>,
}

impl ThingMeta {
    /// Check the metadata at `path`: a family, kind and class named, finite bounds with the
    /// minimum at or below the maximum.
    ///
    /// # Errors
    ///
    /// The first of those that does not hold, at `{path}.family`, `{path}.kind`,
    /// `{path}.class` or `{path}.bounds`.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        name(&self.family, &format!("{path}.family"))?;
        name(&self.kind, &format!("{path}.kind"))?;
        name(&self.class, &format!("{path}.class"))?;
        let [min, max] = self.bounds;
        require(
            min.iter().chain(&max).all(|v| v.is_finite()) && (0..3).all(|k| min[k] <= max[k]),
            &format!("{path}.bounds"),
            &format!(
                "bounds are finite, minimum then maximum, not {:?}",
                self.bounds
            ),
        )
    }
}

/// How one placement of a shared thing file differs from the next, without a material
/// of its own: what `ashlar-bevy` packs into `AshlarInstanceOverrides`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThingLook {
    /// Multiplies the base colour, per channel. One is as authored.
    pub tint: [f32; 3],
    /// `0..=1`: added wear, as the material's smart wear reads it.
    pub wear: f32,
    /// Picks one of eight per-instance variations a material may make.
    pub seed: u8,
}

impl Default for ThingLook {
    fn default() -> Self {
        Self {
            tint: [1.0; 3],
            wear: 0.0,
            seed: 0,
        }
    }
}

/// A loose thing a building places: a reference to its own cooked file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThingRef {
    /// Stable and unique within the building: `s1-bed-1-chest-0/lid-top/chest-top#0`.
    pub id: String,
    /// The thing's cooked file, relative to the asset root, as a structure path is.
    pub asset: String,
    /// Where it stands, building frame.
    pub pose: Pose,
    /// The room it is in, culled with; `None` outdoors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    /// Copied from its file's [`ThingMeta`], so a game knows every loose thing of a building
    /// before any of their files load.
    pub kind: String,
    /// Its class id, from the same metadata.
    pub class: String,
    /// Its tags, from the same metadata.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The farthest its file draws, metres: a far-ring root skips it beyond this.
    pub reach: f32,
    /// How this placement differs from others of the same file.
    #[serde(default)]
    pub look: ThingLook,
}

impl ThingRef {
    /// A loose thing outdoors, with no tags and the default look.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        asset: impl Into<String>,
        pose: Pose,
        kind: impl Into<String>,
        class: impl Into<String>,
        reach: f32,
    ) -> Self {
        Self {
            id: id.into(),
            asset: asset.into(),
            pose,
            room: None,
            kind: kind.into(),
            class: class.into(),
            tags: Vec::new(),
            reach,
            look: ThingLook::default(),
        }
    }

    /// The same thing in `room`, culled with it.
    #[must_use]
    pub fn in_room(mut self, room: impl Into<String>) -> Self {
        self.room = Some(room.into());
        self
    }

    /// The same thing with this look.
    #[must_use]
    pub fn with_look(mut self, look: ThingLook) -> Self {
        self.look = look;
        self
    }

    /// Check one reference at `path` (`things[{id}]`) against the building's rooms.
    pub(crate) fn validate(&self, path: &str, rooms: &[Room]) -> Result<(), ValidationError> {
        name(&self.id, &format!("{path}.id"))?;
        asset_path(&self.asset, &format!("{path}.asset"))?;
        self.pose.validate(&format!("{path}.pose"))?;
        if let Some(room) = &self.room {
            require(
                rooms.iter().any(|declared| &declared.id == room),
                &format!("{path}.room"),
                &format!("the building declares no room {room:?}"),
            )?;
        }
        name(&self.kind, &format!("{path}.kind"))?;
        name(&self.class, &format!("{path}.class"))?;
        require(
            self.reach.is_finite() && self.reach > 0.0,
            &format!("{path}.reach"),
            &format!("a reach is a finite positive distance, not {}", self.reach),
        )?;
        let ThingLook { tint, wear, .. } = self.look;
        require(
            tint.iter().all(|t| t.is_finite() && *t > 0.0)
                && wear.is_finite()
                && (0.0..=1.0).contains(&wear),
            &format!("{path}.look"),
            "a look's tint is finite and positive and its wear within 0..=1",
        )
    }
}

/// Every reference of a building, each checked and their ids unique.
pub(crate) fn validate_things(things: &[ThingRef], rooms: &[Room]) -> Result<(), ValidationError> {
    let mut ids = BTreeSet::new();
    for thing in things {
        let path = format!("things[{}]", thing.id);
        require(
            ids.insert(thing.id.as_str()),
            &format!("{path}.id"),
            &format!("thing id {:?} is used twice", thing.id),
        )?;
        thing.validate(&path, rooms)?;
    }
    Ok(())
}

/// A path under the asset root: not blank, not absolute, with no `..` segment and no
/// backslash.
fn asset_path(asset: &str, path: &str) -> Result<(), ValidationError> {
    name(asset, path)?;
    require(
        !asset.starts_with('/')
            && !asset.contains('\\')
            && !asset.contains("://")
            && asset
                .split('/')
                .all(|segment| segment != ".." && !segment.is_empty()),
        path,
        &format!("a thing's asset is a relative path with no empty or `..` segment, not {asset:?}"),
    )
}

/// Where things can sit on a socket: a rectangle in the socket's XZ plane, +Y up out of it,
/// +Z toward the front.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SocketSurface {
    /// `[across, deep]`, metres, centred on the socket's origin.
    pub size: [f64; 2],
    /// Headroom over the surface, metres: a shelf's to the shelf above. `None` unbounded.
    pub clear: Option<f64>,
    /// Tags of what it takes (`book`, `tableware`); empty takes anything.
    pub holds: Vec<String>,
}

impl SocketSurface {
    /// A surface of `[across, deep]` metres with no headroom limit that takes anything.
    #[must_use]
    pub fn new(size: [f64; 2]) -> Self {
        Self {
            size,
            clear: None,
            holds: Vec::new(),
        }
    }

    /// The same surface with `metres` of headroom.
    #[must_use]
    pub fn clear(mut self, metres: f64) -> Self {
        self.clear = Some(metres);
        self
    }

    /// The same surface, taking only things with one of these tags.
    #[must_use]
    pub fn holding<S: Into<String>>(mut self, tags: impl IntoIterator<Item = S>) -> Self {
        self.holds = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Check the numbers at `path` (`…sockets[{s}].surface`).
    pub(crate) fn validate(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.size.iter().all(|v| v.is_finite() && *v > 0.0),
            &format!("{path}.size"),
            &format!(
                "a surface's size is finite and positive, not {:?}",
                self.size
            ),
        )?;
        if let Some(clear) = self.clear {
            require(
                clear.is_finite() && clear > 0.0,
                &format!("{path}.clear"),
                &format!("a surface's headroom is finite and positive, not {clear}"),
            )?;
        }
        for tag in &self.holds {
            name(tag, &format!("{path}.holds"))?;
        }
        Ok(())
    }
}

/// A socket with a surface of a placed part, as the cooked file carries it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookedSocket {
    /// Index into the file's instances.
    pub instance: u32,
    /// The socket's id within its part.
    pub id: String,
    /// Building frame.
    pub pose: Pose,
    /// Where things can sit on it.
    pub surface: SocketSurface,
}

/// One thing file for the content step to write: a building of one part, its ladder, the
/// shadows of each level and its metadata.
#[derive(Clone, Debug)]
pub struct ThingFile {
    /// Where it goes, relative to the asset root.
    pub path: String,
    /// The thing as a building of one part and one instance.
    pub building: Building,
    /// The levels it is cooked at, level zero first.
    pub ladder: Vec<LodPolicy>,
    /// Whether each level casts shadows; as long as `ladder`.
    pub shadows: Vec<bool>,
    /// What it is, written into the file's [`CookedBuilding::thing`](crate::CookedBuilding::thing).
    pub meta: ThingMeta,
}
