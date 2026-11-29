//! The world as a data-driven routine sees it: open-schema activities, places, ways,
//! and residents.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// An open-schema activity identifier (e.g. `"sleep"`, `"walk"`, `"hoe"`, `"operate"`).
///
/// Replaces hardcoded genre enums so medieval villages, sci-fi stations, modern cities,
/// and fantasy settlements all define their own activity semantics, phrases, and clip
/// tables purely in data via [`ActivityTable`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActivityId(pub String);

impl ActivityId {
    /// Core primitive: sleeping indoors (unseen).
    pub const SLEEP: &'static str = "sleep";
    /// Core primitive: away outside the playable area (unseen).
    pub const AWAY: &'static str = "away";
    /// Core primitive: travelling along a path.
    pub const WALK: &'static str = "walk";
    /// Core primitive: standing with nothing specific in hand.
    pub const IDLE: &'static str = "idle";
    /// Core primitive: default unseen indoor activity when waiting or sent home.
    pub const INDOORS: &'static str = "indoors";

    /// Creates an [`ActivityId`] from any string-like value.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Borrowed string identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this id equals `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.0 == name
    }

    /// Built-in [`Self::SLEEP`] id.
    #[must_use]
    pub fn sleep() -> Self {
        Self(Self::SLEEP.to_owned())
    }

    /// Built-in [`Self::AWAY`] id.
    #[must_use]
    pub fn away() -> Self {
        Self(Self::AWAY.to_owned())
    }

    /// Built-in [`Self::WALK`] id.
    #[must_use]
    pub fn walk() -> Self {
        Self(Self::WALK.to_owned())
    }

    /// Built-in [`Self::IDLE`] id.
    #[must_use]
    pub fn idle() -> Self {
        Self(Self::IDLE.to_owned())
    }

    /// Built-in [`Self::INDOORS`] id.
    #[must_use]
    pub fn indoors() -> Self {
        Self(Self::INDOORS.to_owned())
    }
}

impl From<&str> for ActivityId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for ActivityId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl PartialEq<str> for ActivityId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ActivityId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl fmt::Display for ActivityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A one-shot clip played to enter or leave a stay (e.g. sitting down, picking up a tool).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayedClip {
    /// Clip name in the person's motion bank.
    pub clip: String,
    /// Play backwards (from last frame to first) when `true`.
    #[serde(default)]
    pub backwards: bool,
}

impl PlayedClip {
    /// Plays `clip` forwards.
    #[must_use]
    pub fn forwards(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            backwards: false,
        }
    }

    /// Plays `clip` backwards.
    #[must_use]
    pub fn backwards(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            backwards: true,
        }
    }
}

/// Data-driven semantics and presentation defaults for one activity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityDef {
    /// Whether a person doing this is out of sight (indoors or away).
    #[serde(default)]
    pub unseen: bool,
    /// Whether people doing this at one place converse and take turns speaking.
    #[serde(default)]
    pub together: bool,
    /// Human-readable phrase for diaries and HUDs (e.g. `"drawing water"`, `"at the controls"`).
    #[serde(default)]
    pub phrase: String,
    /// Preferred animation clips when alone, best match first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    /// Preferred clips when speaking in company (falls back to `["talk"]` or `clips`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speak_clips: Vec<String>,
    /// Preferred clips when listening in company (falls back to `["listen"]` or `clips`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listen_clips: Vec<String>,
    /// Optional one-shot clip opening a stay at this activity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begin_clip: Option<PlayedClip>,
    /// Optional one-shot clip closing a stay at this activity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_clip: Option<PlayedClip>,
}

impl ActivityDef {
    /// Creates an [`ActivityDef`] with a display phrase.
    #[must_use]
    pub fn new(phrase: impl Into<String>) -> Self {
        Self {
            phrase: phrase.into(),
            ..Self::default()
        }
    }

    /// Marks this activity as unseen (indoors or away).
    #[must_use]
    pub const fn unseen(mut self) -> Self {
        self.unseen = true;
        self
    }

    /// Marks this activity as social (residents at the same place converse).
    #[must_use]
    pub const fn together(mut self) -> Self {
        self.together = true;
        self
    }

