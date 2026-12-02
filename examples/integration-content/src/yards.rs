//! The houses' yards: each house's land behind and beside it, fenced with a
//! gate where its spur crosses the fence, and dressed by its household.
//!
//! A yard is a structure of its own, `{site}-yard`, placed by the house's
//! plot with no pad. It is built after the world is generated, so its fences
//! and its things stand on the graded ground and not on a flat plane: a
//! fence rakes up a slope or steps down it by its style, and a thing stands
//! 2 cm under the lowest of its footprint's corners. The house's own file does not
//! grow with its yard, and since a structure with no pad changes no terrain
//! and no scatter, adding the yards moves nothing else in the settlement.
//!
//! Each lot is a rectangle round the house in the house's plan frame, as far
//! out on each side as [`LOTS`] says. Its fence is one run a style, a style a
//! side, and its gates are hinges named `gate-{lot}-{n}`, so the game's door
//! rule opens them. What stands in it is [`yard_rules`] for its household,
//! and a shop sign over the street door of a house that trades.
use std::f64::consts::PI;

use anyhow::{Context, Result, bail};
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::world::PlacedWorldAsset;
use ashlar::{Building, Instance, Pose, ThingFile, ThingMeta};
use ashlar_showcase::things::{self, Style, rules};
use ashlar_things::{
    ApplyOptions, Arrangement, Disposition, Dressing, Exposure, Ground, Household, Kit, Lot,
    LotDoor, Opening, Placement, RunSpec, ThingClass, ThingRequest, Value, Way, YardAnchor,
    YardRule, YardZone, apply_with, boundary_run, build_run, by_hand, dress_lot, lay_run, overlaps,
};
use ashlar_world::{GeneratedWorld, ScatterClearing, WorldStructure};

use crate::houses::{self, FLOOR_ABOVE_PAD, House, THINGS_DIR};
use crate::settlement::{self, COTTAGE_DOOR, COTTAGE_DOORSTEP, COTTAGE_PLOT, Plot};

