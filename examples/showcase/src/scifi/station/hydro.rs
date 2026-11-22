//! Hydroponics: the rack frames with their grow lights and upper troughs,
//! the seed bench, the nutrient tanks, the mister, and the service ceiling
//! the works hangs under its roof.
//!
//! A rack is a row of bays on posts from the deck to the service ceiling.
//! Its bottom tier is the deck itself, where the hydroponic tray things
//! stand on their own stands, each under its own lamp; the two tiers over
//! them are the rack's own troughs of greens and herbs, each lit by a grow
//! bar under the deck above it. A rack is authored with its back on `Z = 0`
//! and its front towards `+Z`, centred on `X` and standing on the deck.
//!
//! The bench, the tanks and the mister are authored in their wall's frame:
//! the wall face at `Z = 0`, the room towards `+Z`, `Y` up from the deck.

#![allow(
    clippy::many_single_char_names,
    reason = "solids are laid out in x, y and z, their sizes in w, h and d, as the drawings are"
)]

use ashlar::{
    Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Socket, SocketSurface,
    ValidationError,
};

use super::{bevelled, boxed, rod_x, rod_z, rounded, solid, tuned};

/// The underside of the works' service ceiling, over the deck.
pub const SERVICE: f64 = 2.8;
/// How deep a rack is, back to front.
pub const RACK_DEPTH: f64 = 0.6;
/// One bay of a rack, post to post: a hydroponic tray's 1.2 m and a little.
pub const RACK_BAY: f64 = 1.27;
/// A rack post's side.
const POST: f64 = 0.05;
/// The tops of a rack's two upper decks.
pub const DECKS: [f64; 2] = [1.6, 2.18];
/// Where a tray on the bottom tier stands its back, off the rack's back.
pub const TRAY_BACK: f64 = 0.1;

/// A rack's length for `bays` bays, over its end posts.
#[must_use]
pub fn rack_length(bays: u32) -> f64 {
    RACK_BAY * f64::from(bays) + POST
}

/// The middle of each bay along a rack of `bays` bays, in the rack's frame.
#[must_use]
pub fn bay_middles(bays: u32) -> Vec<f64> {
    let x0 = -rack_length(bays) * 0.5;
    (0..bays)
        .map(|k| x0 + RACK_BAY * f64::from(k) + POST + (RACK_BAY - POST) * 0.5)
        .collect()
}

/// A small hash in `0..1` of a seed and two counters, for the plants' sizes.
fn jitter(seed: u32, a: u32, b: u32) -> f64 {
    let h = seed
        .wrapping_mul(2_654_435_761)
        .wrapping_add(a.wrapping_mul(40_503))
        .wrapping_add(b.wrapping_mul(9_973))
        ^ 0x5bd1_e995;
    f64::from((h >> 8) % 1000) / 1000.0
}

/// A head of greens: a low dome of leaves, `scale` times a hand across.
fn head(at: [f64; 3], scale: f64) -> Geometry {
    let s = scale;
    Geometry::revolve(
        vec![
            [0.0, 0.0],
            [0.055 * s, 0.006],
            [0.07 * s, 0.04 * s],
            [0.04 * s, 0.08 * s],
            [0.0, 0.092 * s],
        ],
        6,
    )
    .placed(Pose::at(at))
}

/// A bunch of herbs: a tall tuft narrowing to its tip.
fn tuft(at: [f64; 3], scale: f64) -> Geometry {
    let s = scale;
    Geometry::revolve(
        vec![
            [0.0, 0.0],
            [0.03 * s, 0.004],
            [0.055 * s, 0.09 * s],
            [0.0, 0.18 * s],
        ],
        5,
    )
    .placed(Pose::at(at))
}

