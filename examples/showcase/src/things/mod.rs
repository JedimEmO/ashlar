//! The reference things: books, chests, beds and tableware, in a village style and a
//! sci-fi one.
//!
//! These are content, not library. Each family is an [`ashlar_things::Family`] a game could
//! have written itself, and a game will: they are here to show what a family looks like at
//! the fidelity a thing a metre from the camera needs, and to dress the showcase's houses.
//! [`kit`] gathers one style's families and maps the roles the [`rules()`] name onto them, so
//! the same rule puts a book on a village shelf and a cartridge on a sci-fi one.
//!
//! Every family makes its thing in the catalogue's frame: the origin at the middle of the
//! back edge of its footprint, at its base, its front toward `+Z`. Every family keeps its
//! coarser levels to itself. A detailed set of elements is drawn at level 0, a lighter set
//! at level 1 and a box or two at level 2, each set limited to its levels by
//! [`Element::lod_size`] and [`StandIn`], so a level never draws two of them and a merged
//! thing, which is interior, needs no far stand-in.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

pub mod armoury;
pub mod bed;
pub mod book;
pub mod chest;
pub mod fences;
pub mod gallery;
pub mod hearth;
pub mod homewares;
pub mod kitchen;
pub mod outdoors;
pub mod rules;
pub mod scifi_devices;
pub mod scifi_seat;
pub mod scifi_storage;
pub mod scifi_tools;
pub mod shapes;
pub mod street;
pub mod tableware;
pub mod tools;
pub mod vessels;

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::Arc;

use ashlar::{Element, Geometry, Pose, StandIn, ThingMeta, UvMode, ValidationError};
use ashlar_things::{Family, Kit, ParamSpec, RunStyle, ThingClass, ThingRequest, Value};

pub use rules::rules;

/// Which set of families a kit holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Oak, iron, linen, wool, leather and earthenware.
    Village,
    /// Moulded polymer, anodised metal, ripstop and status lights.
    Scifi,
}

/// Every reference family of a style, as a kit with the roles the rules name: `book`,
/// `shelf-item`, `plate`, `bowl`, `cup`, `jug`, `tankard`, `knife`, `spoon`, `fork`, `chest`
/// and `bed`, and the roles the populate rules name, from `crock` to `chain`.
///
/// A role may map to a family that is not built yet: the kit holds the name, and
/// [`Kit::get`] answers `None` for it until the family is registered. Roles that share a
/// family are told apart by [`Kit::role_params`]: `jar` is a crock of `form = jar`, `keg` a
/// barrel of `size = keg`, `axe` the hand tool of `tool = axe`. The garden fork plays
/// `garden-fork`, because `fork` is the table's.
#[must_use]
pub fn kit(style: Style) -> Kit {
    let mut kit = Kit::new();
    for family in families() {
        if style
            .prefixes()
            .iter()
            .any(|prefix| family.id().starts_with(prefix))
        {
            kit = kit.with_shared(family);
        }
    }
    let roles: &[(&str, &str)] = match style {
        Style::Village => &VILLAGE_ROLES,
        Style::Scifi => &SCIFI_ROLES,
    };
    for (role, family) in roles {
        kit = kit.role(role, family);
    }
    for (role, params) in role_params(style) {
        kit = kit.role_params(role, params);
    }
    kit
}

