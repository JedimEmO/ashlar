//! Facade grammars: modules fitted to edges.
//!
//! A facade is mostly arithmetic. A row of bays has to fill an edge of a
//! given length, a door wants the middle of it, and the corners take up what
//! is left. [`FacadeGrammar`] states that once, as data, and fits it to any
//! edge; it places nothing itself. What stands in each slot is the caller's
//! business, through [`instances`] or by reading the [`Placement`]s.
//!
//! ```
//! use ashlar::facade::{FacadeGrammar, Module, ModuleWidth, Row, Term};
//!
//! let grammar = FacadeGrammar {
//!     modules: vec![
//!         Module { id: "corner".into(), width: ModuleWidth::Stretch { min: 0.6, max: None } },
//!         Module { id: "bay".into(), width: ModuleWidth::Fixed(2.7) },
//!     ],
//!     rows: vec![Row {
//!         id: "plain".into(),
//!         terms: vec![
//!             Term::One("corner".into()),
//!             Term::Repeat { module: "bay".into(), min: 0, max: None },
//!             Term::One("corner".into()),
//!         ],
//!         symmetric: false,
//!     }],
//!     tiers: Vec::new(),
//! };
//! let slots = grammar.resolve_row("plain", 10.0)?;
//! // Three bays fit; the two corners share the 0.7 m left over.
//! assert_eq!(slots.len(), 5);
//! assert!((slots[0].width - 0.95).abs() < 1e-9);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! A row is resolved in three steps. Every term starts at its fewest
//! placements and every module at its narrowest. Repeats then grow one
//! placement at a time, in term order, while the row still fits; a
//! [`Row::symmetric`] row grows all its repeats together or not at all, so
//! `bay* | entrance | bay*` keeps the entrance in the middle. Whatever length
//! is left is shared evenly among the stretch modules, each up to its widest.
//! A module that is not a stretch module is never scaled: a kit part is fixed
//! geometry, and a [`Pose`] has no scale.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::{Instance, Pose, ValidationError, require};

/// Length left over that still counts as a fit, in metres.
const FIT: f64 = 1e-9;

/// How a module takes up length along an edge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ModuleWidth {
    /// Exactly this many metres.
    Fixed(f64),
    /// Anything from `min` to `max` (unbounded when `None`); takes up slack.
    Stretch {
        /// Narrowest, in metres; may be 0.
        min: f64,
        /// Widest, in metres; unbounded when `None`.
        max: Option<f64>,
    },
}

impl ModuleWidth {
    fn narrowest(self) -> f64 {
        match self {
            Self::Fixed(width) => width,
            Self::Stretch { min, .. } => min,
        }
    }
}

/// A named piece of facade with a width rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    /// Unique within the grammar; rows name modules by it.
    pub id: String,
    /// How much of the edge it takes.
    pub width: ModuleWidth,
}

/// One term of a [`Row`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Term {
    /// Exactly one of the named module.
    One(String),
    /// As many of the named module as fit, from `min` to `max`.
    Repeat {
        /// The module repeated.
        module: String,
        /// Fewest placements; the row refuses an edge too short for them.
        #[serde(default)]
        min: u32,
        /// Most placements; unbounded when `None`.
        #[serde(default)]
        max: Option<u32>,
    },
}

impl Term {
    fn module(&self) -> &str {
        match self {
            Self::One(module) | Self::Repeat { module, .. } => module,
        }
    }
}

/// A horizontal rule: the terms from the edge's start to its end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Unique within the grammar; tiers name rows by it.
    pub id: String,
    /// The terms, in order along the edge.
    pub terms: Vec<Term>,
    /// Every repeat of the row grows together, so `bay* | entrance | bay*` stays centred.
    #[serde(default)]
    pub symmetric: bool,
}

/// How often a [`Tier`] stands in the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TierCount {
    /// Once.
    Once,
    /// As many times as [`FacadeGrammar::stack`] is asked for; one tier at most.
    Fill,
}

/// Which rows a tier tries on an edge, in order; the first that fits the edge's length wins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeRows {
    /// Rows tried on every edge, after any [`Self::by_edge`] rows for it.
    pub default: Vec<String>,
    /// Rows tried first on the edge with this id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_edge: BTreeMap<String, Vec<String>>,
}

