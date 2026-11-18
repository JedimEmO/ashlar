//! `FacadeGrammar`: rows fitted to lengths, tiers stacked, placements posed.
#![allow(
    clippy::float_cmp,
    reason = "whole-metre bays sum exactly, and the test holds that they do"
)]

use std::collections::BTreeMap;

use ashlar::facade::{
    EdgeRows, FacadeEdge, FacadeGrammar, Module, ModuleWidth, Row, Term, Tier, TierCount,
};
use ashlar::glam::DVec3;

fn fixed(id: &str, width: f64) -> Module {
    Module {
        id: id.into(),
        width: ModuleWidth::Fixed(width),
    }
}

fn stretch(id: &str, min: f64, max: Option<f64>) -> Module {
    Module {
        id: id.into(),
        width: ModuleWidth::Stretch { min, max },
    }
}

fn one(module: &str) -> Term {
    Term::One(module.into())
}

fn many(module: &str) -> Term {
    Term::Repeat {
        module: module.into(),
        min: 0,
        max: None,
    }
}

fn row(id: &str, terms: Vec<Term>) -> Row {
    Row {
        id: id.into(),
        terms,
        symmetric: false,
    }
}

fn grammar(modules: Vec<Module>, rows: Vec<Row>) -> FacadeGrammar {
    FacadeGrammar {
        modules,
        rows,
        tiers: Vec::new(),
    }
}

fn tier(id: &str, height: f64, count: TierCount, rows: &[&str]) -> Tier {
    Tier {
        id: id.into(),
        height,
        count,
        rows: EdgeRows {
            default: rows.iter().map(|&r| r.to_owned()).collect(),
            by_edge: BTreeMap::new(),
        },
    }
}

#[test]
fn fixed_bays_fill_an_exact_length() {
    let g = grammar(
        vec![fixed("bay", 4.0)],
        vec![row("bays", vec![many("bay")])],
    );
    let slots = g.resolve_row("bays", 16.0).expect("four bays fill 16 m");
    let starts: Vec<f64> = slots.iter().map(|s| s.start).collect();
    assert_eq!(starts, [0.0, 4.0, 8.0, 12.0]);
    assert!(slots.iter().all(|s| s.width == 4.0 && s.module == "bay"));
    assert_eq!(
        slots.iter().map(|s| s.occurrence).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );

    // Three bays leave 3 m that nothing can take.
    let error = g
        .resolve_row("bays", 15.0)
        .expect_err("15 m is no whole number of bays");
    assert_eq!(error.path, "facade.rows[bays]");
    assert!(error.reason.contains("slack"), "{}", error.reason);
}

#[test]
fn symmetric_repeats_centre_the_entrance() {
    let mut street = row(
        "street",
        vec![
            one("corner"),
            many("bay"),
            one("entrance"),
            many("bay"),
            one("corner"),
        ],
    );
    street.symmetric = true;
    let g = grammar(
        vec![
            stretch("corner", 0.6, None),
            fixed("bay", 2.7),
            fixed("entrance", 3.4),
        ],
        vec![street],
    );
    let slots = g.resolve_row("street", 23.3).expect("the street row fits");
    let entrance = slots
        .iter()
        .position(|s| s.module == "entrance")
        .expect("an entrance");
    let before = slots[..entrance]
        .iter()
        .filter(|s| s.module == "bay")
        .count();
    let after = slots[entrance..]
        .iter()
        .filter(|s| s.module == "bay")
        .count();
    assert_eq!(before, after, "bays either side");
    assert_eq!(before, 3);
    let centre = slots[entrance].start + slots[entrance].width * 0.5;
    assert!((centre - 11.65).abs() < 1e-9, "entrance centre at {centre}");
    let corners: Vec<f64> = slots
        .iter()
        .filter(|s| s.module == "corner")
        .map(|s| s.width)
        .collect();
    assert_eq!(corners.len(), 2);
    assert!((corners[0] - corners[1]).abs() < 1e-12, "{corners:?}");
    let end = slots.last().map(|s| s.start + s.width).expect("slots");
    assert!((end - 23.3).abs() < 1e-9, "the row ends at {end}");

    // 26 m has room for a seventh bay but not an eighth. Grown together,
    // the repeats stop at three each; grown one at a time, the left side
    // takes the odd bay and the entrance leaves the middle.
    let entrance_centre = |g: &FacadeGrammar| {
        let slots = g.resolve_row("street", 26.0).expect("fits");
        let entrance = slots
            .iter()
            .find(|s| s.module == "entrance")
            .expect("an entrance");
        entrance.start + entrance.width * 0.5
    };
    assert!((entrance_centre(&g) - 13.0).abs() < 1e-9);
    let mut lopsided = g.clone();
    lopsided.rows[0].symmetric = false;
    let centre = entrance_centre(&lopsided);
    assert!((centre - 13.0).abs() > 1.0, "off centre at {centre}");
}