/// The village kit's roles and the families that play them.
const VILLAGE_ROLES: [(&str, &str); 79] = [
    ("book", "village:book"),
    ("shelf-item", "village:book"),
    ("chest", "village:chest"),
    ("bed", "village:bed"),
    ("plate", "village:plate"),
    ("bowl", "village:bowl"),
    ("cup", "village:cup"),
    ("tankard", "village:tankard"),
    ("jug", "village:jug"),
    ("knife", "village:knife"),
    ("spoon", "village:spoon"),
    ("fork", "village:fork"),
    // Vessels and containers.
    ("crock", "village:crock"),
    ("jar", "village:crock"),
    ("bottle", "village:bottle"),
    ("basket", "village:basket"),
    ("sack", "village:sack"),
    ("barrel", "village:barrel"),
    ("keg", "village:barrel"),
    ("bucket", "village:bucket"),
    ("crate", "village:crate"),
    // The kitchen.
    ("board", "village:board"),
    ("loaf", "village:loaf"),
    ("cheese", "village:cheese"),
    ("onions", "village:onion-string"),
    ("herbs", "village:herb-bundle"),
    ("utensils", "village:utensil-rail"),
    ("churn", "village:butter-churn"),
    // Homewares.
    ("stool", "village:stool"),
    ("bench", "village:bench"),
    ("trestle", "village:trestle"),
    ("shelf", "village:shelf"),
    ("cupboard", "village:cupboard"),
    ("ladder", "village:ladder"),
    ("peg-rail", "village:peg-rail"),
    ("picture", "village:picture"),
    ("rug", "village:rug"),
    ("hanging", "village:wall-hanging"),
    ("cloak", "village:cloak"),
    ("hat", "village:hat"),
    ("spinning-wheel", "village:spinning-wheel"),
    // Fire and light.
    ("fire-irons", "village:fire-irons"),
    ("kettle", "village:kettle"),
    ("cauldron", "village:cauldron"),
    ("log-basket", "village:log-basket"),
    ("candlestick", "village:candlestick"),
    ("lantern", "village:lantern"),
    // The yard.
    ("well", "village:well"),
    ("trough", "village:trough"),
    ("handcart", "village:handcart"),
    ("woodpile", "village:woodpile"),
    ("chopping-block", "village:chopping-block"),
    ("bale", "village:hay-bale"),
    ("beehive", "village:beehive"),
    ("scarecrow", "village:scarecrow"),
    ("garden-bed", "village:garden-bed"),
    ("planter", "village:garden-bed"),
    ("stepping-stone", "village:stepping-stone"),
    // Tools.
    ("axe", "village:hand-tool"),
    ("hatchet", "village:hand-tool"),
    ("saw", "village:hand-tool"),
    ("sickle", "village:hand-tool"),
    ("hammer", "village:hand-tool"),
    ("spade", "village:hand-tool"),
    ("garden-fork", "village:hand-tool"),
    ("rake", "village:hand-tool"),
    ("broom", "village:broom"),
    ("tool-rack", "village:tool-rack"),
    // The street.
    ("signpost", "village:signpost"),
    ("shop-sign", "village:shop-sign"),
    ("stall", "village:market-stall"),
    ("washing-line", "village:washing-line"),
    ("lamp-post", "village:lamp-post"),
    ("notice-board", "village:notice-board"),
    // The keep.
    ("weapon-rack", "keep:weapon-rack"),
    ("shield", "keep:shield"),
    ("brazier", "keep:brazier"),
    ("torch", "keep:torch-sconce"),
    ("chain", "keep:chain"),
];

/// The sci-fi kit's roles and the families that play them.
const SCIFI_ROLES: [(&str, &str); 24] = [
    ("book", "scifi:slate"),
    ("shelf-item", "scifi:cartridge"),
    ("chest", "scifi:cargo-case"),
    ("bed", "scifi:bunk"),
    ("plate", "scifi:tray"),
    ("bowl", "scifi:tray"),
    ("cup", "scifi:mug"),
    ("tankard", "scifi:mug"),
    ("jug", "scifi:mug"),
    ("knife", "scifi:spork"),
    ("spoon", "scifi:spork"),
    ("fork", "scifi:spork"),
    ("terminal", "scifi:terminal"),
    ("console", "scifi:console"),
    ("generator", "scifi:generator"),
    ("service-panel", "scifi:wall-panel"),
    ("floor-light", "scifi:floor-light"),
    ("locker", "scifi:locker"),
    ("rack", "scifi:cargo-rack"),
    ("crate", "scifi:crate"),
    ("hydro-tray", "scifi:hydro-tray"),
    ("bottle", "scifi:mug"),
    ("seat", "scifi:seat"),
    ("tool", "scifi:tool"),
];

/// The params each role that shares a family is given.
fn role_params(style: Style) -> Vec<(&'static str, BTreeMap<String, Value>)> {
    if style != Style::Village {
        return Vec::new();
    }
    let choice = |name: &str, value: &str| {
        BTreeMap::from([(name.to_owned(), Value::Choice(value.to_owned()))])
    };
    let mut out = vec![
        ("jar", choice("form", "jar")),
        ("barrel", choice("size", "barrel")),
        ("keg", choice("size", "keg")),
        (
            "planter",
            BTreeMap::from([
                ("length".to_owned(), Value::Float(0.8)),
                ("width".to_owned(), Value::Float(0.3)),
            ]),
        ),
    ];
    for (role, tool) in [
        ("axe", "axe"),
        ("hatchet", "hatchet"),
        ("saw", "saw"),
        ("sickle", "sickle"),
        ("hammer", "hammer"),
        ("spade", "spade"),
        ("garden-fork", "fork"),
        ("rake", "rake"),
    ] {
        out.push((role, choice("tool", tool)));
    }
    out
}

impl Style {
    /// The family ids a kit of the style takes: the keep's families are the village's.
    fn prefixes(self) -> &'static [&'static str] {
        match self {
            Self::Village => &["village:", "keep:"],
            Self::Scifi => &["scifi:"],
        }
    }
}