/// The troughs on deck `tier` of a rack of `bays` bays and what grows in
/// them: one trough a bay, two rows of three plants in each, greens on the
/// lower deck and herbs on the upper.
fn troughs(bays: u32, tier: usize, seed: u32) -> (Geometry, Geometry, Geometry) {
    let x0 = -rack_length(bays) * 0.5;
    let y = DECKS[tier];
    let (mut bodies, mut soils, mut plants) = (Vec::new(), Vec::new(), Vec::new());
    for k in 0..bays {
        let a = x0 + RACK_BAY * f64::from(k) + POST + 0.02;
        let b = a + RACK_BAY - POST - 0.04;
        bodies.push(
            boxed([a, y, 0.07], [b, y + 0.12, RACK_DEPTH - 0.07]).subtract(boxed(
                [a + 0.015, y + 0.02, 0.085],
                [b - 0.015, y + 0.13, RACK_DEPTH - 0.085],
            )),
        );
        soils.push(boxed(
            [a + 0.015, y + 0.02, 0.085],
            [b - 0.015, y + 0.1, RACK_DEPTH - 0.085],
        ));
        for row in 0..2_u32 {
            let z = 0.2 + 0.2 * f64::from(row);
            for column in 0..3_u32 {
                let x = a + 0.2 + (b - a - 0.4) * f64::from(column) / 2.0;
                let n = k * 6 + row * 3 + column;
                let s = 0.8 + 0.45 * jitter(seed, n, u32::try_from(tier).unwrap_or(0));
                let at = [x, y + 0.1, z];
                plants.push(if tier == 0 { head(at, s) } else { tuft(at, s) });
            }
        }
    }
    (
        Geometry::union_all(bodies),
        Geometry::union_all(soils),
        Geometry::union_all(plants),
    )
}

/// A hydroponic rack of `bays` bays: posts from the deck to the service
/// ceiling, two upper decks of troughs with greens and herbs in them, a grow
/// bar over each, a feed pipe along the back of each deck and braced ends.
/// The bottom tier is left for the tray things that stand on the deck, one a
/// bay at [`bay_middles`], their backs [`TRAY_BACK`] off the rack's.
///
/// The posts collide as their bounds, so a rack is a block from the deck to
/// the ceiling to a walker, and nothing on it is a top a walker stands on.
///
/// # Errors
///
/// What the part refuses.
pub fn rack(id: &str, bays: u32, seed: u32) -> Result<Part, ValidationError> {
    let length = rack_length(bays);
    let x0 = -length * 0.5;
    let top = SERVICE - 0.005;
    let mut posts = Vec::new();
    for k in 0..=bays {
        let x = x0 + RACK_BAY * f64::from(k);
        for z in [0.0, RACK_DEPTH - POST] {
            posts.push(bevelled([x, 0.0, z], [x + POST, top, z + POST], 0.006));
        }
    }
    let mut frame = Vec::new();
    for y in [0.05, top - 0.04] {
        for z in [0.0, RACK_DEPTH - 0.03] {
            frame.push(boxed([x0, y, z], [-x0, y + 0.04, z + 0.03]));
        }
    }
    for y in DECKS {
        frame.push(bevelled(
            [x0 + 0.004, y - 0.03, 0.004],
            [-x0 - 0.004, y, RACK_DEPTH - 0.004],
            0.004,
        ));
        frame.push(boxed(
            [x0 + 0.004, y, RACK_DEPTH - 0.02],
            [-x0 - 0.004, y + 0.035, RACK_DEPTH - 0.004],
        ));
    }
    // Crossed braces in each end frame, between the bottom rail and the
    // first deck.
    let mut braces = Vec::new();
    for x in [x0 + POST * 0.5, -x0 - POST * 0.5] {
        for (a, b) in [(0.03, RACK_DEPTH - 0.03), (RACK_DEPTH - 0.03, 0.03)] {
            braces.push(Geometry::sweep(
                [
                    [-0.008, -0.008],
                    [0.008, -0.008],
                    [0.008, 0.008],
                    [-0.008, 0.008],
                ],
                [[x, 0.12, a], [x, DECKS[0] - 0.06, b]],
            ));
        }
    }
    let mut part = Part::builder(id)
        .element(solid("posts", Geometry::union_all(posts), "rack").interior())
        .element(Element::new("frame", Geometry::union_all(frame), "rack").interior())
        .element(Element::new("braces", Geometry::union_all(braces), "rib").interior());
    for tier in 0..DECKS.len() {
        let (bodies, soils, plants) = troughs(bays, tier, seed);
        part = part
            .element(Element::new(format!("troughs-{tier}"), bodies, "trough").interior())
            .element(Element::new(format!("soil-{tier}"), soils, "soil").interior())
            .element(
                Element::new(
                    format!("plants-{tier}"),
                    plants,
                    if tier == 0 { "lettuce" } else { "leaf" },
                )
                .interior(),
            );
    }
    // A grow bar over each upper deck's plants: under the next deck, and
    // under the ceiling over the top one.
    let (mut housings, mut lenses) = (Vec::new(), Vec::new());
    for y in [DECKS[1] - 0.03, top - 0.04] {
        for k in 0..bays {
            let a = x0 + RACK_BAY * f64::from(k) + POST + 0.06;
            let b = a + RACK_BAY - POST - 0.12;
            housings.push(bevelled([a, y - 0.028, 0.2], [b, y, 0.4], 0.004));
            lenses.push(boxed(
                [a + 0.02, y - 0.033, 0.22],
                [b - 0.02, y - 0.028, 0.38],
            ));
        }
    }
    let feeds: Vec<Geometry> = DECKS
        .iter()
        .map(|y| rod_x(0.012, x0, -x0, y + 0.16, 0.03, 8))
        .collect();
    part.element(Element::new("bar-housings", Geometry::union_all(housings), "rib").interior())
        .element(
            Element::new("grow", Geometry::union_all(lenses), "grow")
                .interior()
                .standalone(),
        )
        .element(Element::new("feeds", Geometry::union_all(feeds), "pipe-blue").interior())
        .build()
}