    /// Sets the fallback-ordered clip list when alone.
    #[must_use]
    pub fn clips(mut self, clips: &[&str]) -> Self {
        self.clips = clips.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Sets speaking and listening clips for social activities.
    #[must_use]
    pub fn voice_clips(mut self, speak: &[&str], listen: &[&str]) -> Self {
        self.speak_clips = speak.iter().map(|s| (*s).to_owned()).collect();
        self.listen_clips = listen.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Sets opening and closing bracket clips.
    #[must_use]
    pub fn bracket(mut self, begin: Option<PlayedClip>, end: Option<PlayedClip>) -> Self {
        self.begin_clip = begin;
        self.end_clip = end;
        self
    }
}

/// Table defining every custom activity used in a [`Village`].
///
/// Built-in core primitives (`"sleep"`, `"away"`, `"walk"`, `"idle"`, `"indoors"`) always
/// have sensible fallback semantics even if omitted from the table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActivityTable(pub BTreeMap<ActivityId, ActivityDef>);

impl ActivityTable {
    /// Starts a table pre-seeded with the five engine core primitives.
    #[must_use]
    pub fn core() -> Self {
        let mut table = Self::default();
        table.define(ActivityId::SLEEP, ActivityDef::new("asleep").unseen());
        table.define(ActivityId::AWAY, ActivityDef::new("away").unseen());
        table.define(ActivityId::INDOORS, ActivityDef::new("indoors").unseen());
        table.define(ActivityId::WALK, ActivityDef::new("walking"));
        table.define(
            ActivityId::IDLE,
            ActivityDef::new("standing about").clips(&["idle"]),
        );
        table
    }

    /// Inserts or replaces an activity definition.
    pub fn define(&mut self, id: impl Into<ActivityId>, def: ActivityDef) -> &mut Self {
        self.0.insert(id.into(), def);
        self
    }

    /// Looks up the definition for `id`.
    #[must_use]
    pub fn get(&self, id: &ActivityId) -> Option<&ActivityDef> {
        self.0.get(id)
    }

    /// Whether `id` is in the table, or is one of the five core primitives, which are
    /// understood without it.
    #[must_use]
    pub fn defines(&self, id: &ActivityId) -> bool {
        self.0.contains_key(id)
            || matches!(
                id.as_str(),
                ActivityId::SLEEP
                    | ActivityId::AWAY
                    | ActivityId::WALK
                    | ActivityId::IDLE
                    | ActivityId::INDOORS
            )
    }

    /// Whether `id` is unseen (indoors or away).
    #[must_use]
    pub fn is_unseen(&self, id: &ActivityId) -> bool {
        if let Some(def) = self.0.get(id) {
            return def.unseen;
        }
        matches!(
            id.as_str(),
            ActivityId::SLEEP | ActivityId::AWAY | ActivityId::INDOORS
        )
    }

    /// Whether residents doing `id` at the same place converse together.
    #[must_use]
    pub fn is_together(&self, id: &ActivityId) -> bool {
        self.0.get(id).is_some_and(|def| def.together)
    }

    /// Human-readable phrase for `id`, falling back to core defaults or the id string itself.
    #[must_use]
    pub fn phrase<'a>(&'a self, id: &'a ActivityId) -> &'a str {
        if let Some(def) = self.0.get(id)
            && !def.phrase.is_empty()
        {
            return &def.phrase;
        }
        match id.as_str() {
            ActivityId::SLEEP => "asleep",
            ActivityId::AWAY => "away",
            ActivityId::INDOORS => "indoors",
            ActivityId::WALK => "walking",
            ActivityId::IDLE => "standing about",
            other => other,
        }
    }
}

/// Where at a place one person stands, and what can be done there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// World `[x, z]`.
    pub at: [f32; 2],
    /// Optional explicit world height `y` (metres) for multi-storey spots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// Optional building storey index for multi-storey disambiguation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey: Option<i32>,
    /// Which way a person there faces, as `[x, z]`.
    pub facing: [f32; 2],
    /// What can be done at it. Never empty.
    pub doing: Vec<ActivityId>,
    /// The node it is come to and left by, where that is not the place's: the far side
    /// of a stall, say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u16>,
}

impl Spot {
    /// A spot at `at`, facing by `facing`, where `doing` can be done.
    #[must_use]
    pub fn new<A: Into<ActivityId> + Clone>(at: [f32; 2], facing: [f32; 2], doing: &[A]) -> Self {
        Self {
            at,
            y: None,
            storey: None,
            facing,
            doing: doing.iter().cloned().map(Into::into).collect(),
            node: None,
        }
    }

    /// The same spot, come to and left by `node`.
    #[must_use]
    pub const fn by(mut self, node: u16) -> Self {
        self.node = Some(node);
        self
    }

    /// Attaches an explicit 3D height `y` (metres).
    #[must_use]
    pub const fn at_height(mut self, y: f32) -> Self {
        self.y = Some(y);
        self
    }

    /// Attaches a storey index for multi-floor buildings.
    #[must_use]
    pub const fn on_storey(mut self, storey: i32) -> Self {
        self.storey = Some(storey);
        self
    }