/// A vertical rule: one band of the facade.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    /// Unique within the grammar; [`FacadeGrammar::place`] is given edges by it.
    pub id: String,
    /// Height of one band of this tier, in metres; 0 is allowed.
    pub height: f64,
    /// Whether the tier stands once or fills the stack.
    pub count: TierCount,
    /// The rows it tries on each edge.
    pub rows: EdgeRows,
}

/// Named modules, rows of them across an edge, and tiers of rows up it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacadeGrammar {
    /// Every module the rows name.
    pub modules: Vec<Module>,
    /// Every row the tiers name.
    pub rows: Vec<Row>,
    /// The stack, from the bottom up.
    pub tiers: Vec<Tier>,
}

/// An edge to dress. The module frame is the corporate kit's and `Floorplan`'s wall frame:
/// local `+X` along the edge from `origin`, `+Y` up, `+Z` into the building.
#[derive(Clone, Debug, PartialEq)]
pub struct FacadeEdge {
    /// Names the edge in [`EdgeRows::by_edge`] and in each [`Placement`].
    pub id: String,
    /// The edge's start, at the foot of the stack.
    pub origin: DVec3,
    /// Turn about `+Y` from `+X` to the edge's direction.
    pub yaw: f64,
    /// Length to fill, in metres.
    pub length: f64,
}

impl FacadeEdge {
    /// The edge `a -> b` at height `y`, yaw `atan2(-(b.z - a.z), b.x - a.x)`.
    ///
    /// For a counter-clockwise footprint the module's `+Z` then points into it.
    pub fn along(id: impl Into<String>, a: [f64; 2], b: [f64; 2], y: f64) -> Self {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        Self {
            id: id.into(),
            origin: DVec3::new(a[0], y, a[1]),
            yaw: (-dz).atan2(dx),
            length: dx.hypot(dz),
        }
    }
}

/// One module's place along a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// The module standing here.
    pub module: String,
    /// Position in the row, from 0.
    pub index: u32,
    /// How many of this module came before it in the row.
    pub occurrence: u32,
    /// Distance from the edge's start, in metres.
    pub start: f64,
    /// Width it was given, in metres.
    pub width: f64,
}

/// One band's place up the stack.
#[derive(Clone, Debug, PartialEq)]
pub struct TierSlot {
    /// The tier this band is one of.
    pub tier: String,
    /// Repetition within its tier, from 0.
    pub index: u32,
    /// Band counted over the whole stack, from 0.
    pub band: u32,
    /// `Σ heights of earlier Once tiers + index × height` (a product, not a running sum, so a kit's `PODIUM + floor × STOREY` is reproduced bit for bit).
    pub y: f64,
    /// The tier's height.
    pub height: f64,
}

/// One module placed on one edge in one band.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The edge's id.
    pub edge: String,
    /// The band.
    pub tier: TierSlot,
    /// The row that fitted the edge.
    pub row: String,
    /// The module's place along the row.
    pub slot: Slot,
    /// `Pose::at(origin + Y·y + R(yaw)·(start, 0, 0)).rotated(R(yaw))`.
    pub pose: Pose,
}

