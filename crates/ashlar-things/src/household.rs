//! Households: who lives in a house decides what clutters it.
//!
//! A seed draws an occupation, a wealth and a tidiness. Rules carry a [`When`], so a rule for
//! flour sacks holds for the baker alone and one for a mess holds for the untidy; [`select`]
//! keeps the rules that hold, in order. The household's [`dressing`](Household::dressing) is
//! the density, tidiness and seed every dressing step reads.

use crate::arrange::refused;
use crate::dress::Dressing;
use crate::id::{SplitMix64, fnv1a};
use ashlar::ValidationError;

/// What a household is: what it does, how well off and how tidy, from a seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Household {
    /// What it does: `baker`, `weaver`.
    pub occupation: String,
    /// `0..=1`.
    pub wealth: f64,
    /// `0..=1`.
    pub tidiness: f64,
    /// `0..=1`: how full; `0.5 + 0.3 x wealth + 0.2 x (1 - tidiness)`, clamped.
    pub density: f64,
    /// Seeds the household's dressing.
    pub seed: u64,
}

/// One occupation a seed may draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Occupation {
    /// Its name, as a [`When`] names it.
    pub id: &'static str,
    /// Its chance among the table's, relative to the others'.
    pub weight: f64,
    /// `[least, most]` wealth, within `0..=1`.
    pub wealth: [f64; 2],
    /// `[least, most]` tidiness, within `0..=1`.
    pub tidiness: [f64; 2],
}

/// How full a household's rooms are, from its wealth and tidiness.
fn density(wealth: f64, tidiness: f64) -> f64 {
    (0.5 + 0.3 * wealth + 0.2 * (1.0 - tidiness)).clamp(0.0, 1.0)
}

impl Household {
    /// Draw from `occupations` by weight, then wealth and tidiness in its ranges, each from its
    /// own stream of `seed`.
    ///
    /// # Errors
    ///
    /// At `household`: no occupations; at `household.occupations[{id}]`, a weight that is not
    /// finite and positive or a range outside `0..=1` or out of order.
    pub fn draw(seed: u64, occupations: &[Occupation]) -> Result<Self, ValidationError> {
        if occupations.is_empty() {
            return Err(refused(
                "household",
                "a household draws from at least one occupation".into(),
            ));
        }
        let share = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        for occupation in occupations {
            let path = format!("household.occupations[{}]", occupation.id);
            if !(occupation.weight.is_finite() && occupation.weight > 0.0) {
                return Err(refused(
                    &path,
                    format!("a weight is finite and positive, not {}", occupation.weight),
                ));
            }
            for range in [occupation.wealth, occupation.tidiness] {
                if !(share(range[0]) && share(range[1]) && range[0] <= range[1]) {
                    return Err(refused(
                        &path,
                        format!("a range runs least to most within 0..=1, not {range:?}"),
                    ));
                }
            }
        }
        let stream = |what: &str| SplitMix64::new(seed ^ fnv1a(what));
        let total: f64 = occupations.iter().map(|o| o.weight).sum();
        let mut pick = stream("occupation").unit() * total;
        let occupation = occupations
            .iter()
            .find(|o| {
                pick -= o.weight;
                pick < 0.0
            })
            .unwrap_or(&occupations[occupations.len() - 1]);
        let wealth = stream("wealth").range(occupation.wealth[0], occupation.wealth[1]);
        let tidiness = stream("tidiness").range(occupation.tidiness[0], occupation.tidiness[1]);
        Ok(Self::new(occupation.id, wealth, tidiness, seed))
    }

    /// A household set by hand; its density follows from its wealth and tidiness, each
    /// clamped to `0..=1`.
    #[must_use]
    pub fn new(occupation: &str, wealth: f64, tidiness: f64, seed: u64) -> Self {
        let (wealth, tidiness) = (wealth.clamp(0.0, 1.0), tidiness.clamp(0.0, 1.0));
        Self {
            occupation: occupation.to_owned(),
            wealth,
            tidiness,
            density: density(wealth, tidiness),
            seed,
        }
    }

    /// The dressing it implies: its density and tidiness and its seed.
    #[must_use]
    pub fn dressing(&self) -> Dressing {
        Dressing {
            density: self.density,
            tidiness: self.tidiness,
            seed: self.seed,
        }
    }
}

/// When a rule applies.
#[derive(Clone, Debug, PartialEq)]
pub struct When {
    /// The occupations it holds for; empty is any.
    pub occupations: Vec<String>,
    /// `[least, most]` wealth, both included.
    pub wealth: [f64; 2],
    /// `[least, most]` tidiness, both included.
    pub tidiness: [f64; 2],
}

impl When {
    /// Every household.
    #[must_use]
    pub fn always() -> Self {
        Self {
            occupations: Vec::new(),
            wealth: [0.0, 1.0],
            tidiness: [0.0, 1.0],
        }
    }

    /// Whether it holds for `household`.
    #[must_use]
    pub fn holds(&self, household: &Household) -> bool {
        let within = |[lo, hi]: [f64; 2], v: f64| lo <= v && v <= hi;
        (self.occupations.is_empty() || self.occupations.contains(&household.occupation))
            && within(self.wealth, household.wealth)
            && within(self.tidiness, household.tidiness)
    }
}

/// A rule and when it applies.
#[derive(Clone, Debug, PartialEq)]
pub struct Ruled<R> {
    /// The rule.
    pub rule: R,
    /// When it applies.
    pub when: When,
}

/// The rules that hold for `household`, in order.
#[must_use]
pub fn select<R: Clone>(rules: &[Ruled<R>], household: &Household) -> Vec<R> {
    rules
        .iter()
        .filter(|ruled| ruled.when.holds(household))
        .map(|ruled| ruled.rule.clone())
        .collect()
}