/// One lot as the settlement lays it out: the house it belongs to, how far
/// the parcel reaches past the house's walls on each side and the fence on
/// each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LotPlan {
    /// The house's site id, or `"timber-cottage"`.
    pub house: &'static str,
    /// The yard's structure id and asset key.
    pub id: &'static str,
    /// Metres past the house's walls, in its plan: front (`-Z`, the street
    /// door's side), back (`+Z`), west (`-X`) and east (`+X`).
    pub reach: [f64; 4],
    /// The run style of each side, front, east, back and west; `None`
    /// leaves the side open.
    pub fences: [Option<&'static str>; 4],
    /// Who keeps the yard, for the timber cottage, which has no household of
    /// its own; a house's is its site's.
    pub household: (&'static str, f64, f64),
}

const WATTLE: Option<&str> = Some("village:wattle");
const RAIL: Option<&str> = Some("village:post-and-rail");
const PICKET: Option<&str> = Some("village:picket");
const DRYSTONE: Option<&str> = Some("village:drystone");

/// The five lots: the four houses' and the timber cottage's.
///
/// The baker keeps a post-and-rail paddock; the clerk a white picket fence
/// to the street and rails behind; the smallholder and the timber cottage
/// wattle hurdles. The stone house's ground falls away to its east and
/// north, so a drystone wall holds it there, with a picket fence to the
/// street and wattle on the west. The timber cottage's front is open to its
/// spur.
pub const LOTS: [LotPlan; 5] = [
    LotPlan {
        house: "house-baker",
        id: "house-baker-yard",
        reach: [3.6, 11.0, 4.0, 4.0],
        fences: [RAIL, RAIL, RAIL, RAIL],
        household: ("baker", 0.6, 0.7),
    },
    LotPlan {
        house: "house-stone",
        id: "house-stone-yard",
        reach: [2.0, 5.0, 3.5, 3.5],
        fences: [PICKET, DRYSTONE, DRYSTONE, WATTLE],
        household: ("weaver", 0.55, 0.5),
    },
    LotPlan {
        house: "house-cottage",
        id: "house-cottage-yard",
        reach: [3.0, 4.0, 1.5, 3.5],
        fences: [WATTLE, WATTLE, WATTLE, WATTLE],
        household: ("smallholder", 0.2, 0.25),
    },
    LotPlan {
        house: "house-brick",
        id: "house-brick-yard",
        reach: [3.5, 9.0, 4.0, 4.0],
        fences: [PICKET, RAIL, RAIL, RAIL],
        household: ("clerk", 0.85, 0.9),
    },
    LotPlan {
        house: "timber-cottage",
        id: "cottage-yard",
        reach: [0.0, 8.5, 3.0, 3.0],
        fences: [None, WATTLE, WATTLE, WATTLE],
        household: ("woodcutter", 0.3, 0.45),
    },
];

/// The timber cottage's outer wall faces in its plan: 9.6 by 7 m inside
/// walls of 0.26 m.
const TIMBER_COTTAGE: [[f64; 2]; 2] = [[-0.26, -0.26], [9.86, 7.26]];
/// The timber cottage's eaves over its ground, metres.
const TIMBER_COTTAGE_EAVES: f64 = 5.92;

/// How high a walker reaches over what it stands on: its jump, its step and
/// a margin, metres.
pub const REACH: f64 = 0.95 + 0.40 + 0.25;
/// The most a spot's corners may differ for a thing to stand on it: 12 cm,
/// where the design's default is 8. The lots behind the baker's and the stone
/// house fall 10 to 15 cm a metre, and at 8 cm nothing deeper than half a
/// metre found a spot behind either. A thing stands 2 cm under its lowest
/// corner, so no corner floats and its highest is at most 14 cm in.
pub const SLACK: f64 = 0.12;
/// The slack a growing household's beds, hives and scarecrow take when no
/// ground within [`SLACK`] is left for them: the bed is terraced into the
/// slope, its high side as much as this in the ground.
pub const TERRACE: f64 = 0.25;
/// How wide a yard's gate is: a pair of leaves as wide as the spur's
/// paving and a little more, so the fence keeps off the cobbles either side.
pub const GATE: f64 = 2.8;
/// How far a way is kept clear past its own half width, metres.
pub const WAY_MARGIN: f64 = 0.5;
/// A tree, a rock or a log the scatter placed, kept clear as a disc this
/// wide in radius, metres.
pub const TRUNK: f64 = 0.8;
/// How far into a corner the second of two fence styles starts, so the two
/// do not stand a post in the same place.
const STYLE_GAP: f64 = 0.25;

/// A yard as the content step cooks it.
#[derive(Clone, Debug)]
pub struct Yard {
    /// Its plan.
    pub plan: LotPlan,
    /// The lot it was dressed over, in the house's plan frame.
    pub lot: Lot,
    /// The structure's pose in the world.
    pub pose: Pose,
    /// Its household.
    pub household: Household,
    /// The fence's runs, as laid.
    pub runs: Vec<RunSpec>,
    /// Every thing in it, before [`houses::slice_disposition`] chose how
    /// each is drawn.
    pub placements: Vec<Placement>,
    /// The fences and the merged things, with the loose things by
    /// reference.
    pub building: Building,
    /// The loose things' files, under [`THINGS_DIR`].
    pub things: Vec<ThingFile>,
}

/// The rules for a household's yard.
///
/// Every yard has a woodpile against its back wall, the baker's three
/// metres long, a lantern by the street door and a water butt at the side
/// of the house. Most have a chopping block, a barrel and a bucket, tools
/// leant on the back wall, crates and sacks along the back fence and a
/// washing line. The smallholder keeps a handcart, bales, hives, a trough, a
/// scarecrow and garden beds; the weaver garden beds and a full line; the
/// baker sacks and a handcart; the clerk planters at the front; and a
/// household of some means a bench by its door. What a household grows goes
/// first, so the block and the cart do not take its ground.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one table of a yard's rules, in the order they dress"
)]
pub fn yard_rules(household: &Household) -> Vec<YardRule> {
    let is = |occupation: &str| household.occupation == occupation;
    let rule = |id: &str, zone, anchor, depth, arrangement, chance| YardRule {
        id: id.into(),
        zone,
        anchor,
        depth,
        arrangement,
        chance,
    };
    let single = |role: &str| Arrangement::Single {
        role: role.into(),
        state: std::collections::BTreeMap::new(),
        turn: 0.0,
    };
    let weighted = |roles: &[(&str, f64)]| -> Vec<(String, f64)> {
        roles.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect()
    };
    let pile = |roles: &[(&str, f64)], count: [u32; 2]| Arrangement::Pile {
        roles: weighted(roles),
        count,
        layers: 2,
        support: 0.6,
        gap: [0.02, 0.06],
    };
    let growing = is("smallholder") || is("weaver");
    let mut out = vec![
        rule(
            "woodpile",
            YardZone::Back,
            YardAnchor::HouseWall { min: 1.4 },
            0.7,
            single("woodpile"),
            1.0,
        ),
        rule(
            "lantern",
            YardZone::Front,
            YardAnchor::HouseWall { min: 0.3 },
            0.3,
            single("lantern"),
            1.0,
        ),
    ];
    // What a household grows takes its ground first, before the block and
    // the cart take the open middle of the yard.
    if growing {
        out.push(rule(
            "garden-beds",
            YardZone::Back,
            YardAnchor::Boundary { min: 2.5 },
            1.3,
            Arrangement::Scatter {
                roles: weighted(&[("garden-bed", 1.0)]),
                count: [1, 3],
                spacing: 0.5,
            },
            1.0,
        ));
    }
    if is("smallholder") {
        out.push(rule(
            "scarecrow",
            YardZone::Back,
            YardAnchor::Open { clear: 1.0 },
            1.4,
            single("scarecrow"),
            1.0,
        ));
        out.push(rule(
            "hives",
            YardZone::Any,
            YardAnchor::Boundary { min: 1.5 },
            0.7,
            Arrangement::Scatter {
                roles: weighted(&[("beehive", 1.0)]),
                count: [2, 3],
                spacing: 0.5,
            },
            1.0,
        ));
        out.push(rule(
            "bales",
            YardZone::Back,
            YardAnchor::Boundary { min: 2.0 },
            1.0,
            pile(&[("bale", 1.0)], [3, 6]),
            1.0,
        ));
        out.push(rule(
            "trough",
            YardZone::Any,
            YardAnchor::Boundary { min: 1.6 },
            0.7,
            single("trough"),
            1.0,
        ));
    }
    if is("baker") {
        out.push(rule(
            "sacks",
            YardZone::Back,
            YardAnchor::HouseWall { min: 1.2 },
            0.8,
            pile(&[("sack", 1.0)], [2, 5]),
            1.0,
        ));
    }
    // Rain off the roof: a butt under the eaves at the side of the house.
    out.push(rule(
        "water-butt",
        YardZone::Side,
        YardAnchor::HouseWall { min: 0.8 },
        0.7,
        single("barrel"),
        1.0,
    ));
    out.push(rule(
        "barrel-bucket",
        YardZone::Back,
        YardAnchor::HouseWall { min: 1.0 },
        0.7,
        Arrangement::Scatter {
            roles: weighted(&[("barrel", 1.0), ("bucket", 1.0)]),
            count: [1, 2],
            spacing: 0.15,
        },
        1.0,
    ));
    out.push(rule(
        "tools",
        YardZone::Back,
        YardAnchor::HouseWall { min: 0.8 },
        0.45,
        Arrangement::Lean {
            roles: weighted(&[
                ("spade", 1.0),
                ("garden-fork", 1.0),
                ("rake", 1.0),
                ("broom", 1.0),
            ]),
            count: [2, 3],
            angle: [0.15, 0.3],
            gap: [0.05, 0.15],
        },
        1.0,
    ));
    out.push(rule(
        "chopping-block",
        YardZone::Back,
        YardAnchor::Open { clear: 0.8 },
        1.3,
        single("chopping-block"),
        1.0,
    ));
    out.push(rule(
        "crates",
        YardZone::Back,
        YardAnchor::Boundary { min: 1.2 },
        0.8,
        pile(&[("crate", 2.0), ("sack", 1.0)], [2, 4]),
        if is("clerk") { 0.4 } else { 1.0 },
    ));
    if is("smallholder") || is("baker") {
        out.push(rule(
            "handcart",
            YardZone::Any,
            YardAnchor::Open { clear: 0.6 },
            2.5,
            single("handcart"),
            1.0,
        ));
    }
    let washing = if is("weaver") { 1.0 } else { 0.7 };
    out.push(rule(
        "washing",
        YardZone::Back,
        YardAnchor::Boundary { min: 4.0 },
        1.6,
        single("washing-line"),
        washing,
    ));
    if !growing {
        out.push(rule(
            "garden-beds",
            YardZone::Back,
            YardAnchor::Boundary { min: 2.5 },
            1.3,
            Arrangement::Scatter {
                roles: weighted(&[("garden-bed", 1.0)]),
                count: [1, 2],
                spacing: 0.5,
            },
            0.6,
        ));
    }
    if is("clerk") {
        out.push(rule(
            "planters",
            YardZone::Front,
            YardAnchor::HouseWall { min: 1.0 },
            0.4,
            Arrangement::Scatter {
                roles: weighted(&[("planter", 1.0)]),
                count: [1, 2],
                spacing: 0.5,
            },
            1.0,
        ));
    }
    if household.wealth >= 0.4 {
        out.push(rule(
            "bench",
            YardZone::Front,
            YardAnchor::HouseWall { min: 1.6 },
            0.5,
            single("bench"),
            1.0,
        ));
    }
    out
}

