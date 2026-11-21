//! The reference dress rules: what each piece of furniture gets put on it.
//!
//! A rule names a catalogue item, one of its sockets (or every socket with a prefix) and an
//! arrangement of roles; a kit makes the roles a style. The village rules dress the
//! household catalogue: books along every bookcase shelf, a place setting at every seat of
//! a table, an open book and a stack on a study desk, a stack on a chest whose lid is fixed,
//! cups along a dresser's rack. The sci-fi rules name the kit's furniture, for a game that
//! furnishes its hab with a catalogue of its own; the showcase's own sci-fi rooms are placed
//! by hand and dressed with [`ashlar_things::on_surface`].
//!
//! A house that looks lived in needs more than its furniture's tops. The populate rules add
//! the rest, each for a household: [`surface_rules`] put a kettle on the range and a pot on
//! the crane, [`floor_rules`] stand sacks in the kitchen's corner and a stool by the hearth,
//! [`wall_rules`] hang a shelf, a rail of utensils and pictures, and [`content_rules`] fill
//! what those placed: crocks on the shelf, loaves in the basket, cloaks on the pegs. Each rule
//! carries a [`When`], so the baker's kitchen has its flour sacks, the weaver's living room
//! its wheel and the untidy smallholder's floor its clutter. [`household_kit`] gives a poor
//! house wooden cups and iron candlesticks.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use ashlar::furnish::RoomKind;
use ashlar_things::{
    Anchor, Arrangement, ContentRule, DressRule, FloorRule, Household, Kit, Occupation, Over,
    ParamRange, Placement, Ruled, SettingItem, Side2, SillRule, Value, WallRule, When, select,
};

use super::Style;

/// The household occupations the village draws from, with their wealth and tidiness ranges
/// and weights.
pub const OCCUPATIONS: [Occupation; 7] = [
    occupation("baker", 1.0, [0.5, 0.7], [0.6, 0.8]),
    occupation("weaver", 1.0, [0.4, 0.6], [0.4, 0.6]),
    occupation("smallholder", 2.0, [0.1, 0.3], [0.2, 0.4]),
    occupation("clerk", 0.5, [0.7, 0.9], [0.8, 0.95]),
    occupation("smith", 1.0, [0.4, 0.6], [0.3, 0.5]),
    occupation("woodcutter", 1.0, [0.2, 0.4], [0.3, 0.5]),
    occupation("miller", 0.5, [0.5, 0.7], [0.5, 0.7]),
];

const fn occupation(
    id: &'static str,
    weight: f64,
    wealth: [f64; 2],
    tidiness: [f64; 2],
) -> Occupation {
    Occupation {
        id,
        weight,
        wealth,
        tidiness,
    }
}

/// Roles and their weights, as the arrangements take them.
fn weighted(roles: &[(&str, f64)]) -> Vec<(String, f64)> {
    roles
        .iter()
        .map(|(role, w)| ((*role).to_owned(), *w))
        .collect()
}

/// Things spread no closer than `spacing`.
fn scatter(roles: &[(&str, f64)], count: [u32; 2], spacing: f64) -> Arrangement {
    Arrangement::Scatter {
        roles: weighted(roles),
        count,
        spacing,
    }
}

/// One thing, turned up to `turn`.
fn single(role: &str, turn: f64) -> Arrangement {
    Arrangement::Single {
        role: role.into(),
        state: BTreeMap::new(),
        turn,
    }
}

/// A chest on the floor, its lid nailed shut and so a surface: an open chest stood against
/// a wall read as a box with its lid up.
fn shut_chest() -> Arrangement {
    Arrangement::Single {
        role: "chest".into(),
        state: BTreeMap::from([("lid".to_owned(), "fixed".to_owned())]),
        turn: 0.05,
    }
}

/// A pile of `layers`, each thing resting on at least 60 % of what is under it.
fn pile(roles: &[(&str, f64)], count: [u32; 2], layers: u32) -> Arrangement {
    Arrangement::Pile {
        roles: weighted(roles),
        count,
        layers,
        support: 0.6,
        gap: [0.01, 0.04],
    }
}

/// Things leant on the wall, tipped back by `angle`.
fn lean(roles: &[(&str, f64)], count: [u32; 2], angle: [f64; 2]) -> Arrangement {
    Arrangement::Lean {
        roles: weighted(roles),
        count,
        angle,
        gap: [0.02, 0.08],
    }
}

/// A thing on each hook named `{hooks}{n}`, each used at `chance`.
fn hang(roles: &[(&str, f64)], hooks: &str, chance: f64) -> Arrangement {
    Arrangement::Hang {
        roles: weighted(roles),
        hooks: hooks.into(),
        chance,
    }
}

/// Small things packed in a container, heaped or not.
fn fill(roles: &[(&str, f64)], count: [u32; 2], heap: bool) -> Arrangement {
    Arrangement::Fill {
        roles: weighted(roles),
        count,
        heap,
    }
}