#[test]
fn slack_fills_stretch_modules_evenly_up_to_their_limits() {
    let g = grammar(
        vec![
            stretch("capped", 0.2, Some(1.0)),
            stretch("open", 0.2, None),
        ],
        vec![row("pair", vec![one("capped"), one("open")])],
    );
    let slots = g.resolve_row("pair", 5.0).expect("fits");
    assert!(
        (slots[0].width - 1.0).abs() < 1e-12,
        "capped at {}",
        slots[0].width
    );
    assert!(
        (slots[1].width - 4.0).abs() < 1e-12,
        "the rest: {}",
        slots[1].width
    );
    assert!((slots[1].start - 1.0).abs() < 1e-12);

    // Under the cap both share alike.
    let slots = g.resolve_row("pair", 1.0).expect("fits");
    assert!((slots[0].width - 0.5).abs() < 1e-12 && (slots[1].width - 0.5).abs() < 1e-12);

    // With both capped, slack is left and the row is refused.
    let mut both = g.clone();
    both.modules[1] = stretch("open", 0.2, Some(1.5));
    let error = both.resolve_row("pair", 5.0).expect_err("2.5 m at most");
    assert_eq!(error.path, "facade.rows[pair]");
    assert!(error.reason.contains("at its widest"), "{}", error.reason);
}

#[test]
fn the_first_row_that_fits_wins() {
    let mut g = grammar(
        vec![
            stretch("corner", 0.6, None),
            fixed("bay", 2.7),
            stretch("pier", 0.0, None),
        ],
        vec![
            row("plain", vec![one("corner"), many("bay"), one("corner")]),
            row("blank", vec![one("pier")]),
        ],
    );
    g.tiers = vec![tier("ground", 3.0, TierCount::Once, &["plain", "blank"])];
    let mut edges = BTreeMap::new();
    edges.insert(
        "ground".to_owned(),
        vec![
            FacadeEdge::along("short", [0.0, 0.0], [1.0, 0.0], 0.0),
            FacadeEdge::along("long", [1.0, 0.0], [1.0, -8.0], 0.0),
        ],
    );
    let placements = g.place(&edges, 0).expect("both edges fit a row");
    let short: Vec<_> = placements.iter().filter(|p| p.edge == "short").collect();
    assert_eq!(short.len(), 1);
    assert_eq!(
        short[0].row, "blank",
        "plain needs 1.2 m of corners and refuses"
    );
    assert_eq!(short[0].slot.module, "pier");
    assert!((short[0].slot.width - 1.0).abs() < 1e-12);
    assert!(
        placements
            .iter()
            .filter(|p| p.edge == "long")
            .all(|p| p.row == "plain")
    );

    // An edge's id keys its fit, so two edges of a tier may not share one.
    let mut twins = edges.clone();
    twins
        .get_mut("ground")
        .expect("the ground tier's edges")
        .push(FacadeEdge::along("long", [1.0, -8.0], [1.0, -20.0], 0.0));
    let error = g.place(&twins, 0).expect_err("two edges named long");
    assert_eq!(error.path, "facade.tiers[ground].edges[long]");

    // With no row that fits, the edge is named.
    g.tiers[0].rows.default = vec!["plain".into()];
    let error = g.place(&edges, 0).expect_err("plain cannot take 1 m");
    assert_eq!(error.path, "facade.tiers[ground].edges[short]");
}