/// The rules a yard tries under the house's ground-floor windows once the
/// others have stood: things lower than a sill, which the ground there takes
/// where a woodpile or a cart may not. A bench by the back door, planters,
/// a bucket and a basket.
#[must_use]
pub fn under_window_rules(household: &Household) -> Vec<YardRule> {
    let single = |role: &str| Arrangement::Single {
        role: role.into(),
        state: std::collections::BTreeMap::new(),
        turn: 0.0,
    };
    let rule = |id: &str, zone, depth, arrangement| YardRule {
        id: id.into(),
        zone,
        anchor: YardAnchor::HouseWall { min: 0.6 },
        depth,
        arrangement,
        chance: 1.0,
    };
    let mut out = Vec::new();
    if household.wealth >= 0.3 {
        out.push(rule("back-bench", YardZone::Back, 0.5, single("bench")));
    }
    out.push(rule(
        "window-planters",
        YardZone::Back,
        0.4,
        Arrangement::Scatter {
            roles: vec![("planter".into(), 1.0)],
            count: [1, 2],
            spacing: 0.9,
        },
    ));
    out.push(rule("side-planter", YardZone::Side, 0.4, single("planter")));
    out.push(rule(
        "back-clutter",
        YardZone::Back,
        0.5,
        Arrangement::Scatter {
            roles: vec![
                ("bucket".into(), 1.0),
                ("basket".into(), 1.0),
                ("keg".into(), 1.0),
            ],
            count: [1, 3],
            spacing: 0.45,
        },
    ));
    out
}

/// The rules [`yard`] tries again, in order, for a rule that placed nothing
/// on its first try. A rule that stands off the house tries against the
/// house's wall in its own zone, then beside the house: the house's pad
/// levels the ground there, where a sloping lot's boundary or open ground
/// tips a pile or a garden bed past the slack. A rule against the back wall
/// tries beside the house, then along the back fence: windows take most of
/// a back wall, and nothing stands in front of one. Last, a rule off the
/// house tries any open ground in the lot.
#[must_use]
pub fn fallbacks(household: &Household) -> Vec<YardRule> {
    let rules = yard_rules(household);
    let moved = |rule: &YardRule, zone, anchor| YardRule {
        zone,
        anchor,
        depth: rule.depth.max(1.0),
        ..rule.clone()
    };
    let mut out = Vec::new();
    for pass in 0..3 {
        for rule in &rules {
            let wall = YardAnchor::HouseWall { min: 1.0 };
            let open = YardAnchor::Open { clear: 0.6 };
            match (&rule.anchor, rule.zone, pass) {
                (YardAnchor::HouseWall { .. }, _, 2) | (_, YardZone::Front, 2) => {}
                (_, _, 2) => out.push(YardRule {
                    // A square of open ground the longest thing fits in.
                    depth: if rule.id == "washing" {
                        4.2
                    } else {
                        rule.depth.max(2.5)
                    },
                    ..moved(rule, YardZone::Any, open)
                }),
                (YardAnchor::HouseWall { .. }, YardZone::Back, 0) => {
                    out.push(moved(rule, YardZone::Side, rule.anchor.clone()));
                }
                (YardAnchor::HouseWall { min }, YardZone::Back, _) => out.push(moved(
                    rule,
                    YardZone::Back,
                    YardAnchor::Boundary { min: *min },
                )),
                (YardAnchor::HouseWall { .. }, ..) => {}
                (_, zone, 0) => out.push(moved(rule, zone, wall)),
                (_, YardZone::Back, _) => out.push(moved(rule, YardZone::Side, wall)),
                _ => {}
            }
        }
    }
    out
}

