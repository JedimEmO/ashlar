//! Households: the same seed is the same household, occupations come by weight, rules hold
//! by occupation, wealth and tidiness, and a bad table is refused by path.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::assert_is_empty,
    clippy::unnecessary_literal_bound,
    reason = "test counts and micrometre keys far inside every type's range, plan points named as \
              drawn, and a test style's literal names"
)]

use std::collections::BTreeMap;

use ashlar_things::{Household, Occupation, Ruled, When, select};

const TABLE: [Occupation; 3] = [
    Occupation {
        id: "baker",
        weight: 1.0,
        wealth: [0.5, 0.7],
        tidiness: [0.6, 0.8],
    },
    Occupation {
        id: "smallholder",
        weight: 2.0,
        wealth: [0.1, 0.3],
        tidiness: [0.2, 0.4],
    },
    Occupation {
        id: "clerk",
        weight: 0.5,
        wealth: [0.7, 0.9],
        tidiness: [0.8, 0.95],
    },
];

#[test]
fn a_household_is_the_same_for_the_same_seed() {
    for seed in 0..50 {
        let a = Household::draw(seed, &TABLE).expect("draws");
        assert_eq!(a, Household::draw(seed, &TABLE).expect("draws again"));
        let occupation = TABLE
            .iter()
            .find(|o| o.id == a.occupation)
            .expect("from the table");
        assert!((occupation.wealth[0]..=occupation.wealth[1]).contains(&a.wealth));
        assert!((occupation.tidiness[0]..=occupation.tidiness[1]).contains(&a.tidiness));
        let density = (0.5 + 0.3 * a.wealth + 0.2 * (1.0 - a.tidiness)).clamp(0.0, 1.0);
        assert!((a.density - density).abs() < 1e-12);
        let dressing = a.dressing();
        assert_eq!(
            (dressing.density, dressing.tidiness, dressing.seed),
            (a.density, a.tidiness, seed)
        );
    }
    let set = Household::new("weaver", 0.5, 0.5, 9);
    assert_eq!(set.occupation, "weaver");
    assert!((set.density - 0.75).abs() < 1e-12);
}

#[test]
fn occupations_are_drawn_by_weight_over_ten_thousand_seeds() {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let draws = 10_000;
    for seed in 0..draws {
        *counts
            .entry(Household::draw(seed, &TABLE).expect("draws").occupation)
            .or_default() += 1;
    }
    let total: f64 = TABLE.iter().map(|o| o.weight).sum();
    for occupation in &TABLE {
        let share = f64::from(counts.get(occupation.id).copied().unwrap_or(0)) / draws as f64;
        let expected = occupation.weight / total;
        assert!(
            (share - expected).abs() < 0.03,
            "{}: {share:.3} of the draws, expected {expected:.3}",
            occupation.id
        );
    }
}

#[test]
fn when_selects_by_occupation_wealth_and_tidiness() {
    let rules = vec![
        Ruled {
            rule: "always",
            when: When::always(),
        },
        Ruled {
            rule: "baker",
            when: When {
                occupations: vec!["baker".into()],
                ..When::always()
            },
        },
        Ruled {
            rule: "rich",
            when: When {
                wealth: [0.6, 1.0],
                ..When::always()
            },
        },
        Ruled {
            rule: "untidy",
            when: When {
                tidiness: [0.0, 0.4],
                ..When::always()
            },
        },
    ];
    let baker = Household::new("baker", 0.65, 0.7, 1);
    let poor = Household::new("smallholder", 0.2, 0.3, 1);
    let clerk = Household::new("clerk", 0.8, 0.9, 1);
    assert_eq!(select(&rules, &baker), ["always", "baker", "rich"]);
    assert_eq!(select(&rules, &poor), ["always", "untidy"]);
    assert_eq!(select(&rules, &clerk), ["always", "rich"]);
    // The bounds are both included.
    let edge = Household::new("weaver", 0.6, 0.4, 1);
    assert_eq!(select(&rules, &edge), ["always", "rich", "untidy"]);
}

#[test]
fn a_bad_occupation_table_is_refused_by_path() {
    assert_eq!(
        Household::draw(1, &[]).expect_err("empty").path,
        "household"
    );
    let bad = |occupation: Occupation| {
        Household::draw(1, &[TABLE[0].clone(), occupation])
            .expect_err("refused")
            .path
    };
    let weightless = Occupation {
        weight: 0.0,
        ..TABLE[1].clone()
    };
    assert_eq!(bad(weightless), "household.occupations[smallholder]");
    let backwards = Occupation {
        wealth: [0.6, 0.2],
        ..TABLE[2].clone()
    };
    assert_eq!(bad(backwards), "household.occupations[clerk]");
    let past_one = Occupation {
        tidiness: [0.5, 1.5],
        ..TABLE[2].clone()
    };
    assert_eq!(bad(past_one), "household.occupations[clerk]");
    let infinite = Occupation {
        weight: f64::INFINITY,
        ..TABLE[2].clone()
    };
    assert_eq!(bad(infinite), "household.occupations[clerk]");
}