/// Every reference family, both styles, ordered by id.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    let mut all: Vec<Arc<dyn Family>> = vec![
        Arc::new(book::Book::new()),
        Arc::new(book::Slate::new()),
        Arc::new(book::Cartridge::new()),
    ];
    all.extend(chest::families());
    all.extend(bed::families());
    all.extend(tableware::families());
    all.extend(vessels::families());
    all.extend(kitchen::families());
    all.extend(homewares::families());
    all.extend(hearth::families());
    all.extend(armoury::families());
    all.extend(scifi_devices::families());
    all.extend(scifi_storage::families());
    all.extend(scifi_seat::families());
    all.extend(scifi_tools::families());
    all.extend(outdoors::families());
    all.extend(tools::families());
    all.extend(street::families());
    all.sort_by(|a, b| a.id().cmp(b.id()));
    all
}

/// Every reference run style, both styles, ordered by id: the fences and the sci-fi railing.
#[must_use]
pub fn styles() -> Vec<Arc<dyn RunStyle>> {
    let mut all = fences::styles();
    all.extend(scifi_devices::styles());
    all.sort_by(|a, b| a.id().cmp(b.id()));
    all
}

/// What every slot a reference thing or run wears is bound to in the showcase's library:
/// [`BINDINGS`], then each family file's own `SLOTS`. Each slot is named once.
#[must_use]
pub fn bindings() -> Vec<(&'static str, &'static str)> {
    let mut all: Vec<(&'static str, &'static str)> = BINDINGS.to_vec();
    for slots in [
        vessels::SLOTS,
        kitchen::SLOTS,
        homewares::SLOTS,
        hearth::SLOTS,
        armoury::SLOTS,
        scifi_devices::SLOTS,
        scifi_storage::SLOTS,
        outdoors::SLOTS,
        tools::SLOTS,
        street::SLOTS,
        fences::SLOTS,
    ] {
        all.extend_from_slice(slots);
    }
    all
}

/// What every slot a reference thing wears is bound to in the showcase's library.
pub const BINDINGS: [(&str, &str); 26] = [
    ("furniture", "showcase:furniture-oak"),
    ("iron", "showcase:dark-metal"),
    ("furniture_inner", "showcase:furniture-oak-inner"),
    ("end_grain", "showcase:oak-end-grain"),
    ("metal", "showcase:forged-iron"),
    ("book_cover", "showcase:book-cloth"),
    ("page_block", "showcase:page-block"),
    ("mattress", "showcase:mattress-ticking"),
    ("sheet", "showcase:bedsheet"),
    ("pillow", "showcase:bedsheet"),
    ("blanket_madder", "showcase:blanket-madder"),
    ("blanket_indigo", "showcase:blanket-indigo"),
    ("ceramic", "showcase:earthenware"),
    // Pewter reads as worn steel: the forged-iron graph `showcase:pewter` is drawn on is
    // hammered in cells the size of a tankard.
    ("pewter", "showcase:brushed-steel"),
    ("case", "showcase:cargo-polymer"),
    ("rubber", "showcase:case-rubber"),
    ("anodised", "showcase:case-metal"),
    ("status_green", "showcase:status-green"),
    ("status_red", "showcase:status-red"),
    ("screen", "showcase:slate-screen"),
    ("thermal", "showcase:thermal-blanket"),
    ("foam", "showcase:pod-foam"),
    ("curtain_dark", "showcase:case-rubber"),
    ("lamp", "showcase:lamp-glow"),
    ("label", "library:signage-ink"),
    ("steel", "showcase:case-metal"),
];

/// A family's parameters as resolved for one request: set, or drawn from its seed.
pub(crate) struct Params(BTreeMap<String, Value>);

impl Params {
    /// Resolve `request` against `specs`, refusing at `{family}.params[..]`.
    pub(crate) fn of(
        request: &ThingRequest,
        specs: &[ParamSpec],
        family: &str,
    ) -> Result<Self, ValidationError> {
        request.resolve(specs, family).map(Self)
    }

    /// Resolve, for `footprint`, which may not fail: an unresolvable request has the
    /// defaults its family draws for seed 0.
    pub(crate) fn lenient(request: &ThingRequest, specs: &[ParamSpec], family: &str) -> Self {
        Self::of(request, specs, family).unwrap_or_else(|_| {
            Self::of(&ThingRequest::seeded(request.seed), specs, family)
                .unwrap_or(Self(BTreeMap::new()))
        })
    }

    pub(crate) fn float(&self, name: &str) -> f64 {
        self.0.get(name).and_then(Value::float).unwrap_or(0.0)
    }

    pub(crate) fn int(&self, name: &str) -> i64 {
        self.0.get(name).and_then(Value::int).unwrap_or(0)
    }

    pub(crate) fn flag(&self, name: &str) -> bool {
        self.0.get(name).and_then(Value::bool).unwrap_or(false)
    }

    pub(crate) fn choice(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::choice).unwrap_or("")
    }
}

