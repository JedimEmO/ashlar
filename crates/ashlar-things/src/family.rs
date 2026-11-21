//! Families: parametric generators of one kind of thing in one style, and kits of them.
//!
//! A family makes a [`Thing`] from a [`ThingRequest`]: parameters, a seed, wear and named
//! states. What the request leaves unset the family draws from the seed within its ranges,
//! so every seed is a different book and the same seed is the same book.
//!
//! A family makes its thing as it rests, in the frame every catalogue part uses: the origin
//! at the middle of the back edge of its footprint, at its base, front toward +Z. A family
//! whose things stand in a row and lie in a stack (a book) declares the state [`REST`] with
//! the values [`UPRIGHT`] and [`FLAT`], and makes each standing or lying as asked; the
//! arrangements ask, and never tip a thing over themselves.

use std::collections::BTreeMap;
use std::sync::Arc;

use ashlar::{Part, Pose, SocketSurface, ThingMeta, ValidationError};
use serde::{Deserialize, Serialize};

use crate::class::ThingClass;
use crate::id::{SplitMix64, fnv1a};

/// The state an arrangement sets on a family that declares it: how the thing rests.
pub const REST: &str = "rest";
/// [`REST`] for a thing standing in a row: a book on its tail, spine toward +Z.
pub const UPRIGHT: &str = "upright";
/// [`REST`] for a thing lying in a stack: a book on its back board, spine toward +Z.
pub const FLAT: &str = "flat";
/// [`REST`] for a thing standing on one end, tipped against a wall by
/// [`Arrangement::Lean`](crate::Arrangement::Lean).
pub const LEANING: &str = "lean";
/// [`REST`] for a thing hung from its hook.
pub const HUNG: &str = "hung";

/// A parameter value a family reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    /// A number: metres, a share, an angle.
    Float(f64),
    /// A count.
    Int(i64),
    /// A yes or no.
    Bool(bool),
    /// One of a family's named choices.
    Choice(String),
}

impl Value {
    /// The number, if this is a float or an int.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "a family's counts are far below 2^53"
    )]
    pub fn float(&self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(*value),
            Self::Int(value) => Some(*value as f64),
            _ => None,
        }
    }

    /// The count, if this is an int.
    #[must_use]
    pub fn int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// The flag, if this is a bool.
    #[must_use]
    pub fn bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The choice, if this is one.
    #[must_use]
    pub fn choice(&self) -> Option<&str> {
        match self {
            Self::Choice(value) => Some(value),
            _ => None,
        }
    }

    /// The value as a cache key writes it: floats to 1e-6, negative zero as zero.
    fn key(&self) -> String {
        match self {
            Self::Float(value) => {
                let value = if *value == 0.0 { 0.0 } else { *value };
                format!("f{value:.6}")
            }
            Self::Int(value) => format!("i{value}"),
            Self::Bool(value) => format!("b{value}"),
            Self::Choice(value) => format!("c{value}"),
        }
    }
}

/// What is asked of a family. Unset parameters are drawn from `seed` within the family's
/// ranges, so no two requests with different seeds make the same thing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThingRequest {
    /// Parameters set by name; the rest are drawn.
    pub params: BTreeMap<String, Value>,
    /// Seeds every draw the family makes.
    pub seed: u64,
    /// `0..=1`: worn edges, rubbed covers, dents. Also the material's wear.
    pub wear: f64,
    /// Named states: `state = open`, `bedding = slept-in`, `lid = fixed`.
    pub state: BTreeMap<String, String>,
}

impl ThingRequest {
    /// A request with this seed and nothing else set.
    #[must_use]
    pub fn seeded(seed: u64) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    /// The same request with a parameter set.
    #[must_use]
    pub fn with_param(mut self, name: impl Into<String>, value: Value) -> Self {
        self.params.insert(name.into(), value);
        self
    }

    /// The same request with a state set.
    #[must_use]
    pub fn with_state(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.state.insert(name.into(), value.into());
        self
    }

    /// Everything that decides the geometry, written canonically (keys sorted, floats to
    /// 1e-6), as a cache and file key.
    #[must_use]
    pub fn key(&self, family: &str) -> String {
        let wear = if self.wear == 0.0 { 0.0 } else { self.wear };
        let mut key = format!("{family}|seed={}|wear={wear:.6}|params", self.seed);
        for (name, value) in &self.params {
            key.push(';');
            key.push_str(name);
            key.push('=');
            key.push_str(&value.key());
        }
        key.push_str("|state");
        for (name, value) in &self.state {
            key.push(';');
            key.push_str(name);
            key.push('=');
            key.push_str(value);
        }
        key
    }

    /// The stream a family draws its unnamed choices from: seeded by the seed and `what`, so
    /// a draw added for one feature moves no other.
    #[must_use]
    pub fn stream(&self, what: &str) -> SplitMix64 {
        SplitMix64::new(self.seed ^ fnv1a(what))
    }