/// When a rule holds for these occupations alone.
fn only(occupations: &[&str]) -> When {
    When {
        occupations: occupations.iter().map(|o| (*o).to_owned()).collect(),
        ..When::always()
    }
}

/// When a rule holds for every occupation but these: the village's others.
fn but(occupations: &[&str]) -> When {
    only(
        &OCCUPATIONS
            .iter()
            .map(|o| o.id)
            .filter(|id| !occupations.contains(id))
            .collect::<Vec<_>>(),
    )
}

/// When a rule holds for a household this well off, both ends included.
fn wealth(range: [f64; 2]) -> When {
    When {
        wealth: range,
        ..When::always()
    }
}

/// When a rule holds for a household this tidy, both ends included.
fn tidiness(range: [f64; 2]) -> When {
    When {
        tidiness: range,
        ..When::always()
    }
}

/// `rule` for every household.
fn always<R>(rule: R) -> Ruled<R> {
    Ruled {
        rule,
        when: When::always(),
    }
}

/// `rule` when `when` holds.
fn when<R>(rule: R, when: When) -> Ruled<R> {
    Ruled { rule, when }
}

/// Each rule of `ruled`, and after it the copies `again` asks for, `{id}-2`, `{id}-3`: a floor
/// or wall rule dresses one strip of a room, so a room with three bare walls takes three rules
/// to dress them. Each copy draws from its own stream, as any rule does.
fn again<R: Clone>(
    ruled: impl IntoIterator<Item = Ruled<R>>,
    again: &[(&str, u32)],
    id: fn(&mut R) -> &mut String,
) -> Vec<Ruled<R>> {
    let mut out = Vec::new();
    for each in ruled {
        let mut each = each;
        let base = id(&mut each.rule).clone();
        let copies = again
            .iter()
            .find(|(name, _)| *name == base)
            .map_or(0, |(_, n)| *n);
        out.push(each.clone());
        for k in 0..copies {
            let mut copy = each.clone();
            *id(&mut copy.rule) = format!("{base}-{}", k + 2);
            out.push(copy);
        }
    }
    out
}

/// The surface rules for a household: [`rules()`] for the style, and for the village the
/// populate rules on the household catalogue's new sockets. The household decides nothing
/// here yet; the argument keeps the rules' signatures alike.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the village's surface rules, one table"
)]
pub fn surface_rules(style: Style, household: &Household) -> Vec<DressRule> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store};
    let mut out = rules(style);
    if style != Style::Village {
        return out;
    }
    let rule = |id: &str, host: &str, socket: &str, rooms: &[RoomKind], arrangement, chance| {
        always(DressRule {
            id: id.into(),
            host: host.into(),
            socket: socket.into(),
            rooms: rooms.to_vec(),
            arrangement,
            chance,
        })
    };
    let ruled = [
        rule(
            "dresser-ware",
            "dresser",
            "shelf-",
            &[Kitchen],
            scatter(
                &[("crock", 3.0), ("jug", 1.0), ("bowl", 2.0), ("bottle", 1.0)],
                [2, 4],
                0.16,
            ),
            0.8,
        ),
        rule(
            "dresser-counter",
            "dresser",
            "counter",
            &[Kitchen],
            scatter(&[("crock", 2.0), ("jug", 1.0), ("bowl", 1.0)], [1, 3], 0.2),
            0.7,
        ),
        rule(
            "mantel-ware",
            "hearth",
            "mantel",
            &[Living],
            scatter(
                &[("candlestick", 2.0), ("crock", 1.0), ("jug", 1.0)],
                [2, 4],
                0.22,
            ),
            0.9,
        ),
        rule(
            "hearth-pot",
            "hearth",
            "hook-",
            &[Living],
            hang(&[("cauldron", 1.0)], "hook-", 1.0),
            0.9,
        ),
        rule(
            "range-kettle",
            "range",
            "top",
            &[Kitchen],
            single("kettle", 0.3),
            0.8,
        ),
        rule(
            "worktable-board",
            "worktable",
            "top",
            &[Kitchen],
            single("board", 0.15),
            1.0,
        ),
        // A cheese is wider than a bread board, so it has the worktable's top beside the board.
        rule(
            "worktable-cheese",
            "worktable",
            "top",
            &[Kitchen],
            single("cheese", 0.4),
            0.6,
        ),
        rule(
            "worktable-under",
            "worktable",
            "under",
            &[Kitchen],
            scatter(
                &[("basket", 2.0), ("crock", 2.0), ("bucket", 1.0)],
                [1, 3],
                0.36,
            ),
            0.8,
        ),
        rule(
            "pegs-garments",
            "bench-pegs",
            "peg-",
            &[Hall],
            hang(&[("cloak", 1.0), ("hat", 1.0)], "peg-", 0.5),
            1.0,
        ),
        rule(
            "wardrobe-top",
            "wardrobe",
            "top",
            &[Bedroom],
            scatter(&[("basket", 1.0), ("crate", 1.0)], [1, 2], 0.4),
            0.5,
        ),
        rule(
            "washstand-jug",
            "washstand",
            "top",
            &[Bath],
            single("jug", 0.4),
            0.6,
        ),
        rule(
            "bedroom-washstand-jug",
            "bedroom-washstand",
            "top",
            &[Bedroom],
            single("jug", 0.4),
            0.6,
        ),
        rule(
            "barrel-top",
            "barrels",
            "top",
            &[Kitchen, Store],
            single("jug", 0.5),
            0.5,
        ),
        // The shelf over the range is the kitchen's mantel: a row of jars, then the rest.
        rule(
            "range-jars",
            "range",
            "shelf",
            &[Kitchen],
            Arrangement::Row {
                role: "jar".into(),
                fill: [0.3, 0.5],
                gap: [0.03, 0.08],
                lean: 0.0,
                lying: 0.0,
            },
            1.0,
        ),
        rule(
            "range-shelf",
            "range",
            "shelf",
            &[Kitchen],
            scatter(
                &[
                    ("crock", 2.0),
                    ("jar", 2.0),
                    ("jug", 1.0),
                    ("candlestick", 1.0),
                    ("bottle", 1.0),
                ],
                [2, 4],
                0.17,
            ),
            1.0,
        ),
        rule(
            "dresser-top",
            "dresser",
            "top",
            &[Kitchen],
            scatter(
                &[("crock", 2.0), ("basket", 1.0), ("jar", 1.0)],
                [1, 3],
                0.3,
            ),
            0.9,
        ),
    ];
    out.extend(select(&ruled, household));
    out
}