/// The kit a yard is dressed from: the household's, with the baker's long
/// woodpile, the clerk's small planters and a short line of washing, full
/// for the weaver.
#[must_use]
pub fn yard_kit(household: &Household) -> Kit {
    let mut kit = rules::household_kit(Style::Village, household);
    let set = |pairs: &[(&str, Value)]| -> std::collections::BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    };
    kit = kit.role_params(
        "planter",
        set(&[("length", Value::Float(0.8)), ("width", Value::Float(0.3))]),
    );
    if household.occupation == "baker" {
        kit = kit.role_params("woodpile", set(&[("length", Value::Float(2.4))]));
    }
    // A line of 3.5 m: along a yard's back fence the ground seldom falls
    // more than the slack over that, where a longer line's posts would not
    // both stand on it.
    let pieces = if household.occupation == "weaver" {
        5
    } else {
        3
    };
    kit = kit.role_params(
        "washing-line",
        set(&[("span", Value::Float(3.5)), ("pieces", Value::Int(pieces))]),
    );
    kit
}

/// The trade a house's shop sign shows, by its occupation, if it has one.
#[must_use]
pub fn trade(occupation: &str) -> Option<&'static str> {
    match occupation {
        "baker" => Some("loaf"),
        "weaver" => Some("shuttle"),
        "clerk" => Some("quill"),
        _ => None,
    }
}

/// The structure a lot is cooked as: placed by its house's plot, with no
/// pad.
///
/// # Errors
///
/// No house has the lot's id.
pub fn structure(plan: &LotPlan) -> Result<WorldStructure> {
    Ok(plot_of(plan)?.structure(plan.id, plan.id))
}

/// The plot a lot's house stands on.
fn plot_of(plan: &LotPlan) -> Result<Plot> {
    if plan.house == "timber-cottage" {
        Ok(COTTAGE_PLOT)
    } else {
        houses::plot(&houses::site(plan.house)?)
    }
}

/// Where the generated world placed the structure `id`.
///
/// # Errors
///
/// The world has no structure of that id.
pub fn placed(world: &GeneratedWorld, id: &str) -> Result<Pose> {
    world
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.structures)
        .find(|placed| placed.id == id)
        .map(PlacedWorldAsset::pose)
        .with_context(|| format!("the world places no {id}"))
}

/// A point of the world in the plan frame of a structure at `pose`.
#[must_use]
pub fn to_plan(pose: Pose, [x, z]: [f64; 2]) -> [f64; 2] {
    let local = pose
        .inverse()
        .transform_point(DVec3::new(x, pose.translation.y, z));
    [local.x, local.z]
}

/// A point of a structure's plan at `pose` in the world.
#[must_use]
pub fn to_world(pose: Pose, [x, z]: [f64; 2]) -> [f64; 2] {
    let at = pose.transform_point(DVec3::new(x, 0.0, z));
    [at.x, at.z]
}

/// The ground under a structure at `pose`, in its own frame: its height at
/// plan `(x, z)` over the structure's origin.
pub fn ground_of(world: &GeneratedWorld, pose: Pose) -> impl Fn(f64, f64) -> f64 + '_ {
    move |x, z| {
        let [wx, wz] = to_world(pose, [x, z]);
        world.sample_height(wx, wz) - pose.translation.y
    }
}

/// How far past a lot's line the grass thins before it is whole, metres:
/// far enough that no blade leans in through the rails, and no further.
/// Nobody mows under a fence, and at 0.8 m the fence stood on a strip of bare
/// turf.
pub const VERGE: f64 = 0.3;

/// The ground each lot keeps clear of grass and understory: its parcel as
/// [`LOTS`] reaches, turned with its house, and [`VERGE`] of thinning round
/// it.
///
/// The fence is laid after the world is generated and is drawn in from this
/// line where a trunk stands on it ([`lot`]), so the clearing is the parcel
/// at its widest and needs no world.
///
/// # Errors
///
/// A lot whose house is not one of the settlement's.
pub fn clearings() -> Result<Vec<ScatterClearing>> {
    LOTS.iter()
        .map(|plan| {
            let plot = plot_of(plan)?;
            let [lo, hi] = if plan.house == "timber-cottage" {
                TIMBER_COTTAGE
            } else {
                let [min, max] = houses::spec_of(plan.house)?.footprint.bounds();
                [min.to_array(), max.to_array()]
            };
            let [front, back, west, east] = plan.reach;
            let (x0, x1, z0, z1) = (lo[0] - west, hi[0] + east, lo[1] - front, hi[1] + back);
            Ok(ScatterClearing::new(
                plot.plan_point(f64::midpoint(x0, x1), f64::midpoint(z0, z1)),
                [0.5 * (x1 - x0), 0.5 * (z1 - z0)],
            )
            .with_yaw(plot.yaw)
            .with_margin(VERGE))
        })
        .collect()
}

/// A quad `width` wide round the segment `a` to `b`, reaching `width / 2`
/// past each end.
fn band(a: DVec2, b: DVec2, width: f64) -> Option<Vec<[f64; 2]>> {
    let u = (b - a).try_normalize()?;
    let n = u.perp() * (0.5 * width);
    let (a, b) = (a - u * (0.5 * width), b + u * (0.5 * width));
    Some(vec![
        (a - n).to_array(),
        (b - n).to_array(),
        (b + n).to_array(),
        (a + n).to_array(),
    ])
}

/// A square ring of half side `half` round `at`.
fn disc(at: [f64; 2], half: f64) -> Vec<[f64; 2]> {
    let [x, z] = at;
    vec![
        [x - half, z - half],
        [x + half, z - half],
        [x + half, z + half],
        [x - half, z + half],
    ]
}

/// What the scatter put on the ground that a yard keeps clear of: trees,
/// rocks and logs, by archetype. Shrubs, ferns and reeds are a stratum's, and
/// [`clearings`] keeps them out of a yard.
pub const SCATTERED: [&str; 5] = ["oak", "birch", "boulder", "log", "bluff"];