#[test]
fn tiers_stack_with_one_fill_tier() {
    let mut g = grammar(
        vec![fixed("bay", 4.0)],
        vec![row("bays", vec![many("bay")])],
    );
    g.tiers = vec![
        tier("podium", 6.45, TierCount::Once, &["bays"]),
        tier("body", 3.8, TierCount::Fill, &["bays"]),
    ];
    let stack = g.stack(40).expect("stacks");
    assert_eq!(stack.len(), 41);
    assert_eq!(stack[0].tier, "podium");
    assert_eq!(stack[0].y, 0.0);
    let top = &stack[40];
    assert_eq!((top.tier.as_str(), top.index, top.band), ("body", 39, 40));
    assert_eq!(
        top.y.to_bits(),
        (6.45 + 39.0 * 3.8_f64).to_bits(),
        "{}",
        top.y
    );

    g.tiers.push(tier("crown", 2.0, TierCount::Fill, &["bays"]));
    let error = g.stack(1).expect_err("two Fill tiers");
    assert_eq!(error.path, "facade.tiers[crown]");
}

#[test]
fn placements_follow_the_edge_frame() {
    let mut g = grammar(
        vec![fixed("bay", 4.0)],
        vec![row("bays", vec![many("bay")])],
    );
    g.tiers = vec![tier("ground", 3.0, TierCount::Fill, &["bays"])];
    let edge = FacadeEdge::along("e", [2.0, 3.0], [2.0, -5.0], 0.0);
    assert!((edge.yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
    assert!((edge.length - 8.0).abs() < 1e-15);
    let edges = BTreeMap::from([("ground".to_owned(), vec![edge])]);
    let placements = g.place(&edges, 2).expect("fits");
    assert_eq!(placements.len(), 4, "two bays in each of two bands");
    let second = placements
        .iter()
        .find(|p| p.tier.band == 1 && p.slot.index == 1)
        .expect("band 1, bay 1");
    let at = second.pose.translation;
    assert!(at.abs_diff_eq(DVec3::new(2.0, 3.0, -1.0), 1e-12), "{at}");
    let inward = second.pose.rotation * DVec3::Z;
    assert!(inward.abs_diff_eq(DVec3::X, 1e-12), "module +Z is {inward}");
    let along = second.pose.rotation * DVec3::X;
    assert!(
        along.abs_diff_eq(DVec3::NEG_Z, 1e-12),
        "module +X is {along}"
    );
}

#[test]
fn a_grammar_round_trips_through_ron() {
    let mut street = row(
        "street",
        vec![
            one("corner"),
            Term::Repeat {
                module: "bay".into(),
                min: 1,
                max: Some(6),
            },
            one("corner"),
        ],
    );
    street.symmetric = true;
    let mut g = grammar(
        vec![stretch("corner", 0.5, None), fixed("bay", 2.7)],
        vec![street],
    );
    let mut ground = tier("ground", 3.0, TierCount::Once, &["street"]);
    ground
        .rows
        .by_edge
        .insert("e0".into(), vec!["street".into()]);
    g.tiers = vec![ground, tier("upper", 3.0, TierCount::Fill, &["street"])];
    let text = ron::to_string(&g).expect("serialises");
    let back: FacadeGrammar = ron::from_str(&text).expect("reads back");
    assert_eq!(back, g);

    let mut unknown = g.clone();
    unknown.rows[0].terms[1] = many("door");
    let error = unknown.validate().expect_err("no module door");
    assert_eq!(error.path, "facade.rows[street].terms[1]");
    let text = ron::to_string(&unknown).expect("serialises");
    let read: FacadeGrammar = ron::from_str(&text).expect("reads; validation is separate");
    assert_eq!(
        read.resolve_row("street", 10.0).expect_err("refused").path,
        "facade.rows[street].terms[1]"
    );
}