    /// Every parameter of `specs`: as set, or drawn from the seed within its range. Each
    /// parameter draws from its own stream, so setting one changes no other.
    ///
    /// # Errors
    ///
    /// At `{path}.params[{name}]`: a parameter the family does not declare, or one set to
    /// the wrong kind of value or outside its range.
    pub fn resolve(
        &self,
        specs: &[ParamSpec],
        path: &str,
    ) -> Result<BTreeMap<String, Value>, ValidationError> {
        for name in self.params.keys() {
            if !specs.iter().any(|spec| spec.name == name) {
                return Err(ValidationError {
                    path: format!("{path}.params[{name}]"),
                    reason: "the family has no such parameter".into(),
                });
            }
        }
        let mut resolved = BTreeMap::new();
        for spec in specs {
            let at = format!("{path}.params[{}]", spec.name);
            let value = match self.params.get(spec.name) {
                Some(value) => {
                    spec.range.admits(value, &at)?;
                    value.clone()
                }
                None => spec.range.draw(&mut self.stream(spec.name)),
            };
            resolved.insert(spec.name.to_owned(), value);
        }
        Ok(resolved)
    }

    /// The state `name` is asked in, or its default from `specs`.
    #[must_use]
    pub fn state_of<'a>(&'a self, specs: &'a [StateSpec], name: &str) -> &'a str {
        self.state.get(name).map_or_else(
            || {
                specs
                    .iter()
                    .find(|spec| spec.name == name)
                    .map_or("", |spec| spec.default)
            },
            String::as_str,
        )
    }

    /// Check every state set against `specs`.
    ///
    /// # Errors
    ///
    /// At `{path}.state[{name}]`: a state the family does not declare, or a value it does
    /// not list (a state that lists no values takes any text).
    pub fn check_states(&self, specs: &[StateSpec], path: &str) -> Result<(), ValidationError> {
        for (name, value) in &self.state {
            let at = format!("{path}.state[{name}]");
            let Some(spec) = specs.iter().find(|spec| spec.name == name) else {
                return Err(ValidationError {
                    path: at,
                    reason: "the family has no such state".into(),
                });
            };
            if !spec.values.is_empty() && !spec.values.contains(&value.as_str()) {
                return Err(ValidationError {
                    path: at,
                    reason: format!("{value:?} is not one of {:?}", spec.values),
                });
            }
        }
        if !(self.wear.is_finite() && (0.0..=1.0).contains(&self.wear)) {
            return Err(ValidationError {
                path: format!("{path}.wear"),
                reason: format!("wear is within 0..=1, not {}", self.wear),
            });
        }
        Ok(())
    }
}

/// One parameter a family reads.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    /// Its name in [`ThingRequest::params`].
    pub name: &'static str,
    /// What it may be.
    pub range: ParamRange,
    /// One line saying what it changes.
    pub doc: &'static str,
}

/// What a parameter may be.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamRange {
    /// A number in `[min, max]`.
    Float([f64; 2]),
    /// A count in `min..=max`.
    Int([i64; 2]),
    /// A yes or no.
    Bool,
    /// One of these names.
    Choice(&'static [&'static str]),
}

impl ParamRange {
    fn admits(&self, value: &Value, path: &str) -> Result<(), ValidationError> {
        let fits = match (self, value) {
            (Self::Float([lo, hi]), Value::Float(v)) => v.is_finite() && (*lo..=*hi).contains(v),
            (Self::Float([lo, hi]), Value::Int(v)) => {
                value.float().is_some_and(|v| (*lo..=*hi).contains(&v)) && v.abs() < 1 << 52
            }
            (Self::Int([lo, hi]), Value::Int(v)) => (*lo..=*hi).contains(v),
            (Self::Bool, Value::Bool(_)) => true,
            (Self::Choice(names), Value::Choice(v)) => names.contains(&v.as_str()),
            _ => false,
        };
        if fits {
            Ok(())
        } else {
            Err(ValidationError {
                path: path.to_owned(),
                reason: format!("{value:?} is not within {self:?}"),
            })
        }
    }

    fn draw(&self, rng: &mut SplitMix64) -> Value {
        match self {
            Self::Float([lo, hi]) => Value::Float(rng.range(*lo, *hi)),
            Self::Int([lo, hi]) => {
                let span = u64::try_from(hi.saturating_sub(*lo)).unwrap_or(0) + 1;
                let offset = i64::try_from(rng.next_u64() % span).unwrap_or(0);
                Value::Int(lo + offset)
            }
            Self::Bool => Value::Bool(rng.unit() < 0.5),
            Self::Choice(names) => {
                let count = u64::try_from(names.len().max(1)).unwrap_or(1);
                let at = usize::try_from(rng.next_u64() % count).unwrap_or(0);
                Value::Choice(names.get(at).copied().unwrap_or_default().to_owned())
            }
        }
    }
}

/// One named state a family makes things in.
#[derive(Clone, Debug, PartialEq)]
pub struct StateSpec {
    /// Its name in [`ThingRequest::state`].
    pub name: &'static str,
    /// The values it takes; empty takes any text (an angle, a depth).
    pub values: &'static [&'static str],
    /// The value when the request does not set it.
    pub default: &'static str,
}