/// The world `[x, z]` of every scattered trunk, rock and log of `world`.
#[must_use]
pub fn trunks(world: &GeneratedWorld) -> Vec<[f64; 2]> {
    // The trees are a stratum's points, chunk-local; the rocks and logs are props.
    let trees = world.scatter.iter().flat_map(|(coords, layers)| {
        let centre = coords.map(|c| f64::from(c) * world.manifest.chunk_size);
        layers
            .iter()
            .filter(|layer| layer.stratum == crate::settlement::TREES)
            .flat_map(|layer| &layer.points)
            .map(move |point| [point.position[0] + centre[0], point.position[2] + centre[1]])
    });
    let props = world
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.props)
        .filter(|prop| SCATTERED.contains(&prop.asset.as_str()))
        .map(|prop| [prop.translation[0], prop.translation[2]]);
    trees.chain(props).collect()
}

/// The house's outline, eaves and doors in its plan, for a lot.
struct HouseShape {
    ring: Vec<[f64; 2]>,
    eaves: f64,
    doors: Vec<LotDoor>,
    /// The ground under each window of the ground storey, outside it.
    windows: Vec<Vec<[f64; 2]>>,
    /// The lowest sill of those windows over the house's floor, metres.
    sill: f64,
}

/// The nearest point of `ring`'s edges to `p`.
#[allow(
    clippy::many_single_char_names,
    reason = "a segment's ends and a point, as geometry names them"
)]
fn onto_ring(ring: &[DVec2], p: DVec2) -> DVec2 {
    let mut best = (f64::INFINITY, p);
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let q = a + ab * t;
        let d = q.distance(p);
        if d < best.0 {
            best = (d, q);
        }
    }
    best.1
}

/// The shape of a generated house for its lot.
fn house_shape(house: &House) -> HouseShape {
    let ring: Vec<DVec2> = house.spec.footprint.outer().to_vec();
    #[expect(clippy::cast_precision_loss, reason = "one to four storeys")]
    let eaves = FLOOR_ABOVE_PAD + house.spec.storey_height * house.spec.storeys.len() as f64;
    let mut doors = Vec::new();
    let mut windows = Vec::new();
    let mut sill = f64::INFINITY;
    let report = &house.generated.report;
    let openings = report
        .doors
        .iter()
        .enumerate()
        .chain(report.windows.iter().map(|window| (usize::MAX, window)));
    for (k, door) in openings {
        if door.storey != 0 || door.rooms[1].is_some() {
            continue;
        }
        let at = onto_ring(&ring, DVec2::from_array(door.at));
        let out = -DVec2::from_array(door.normal);
        if door.sill <= 1e-6 {
            doors.push(LotDoor {
                at: at.to_array(),
                facing: out.to_array(),
                width: door.width,
                street: k == 0,
            });
        } else {
            let across = out.perp() * (0.5 * door.width + 0.1);
            let deep = out * 0.8;
            sill = sill.min(door.sill);
            windows.push(vec![
                (at - across).to_array(),
                (at + across).to_array(),
                (at + across + deep).to_array(),
                (at - across + deep).to_array(),
            ]);
        }
    }
    HouseShape {
        ring: ring.iter().map(DVec2::to_array).collect(),
        eaves,
        doors,
        windows,
        sill: sill + FLOOR_ABOVE_PAD,
    }
}

/// The timber cottage's shape for its lot: its walls, its eaves and its
/// front door, which opens onto its porch.
fn cottage_shape() -> HouseShape {
    let [[x0, z0], [x1, z1]] = TIMBER_COTTAGE;
    HouseShape {
        ring: vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]],
        eaves: TIMBER_COTTAGE_EAVES,
        doors: vec![LotDoor {
            at: [COTTAGE_DOORSTEP[0], z0],
            facing: [0.0, -1.0],
            width: 1.0,
            street: true,
        }],
        windows: Vec::new(),
        sill: f64::INFINITY,
    }
}

/// The world points of the spur from a lot's street door to the road.
fn spur_points(plan: &LotPlan, house: Option<&House>) -> Result<Vec<[f64; 2]>> {
    if let Some(house) = house {
        let site = house.site;
        let door = houses::HOUSE_DOORS[houses::SITES
            .iter()
            .position(|each| each.id == site.id)
            .context("a house of the sites")?];
        let spur = houses::spur(&site, door);
        let mut points = vec![house.plot.plan_point(house.street_door().at[0], 0.0)];
        points.extend(spur.points);
        Ok(points)
    } else if plan.house == "timber-cottage" {
        let mut points = vec![
            COTTAGE_PLOT.plan_point(COTTAGE_DOORSTEP[0], -0.26),
            COTTAGE_DOOR,
        ];
        points.push(COTTAGE_PLOT.plan_point(COTTAGE_DOORSTEP[0], COTTAGE_DOORSTEP[1] - 2.5));
        points.extend([[83.0, 76.0], [82.0, 62.4]]);
        Ok(points)
    } else {
        bail!("{} is not a house of the settlement", plan.house)
    }
}

/// The lot for `plan` in the plan frame of its structure at `pose`.
///
/// # Errors
///
/// A house the plan names is not in `houses`.
pub fn lot(plan: &LotPlan, houses: &[House], world: &GeneratedWorld, pose: Pose) -> Result<Lot> {
    Ok(lot_under_windows(plan, houses, world, pose)?.0)
}