    /// Whether this spot allows `doing`.
    #[must_use]
    pub fn allows(&self, doing: &ActivityId) -> bool {
        self.doing.contains(doing)
    }
}

/// Somewhere a person goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// What it is called: `"the well"`. Read after "at" and "to".
    pub name: String,
    /// The node of the ways a person leaves it by and comes to it by.
    pub node: u16,
    /// Where people stand at it.
    pub spots: Vec<Spot>,
    /// The tools that lie at it, for the work done there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
}

/// A tool or prop that lies at a place until somebody takes it up for their work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// The work it is for.
    pub doing: ActivityId,
    /// What the game knows the tool by.
    pub thing: String,
    /// The spot it lies at, if it is one: only somebody at the work there takes it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<u16>,
    /// Where on the tool the primary hand holds it, in the tool's own frame.
    #[serde(default)]
    pub grip: [f32; 3],
    /// Whether the secondary hand holds it too, further down the handle.
    #[serde(default)]
    pub both_hands: bool,
    /// Optional socket override (e.g. `"hand_grip_l"`, `"hip_l"`, `"back"`) for non-standard
    /// props carried outside the default right/two-hand grip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
}

impl Place {
    /// Whether any spot of the place takes `doing`.
    #[must_use]
    pub fn offers(&self, doing: &ActivityId) -> bool {
        self.spots.iter().any(|spot| spot.allows(doing))
    }

    /// Whether any spot of the place takes activity name `name`.
    #[must_use]
    pub fn offers_name(&self, name: &str) -> bool {
        self.spots
            .iter()
            .any(|spot| spot.doing.iter().any(|a| a.is(name)))
    }
}

/// Where a task is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Where {
    /// At the person's home.
    Home,
    /// At one of the person's places of work.
    Work,
    /// At any place that offers the activity.
    Anywhere,
    /// At every one of the person's places of work that offers it, one after another,
    /// the shortest tour: a round.
    Round,
}

/// Something a routine has a person do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// What.
    pub doing: ActivityId,
    /// Where.
    pub at: Where,
    /// The hour of the day from which it can be started.
    pub from: f32,
    /// The hour by which it has to have been started. Less than `from` for a span over midnight.
    pub until: f32,
    /// The least and the most minutes of the day's clock it is done for.
    pub minutes: [f32; 2],
    /// How readily it is picked among the tasks open at one time.
    pub weight: f32,
    /// The most times it is done in one day, or zero for any number.
    pub times: u8,
    /// Whether it has to be done: nothing else is begun that would run past the hour it
    /// has to be started by, and once it is open it is done before anything else.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub must: bool,
}

impl Task {
    /// A task open between two hours, done for between two lengths of minutes.
    #[must_use]
    pub fn new(
        doing: impl Into<ActivityId>,
        at: Where,
        hours: [f32; 2],
        minutes: [f32; 2],
    ) -> Self {
        Self {
            doing: doing.into(),
            at,
            from: hours[0],
            until: hours[1],
            minutes,
            weight: 1.0,
            times: 0,
            must: false,
        }
    }

    /// The same task, picked `weight` times as readily.
    #[must_use]
    pub const fn weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }

    /// The same task, done at most `times` times a day.
    #[must_use]
    pub const fn times(mut self, times: u8) -> Self {
        self.times = times;
        self
    }

    /// The same task, once a day and not to be missed.
    #[must_use]
    pub const fn must(mut self) -> Self {
        self.must = true;
        self.times = 1;
        self
    }

    /// Whether the task can be started at `hour` of the day.
    #[must_use]
    pub fn open_at(&self, hour: f32) -> bool {
        if self.from <= self.until {
            (self.from..self.until).contains(&hour)
        } else {
            hour >= self.from || hour < self.until
        }
    }
}

/// What a person's days are made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    /// The hour they wake.
    pub wake: f32,
    /// The hour they are in bed by. Earlier than `wake` for somebody who sleeps by day.
    pub bed: f32,
    /// What they do between the two.
    pub tasks: Vec<Task>,
}

impl Routine {
    /// Hours awake in a day.
    #[must_use]
    pub fn awake(&self) -> f32 {
        (self.bed - self.wake).rem_euclid(24.0)
    }
}