/// A grow light's fixture: a slim bar `length` long whose lens faces `+Z`
/// from the part origin, so a light placed at the origin shines where its
/// `+Z` points.
///
/// # Errors
///
/// What the part refuses.
pub fn grow_light(id: &str, length: f64) -> Result<Part, ValidationError> {
    let l = length * 0.5;
    Part::builder(id)
        .element(
            Element::new("lens", boxed([-l, -0.05, -0.004], [l, 0.05, 0.0]), "grow")
                .interior()
                .standalone(),
        )
        .element(
            Element::new(
                "housing",
                bevelled([-l - 0.02, -0.07, -0.03], [l + 0.02, 0.07, -0.004], 0.004),
                "rib",
            )
            .interior(),
        )
        .build()
}

/// The botanist's seed bench `length` long on a wall: a steel top 0.9 m up
/// with a splash back, legs, and an under shelf of seed trays. Things stand
/// on its `top`.
///
/// # Errors
///
/// What the part refuses.
pub fn seed_bench(id: &str, length: f64) -> Result<Part, ValidationError> {
    let x = length * 0.5;
    let (y, d) = (0.9, 0.6);
    let mut carcass = vec![
        rounded([-x, y - 0.04, 0.0], [x, y, d], 0.01),
        boxed([-x + 0.03, 0.18, 0.04], [x - 0.03, 0.21, d - 0.04]),
    ];
    for lx in [-x + 0.03, x - 0.08] {
        for lz in [0.03, d - 0.08] {
            carcass.push(boxed([lx, 0.0, lz], [lx + 0.05, y - 0.04, lz + 0.05]));
        }
    }
    let mut trays = Vec::new();
    let mut soils = Vec::new();
    let count = ((length - 0.1) / 0.42).floor().max(1.0);
    let pitch = (length - 0.1) / count;
    let mut k = -x + 0.05;
    while k + pitch <= x - 0.05 + 1e-9 {
        let (a, b) = (k + 0.02, k + pitch - 0.02);
        trays.push(
            boxed([a, 0.21, 0.08], [b, 0.27, d - 0.08])
                .subtract(boxed([a + 0.01, 0.22, 0.09], [b - 0.01, 0.28, d - 0.09])),
        );
        soils.push(boxed([a + 0.01, 0.22, 0.09], [b - 0.01, 0.255, d - 0.09]));
        k += pitch;
    }
    Part::builder(id)
        .element(solid("carcass", Geometry::union_all(carcass), "desk").interior())
        .element(
            Element::new(
                "splash",
                bevelled([-x, y, 0.0], [x, y + 0.14, 0.02], 0.004),
                "desk",
            )
            .interior(),
        )
        .element(Element::new("seed-trays", Geometry::union_all(trays), "trough").interior())
        .element(Element::new("seed-soil", Geometry::union_all(soils), "soil").interior())
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, y, f64::midpoint(d, 0.02)]),
            SocketSurface::new([length - 0.08, d - 0.08]).clear(0.5),
        ))
        .build()
}