/// [`lot`], with how many of its keep-out areas, first in the list, are the
/// ground under the house's windows, and the lowest sill over the yard's
/// ground, metres.
fn lot_under_windows(
    plan: &LotPlan,
    houses: &[House],
    world: &GeneratedWorld,
    pose: Pose,
) -> Result<(Lot, usize, f64)> {
    let house = houses.iter().find(|house| house.site.id == plan.house);
    let shape = match house {
        Some(house) => house_shape(house),
        None if plan.house == "timber-cottage" => cottage_shape(),
        None => bail!("no house {}", plan.house),
    };
    let (lo, hi) = shape.ring.iter().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        },
    );
    let trunks_here: Vec<DVec2> = trunks(world)
        .into_iter()
        .map(|t| DVec2::from_array(to_plan(pose, t)))
        .collect();
    let [x0, x1, z0, z1] = clear_sides(plan.reach, lo, hi, &trunks_here);
    let mut parcel = vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
    // The parcel winds as the house does.
    if area(&parcel).signum() != area(&shape.ring).signum() {
        parcel.reverse();
    }
    let spur: Vec<[f64; 2]> = spur_points(plan, house)?
        .into_iter()
        .map(|p| to_plan(pose, p))
        .collect();
    let mut keep_out: Vec<Vec<[f64; 2]>> = shape.windows.clone();
    // Every road and spur that comes near, its own included, at its width
    // and a margin.
    for road in &settlement::spec().roads {
        for pair in road.points.windows(2) {
            let (a, b) = (
                DVec2::from_array(to_plan(pose, pair[0])),
                DVec2::from_array(to_plan(pose, pair[1])),
            );
            keep_out.extend(band(a, b, road.width + 2.0 * WAY_MARGIN));
        }
    }
    for trunk in trunks(world) {
        let at = to_plan(pose, trunk);
        let inside =
            (x0 - 2.0..=x1 + 2.0).contains(&at[0]) && (z0 - 2.0..=z1 + 2.0).contains(&at[1]);
        if inside {
            keep_out.push(disc(at, TRUNK));
        }
    }
    let (windows, sill) = (shape.windows.len(), shape.sill);
    let lot = Lot {
        id: plan.id.to_owned(),
        parcel,
        eaves: vec![shape.eaves; shape.ring.len()],
        house: shape.ring,
        doors: shape.doors,
        ways: vec![Way {
            points: spur,
            width: 2.4 + 2.0 * WAY_MARGIN,
        }],
        keep_out,
        reach: REACH,
    };
    Ok((lot, windows, sill))
}

/// How far a fence keeps from a trunk, metres.
pub const FENCE_TRUNK: f64 = 0.8;
/// The least a parcel reaches past the house on a side, metres.
const LEAST_REACH: f64 = 1.0;