/// Somebody who lives in the village, or passes through it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resident {
    /// What the game knows them by.
    pub name: String,
    /// What they are, in a word: `"farmer"`, `"engineer"`.
    pub calling: String,
    /// The place they sleep at. Its first spot is where they go in and come out.
    pub home: u16,
    /// Where they work.
    pub work: Vec<u16>,
    /// How fast they walk, metres a second.
    pub pace: f32,
    /// How fast they go when they hurry, metres a second: home, out of the rain.
    #[serde(default)]
    pub hurry: f32,
    /// What makes their days differ from another's with the same routine.
    pub seed: u64,
    /// What their days are made of.
    pub routine: Routine,
    /// Metres one loop of their walk takes them; nought where it is not known.
    #[serde(default)]
    pub stride: f32,
    /// How their walk sets out from a stand, if they have a clip of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting_out: Option<Gather>,
    /// How it comes to a stand, if they have a clip of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopping: Option<Gather>,
}

/// How a walk sets out from a stand or comes to one: the clip that does it, as far as the
/// plan needs it, how long it lasts and how far the body goes in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gather {
    /// Seconds the clip lasts.
    pub seconds: f32,
    /// How far the body has gone at even steps through it, metres from the first, which
    /// is nought, to the last, at `seconds`.
    pub metres: Vec<f32>,
}

impl Gather {
    /// How far it goes in all, metres.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.metres.last().copied().unwrap_or(0.0)
    }

    /// How far the body has gone `seconds` into it, held at its ends.
    #[must_use]
    pub fn at(&self, seconds: f32) -> f32 {
        let steps = self.metres.len().saturating_sub(1);
        if steps == 0 || self.seconds <= 0.0 {
            return self.length();
        }
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few hundred steps"
        )]
        let (at, lower) = {
            let at = (seconds / self.seconds * steps as f32).clamp(0.0, steps as f32);
            (at, at.floor() as usize)
        };
        let upper = (lower + 1).min(steps);
        self.metres[lower] + (self.metres[upper] - self.metres[lower]) * at.fract()
    }
}

/// A settlement: its places, ways, activity definitions, and residents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Village {
    /// Seconds of play an hour of the day takes.
    pub seconds_per_hour: f32,
    /// The points the ways run between, world `[x, z]`.
    pub nodes: Vec<[f32; 2]>,
    /// Optional per-node heights `y` (parallel to `nodes`) for multi-storey settlements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_heights: Vec<f32>,
    /// Optional per-node storeys (parallel to `nodes`) for multi-storey settlements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_storeys: Vec<Option<i32>>,
    /// The ways: pairs of nodes a person can walk between, either way.
    pub ways: Vec<[u16; 2]>,
    /// The nodes a walker goes straight over and does not keep right at: a gate, a
    /// doorstep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub narrows: Vec<u16>,
    /// The places.
    pub places: Vec<Place>,
    /// The people.
    pub residents: Vec<Resident>,
    /// Activity definitions (unseen, social, display phrases, default clips & brackets).
    #[serde(default)]
    pub activities: ActivityTable,
    /// Optional default unseen indoor activity used when waiting at home or sent home
    /// (defaults to `"indoors"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indoor_activity: Option<ActivityId>,
    /// How far to the right of a way its people keep, metres: [`KEEP_RIGHT`] when `None`.
    ///
    /// [`KEEP_RIGHT`]: crate::KEEP_RIGHT
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_right: Option<f32>,
    /// The walls the ways keep to, where they were derived from buildings that say where
    /// theirs are: a walk joining or leaving the ways does not cross one, and crowd
    /// steering keeps a walker off them. Empty for ways laid by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<Wall>,
}

/// A wall the ways keep to: a segment in the plane, world `[x, z]`, on a storey or on all.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    /// One end.
    pub from: [f32; 2],
    /// The other end.
    pub to: [f32; 2],
    /// The storey it stands on, or `None` for every storey.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey: Option<i32>,
}

impl Village {
    /// How far to the right of a way its people keep, metres.
    #[must_use]
    pub fn keep_right(&self) -> f32 {
        self.keep_right.unwrap_or(crate::KEEP_RIGHT)
    }

    /// Activity used when staying indoors awake (defaults to `"indoors"`).
    #[must_use]
    pub fn indoors_activity(&self) -> ActivityId {
        self.indoor_activity
            .clone()
            .unwrap_or_else(ActivityId::indoors)
    }

    /// 3D world position of node `node`, combining `nodes[node]` with `node_heights` if present.
    #[must_use]
    pub fn node_pos_3d(&self, node: usize) -> [f32; 3] {
        let [x, z] = self.nodes[node];
        let y = self.node_heights.get(node).copied().unwrap_or(0.0);
        [x, y, z]
    }
}