/// A nutrient tank on a skid against a wall: a drum 1.1 m tall with a domed
/// lid, banded, a sight glass and a feed pipe from its lid into the wall.
/// Its body collides as its bounds, a top lower than a walker's jump.
///
/// # Errors
///
/// What the part refuses.
pub fn tank(id: &str) -> Result<Part, ValidationError> {
    let (r, z) = (0.3, 0.34);
    let body = Geometry::revolve(
        vec![
            [0.0, 0.05],
            [r, 0.05],
            [r, 1.02],
            [r - 0.06, 1.1],
            [0.08, 1.14],
            [0.0, 1.14],
        ],
        20,
    )
    .placed(Pose::at([0.0, 0.0, z]));
    let bands = Geometry::union_all(
        [0.25, 0.6, 0.95]
            .map(|y| Geometry::cylinder(r + 0.012, 0.04, 20).placed(Pose::at([0.0, y, z]))),
    );
    let skid = Geometry::union_all([
        boxed([-0.34, 0.0, z - 0.3], [-0.26, 0.05, z + 0.3]),
        boxed([0.26, 0.0, z - 0.3], [0.34, 0.05, z + 0.3]),
    ]);
    let pipe = Geometry::union_all([
        Geometry::cylinder(0.025, 0.18, 10).placed(Pose::at([0.0, 1.1, z])),
        rod_z(0.025, 0.0, z + 0.025, 0.0, 1.25, 10),
    ]);
    Part::builder(id)
        .element(solid("body", body, "tank").interior())
        .element(Element::new("bands", bands, "rib").interior())
        .element(Element::new("skid", skid, "rib").interior())
        .element(Element::new("feed", pipe, "pipe-blue").interior())
        .element(
            Element::new(
                "sight",
                rounded(
                    [-0.03, 0.3, z + r - 0.01],
                    [0.03, 0.85, z + r + 0.008],
                    0.004,
                ),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// The mister: a nozzle bar 1.2 m long on two brackets out from a wall, a
/// pump box on the wall behind it and a feed hose. The part origin is the
/// middle of the nozzle bar, where the mist comes from; the wall is
/// [`MIST_OUT`] behind it at `-Z`.
///
/// # Errors
///
/// What the part refuses.
pub fn mister(id: &str) -> Result<Part, ValidationError> {
    let w = -MIST_OUT;
    let mut nozzles = Vec::new();
    for k in 0..5 {
        let x = -0.5 + 0.25 * f64::from(k);
        nozzles.push(
            Geometry::revolve(
                vec![[0.0, -0.05], [0.012, -0.05], [0.009, 0.0], [0.0, 0.0]],
                8,
            )
            .placed(Pose::at([x, -0.012, 0.0])),
        );
    }
    let brackets = Geometry::union_all(
        [-0.45, 0.45].map(|x| boxed([x - 0.015, -0.02, w], [x + 0.015, 0.02, 0.0])),
    );
    Part::builder(id)
        .element(Element::new("bar", rod_x(0.018, -0.6, 0.6, 0.0, 0.0, 10), "pipe-blue").interior())
        .element(Element::new("nozzles", Geometry::union_all(nozzles), "rib").interior())
        .element(Element::new("brackets", brackets, "rib").interior())
        .element(
            Element::new(
                "pump",
                bevelled([0.62, -0.12, w], [0.9, 0.12, w + 0.16], 0.01),
                "seal",
            )
            .interior(),
        )
        .element(
            Element::new(
                "hose",
                Geometry::sweep(
                    super::circle(0.012, 8),
                    [[0.6, 0.0, 0.0], [0.7, 0.0, w + 0.2], [0.72, 0.0, w + 0.16]],
                ),
                "cable-black",
            )
            .interior(),
        )
        .build()
}

/// How far the mister's bar stands off its wall.
pub const MIST_OUT: f64 = 0.3;

/// A panel of the service ceiling `size` across in `X` and `Z`, its
/// underside at the part origin: a grid of open grating over the void, on
/// tee bars across it every `pitch` along `X`. It collides as its bounds, so
/// a jump does not carry a walker into the void.
///
/// # Errors
///
/// What the part refuses.
pub fn service_plate(id: &str, size: [f64; 2], pitch: f64) -> Result<Part, ValidationError> {
    let [x, z] = [size[0] * 0.5, size[1] * 0.5];
    let mut tees = Vec::new();
    let count = (size[0] / pitch).floor();
    let mut at = -pitch * (count - 1.0) * 0.5;
    while at < x - 0.05 {
        if at > -x + 0.05 {
            tees.push(boxed([at - 0.0125, -0.018, -z], [at + 0.0125, 0.0, z]));
        }
        at += pitch;
    }
    let mut part = Part::builder(id)
        .element(solid("grid", boxed([-x, 0.0, -z], [x, 0.015, z]), "service").interior());
    if !tees.is_empty() {
        part = part.element(
            Element::new(
                "tees",
                if tees.len() == 1 {
                    tees.remove(0)
                } else {
                    Geometry::union_all(tees)
                },
                "rib",
            )
            .interior(),
        );
    }
    part.build()
}

/// The slots this module's pieces wear beyond the kit's [`PALETTE`] and the
/// sci-fi things' bindings, and the key each one wears.
///
/// [`PALETTE`]: super::PALETTE
pub const SLOTS: [(&str, &str); 5] = [
    ("rack", "station:rack"),
    ("trough", "station:trough"),
    ("grow", "station:grow-light"),
    ("service", "station:service-grid"),
    ("tank", "station:tank"),
];

/// The pieces of [`pieces`] that wear the kit's palette alone.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(on_palette(pieces()?))
}

/// The parts of `parts` that wear no slot outside the kit's palette: what
/// the kit's own tests bind and mesh.
pub(crate) fn on_palette(parts: Vec<Part>) -> Vec<Part> {
    parts
        .into_iter()
        .filter(|part| {
            part.slots()
                .iter()
                .all(|slot| super::PALETTE.iter().any(|(name, _)| name == slot))
        })
        .collect()
}

/// One of each piece, at the works' sizes.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn pieces() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        rack("station:hydro-rack", 4, 1)?,
        grow_light("station:grow-light", 1.0)?,
        seed_bench("station:seed-bench", 1.9)?,
        tank("station:tank")?,
        mister("station:mister")?,
        service_plate("station:service-plate", [2.4, 1.2], 0.6)?,
    ])
}