/// A parametric generator of one kind of thing in one style.
pub trait Family: Send + Sync {
    /// Unique: `village:book`, `scifi:cargo-case`.
    fn id(&self) -> &str;
    /// What it makes, copied into the metadata: `book`.
    fn kind(&self) -> &str;
    /// Its class: reach, levels, shadows, triangle ceilings.
    fn class(&self) -> &ThingClass;
    /// The parameters it reads.
    fn params(&self) -> &[ParamSpec];
    /// The states it makes things in.
    fn states(&self) -> &[StateSpec];
    /// How many mesh variants an instanced placement's seed folds into.
    fn variants(&self) -> u32;
    /// Its size `[across, up, deep]` before it is made: what an arrangement packs.
    /// The made thing's bounds lie inside it (1 mm tolerance) and reach it within 5 mm on
    /// both plan axes (a test holds it).
    fn footprint(&self, request: &ThingRequest) -> [f64; 3];
    /// Make it.
    ///
    /// # Errors
    ///
    /// A request the family refuses, by path, or a part that does not validate.
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError>;

    /// Where the thing hangs from, in its own frame: a cloak's loop, a lantern's ring, a tool's
    /// hole. `None` (the default) for a thing that does not hang.
    /// [`Arrangement::Hang`](crate::Arrangement::Hang) puts this point on the hook socket's
    /// origin.
    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        let _ = request;
        None
    }

    /// The sockets with surfaces the made thing offers, in its own frame. The default makes the
    /// thing and reads its part's sockets, and a thing that cannot be made offers none; a
    /// family whose `make` is costly overrides it.
    fn surfaces(&self, request: &ThingRequest) -> Vec<(String, Pose, SocketSurface)> {
        self.make(request).map_or_else(
            |_| Vec::new(),
            |thing| {
                thing
                    .part
                    .sockets
                    .into_iter()
                    .filter_map(|socket| {
                        let surface = socket.surface?;
                        Some((socket.id, socket.pose, surface))
                    })
                    .collect()
            },
        )
    }
}

/// What a family makes. The part's origin is the middle of its footprint's back edge at its
/// base, front toward +Z, as a catalogue's parts are; its elements carry no zone and are not
/// interior ([`apply`](crate::apply()) sets both); its sockets carry surfaces; its joints are
/// its own. Its jointed elements, its grid cloth and any element it marks
/// [standalone](ashlar::Element::standalone) stay their own meshes when the thing is merged.
#[derive(Clone, Debug)]
pub struct Thing {
    /// The geometry, materials by slot, sockets and joints.
    pub part: Part,
    /// What it is.
    pub meta: ThingMeta,
}

/// Families by id, and roles mapped to families: "book" to `village:book` in a village kit,
/// to `scifi:slate` in a sci-fi one. Rules name roles; a kit makes them a style.
#[derive(Clone, Default)]
pub struct Kit {
    families: BTreeMap<String, Arc<dyn Family>>,
    roles: BTreeMap<String, String>,
    params: BTreeMap<String, BTreeMap<String, Value>>,
}

impl std::fmt::Debug for Kit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kit")
            .field("families", &self.families.keys().collect::<Vec<_>>())
            .field("roles", &self.roles)
            .field("params", &self.params)
            .finish()
    }
}

impl Kit {
    /// An empty kit.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The kit with `family` added under its id, replacing one of the same id.
    #[must_use]
    pub fn with(mut self, family: impl Family + 'static) -> Self {
        self.families
            .insert(family.id().to_owned(), Arc::new(family));
        self
    }

    /// The kit with a family it may share with another kit.
    #[must_use]
    pub fn with_shared(mut self, family: Arc<dyn Family>) -> Self {
        self.families.insert(family.id().to_owned(), family);
        self
    }

    /// The kit with `role` played by the family `family`.
    #[must_use]
    pub fn role(mut self, role: &str, family: &str) -> Self {
        self.roles.insert(role.to_owned(), family.to_owned());
        self
    }

    /// The kit with `params` set on every request it draws for `role` before the request's own
    /// draws: `tool = axe` for the role `axe`, `ware = wood` for a poor household's `cup`. A
    /// param the arrangement sets itself (none today) wins. Called again for one role, the
    /// params merge, the later value of a name winning.
    #[must_use]
    pub fn role_params(mut self, role: &str, params: BTreeMap<String, Value>) -> Self {
        self.params
            .entry(role.to_owned())
            .or_default()
            .extend(params);
        self
    }

    /// The params `role` is given, if any.
    #[must_use]
    pub fn params_of(&self, role: &str) -> Option<&BTreeMap<String, Value>> {
        self.params.get(role)
    }

    /// A family by role, then by id.
    #[must_use]
    pub fn get(&self, role_or_id: &str) -> Option<&Arc<dyn Family>> {
        self.roles
            .get(role_or_id)
            .and_then(|id| self.families.get(id))
            .or_else(|| self.families.get(role_or_id))
    }

    /// Every family, by id.
    pub fn families(&self) -> impl Iterator<Item = &Arc<dyn Family>> {
        self.families.values()
    }

    /// Every role and the family id it maps to.
    pub fn roles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.roles
            .iter()
            .map(|(role, id)| (role.as_str(), id.as_str()))
    }
}