impl FacadeGrammar {
    /// Check the grammar on its own, before any edge is fitted.
    ///
    /// # Errors
    ///
    /// Paths `facade.modules[{id}]`, `facade.rows[{id}].terms[{i}]`, `facade.tiers[{id}]`: duplicate ids, unknown module or row,
    /// a non-finite or non-positive width or height (a height of 0 is allowed), `min > max`, more than one `Fill` tier.
    /// A row with no terms is refused at `facade.rows[{id}]`, and a repeat with no `max`
    /// of a module that may be 0 m wide at its term, because it would grow without end.
    pub fn validate(&self) -> Result<(), ValidationError> {
        let mut modules = BTreeMap::new();
        for module in &self.modules {
            let path = format!("facade.modules[{}]", module.id);
            require(
                modules.insert(module.id.as_str(), module.width).is_none(),
                &path,
                "duplicate module id",
            )?;
            match module.width {
                ModuleWidth::Fixed(width) => require(
                    width.is_finite() && width > 0.0,
                    &path,
                    &format!("a fixed width must be finite and over 0 m, not {width}"),
                )?,
                ModuleWidth::Stretch { min, max } => {
                    require(
                        min.is_finite() && min >= 0.0,
                        &path,
                        &format!("a stretch minimum must be finite and at least 0 m, not {min}"),
                    )?;
                    if let Some(max) = max {
                        require(
                            max.is_finite() && max > 0.0 && max >= min,
                            &path,
                            &format!(
                                "a stretch maximum must be finite, over 0 m and at least the \
                                 minimum {min}, not {max}"
                            ),
                        )?;
                    }
                }
            }
        }
        let mut rows = BTreeSet::new();
        for row in &self.rows {
            let path = format!("facade.rows[{}]", row.id);
            require(rows.insert(row.id.as_str()), &path, "duplicate row id")?;
            require(
                !row.terms.is_empty(),
                &path,
                "a row needs at least one term",
            )?;
            for (i, term) in row.terms.iter().enumerate() {
                let term_path = format!("{path}.terms[{i}]");
                let Some(&width) = modules.get(term.module()) else {
                    return Err(ValidationError {
                        path: term_path,
                        reason: format!("unknown module {:?}", term.module()),
                    });
                };
                if let Term::Repeat { min, max, .. } = term {
                    require(
                        max.is_none_or(|max| *min <= max),
                        &term_path,
                        &format!("repeat min {min} is over its max {max:?}"),
                    )?;
                    require(
                        max.is_some() || width.narrowest() > 0.0,
                        &term_path,
                        "a repeat of a module that may be 0 m wide needs a max",
                    )?;
                }
            }
        }
        let mut tiers = BTreeSet::new();
        let mut fill = false;
        for tier in &self.tiers {
            let path = format!("facade.tiers[{}]", tier.id);
            require(tiers.insert(tier.id.as_str()), &path, "duplicate tier id")?;
            require(
                tier.height.is_finite() && tier.height >= 0.0,
                &path,
                &format!(
                    "a tier height must be finite and at least 0 m, not {}",
                    tier.height
                ),
            )?;
            if tier.count == TierCount::Fill {
                require(!fill, &path, "a grammar may have only one Fill tier")?;
                fill = true;
            }
            for row in tier
                .rows
                .default
                .iter()
                .chain(tier.rows.by_edge.values().flatten())
            {
                require(
                    rows.contains(row.as_str()),
                    &path,
                    &format!("unknown row {row:?}"),
                )?;
            }
        }
        Ok(())
    }

    /// Fit `row` to `length`. Path `facade.rows[{id}]` when it cannot: the shortest the row can be is over `length`,
    /// or slack is left once every stretch module is at its widest.
    ///
    /// # Errors
    ///
    /// Those two, an unknown row, and anything [`Self::validate`] refuses.
    pub fn resolve_row(&self, row: &str, length: f64) -> Result<Vec<Slot>, ValidationError> {
        self.validate()?;
        self.resolve_valid_row(row, length)
    }