/// The floor rules for a household: what stands on a room's floor once the furniture is in.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the village's floor rules, one table"
)]
pub fn floor_rules(style: Style, household: &Household) -> Vec<FloorRule> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
    if style != Style::Village {
        return Vec::new();
    }
    let rule = |id: &str, rooms: &[RoomKind], anchor, depth, arrangement, chance| FloorRule {
        id: id.into(),
        rooms: rooms.to_vec(),
        anchor,
        depth,
        arrangement,
        chance,
    };
    let wall = |min: f64| Anchor::Wall { min };
    let beside = |item: &str, side: Side2, gap: f64| Anchor::Beside {
        item: item.into(),
        side,
        gap,
    };
    let angle = [0.15, 0.30];
    let under = |item: &str, front: f64| Anchor::Under {
        item: item.into(),
        front,
    };
    // Rugs go down first, so what stands on the floor later keeps off them. The weaver's wheel
    // and baskets are what says who lives here: they go before the cupboard and the stools
    // take the living room's wall. The kitchen's sacks stand against a free run of wall, not in
    // a corner: a generated kitchen's corners are its range's, its dresser's and its doors'.
    // The baker's flour stands upright along the kitchen's and the store's wall, where a pile
    // lays a sack on its side and so fits one. A thing lower than the sills may stand under a
    // window, so a basket or a sack takes the floor there that a cupboard may not.
    let ruled = [
        when(
            rule(
                "table-rug",
                &[Living, Kitchen],
                under("table-set", 0.0),
                0.35,
                single("table-rug", 0.05),
                1.0,
            ),
            wealth([0.3, 1.0]),
        ),
        when(
            rule(
                "bed-rug",
                &[Bedroom],
                under("bed", 1.0),
                0.45,
                single("bed-rug", 0.08),
                1.0,
            ),
            wealth([0.3, 1.0]),
        ),
        when(
            rule(
                "desk-rug",
                &[Study],
                under("desk", 1.0),
                0.5,
                single("mat", 0.05),
                1.0,
            ),
            wealth([0.4, 1.0]),
        ),
        always(rule(
            "bath-mat",
            &[Bath],
            under("tub", 1.0),
            0.4,
            single("mat", 0.1),
            0.6,
        )),
        when(
            rule(
                "weaver-wheel",
                &[Living],
                wall(1.0),
                0.5,
                single("spinning-wheel", 0.2),
                1.0,
            ),
            only(&["weaver"]),
        ),
        when(
            rule(
                "weaver-baskets",
                &[Living, Store],
                wall(0.5),
                0.5,
                scatter(&[("basket", 1.0)], [2, 4], 0.42),
                1.0,
            ),
            only(&["weaver"]),
        ),
        always(rule(
            "hearth-irons",
            &[Living],
            beside("hearth", Side2::Left, 0.10),
            0.4,
            single("fire-irons", 0.2),
            1.0,
        )),
        always(rule(
            "hearth-logs",
            &[Living],
            beside("hearth", Side2::Right, 0.10),
            0.6,
            single("log-basket", 0.2),
            1.0,
        )),
        // Every fire has its firewood: the range's basket of logs beside it.
        always(rule(
            "range-logs",
            &[Kitchen],
            beside("range", Side2::Either, 0.06),
            0.62,
            single("log-basket", 0.2),
            1.0,
        )),
        when(
            rule(
                "kitchen-sacks",
                &[Kitchen, Store],
                wall(0.5),
                0.45,
                scatter(&[("sack", 1.0)], [3, 6], 0.34),
                1.0,
            ),
            only(&["baker"]),
        ),
        when(
            rule(
                "kitchen-sacks",
                &[Kitchen],
                wall(0.5),
                0.6,
                pile(&[("sack", 1.0)], [1, 3], 2),
                1.0,
            ),
            but(&["baker"]),
        ),
        when(
            rule(
                "kitchen-churn",
                &[Kitchen],
                wall(0.4),
                0.45,
                single("churn", 0.3),
                1.0,
            ),
            wealth([0.2, 1.0]),
        ),
        always(rule(
            "kitchen-cupboard",
            &[Kitchen, Living],
            wall(1.2),
            0.5,
            single("cupboard", 0.0),
            0.8,
        )),
        always(rule(
            "kitchen-stool",
            &[Kitchen],
            beside("worktable", Side2::Either, 0.10),
            0.4,
            single("stool", 0.4),
            1.0,
        )),
        always(rule(
            "kitchen-floor",
            &[Kitchen],
            wall(0.5),
            0.45,
            scatter(
                &[
                    ("basket", 2.0),
                    ("crock", 2.0),
                    ("jar", 1.0),
                    ("bucket", 1.0),
                ],
                [2, 4],
                0.36,
            ),
            1.0,
        )),
        always(rule(
            "kitchen-keg",
            &[Kitchen, Store],
            wall(0.6),
            0.6,
            scatter(&[("keg", 2.0), ("barrel", 1.0)], [1, 2], 0.62),
            0.7,
        )),
        always(rule(
            "corner-broom",
            &[Kitchen, Hall, Store],
            Anchor::Corner,
            0.3,
            lean(&[("broom", 1.0)], [1, 1], angle),
            1.0,
        )),
        always(rule(
            "living-stool",
            &[Living],
            beside("hearth", Side2::Either, 0.5),
            0.4,
            single("stool", 0.4),
            1.0,
        )),
        always(rule(
            "living-basket",
            &[Living],
            wall(0.5),
            0.5,
            scatter(&[("basket", 2.0), ("log-basket", 1.0)], [1, 2], 0.5),
            1.0,
        )),
        always(rule(
            "window-bench",
            &[Living, Hall],
            wall(1.1),
            0.45,
            single("bench", 0.05),
            1.0,
        )),
        always(rule(
            "hall-basket",
            &[Hall],
            wall(0.45),
            0.45,
            scatter(
                &[("basket", 1.0), ("bucket", 1.0), ("crate", 1.0)],
                [1, 2],
                0.45,
            ),
            1.0,
        )),
        always(rule(
            "store-sacks",
            &[Store],
            wall(1.0),
            0.6,
            pile(&[("sack", 1.0)], [2, 6], 2),
            1.0,
        )),
        always(rule(
            "store-crates",
            &[Store],
            wall(0.8),
            0.65,
            pile(&[("crate", 1.0)], [1, 3], 2),
            1.0,
        )),
        always(rule(
            "store-crocks",
            &[Store],
            wall(0.5),
            0.35,
            scatter(
                &[("crock", 3.0), ("jar", 2.0), ("bottle", 1.0)],
                [2, 5],
                0.2,
            ),
            1.0,
        )),
        when(
            rule(
                "store-tools",
                &[Store],
                wall(0.6),
                0.3,
                lean(
                    &[
                        ("spade", 1.0),
                        ("garden-fork", 1.0),
                        ("rake", 1.0),
                        ("broom", 1.0),
                    ],
                    [2, 4],
                    angle,
                ),
                1.0,
            ),
            only(&["smallholder"]),
        ),
        when(
            rule(
                "store-tools",
                &[Store],
                wall(0.6),
                0.3,
                lean(
                    &[
                        ("spade", 1.0),
                        ("garden-fork", 1.0),
                        ("rake", 1.0),
                        ("broom", 1.0),
                    ],
                    [2, 4],
                    angle,
                ),
                0.6,
            ),
            but(&["smallholder"]),
        ),
        always(rule(
            "store-ladder",
            &[Store],
            wall(0.6),
            0.6,
            lean(&[("ladder", 1.0)], [1, 1], [0.15, 0.25]),
            0.8,
        )),
        always(rule(
            "store-baskets",
            &[Store],
            wall(0.45),
            0.45,
            scatter(&[("basket", 2.0), ("bucket", 1.0)], [1, 3], 0.42),
            1.0,
        )),
        always(rule(
            "bed-stool",
            &[Bedroom],
            beside("bed", Side2::Either, 0.10),
            0.4,
            single("stool", 0.4),
            1.0,
        )),
        always(rule(
            "bed-basket",
            &[Bedroom, Bath],
            wall(0.45),
            0.45,
            scatter(&[("basket", 1.0)], [1, 1], 0.45),
            1.0,
        )),
        always(rule(
            "bath-bucket",
            &[Bath],
            beside("tub", Side2::Either, 0.10),
            0.35,
            single("bucket", 0.4),
            0.9,
        )),
        always(rule(
            "bath-stool",
            &[Bath],
            wall(0.45),
            0.4,
            single("stool", 0.3),
            1.0,
        )),
        always(rule(
            "room-floor",
            &[Living, Hall],
            wall(0.5),
            0.5,
            scatter(
                &[("basket", 2.0), ("keg", 1.0), ("log-basket", 1.0)],
                [1, 2],
                0.5,
            ),
            0.9,
        )),
        always(rule(
            "study-chest",
            &[Study],
            wall(1.0),
            0.55,
            shut_chest(),
            1.0,
        )),
        always(rule(
            "study-books",
            &[Study],
            wall(0.4),
            0.35,
            Arrangement::Stack {
                role: "book".into(),
                count: [2, 5],
                skew: 0.3,
            },
            0.8,
        )),
        when(
            rule(
                "untidy",
                &[Kitchen, Hall, Store, Living],
                wall(0.5),
                0.45,
                scatter(
                    &[
                        ("basket", 1.0),
                        ("bucket", 1.0),
                        ("crock", 1.0),
                        ("sack", 1.0),
                        ("crate", 1.0),
                    ],
                    [2, 4],
                    0.4,
                ),
                1.0,
            ),
            tidiness([0.0, 0.4]),
        ),
        when(
            rule(
                "untidy-pile",
                &[Kitchen, Store, Bedroom],
                wall(0.8),
                0.6,
                pile(&[("sack", 2.0), ("crate", 1.0)], [2, 4], 2),
                1.0,
            ),
            tidiness([0.0, 0.4]),
        ),
    ];
    let ruled = again(
        ruled,
        &[
            ("kitchen-floor", 3),
            ("living-basket", 2),
            ("hall-basket", 2),
            ("store-baskets", 2),
            ("study-books", 1),
            ("room-floor", 1),
            ("store-sacks", 2),
            ("untidy", 2),
        ],
        |rule: &mut FloorRule| &mut rule.id,
    );
    select(&ruled, household)
}