/// The parcel's sides, `[x0, x1, z0, z1]` in the plan, `reach` past the
/// house's bounds `lo` and `hi`, each side drawn in by quarter metres until
/// it keeps [`FENCE_TRUNK`] from every trunk: a fence is run inside a tree
/// on its line, so its posts never stand in the trunk.
fn clear_sides(reach: [f64; 4], lo: [f64; 2], hi: [f64; 2], trunks: &[DVec2]) -> [f64; 4] {
    let [front, back, west, east] = reach;
    let mut r = [west, east, front, back];
    for _ in 0..40 {
        let sides = [lo[0] - r[0], hi[0] + r[1], lo[1] - r[2], hi[1] + r[3]];
        let [x0, x1, z0, z1] = sides;
        let near = |a: DVec2, b: DVec2| {
            trunks.iter().any(|t| {
                let ab = b - a;
                let u = ((*t - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
                (a + ab * u).distance(*t) < FENCE_TRUNK
            })
        };
        let edges = [
            (DVec2::new(x0, z0), DVec2::new(x0, z1)),
            (DVec2::new(x1, z0), DVec2::new(x1, z1)),
            (DVec2::new(x0, z0), DVec2::new(x1, z0)),
            (DVec2::new(x0, z1), DVec2::new(x1, z1)),
        ];
        let Some(k) = (0..4).find(|&k| near(edges[k].0, edges[k].1) && r[k] > LEAST_REACH) else {
            return sides;
        };
        r[k] -= 0.25;
    }
    [lo[0] - r[0], hi[0] + r[1], lo[1] - r[2], hi[1] + r[3]]
}

/// Twice the signed area of a ring.
fn area(ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// The bays a style is laid in, metres.
fn bays(style: &str) -> [f64; 2] {
    match style {
        "village:post-and-rail" => [1.5, 3.0],
        "village:picket" => [1.2, 2.2],
        "village:drystone" => [1.0, 2.5],
        _ => [1.2, 2.4],
    }
}

/// The side of the parcel each edge is, in the order the parcel winds:
/// front, east, back, west when it winds as `[x0, z0]` to `[x1, z0]`.
fn sides_of(parcel: &[[f64; 2]]) -> Vec<usize> {
    (0..parcel.len())
        .map(|k| {
            let (a, b) = (parcel[k], parcel[(k + 1) % parcel.len()]);
            let mid = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
            let (lo, hi) = parcel.iter().fold(
                ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
                |(lo, hi), p| {
                    (
                        [lo[0].min(p[0]), lo[1].min(p[1])],
                        [hi[0].max(p[0]), hi[1].max(p[1])],
                    )
                },
            );
            if (mid[1] - lo[1]).abs() < 1e-9 {
                0
            } else if (mid[0] - hi[0]).abs() < 1e-9 {
                1
            } else if (mid[1] - hi[1]).abs() < 1e-9 {
                2
            } else {
                3
            }
        })
        .collect()
}

/// The fence's runs: one a run of sides of the same style, each with the
/// gates where the lot's spur crosses it.
///
/// A lot fenced all round in one style is one closed run. Where two styles
/// meet at a corner, the first ends on its corner post and the second starts
/// `STYLE_GAP` along its side, so the two do not share a post.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one side of the lot after another, in order"
)]
pub fn fence_runs(plan: &LotPlan, lot: &Lot) -> Vec<(RunSpec, &'static str)> {
    let short = plan
        .id
        .trim_end_matches("-yard")
        .trim_start_matches("house-");
    let seed = ashlar_things::fnv1a(plan.id);
    let whole = boundary_run(lot, plan.id, [1.2, 2.4], GATE, seed);
    let parcel = &lot.parcel;
    let n = parcel.len();
    let sides = sides_of(parcel);
    let style = |k: usize| plan.fences[sides[k]];
    let lengths: Vec<f64> = (0..n)
        .map(|k| DVec2::from_array(parcel[k]).distance(DVec2::from_array(parcel[(k + 1) % n])))
        .collect();
    let starts: Vec<f64> = lengths
        .iter()
        .scan(0.0, |s, l| {
            let at = *s;
            *s += l;
            Some(at)
        })
        .collect();
    let named = |openings: Vec<Opening>| -> Vec<Opening> {
        openings
            .into_iter()
            .enumerate()
            .map(|(k, opening)| Opening {
                id: format!("{short}-{k}"),
                ..opening
            })
            .collect()
    };
    if (0..n).all(|k| style(k) == style(0)) {
        let Some(id) = style(0) else {
            return Vec::new();
        };
        let spec = RunSpec {
            id: format!("{}-fence", plan.id),
            bay: bays(id),
            openings: named(whole.openings),
            ..whole
        };
        return vec![(spec, id)];
    }
    // Start at an edge whose style differs from the one before it.
    let first = (0..n)
        .find(|&k| style(k) != style((k + n - 1) % n))
        .unwrap_or(0);
    let mut out = Vec::new();
    let mut k = 0;
    while k < n {
        let begin = (first + k) % n;
        let mut count = 1;
        while k + count < n && style((first + k + count) % n) == style(begin) {
            count += 1;
        }
        k += count;
        let Some(id) = style(begin) else {
            continue;
        };
        let mut path: Vec<DVec2> = (0..=count)
            .map(|j| DVec2::from_array(parcel[(begin + j) % n]))
            .collect();
        // The second style of a corner starts a little along its side.
        let gap = if style((begin + n - 1) % n).is_some() {
            STYLE_GAP
        } else {
            0.0
        };
        let u = (path[1] - path[0]).normalize_or_zero();
        path[0] += u * gap;
        let mut openings = Vec::new();
        for j in 0..count {
            let edge = (begin + j) % n;
            let (s0, s1) = (starts[edge], starts[edge] + lengths[edge]);
            let before: f64 = (0..j).map(|i| lengths[(begin + i) % n]).sum();
            for opening in &whole.openings {
                if opening.at > s0 && opening.at < s1 {
                    openings.push(Opening {
                        at: before + (opening.at - s0) - gap,
                        ..opening.clone()
                    });
                }
            }
        }
        out.push((
            RunSpec {
                id: format!("{}-fence-{}", plan.id, out.len()),
                path: path.iter().map(DVec2::to_array).collect(),
                closed: false,
                bay: bays(id),
                openings,
                seed: seed.wrapping_add(begin as u64),
            },
            id,
        ));
    }
    // Number the gates along the whole boundary, whichever run holds them.
    let mut gate = 0;
    for (spec, _) in &mut out {
        for opening in &mut spec.openings {
            opening.id = format!("{short}-{gate}");
            gate += 1;
        }
    }
    out
}

/// The yard for `plan`, its structure placed at `pose`, dressed over
/// `world`'s ground.
///
/// # Errors
///
/// A house the plan names is missing, a run or a rule refuses, or the
/// building does not validate.
#[allow(
    clippy::too_many_lines,
    reason = "a yard's fences, its rules and their fallbacks, its sign, then its things applied"
)]
pub fn yard(plan: &LotPlan, houses: &[House], world: &GeneratedWorld, pose: Pose) -> Result<Yard> {
    let (lot, windows, sill) = lot_under_windows(plan, houses, world, pose)?;
    let height = ground_of(world, pose);
    let house = houses.iter().find(|house| house.site.id == plan.house);
    let household = if let Some(house) = house {
        house.household.clone()
    } else {
        let (occupation, wealth, tidiness) = plan.household;
        Household::new(occupation, wealth, tidiness, ashlar_things::fnv1a(plan.id))
    };
    let kit = yard_kit(&household);
    let runs = fence_runs(plan, &lot);
    let styles = things::styles();
    let mut builder = Building::builder(format!("integration:{}", plan.id)).merged();
    for (slot, key) in things::bindings() {
        builder = builder.material(slot, key);
    }
    // Out of doors, dressed stone is the darker field stone.
    builder = builder.material("dressed_stone", crate::palette::FIELD_STONE);
    for (spec, style) in &runs {
        let style = styles
            .iter()
            .find(|each| each.id() == *style)
            .with_context(|| format!("no run style {style}"))?;
        let laid = lay_run(spec, &height).with_context(|| format!("laying {}", spec.id))?;
        let part = build_run(spec, &laid, style.as_ref())
            .with_context(|| format!("building {}", spec.id))?;
        builder = builder
            .instance(Instance::new(&spec.id, &part.id))
            .part(part);
    }
    let building = builder
        .build()
        .with_context(|| format!("{}'s fences", plan.id))?;
    let dressing = Dressing {
        density: 1.0,
        tidiness: household.tidiness,
        seed: household.seed ^ 0x9a2d,
    };
    let ground = Ground {
        height: &height,
        slack: SLACK,
    };
    let mut placements = dress_lot(&lot, &yard_rules(&household), &kit, &dressing, &ground)
        .with_context(|| format!("dressing {}", plan.id))?;
    // A rule that found no level strip on a sloping lot tries again on the
    // level ground by the house, keeping off what already stands.
    for fallback in fallbacks(&household) {
        let placed = placements
            .iter()
            .any(|p| p.id.as_str().contains(&format!("/yard/{}#", fallback.id)));
        if placed {
            continue;
        }
        let mut kept = lot.clone();
        kept.keep_out.extend(
            placements
                .iter()
                .filter_map(|p| houses::plan_quad(p, &kit))
                .map(Vec::from),
        );
        placements.extend(
            dress_lot(&kept, &[fallback], &kit, &dressing, &ground)
                .with_context(|| format!("dressing {} again", plan.id))?,
        );
    }
    // A woodpile that found no place stands under a window, kept below its
    // sill, as woodpiles do.
    let has = |placements: &[Placement], id: &str| {
        placements
            .iter()
            .any(|p| p.id.as_str().contains(&format!("/yard/{id}#")))
    };
    if !has(&placements, "woodpile") && sill.is_finite() {
        let mut under = lot.clone();
        under.keep_out.drain(..windows);
        under.keep_out.extend(
            placements
                .iter()
                .filter_map(|p| houses::plan_quad(p, &kit))
                .map(Vec::from),
        );
        let low = kit.clone().role_params(
            "woodpile",
            [(
                "height".to_owned(),
                Value::Float((sill - 0.12).clamp(0.6, 1.3)),
            )]
            .into(),
        );
        for rule in yard_rules(&household)
            .into_iter()
            .filter(|rule| rule.id == "woodpile")
        {
            for zone in [YardZone::Back, YardZone::Side] {
                if has(&placements, "woodpile") {
                    break;
                }
                let rule = YardRule {
                    zone,
                    ..rule.clone()
                };
                placements.extend(
                    dress_lot(&under, &[rule], &low, &dressing, &ground)
                        .with_context(|| format!("dressing {} under its windows", plan.id))?,
                );
            }
        }
    }
    // Under the windows, what stands lower than a sill: a bench, planters, a
    // bucket and a basket.
    if sill.is_finite() {
        let mut under = lot.clone();
        under.keep_out.drain(..windows);
        under.keep_out.extend(
            placements
                .iter()
                .filter_map(|p| houses::plan_quad(p, &kit))
                .map(Vec::from),
        );
        placements.extend(
            dress_lot(
                &under,
                &under_window_rules(&household),
                &kit,
                &dressing,
                &ground,
            )
            .with_context(|| format!("dressing {} under its windows", plan.id))?,
        );
    }
    // A growing household's beds, hives and scarecrow that found no ground
    // within the slack are cut into the slope: a bed terraced into it, its
    // high side up to a quarter metre in the ground.
    let terraced = Ground {
        height: &height,
        slack: TERRACE,
    };
    for rule in yard_rules(&household)
        .into_iter()
        .filter(|rule| matches!(rule.id.as_str(), "garden-beds" | "scarecrow" | "hives"))
    {
        if has(&placements, &rule.id) {
            continue;
        }
        let mut kept = lot.clone();
        kept.keep_out.extend(
            placements
                .iter()
                .filter_map(|p| houses::plan_quad(p, &kit))
                .map(Vec::from),
        );
        for zone in [rule.zone, YardZone::Side, YardZone::Any] {
            if has(&placements, &rule.id) {
                break;
            }
            let anchor = if zone == rule.zone {
                rule.anchor.clone()
            } else {
                YardAnchor::Open { clear: 0.6 }
            };
            let tried = YardRule {
                zone,
                anchor,
                ..rule.clone()
            };
            placements.extend(
                dress_lot(&kept, &[tried], &kit, &dressing, &terraced)
                    .with_context(|| format!("terracing {}", plan.id))?,
            );
        }
    }
    if let (Some(house), Some(symbol)) = (house, trade(&household.occupation)) {
        placements.push(shop_sign(house, symbol, &height));
    }
    if let Some((a, b, depth)) = overlaps(&placements, &kit, 0.002).first() {
        bail!("{}: {a} passes {depth:.3} m into {b}", plan.id);
    }
    rules::merged_detail(&mut placements, &kit, &|placement, kind| {
        !houses::is_loose(placement, kind)
    });
    let outdoors = Exposure {
        sky: 1.0,
        class: Some(ThingClass::outdoor()),
    };
    let applied = apply_with(
        building,
        &placements,
        &kit,
        &[],
        &ApplyOptions {
            dir: THINGS_DIR,
            exposure: &|_| outdoors.clone(),
            twins: &houses::lit_twins,
        },
        &yard_disposition,
    )
    .with_context(|| format!("applying {}'s things", plan.id))?;
    Ok(Yard {
        plan: *plan,
        lot,
        pose,
        household,
        runs: runs.into_iter().map(|(spec, _)| spec).collect(),
        placements,
        building: applied.building,
        things: applied.files,
    })
}