    fn resolve_valid_row(&self, row_id: &str, length: f64) -> Result<Vec<Slot>, ValidationError> {
        let path = format!("facade.rows[{row_id}]");
        let Some(row) = self.rows.iter().find(|row| row.id == row_id) else {
            return Err(ValidationError {
                path,
                reason: "unknown row".into(),
            });
        };
        require(
            length.is_finite() && length >= 0.0,
            &path,
            &format!("an edge length must be finite and at least 0 m, not {length}"),
        )?;
        let width = |module: &str| {
            self.modules
                .iter()
                .find(|m| m.id == module)
                .map(|m| m.width)
                .expect("validated rows name known modules")
        };

        // Fewest placements at their narrowest.
        let mut counts: Vec<u32> = row
            .terms
            .iter()
            .map(|term| match term {
                Term::One(_) => 1,
                Term::Repeat { min, .. } => *min,
            })
            .collect();
        let narrowest: Vec<f64> = row
            .terms
            .iter()
            .map(|term| width(term.module()).narrowest())
            .collect();
        let total: f64 = counts
            .iter()
            .zip(&narrowest)
            .map(|(&count, &w)| f64::from(count) * w)
            .sum();
        if total > length + FIT {
            return Err(ValidationError {
                path,
                reason: format!(
                    "the shortest this row can be is {total} m, over the edge's {length} m"
                ),
            });
        }

        let total = grow_repeats(row, &mut counts, &narrowest, total, length);

        // Share the slack among the stretch placements, water-filling.
        let mut widths: Vec<(usize, f64)> = Vec::new();
        for t in 0..row.terms.len() {
            for _ in 0..counts[t] {
                widths.push((t, narrowest[t]));
            }
        }
        let room: Vec<f64> = widths
            .iter()
            .map(|&(t, w)| match width(row.terms[t].module()) {
                ModuleWidth::Fixed(_) => 0.0,
                ModuleWidth::Stretch { max, .. } => max.map_or(f64::INFINITY, |max| max - w),
            })
            .collect();
        let slack = share_slack(&mut widths, &room, length - total);
        if slack > FIT {
            return Err(ValidationError {
                path,
                reason: format!("slack of {slack} m left with every stretch module at its widest"),
            });
        }

        let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
        let mut start = 0.0;
        let mut slots = Vec::with_capacity(widths.len());
        for (index, (t, w)) in (0u32..).zip(widths) {
            let module = row.terms[t].module();
            let occurrence = seen.entry(module).or_insert(0);
            slots.push(Slot {
                module: module.to_owned(),
                index,
                occurrence: *occurrence,
                start,
                width: w,
            });
            *occurrence += 1;
            start += w;
        }
        Ok(slots)
    }

    /// The stack with the `Fill` tier repeated `fill` times.
    ///
    /// A `Once` tier after the `Fill` tier stands on top of all `fill` of it.
    ///
    /// # Errors
    ///
    /// Anything [`Self::validate`] refuses.
    pub fn stack(&self, fill: u32) -> Result<Vec<TierSlot>, ValidationError> {
        self.validate()?;
        let mut slots = Vec::new();
        let mut base = 0.0;
        let mut band = 0;
        for tier in &self.tiers {
            let count = match tier.count {
                TierCount::Once => 1,
                TierCount::Fill => fill,
            };
            for index in 0..count {
                slots.push(TierSlot {
                    tier: tier.id.clone(),
                    index,
                    band,
                    y: base + f64::from(index) * tier.height,
                    height: tier.height,
                });
                band += 1;
            }
            base += f64::from(count) * tier.height;
        }
        Ok(slots)
    }

    /// Every placement, band by band, then edge by edge in the order given, then along the row.
    /// `edges` gives each tier's edges by tier id, because a set-back tower dresses other edges than its podium.
    /// A tier with no entry in `edges` places nothing.
    ///
    /// # Errors
    ///
    /// Path `facade.tiers[{tier}].edges[{edge}]` when no row of the tier fits an edge,
    /// with why the last row tried did not, or when two of a tier's edges share an id; anything
    /// [`Self::validate`] refuses.
    pub fn place(
        &self,
        edges: &BTreeMap<String, Vec<FacadeEdge>>,
        fill: u32,
    ) -> Result<Vec<Placement>, ValidationError> {
        let stack = self.stack(fill)?;
        // Each tier's rows are fitted to each of its edges once, not once a band.
        let mut fitted: BTreeMap<(&str, &str), (String, Vec<Slot>)> = BTreeMap::new();
        for tier in &self.tiers {
            for edge in edges.get(&tier.id).into_iter().flatten() {
                if fitted.contains_key(&(tier.id.as_str(), edge.id.as_str())) {
                    return Err(ValidationError {
                        path: format!("facade.tiers[{}].edges[{}]", tier.id, edge.id),
                        reason:
                            "two of the tier's edges share this id, and an edge's id keys its fit"
                                .into(),
                    });
                }
                let tried = tier
                    .rows
                    .by_edge
                    .get(&edge.id)
                    .into_iter()
                    .flatten()
                    .chain(&tier.rows.default);
                let mut last = None;
                let mut found = None;
                for row in tried {
                    match self.resolve_valid_row(row, edge.length) {
                        Ok(slots) => {
                            found = Some((row.clone(), slots));
                            break;
                        }
                        Err(error) => last = Some(error),
                    }
                }
                let Some(found) = found else {
                    return Err(ValidationError {
                        path: format!("facade.tiers[{}].edges[{}]", tier.id, edge.id),
                        reason: match last {
                            Some(error) => format!(
                                "no row fits the edge's {} m; the last tried: {}: {}",
                                edge.length, error.path, error.reason
                            ),
                            None => "the tier has no rows for this edge".into(),
                        },
                    });
                };
                fitted.insert((tier.id.as_str(), edge.id.as_str()), found);
            }
        }

        let mut placements = Vec::new();
        for band in &stack {
            for edge in edges.get(&band.tier).into_iter().flatten() {
                let (row, slots) = &fitted[&(band.tier.as_str(), edge.id.as_str())];
                let rotation = DQuat::from_rotation_y(edge.yaw);
                for slot in slots {
                    let at = edge.origin
                        + DVec3::Y * band.y
                        + rotation * DVec3::new(slot.start, 0.0, 0.0);
                    placements.push(Placement {
                        edge: edge.id.clone(),
                        tier: band.clone(),
                        row: row.clone(),
                        slot: slot.clone(),
                        pose: Pose::at(at.to_array()).rotated(rotation),
                    });
                }
            }
        }
        Ok(placements)
    }
}