/// A row of the wall rules' table.
#[allow(clippy::too_many_arguments, reason = "a row of the wall rules' table")]
fn wall_rule(
    id: &str,
    rooms: &[RoomKind],
    base: [f64; 2],
    band: f64,
    depth: f64,
    over: Over,
    arrangement: Arrangement,
    chance: f64,
) -> WallRule {
    WallRule {
        id: id.into(),
        rooms: rooms.to_vec(),
        base,
        band,
        depth,
        over,
        arrangement,
        chance,
    }
}

/// The wall rules for a household: shelves, rails, strings of onions, pictures and pegs on
/// free wall, clear of windows and doors.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the village's wall rules, one table")]
pub fn wall_rules(style: Style, household: &Household) -> Vec<WallRule> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
    if style != Style::Village {
        return Vec::new();
    }
    let row = |role: &str, fill: [f64; 2], gap: [f64; 2]| Arrangement::Row {
        role: role.into(),
        fill,
        gap,
        lean: 0.0,
        lying: 0.0,
    };
    // A rule dresses one span a room, so a second shelf or a second string of herbs is a rule
    // of its own. The kitchen's go first: its wall is the scarcest.
    let ruled = [
        always(wall_rule(
            "kitchen-shelf",
            &[Kitchen, Store],
            [1.35, 1.60],
            0.6,
            0.26,
            Over::Low(1.0),
            single("shelf", 0.0),
            0.95,
        )),
        always(wall_rule(
            "kitchen-rail",
            &[Kitchen],
            [1.20, 1.40],
            0.5,
            0.08,
            Over::Low(1.0),
            single("utensils", 0.0),
            0.7,
        )),
        always(wall_rule(
            "kitchen-hang",
            &[Kitchen, Store],
            [1.05, 1.30],
            0.9,
            0.14,
            Over::Low(0.95),
            scatter(&[("onions", 1.0), ("herbs", 2.0)], [2, 4], 0.2),
            0.95,
        )),
        always(wall_rule(
            "kitchen-shelf-2",
            &[Kitchen, Store],
            [1.40, 1.65],
            0.6,
            0.26,
            Over::Low(1.0),
            single("shelf", 0.0),
            0.9,
        )),
        always(wall_rule(
            "herbs-drying",
            &[Kitchen, Store],
            [1.10, 1.35],
            0.9,
            0.14,
            Over::Low(0.95),
            scatter(&[("herbs", 3.0), ("onions", 1.0)], [1, 3], 0.2),
            0.9,
        )),
        when(
            wall_rule(
                "wall-picture",
                &[Living, Hall, Study, Bedroom],
                [1.25, 1.50],
                0.6,
                0.06,
                Over::Low(1.1),
                row("picture", [0.2, 0.5], [0.25, 0.5]),
                1.0,
            ),
            wealth([0.3, 1.0]),
        ),
        when(
            wall_rule(
                "living-hanging",
                &[Living],
                [0.95, 1.10],
                1.4,
                0.08,
                Over::Bare,
                single("hanging", 0.0),
                0.85,
            ),
            wealth([0.5, 1.0]),
        ),
        always(wall_rule(
            "bed-pegs",
            &[Bedroom, Hall, Kitchen],
            [1.50, 1.60],
            0.5,
            0.12,
            Over::Low(0.6),
            single("peg-rail", 0.0),
            1.0,
        )),
        always(wall_rule(
            "living-shelf",
            &[Living, Study],
            [1.40, 1.60],
            0.6,
            0.24,
            Over::Low(1.0),
            single("shelf", 0.0),
            0.9,
        )),
        always(wall_rule(
            "room-shelf",
            &[Bedroom, Hall, Bath],
            [1.40, 1.60],
            0.6,
            0.24,
            Over::Low(1.0),
            single("shelf", 0.0),
            0.8,
        )),
        when(
            wall_rule(
                "wall-picture-small",
                &[Living, Hall, Bedroom, Study],
                [1.30, 1.55],
                0.6,
                0.06,
                Over::Low(1.1),
                row("picture", [0.15, 0.4], [0.3, 0.6]),
                0.8,
            ),
            wealth([0.5, 1.0]),
        ),
        when(
            wall_rule(
                "bed-hanging",
                &[Bedroom, Hall],
                [0.95, 1.15],
                1.3,
                0.08,
                Over::Bare,
                single("hanging", 0.0),
                0.7,
            ),
            wealth([0.5, 1.0]),
        ),
        always(wall_rule(
            "hall-pegs",
            &[Hall, Bath],
            [1.50, 1.60],
            0.5,
            0.12,
            Over::Low(0.6),
            single("peg-rail", 0.0),
            0.8,
        )),
        when(
            wall_rule(
                "store-rack",
                &[Store, Kitchen],
                [1.00, 1.10],
                0.9,
                0.20,
                Over::Low(0.5),
                single("tool-rack", 0.0),
                1.0,
            ),
            but(&["clerk"]),
        ),
    ];
    let ruled = again(
        ruled,
        &[
            ("herbs-drying", 1),
            ("wall-picture", 1),
            ("kitchen-shelf-2", 1),
            ("living-shelf", 1),
            ("bed-pegs", 1),
        ],
        |rule: &mut WallRule| &mut rule.id,
    );
    select(&ruled, household)
}