/// What is wrong with a village.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum VillageError {
    /// A way, a place or a resident names something that is not there.
    #[error("{what} names {kind} {index}, and there are {len}")]
    Index {
        /// What holds the index.
        what: String,
        /// What kind of thing it indexes.
        kind: &'static str,
        /// The index.
        index: usize,
        /// How many there are.
        len: usize,
    },
    /// A place has no spot, or a spot nothing to do at it.
    #[error("{0} has nowhere to stand, or a spot with nothing to do at it")]
    Empty(String),
    /// One place cannot be walked to from another.
    #[error("there is no way from {from} to {to}")]
    NoWay {
        /// Where from.
        from: String,
        /// Where to.
        to: String,
    },
    /// A resident's home takes no sleeper, or their pace or the hour's length is not positive.
    #[error("{0}")]
    Resident(String),
    /// A task, a spot, a tool or the indoor activity names an activity the village's
    /// table does not define.
    #[error("{what} names the activity `{activity}`, which the village's table does not define")]
    Activity {
        /// What names it.
        what: String,
        /// The activity.
        activity: ActivityId,
    },
}

/// Checks every index of `village`, every number a plan divides by, and that every
/// activity it names is defined.
pub(crate) fn check(village: &Village) -> Result<(), VillageError> {
    check_indices(village)?;
    check_activities(village)
}

/// Checks that every activity `village` names is one its table defines.
fn check_activities(village: &Village) -> Result<(), VillageError> {
    let defined = |what: &dyn Fn() -> String, activity: &ActivityId| {
        if village.activities.defines(activity) {
            Ok(())
        } else {
            Err(VillageError::Activity {
                what: what(),
                activity: activity.clone(),
            })
        }
    };
    if let Some(indoors) = &village.indoor_activity {
        defined(&|| "the village's indoor activity".to_owned(), indoors)?;
    }
    for place in &village.places {
        for (number, spot) in place.spots.iter().enumerate() {
            for doing in &spot.doing {
                defined(&|| format!("spot {number} of {}", place.name), doing)?;
            }
        }
        for tool in &place.tools {
            defined(
                &|| format!("the {} at {}", tool.thing, place.name),
                &tool.doing,
            )?;
        }
    }
    for resident in &village.residents {
        for task in &resident.routine.tasks {
            defined(&|| format!("{}'s routine", resident.name), &task.doing)?;
        }
    }
    Ok(())
}

/// Checks every index of `village` and every number a plan divides by.
fn check_indices(village: &Village) -> Result<(), VillageError> {
    let index = |what: String, kind, index: usize, len: usize| {
        if index < len {
            Ok(())
        } else {
            Err(VillageError::Index {
                what,
                kind,
                index,
                len,
            })
        }
    };
    if village.seconds_per_hour.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return Err(VillageError::Resident(
            "an hour of the village's day has no length".to_owned(),
        ));
    }
    if village.nodes.len() > usize::from(u16::MAX) || village.places.len() > usize::from(u16::MAX) {
        return Err(VillageError::Resident(
            "the village has more nodes or places than are counted".to_owned(),
        ));
    }
    for &narrow in &village.narrows {
        index(
            "the narrows".to_owned(),
            "node",
            usize::from(narrow),
            village.nodes.len(),
        )?;
    }
    for place in &village.places {
        index(
            place.name.clone(),
            "node",
            usize::from(place.node),
            village.nodes.len(),
        )?;
        for spot in &place.spots {
            if let Some(node) = spot.node {
                index(
                    place.name.clone(),
                    "node",
                    usize::from(node),
                    village.nodes.len(),
                )?;
            }
        }
        if place.spots.is_empty()
            || place.spots.len() > usize::from(u16::MAX)
            || place.spots.iter().any(|spot| spot.doing.is_empty())
        {
            return Err(VillageError::Empty(place.name.clone()));
        }
    }
    for resident in &village.residents {
        let places = village.places.len();
        index(
            resident.name.clone(),
            "place",
            usize::from(resident.home),
            places,
        )?;
        for &work in &resident.work {
            index(resident.name.clone(), "place", usize::from(work), places)?;
        }
        let door = &village.places[usize::from(resident.home)].spots[0];
        let takes_sleep = door.doing.iter().any(|a| a.is(ActivityId::SLEEP));
        let takes_away = door.doing.iter().any(|a| a.is(ActivityId::AWAY));
        if !takes_sleep && !takes_away {
            return Err(VillageError::Resident(format!(
                "{} lives at {}, whose first spot takes neither a sleeper nor one who is away",
                resident.name,
                village.places[usize::from(resident.home)].name
            )));
        }
        if resident.pace.partial_cmp(&0.05) != Some(std::cmp::Ordering::Greater) {
            return Err(VillageError::Resident(format!(
                "{} walks at {} m/s",
                resident.name, resident.pace
            )));
        }
    }
    Ok(())
}
