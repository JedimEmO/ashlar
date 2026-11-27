//! The village as a routine sees it: places, the ways between them, and who lives there.

use serde::{Deserialize, Serialize};

/// What a person can be doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Activity {
    /// Asleep, indoors.
    Sleep,
    /// At a meal, indoors.
    Eat,
    /// About the house, indoors.
    Housework,
    /// Out of the village altogether.
    Away,
    /// On the way from one place to the next.
    Walk,
    /// Standing with nothing in hand.
    Idle,
    /// In talk with whoever else is at the place.
    Chat,
    /// Looking about.
    Watch,
    /// Taking a rest on their feet.
    Rest,
    /// Drawing water.
    DrawWater,
    /// Working the ground with a hoe.
    Hoe,
    /// Down among the plants, weeding or picking.
    Weed,
    /// Sweeping.
    Sweep,
    /// Splitting wood.
    Chop,
    /// Keeping a stall.
    Sell,
    /// Looking over what a stall has.
    Browse,
    /// Standing a post.
    Guard,
    /// Sitting.
    Sit,
    /// Stretching the back out.
    Stretch,
    /// Hammering at a bench or a fence.
    Hammer,
    /// Seeing to a lamp: lighting it at dusk, putting it out at dawn.
    TendLamp,
    /// At a console or at the controls of a machine, standing.
    Operate,
    /// Working a panel or a fitting at chest height.
    Adjust,
    /// Down at a machine or a panel in the floor, putting it right.
    Mend,
    /// Looking a machine over, up and down, with something in hand to read it.
    Inspect,
    /// Reading something held in the hands.
    Read,
    /// Seeing to plants grown on racks or benches.
    Tend,
    /// Cooking at a counter or a stove.
    Cook,
    /// At a meal where others can see, at a table with whoever else is there.
    Dine,
}

impl Activity {
    /// Whether a person doing this is out of sight: indoors, or gone.
    #[must_use]
    pub const fn unseen(self) -> bool {
        matches!(self, Self::Sleep | Self::Eat | Self::Housework | Self::Away)
    }

    /// Whether people doing this at one place do it together, taking turns to speak.
    #[must_use]
    pub const fn together(self) -> bool {
        matches!(self, Self::Chat | Self::Sell | Self::Browse | Self::Dine)
    }

    /// The activity in words, to follow a name: "is drawing water".
    #[must_use]
    pub const fn phrase(self) -> &'static str {
        match self {
            Self::Sleep => "asleep",
            Self::Eat | Self::Dine => "at a meal",
            Self::Housework => "about the house",
            Self::Away => "away",
            Self::Walk => "walking",
            Self::Idle => "standing about",
            Self::Chat => "talking",
            Self::Watch => "looking about",
            Self::Rest => "taking a rest",
            Self::DrawWater => "drawing water",
            Self::Hoe => "hoeing",
            Self::Weed => "weeding",
            Self::Sweep => "sweeping",
            Self::Chop => "splitting wood",
            Self::Sell => "keeping the stall",
            Self::Browse => "looking over the stall",
            Self::Guard => "on watch",
            Self::Sit => "sitting",
            Self::Stretch => "stretching",
            Self::Hammer => "hammering",
            Self::TendLamp => "seeing to the lamp",
            Self::Operate => "at the controls",
            Self::Adjust => "working a panel",
            Self::Mend => "mending",
            Self::Inspect => "looking things over",
            Self::Read => "reading",
            Self::Tend => "tending the plants",
            Self::Cook => "cooking",
        }
    }
}

/// Where at a place one person stands, and what can be done there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// World `[x, z]`.
    pub at: [f32; 2],
    /// Which way a person there faces, as `[x, z]`.
    pub facing: [f32; 2],
    /// What can be done at it. Never empty.
    pub doing: Vec<Activity>,
    /// The node it is come to and left by, where that is not the place's: the far side
    /// of a stall, say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u16>,
}

impl Spot {
    /// A spot at `at`, facing by `facing`, where `doing` can be done.
    #[must_use]
    pub fn new(at: [f32; 2], facing: [f32; 2], doing: &[Activity]) -> Self {
        Self {
            at,
            facing,
            doing: doing.to_vec(),
            node: None,
        }
    }

    /// The same spot, come to and left by `node`.
    #[must_use]
    pub const fn by(mut self, node: u16) -> Self {
        self.node = Some(node);
        self
    }
}

/// Somewhere a person goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// What it is called: "the well". Read after "at" and "to".
    pub name: String,
    /// The node of the ways a person leaves it by and comes to it by.
    pub node: u16,
    /// Where people stand at it.
    pub spots: Vec<Spot>,
    /// The tools that lie at it, for the work done there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
}

/// A tool that lies at a place until somebody takes it up for their work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// The work it is for.
    pub doing: Activity,
    /// What the game knows the tool by.
    pub thing: String,
    /// The spot it lies at, if it is one: only somebody at the work there takes it up. A
    /// tool lies where the hands of the one who takes it come down, and that is in front
    /// of one spot. Nothing for whoever does the work anywhere at the place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<u16>,
    /// Where on the tool the right hand holds it, in the tool's own frame: its handle
    /// along `x` with the head at `-x`, lying flat.
    #[serde(default)]
    pub grip: [f32; 3],
    /// Whether the left hand holds it too, further down the handle.
    #[serde(default)]
    pub both_hands: bool,
}

impl Place {
    /// Whether any spot of the place takes `doing`.
    #[must_use]
    pub fn offers(&self, doing: Activity) -> bool {
        self.spots.iter().any(|spot| spot.doing.contains(&doing))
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
    /// the nearest next: a round.
    Round,
}

/// Something a routine has a person do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// What.
    pub doing: Activity,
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
    pub const fn new(doing: Activity, at: Where, hours: [f32; 2], minutes: [f32; 2]) -> Self {
        Self {
            doing,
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
    /// What they are, in a word: "farmer".
    pub calling: String,
    /// The place they sleep at. Its first spot is where they go in and come out.
    pub home: u16,
    /// Where they work.
    pub work: Vec<u16>,
    /// How fast they walk, metres a second.
    pub pace: f32,
    /// How fast they go when they hurry, metres a second: home, out of the rain. One with
    /// none, or none faster than their walk, walks.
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

/// A village: its places, the ways between them, and its people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Village {
    /// Seconds of play an hour of the day takes.
    pub seconds_per_hour: f32,
    /// The points the ways run between, world `[x, z]`.
    pub nodes: Vec<[f32; 2]>,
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
    /// How far to the right of a way its people keep, metres: [`KEEP_RIGHT`] when `None`.
    /// A narrow place, a ship's corridor, wants less.
    ///
    /// [`KEEP_RIGHT`]: crate::KEEP_RIGHT
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_right: Option<f32>,
}

impl Village {
    /// How far to the right of a way its people keep, metres.
    #[must_use]
    pub fn keep_right(&self) -> f32 {
        self.keep_right.unwrap_or(crate::KEEP_RIGHT)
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
}

/// Checks every index of `village` and every number a plan divides by.
pub(crate) fn check(village: &Village) -> Result<(), VillageError> {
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
        if !door.doing.contains(&Activity::Sleep) && !door.doing.contains(&Activity::Away) {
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