/// The racks' white powder coat, the troughs' black polymer, the grow
/// bars' magenta-white, the service ceiling's grid, the hydroponics' clean
/// panels with a teal accent, and the tanks' pale polymer.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut grow = super::base().materials["library:emissive-strip"].clone();
    grow.base_color = [1.0, 0.62, 0.92];
    grow.emissive = [7.0, 3.6, 6.4];
    let mut grid = tuned(
        "library:deck-grating",
        &[
            ("color", Color([0.5, 0.51, 0.52])),
            ("void", Float(0.22)),
            ("wear", Float(0.2)),
        ],
    );
    grid.parallax_depth = 0.06;
    vec![
        (
            "station:rack".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.62, 0.64, 0.63])), ("wear", Float(0.3))],
            ),
        ),
        (
            "station:trough".to_owned(),
            tuned(
                "library:moulded-polymer",
                &[("color", Color([0.06, 0.07, 0.07]))],
            ),
        ),
        ("station:grow-light".to_owned(), grow),
        ("station:service-grid".to_owned(), grid),
        (
            "station:panel-hydro".to_owned(),
            tuned(
                "library:station-panel",
                &[
                    ("color", Color([0.56, 0.57, 0.55])),
                    ("accent", Color([0.10, 0.34, 0.33])),
                    ("grime", Float(0.55)),
                    ("wear", Float(0.35)),
                ],
            ),
        ),
        (
            "station:tank".to_owned(),
            tuned(
                "library:moulded-polymer",
                &[("color", Color([0.52, 0.57, 0.55]))],
            ),
        ),
    ]
}