/// The sill rules for a household: what stands on the boards under the windows.
#[must_use]
pub fn sill_rules(style: Style, household: &Household) -> Vec<SillRule> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
    if style != Style::Village {
        return Vec::new();
    }
    let rule = |id: &str, rooms: &[RoomKind], arrangement, chance| SillRule {
        id: id.into(),
        rooms: rooms.to_vec(),
        arrangement,
        chance,
    };
    let ruled = [
        always(rule(
            "kitchen-sill",
            &[Kitchen, Store],
            scatter(
                &[("crock", 2.0), ("jar", 2.0), ("bottle", 1.0)],
                [1, 3],
                0.13,
            ),
            1.0,
        )),
        always(rule(
            "room-sill",
            &[Living, Bedroom, Study, Hall, Bath],
            scatter(
                &[("jar", 1.0), ("crock", 1.0), ("bottle", 1.0)],
                [1, 3],
                0.15,
            ),
            0.6,
        )),
    ];
    select(&ruled, household)
}

/// The content rules for a household: what goes on and in the things the other steps placed.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the village's content rules, one table"
)]
pub fn content_rules(style: Style, household: &Household) -> Vec<ContentRule> {
    use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
    if style != Style::Village {
        return Vec::new();
    }
    let rule = |id: &str, kind: &str, socket: &str, arrangement, chance| ContentRule {
        id: id.into(),
        kind: kind.into(),
        socket: socket.into(),
        rooms: Vec::new(),
        arrangement,
        chance,
    };
    let ruled = [
        // A shelf is a row of crocks along its back, then what else is kept there in front
        // and between: a scatter alone leaves a long shelf with two pots on it.
        always(ContentRule {
            rooms: vec![Kitchen, Store],
            ..rule(
                "shelf-crocks",
                "shelf",
                "top-",
                Arrangement::Row {
                    role: "crock".into(),
                    fill: [0.25, 0.5],
                    gap: [0.03, 0.1],
                    lean: 0.0,
                    lying: 0.0,
                },
                0.95,
            )
        }),
        always(ContentRule {
            rooms: vec![Kitchen, Store, Living, Bedroom, Hall, Bath],
            ..rule(
                "shelf-ware",
                "shelf",
                "top-",
                scatter(
                    &[
                        ("crock", 3.0),
                        ("jar", 2.0),
                        ("jug", 1.0),
                        ("bowl", 1.0),
                        ("bottle", 1.0),
                    ],
                    [1, 2],
                    0.13,
                ),
                1.0,
            )
        }),
        // Elsewhere a shelf holds books, and a jar or a bottle beside them: a row of books
        // is a fifth of a row of crocks to draw.
        always(ContentRule {
            rooms: vec![Study, Living, Bedroom, Hall, Bath],
            ..rule(
                "shelf-row-books",
                "shelf",
                "top-",
                Arrangement::Row {
                    role: "book".into(),
                    fill: [0.55, 0.9],
                    gap: [0.0005, 0.004],
                    lean: 0.5,
                    lying: 0.2,
                },
                1.0,
            )
        }),
        always(rule(
            "cupboard-top",
            "cupboard",
            "top",
            scatter(
                &[("basket", 1.0), ("crock", 2.0), ("jar", 1.0)],
                [1, 2],
                0.3,
            ),
            0.7,
        )),
        always(ContentRule {
            rooms: vec![Bedroom, Bath],
            ..rule(
                "stool-top",
                "stool",
                "top",
                scatter(
                    &[("candlestick", 2.0), ("jug", 1.0), ("book", 1.0)],
                    [1, 1],
                    0.2,
                ),
                0.7,
            )
        }),
        always(rule(
            "chest-lid",
            "chest",
            "lid-top",
            scatter(
                &[
                    ("basket", 1.0),
                    ("book", 1.0),
                    ("crock", 1.0),
                    ("candlestick", 1.0),
                ],
                [1, 2],
                0.3,
            ),
            0.8,
        )),
        always(rule(
            "keg-top",
            "barrel",
            "top",
            scatter(
                &[("crock", 1.0), ("jar", 1.0), ("basket", 1.0)],
                [1, 1],
                0.2,
            ),
            0.5,
        )),
        always(rule(
            "crate-top",
            "crate",
            "top",
            scatter(
                &[("crock", 1.0), ("jar", 1.0), ("basket", 1.0)],
                [1, 2],
                0.25,
            ),
            0.4,
        )),
        always(rule(
            "cupboard-ware",
            "cupboard",
            "shelf-",
            scatter(
                &[("crock", 1.0), ("bowl", 1.0), ("bottle", 1.0)],
                [2, 4],
                0.15,
            ),
            0.9,
        )),
        when(
            rule(
                "board-food",
                "board",
                "top",
                fill(&[("loaf", 1.0)], [1, 2], false),
                1.0,
            ),
            only(&["baker"]),
        ),
        when(
            rule(
                "board-food",
                "board",
                "top",
                fill(&[("loaf", 1.0)], [1, 2], false),
                0.7,
            ),
            but(&["baker"]),
        ),
        when(
            rule(
                "basket-food",
                "basket",
                "inside",
                fill(&[("loaf", 1.0)], [1, 4], true),
                1.0,
            ),
            only(&["baker"]),
        ),
        when(
            rule(
                "basket-food",
                "basket",
                "inside",
                fill(&[("loaf", 1.0)], [1, 4], true),
                0.4,
            ),
            but(&["baker"]),
        ),
        always(rule(
            "crate-bottles",
            "crate",
            "inside",
            fill(&[("bottle", 1.0)], [2, 6], false),
            0.5,
        )),
        always(rule(
            "pegs-cloaks",
            "peg-rail",
            "peg-",
            hang(&[("cloak", 1.0), ("hat", 1.0)], "peg-", 0.5),
            1.0,
        )),
        always(rule(
            "rack-tools",
            "tool-rack",
            "peg-",
            hang(
                &[
                    ("saw", 1.0),
                    ("sickle", 1.0),
                    ("hammer", 1.0),
                    ("hatchet", 1.0),
                    ("axe", 1.0),
                ],
                "peg-",
                0.8,
            ),
            1.0,
        )),
        always(rule(
            "stall-goods",
            "stall",
            "counter",
            fill(
                &[
                    ("loaf", 1.0),
                    ("cheese", 1.0),
                    ("crock", 1.0),
                    ("basket", 1.0),
                ],
                [4, 9],
                false,
            ),
            1.0,
        )),
        always(rule(
            "cart-load",
            "handcart",
            "bed",
            pile(&[("sack", 1.0), ("crate", 1.0), ("bale", 1.0)], [1, 4], 2),
            0.7,
        )),
    ];
    select(&ruled, household)
}