/// Grow the repeats of `row` a round at a time while the row fits `length`,
/// all together in a symmetric row; returns the row's new narrowest length.
fn grow_repeats(
    row: &Row,
    counts: &mut [u32],
    narrowest: &[f64],
    mut total: f64,
    length: f64,
) -> f64 {
    let repeats: Vec<usize> = (0..row.terms.len())
        .filter(|&t| matches!(row.terms[t], Term::Repeat { .. }))
        .collect();
    let under_max = |t: usize, count: u32| match &row.terms[t] {
        Term::Repeat { max, .. } => max.is_none_or(|max| count < max),
        Term::One(_) => false,
    };
    loop {
        let mut added = false;
        if row.symmetric {
            let grow: f64 = repeats.iter().map(|&t| narrowest[t]).sum();
            if !repeats.is_empty()
                && repeats.iter().all(|&t| under_max(t, counts[t]))
                && total + grow <= length + FIT
            {
                for &t in &repeats {
                    counts[t] += 1;
                }
                total += grow;
                added = true;
            }
        } else {
            for &t in &repeats {
                if under_max(t, counts[t]) && total + narrowest[t] <= length + FIT {
                    counts[t] += 1;
                    total += narrowest[t];
                    added = true;
                }
            }
        }
        if !added {
            return total;
        }
    }
}

/// Share `slack` among the placements by water-filling: equal shares, each
/// capped at the `room` it has to grow, the excess shared again among the
/// rest. Returns what is left once every placement is full.
fn share_slack(widths: &mut [(usize, f64)], room: &[f64], mut slack: f64) -> f64 {
    let mut grown = vec![0.0; widths.len()];
    let mut open: Vec<usize> = (0..widths.len()).filter(|&i| room[i] > 0.0).collect();
    while slack > FIT && !open.is_empty() {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a row holds far fewer than 2^52 placements"
        )]
        let share = slack / open.len() as f64;
        let capped: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&i| room[i] - grown[i] <= share)
            .collect();
        if capped.is_empty() {
            for &i in &open {
                grown[i] += share;
            }
            slack = 0.0;
        } else {
            for &i in &capped {
                let left = room[i] - grown[i];
                grown[i] += left;
                slack -= left;
            }
            open.retain(|i| !capped.contains(i));
        }
    }
    for (width, grown) in widths.iter_mut().zip(grown) {
        width.1 += grown;
    }
    slack
}

/// Turn placements into instances: `make` names the instance and its part (or returns `None` to skip),
/// and the pose is set from the placement.
pub fn instances(
    placements: &[Placement],
    mut make: impl FnMut(&Placement) -> Option<Instance>,
) -> Vec<Instance> {
    placements
        .iter()
        .filter_map(|placement| {
            make(placement).map(|mut instance| {
                instance.pose = placement.pose;
                instance
            })
        })
        .collect()
}