/// How a yard draws its things: as a house does.
fn yard_disposition(placement: &Placement, meta: &ThingMeta) -> Disposition {
    houses::slice_disposition(placement, meta)
}

/// A shop sign over `house`'s street door, a metre to its east and 2.6 m
/// over the house's floor, its back to the wall and showing `symbol`.
fn shop_sign(house: &House, symbol: &str, height: &dyn Fn(f64, f64) -> f64) -> Placement {
    let ring: Vec<DVec2> = house.spec.footprint.outer().to_vec();
    let door = house.street_door();
    let at = onto_ring(&ring, DVec2::from_array(door.at) + DVec2::X * 1.0);
    let _ = height;
    let pose = Pose::at([at.x, FLOOR_ABOVE_PAD + 2.6, at.y]).rotated(DQuat::from_rotation_y(PI));
    by_hand(
        &format!("{}/sign", house.site.id),
        "village:shop-sign",
        ThingRequest::seeded(ashlar_things::fnv1a(house.site.id))
            .with_param("symbol", Value::Choice(symbol.into())),
        pose,
        None,
    )
}

/// The structure ids of every yard, in the order of [`LOTS`].
#[must_use]
pub fn ids() -> Vec<&'static str> {
    LOTS.iter().map(|plan| plan.id).collect()
}

/// Every yard, over `world`, at the place the world gave its structure.
///
/// # Errors
///
/// As [`yard`], or a yard the world does not place.
pub fn yards(houses: &[House], world: &GeneratedWorld) -> Result<Vec<Yard>> {
    LOTS.iter()
        .map(|plan| yard(plan, houses, world, placed(world, plan.id)?))
        .collect()
}