/// The kit for a household: [`super::kit`] for the style, with role params by wealth. Under a
/// wealth of 0.3 the cups, bowls and plates are turned wood; under 0.5 the candlesticks are
/// iron; under 0.6 the pictures' frames are dark; under 0.4 the crates are weathered.
#[must_use]
pub fn household_kit(style: Style, household: &Household) -> Kit {
    let mut kit = super::kit(style);
    if style != Style::Village {
        return kit;
    }
    let set = |name: &str, value: Value| BTreeMap::from([(name.to_owned(), value)]);
    let choice = |value: &str| Value::Choice(value.to_owned());
    let poorer = |under: f64| household.wealth < under;
    if poorer(0.3) {
        for role in ["cup", "bowl", "plate"] {
            kit = kit.role_params(role, set("ware", choice("wood")));
        }
    }
    if poorer(0.5) {
        kit = kit.role_params("candlestick", set("metal", choice("iron")));
    }
    if poorer(0.6) {
        kit = kit.role_params("picture", set("frame", choice("dark")));
    }
    // A crate the rules stand is one crate: a pile stacks them where it wants more.
    let mut crate_params = set("stack", Value::Int(1));
    if poorer(0.4) {
        crate_params.insert("weathered".into(), Value::Bool(true));
    }
    kit = kit.role_params("crate", crate_params);
    // Rugs at the sizes the floor rules lay them: under a table, at a bed's foot, a mat.
    let rug = |width: f64, depth: f64| {
        BTreeMap::from([
            ("width".to_owned(), Value::Float(width)),
            ("depth".to_owned(), Value::Float(depth)),
        ])
    };
    for (role, width, depth) in [
        ("table-rug", 2.0, 1.4),
        ("bed-rug", 1.5, 0.9),
        ("mat", 1.2, 0.8),
    ] {
        kit = kit
            .role(role, "village:rug")
            .role_params(role, rug(width, depth));
    }
    kit
}