/// A refusal at `path`.
pub(crate) fn refused(path: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.to_owned(),
        reason: reason.into(),
    }
}

/// The metadata of a made thing: kind, tags, class and bounds; `apply` fills in the
/// family's own words again, so a thing made outside it says the same.
pub(crate) fn meta(
    family: &dyn Family,
    tags: &[&str],
    bounds: [[f64; 3]; 2],
    holds: &[&str],
    request: &ThingRequest,
) -> ThingMeta {
    ThingMeta {
        family: family.id().to_owned(),
        kind: family.kind().to_owned(),
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        class: family.class().id.clone(),
        bounds,
        holds: holds.iter().map(|id| (*id).to_owned()).collect(),
        state: request.state.clone(),
    }
}

/// The three tiers of a class's ladder: the feature size below which the level-0 set is
/// kept, and the one below which the level-1 set is.
pub(crate) fn tiers(class: &ThingClass) -> (f64, f64) {
    let size = |k: usize| class.levels.get(k).map_or(1.0, |level| level.min_feature);
    let first = size(1) * 0.5;
    let second = (size(1) + size(2)) * 0.5;
    (first, second)
}

/// Mark `element` as drawn at level 0 only.
pub(crate) fn fine(element: Element, class: &ThingClass) -> Element {
    element.lod_size(tiers(class).0)
}

/// Mark `element` as drawn at level 1 only.
pub(crate) fn middle(element: Element, class: &ThingClass) -> Element {
    let (first, second) = tiers(class);
    element.stand_in(StandIn::from_size(first)).lod_size(second)
}

/// Mark `element` as drawn from level 2 on.
pub(crate) fn coarse(element: Element, class: &ThingClass) -> Element {
    element.stand_in(StandIn::from_size(tiers(class).1))
}

/// Mark `element` as drawn from level 1 on (a class with two levels, or a piece that does not
/// change after level 0).
pub(crate) fn from_middle(element: Element, class: &ThingClass) -> Element {
    element.stand_in(StandIn::from_size(tiers(class).0))
}

/// An element in `slot` mapped by its intrinsic UVs.
pub(crate) fn intrinsic(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Intrinsic)
}

/// A rounded box from `min` to `max`, every edge rounded by `radius` in `segments` steps;
/// the radius shrinks to fit a thin box, so a plate a few millimetres thick still rounds.
pub(crate) fn rounded(min: [f64; 3], max: [f64; 3], radius: f64, segments: u32) -> Geometry {
    let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let fits = (size[0].min(size[2]) * 0.45).min(size[1] * 0.45 / 0.9);
    Geometry::rounded_box(size, radius.min(fits), segments).placed(Pose::at(min))
}

/// A plain box from `min` to `max`.
pub(crate) fn cube(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// Union of every solid, left to right; `None` for none.
pub(crate) fn union(solids: impl IntoIterator<Item = Geometry>) -> Option<Geometry> {
    let solids: Vec<Geometry> = solids.into_iter().collect();
    match solids.len() {
        0 => None,
        1 => solids.into_iter().next(),
        _ => Some(Geometry::union_all(solids)),
    }
}

/// `count` points round a quarter circle of `radius` centred at `centre`, from angle `from`
/// (radians, from `+x` toward `+y`) through a quarter turn, both ends included.
pub(crate) fn quarter(centre: [f64; 2], radius: f64, from: f64, count: u32) -> Vec<[f64; 2]> {
    (0..=count)
        .map(|k| {
            let a = from + PI * 0.5 * f64::from(k) / f64::from(count.max(1));
            [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]
        })
        .collect()
}

/// A rectangle `[x0, x1] x [y0, y1]` with its corners rounded by `radius` in `segments`
/// steps, counter-clockwise from the bottom of its `+x` side; with `radius` zero, its four
/// corners.
pub(crate) fn rounded_rect(x: [f64; 2], y: [f64; 2], radius: f64, segments: u32) -> Vec<[f64; 2]> {
    if radius <= 0.0 {
        return vec![[x[1], y[0]], [x[1], y[1]], [x[0], y[1]], [x[0], y[0]]];
    }
    let r = radius;
    let mut points = Vec::new();
    points.extend(quarter([x[1] - r, y[1] - r], r, 0.0, segments));
    points.extend(quarter([x[0] + r, y[1] - r], r, PI * 0.5, segments));
    points.extend(quarter([x[0] + r, y[0] + r], r, PI, segments));
    points.extend(quarter([x[1] - r, y[0] + r], r, PI * 1.5, segments));
    // Start at the bottom of the +x side: the last point, rotated to the front.
    points.rotate_right(1);
    points
}

/// The length of a closed outline.
pub(crate) fn perimeter(points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|k| {
            let [a, b] = [points[k], points[(k + 1) % n]];
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .sum()
}