/// Ask every placement `merged` says is merged for `detail = merged`, where its family takes
/// the param: a merged thing is drawn lighter, at the same footprint. `merged` is given the
/// placement and its family's kind.
pub fn merged_detail(
    placements: &mut [Placement],
    kit: &Kit,
    merged: &dyn Fn(&Placement, &str) -> bool,
) {
    for placement in placements {
        let Some(family) = kit.get(&placement.family) else {
            continue;
        };
        let takes = family.params().iter().any(|spec| {
            spec.name == "detail"
                && matches!(spec.range, ParamRange::Choice(names) if names.contains(&"merged"))
        });
        if takes && merged(placement, family.kind()) {
            placement
                .request
                .params
                .insert("detail".into(), Value::Choice("merged".into()));
        }
    }
}

/// A row of `role` along a shelf.
fn row(role: &str, fill: [f64; 2], lean: f64, lying: f64) -> Arrangement {
    Arrangement::Row {
        role: role.into(),
        fill,
        gap: [0.0005, 0.004],
        lean,
        lying,
    }
}

/// A place setting: a plate in front of the seat, a fork to the sitter's left, a knife and
/// spoon to the right, a cup above the knife; a jug and a bowl down the middle.
fn settings() -> Arrangement {
    let item = |role: &str, at: [f64; 2], turn: f64| SettingItem {
        role: role.into(),
        at,
        turn,
    };
    Arrangement::Settings {
        seat: "seat".into(),
        setting: vec![
            item("plate", [0.0, 0.17], 0.0),
            item("fork", [0.17, 0.16], FRAC_PI_2),
            item("knife", [-0.165, 0.16], FRAC_PI_2),
            item("spoon", [-0.2, 0.16], FRAC_PI_2),
            item("cup", [-0.2, 0.34], 0.0),
        ],
        centre: vec!["jug".into(), "bowl".into()],
    }
}

/// The reference rules of a style.
#[must_use]
pub fn rules(style: Style) -> Vec<DressRule> {
    use RoomKind::{Bedroom, Hall, Kitchen, Living, Store, Study};
    let rule =
        |id: &str, host: &str, socket: &str, rooms: &[RoomKind], arrangement, chance| DressRule {
            id: id.into(),
            host: host.into(),
            socket: socket.into(),
            rooms: rooms.to_vec(),
            arrangement,
            chance,
        };
    let open = BTreeMap::from([("state".to_owned(), "open".to_owned())]);
    match style {
        Style::Village => vec![
            rule(
                "shelf-books",
                "bookshelf",
                "shelf-",
                &[],
                row("book", [0.6, 0.95], 0.5, 0.15),
                1.0,
            ),
            rule(
                "table-settings",
                "table-set",
                "top",
                &[Kitchen, Living],
                settings(),
                1.0,
            ),
            rule(
                "desk-book",
                "desk",
                "top",
                &[Study],
                Arrangement::Single {
                    role: "book".into(),
                    state: open,
                    turn: 0.25,
                },
                1.0,
            ),
            rule(
                "desk-stack",
                "desk",
                "top",
                &[Study],
                Arrangement::Stack {
                    role: "book".into(),
                    count: [1, 4],
                    skew: 0.25,
                },
                0.7,
            ),
            rule(
                "chest-top",
                "chest",
                "lid-top",
                &[Hall, Bedroom, Store],
                Arrangement::Stack {
                    role: "book".into(),
                    count: [1, 3],
                    skew: 0.3,
                },
                0.5,
            ),
            rule(
                "dresser-cups",
                "dresser",
                "shelf-",
                &[Kitchen],
                row("cup", [0.3, 0.6], 0.0, 0.0),
                0.7,
            ),
        ],
        Style::Scifi => vec![
            rule(
                "shelf-cartridges",
                "shelving",
                "shelf-",
                &[],
                row("shelf-item", [0.5, 0.9], 0.3, 0.1),
                1.0,
            ),
            rule("table-settings", "table", "top", &[], settings(), 1.0),
            rule(
                "console-slate",
                "console",
                "top",
                &[],
                Arrangement::Single {
                    role: "book".into(),
                    state: BTreeMap::new(),
                    turn: 0.3,
                },
                1.0,
            ),
        ],
    }
}
