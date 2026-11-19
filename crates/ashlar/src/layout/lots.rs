//! Seeded lots: one footprint family, its dimensions, a turn and an offset, from a seed.
//!
//! The acceptance test and the showcase street draw their lots from here, so both see the same
//! buildings. Sizes snap to 5 cm before the lot is turned, and every corner of a lot is 60 to
//! 300 degrees: a wedge's sharper corner is chamfered 1.2 m.

use glam::DVec2;

use super::{LotSpec, RoomRequest, StoreyProgram};
use crate::footprint::Footprint;
use crate::roof::RoofSpec;

/// The shape of a seeded lot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotFamily {
    /// 8 to 24 by 7 to 16 m.
    Rectangle,
    /// A 12 to 24 by 10 to 20 m rectangle with one corner notched, each wing 6 m to 0.6 of its side.
    L,
    /// A bar 14 to 26 by 6 to 9 m, with a stem 6 to 9 m wide and 5 to 12 m long from its middle.
    T,
    /// 16 to 26 by 12 to 20 m, arms 6 to 8 m wide and at least 4 m apart.
    U,
    /// A rectangle as [`LotFamily::Rectangle`] with one corner cut 2 to 5 m at 45 degrees.
    ChamferedCorner,
    /// A 12 to 22 by 8 to 14 m quadrilateral with one end slanted 15 to 35 degrees off square.
    Wedge,
}

impl LotFamily {
    /// Every family, in the order [`seeded_spec`] cycles through them.
    pub const ALL: [Self; 6] = [
        Self::Rectangle,
        Self::L,
        Self::T,
        Self::U,
        Self::ChamferedCorner,
        Self::Wedge,
    ];
}

/// `SplitMix64`: small, fast, and the same on every machine.
#[derive(Clone, Debug)]
pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    #[allow(
        clippy::cast_precision_loss,
        reason = "53 bits of a u64 are exactly an f64 mantissa"
    )]
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Uniform in `[lo, hi]`.
    pub(crate) fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    /// Uniform in `[lo, hi]`, snapped to 5 cm and kept inside.
    pub(crate) fn metres(&mut self, lo: f64, hi: f64) -> f64 {
        let snapped = (self.range(lo, hi) / 0.05).round() * 0.05;
        snapped.clamp((lo / 0.05).ceil() * 0.05, (hi / 0.05).floor() * 0.05)
    }

    /// Uniform in `0..n`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "n is a small count, and the remainder is below it"
    )]
    pub(crate) fn below(&mut self, n: u64) -> usize {
        (self.next_u64() % n.max(1)) as usize
    }
}

/// A lot of `family`, from `seed`: always a valid footprint with every corner 60 to 300 degrees,
/// turned by a yaw in `[0, 2π)` and moved by up to 50 m.
///
/// # Panics
///
/// Never for the ranges this draws from; a panic would be a bug in a family's construction.
pub fn seeded_lot(family: LotFamily, seed: u64) -> Footprint {
    let mut rng = SplitMix64::new(seed ^ 0x6C6F_7473_0000_0000 ^ (family as u64) << 8);
    let ring: Vec<[f64; 2]> = match family {
        LotFamily::Rectangle => {
            let (w, d) = (rng.metres(8.0, 24.0), rng.metres(7.0, 16.0));
            vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]]
        }
        LotFamily::L => {
            let (w, d) = (rng.metres(12.0, 24.0), rng.metres(10.0, 20.0));
            let a = rng.metres(6.0, 0.6 * w);
            let b = rng.metres(6.0, 0.6 * d);
            vec![[0.0, 0.0], [w, 0.0], [w, b], [a, b], [a, d], [0.0, d]]
        }
        LotFamily::T => {
            let (bar, thick) = (rng.metres(14.0, 26.0), rng.metres(6.0, 9.0));
            let (stem, long) = (rng.metres(6.0, 9.0), rng.metres(5.0, 12.0));
            let c = (bar * 0.5 / 0.05).round() * 0.05;
            let half = stem * 0.5;
            vec![
                [c - half, 0.0],
                [c + half, 0.0],
                [c + half, long],
                [bar, long],
                [bar, long + thick],
                [0.0, long + thick],
                [0.0, long],
                [c - half, long],
            ]
        }
        LotFamily::U => {
            let (w, d) = (rng.metres(16.0, 26.0), rng.metres(12.0, 20.0));
            let arm = rng.metres(6.0, ((w - 4.0) * 0.5).min(8.0));
            let base = rng.metres(6.0, d - 4.0);
            vec![
                [0.0, 0.0],
                [w, 0.0],
                [w, d],
                [w - arm, d],
                [w - arm, base],
                [arm, base],
                [arm, d],
                [0.0, d],
            ]
        }
        LotFamily::ChamferedCorner => {
            let (w, d) = (rng.metres(8.0, 24.0), rng.metres(7.0, 16.0));
            let cut = rng.metres(2.0, 5.0);
            let mut ring = vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]];
            let corner = rng.below(4);
            let (prev, here, next) = (ring[(corner + 3) % 4], ring[corner], ring[(corner + 1) % 4]);
            let toward = |to: [f64; 2]| {
                let d = (DVec2::from_array(to) - DVec2::from_array(here)).normalize();
                (DVec2::from_array(here) + d * cut).to_array()
            };
            let cuts = [toward(prev), toward(next)];
            ring.splice(corner..=corner, cuts);
            ring
        }
        LotFamily::Wedge => {
            let (long, deep) = (rng.metres(12.0, 22.0), rng.metres(8.0, 14.0));
            let lean = rng.range(15.0, 35.0).to_radians();
            let short = long - deep * lean.tan();
            // The acute corner at the bottom or at the top of the slanted end.
            if rng.below(2) == 0 {
                vec![[0.0, 0.0], [long, 0.0], [short, deep], [0.0, deep]]
            } else {
                vec![[0.0, 0.0], [short, 0.0], [long, deep], [0.0, deep]]
            }
        }
    };
    let footprint = Footprint::new(ring).expect("a seeded lot is a valid footprint");
    let footprint = if family == LotFamily::Wedge {
        footprint
            .chamfered(60_f64.to_radians(), 1.2)
            .expect("a wedge's acute corner takes a 1.2 m chamfer")
    } else {
        footprint
    };
    let yaw = rng.range(0.0, std::f64::consts::TAU);
    let offset = DVec2::new(rng.range(-50.0, 50.0), rng.range(-50.0, 50.0));
    footprint.transformed(yaw, offset)
}

/// A whole lot spec from `seed`: family `LotFamily::ALL[seed % 6]`, a 3 m storey height, one to
/// three storeys, a program sized to the lot, and a roof.
///
/// A rectangle is gabled on its two short ends at 35 to 45 degrees; one seed in three of every
/// other family is a mansard (65 degrees for 1.2 m, then 20), and the rest are hipped at 30 to
/// 40 degrees.
pub fn seeded_spec(seed: u64) -> LotSpec {
    #[allow(clippy::cast_possible_truncation, reason = "seed % 6 is below 6")]
    let family = LotFamily::ALL[(seed % 6) as usize];
    let footprint = seeded_lot(family, seed);
    let mut rng = SplitMix64::new(seed ^ 0x7370_6563_0000_0000);
    let storeys = 1 + rng.below(3);
    let storey_height = 3.0;
    // Floor inside the exterior walls, less the stair core where there is one.
    let floor = footprint
        .offset(0.28)
        .map_or(footprint.area(), |line| line.area())
        - if storeys > 1 { 2.34 * 4.57 } else { 0.0 };
    #[allow(clippy::cast_precision_loss, reason = "room counts are below ten")]
    let fits = |count: usize, per_room: f64| floor / (count + 1) as f64 > per_room;
    let request = |id: &str, weight: f64, entrance: bool| RoomRequest {
        id: id.into(),
        weight,
        entrance,
        kind: None,
    };
    let mut ground = vec![
        request("hall", 1.0, true),
        request("living", 2.2, false),
        request("kitchen", 1.4, false),
    ];
    for (id, weight) in [("study", 1.0), ("wc", 0.4), ("store", 0.6)] {
        if !fits(ground.len(), 12.0) {
            break;
        }
        ground.push(request(id, weight, false));
    }
    let mut programs = vec![StoreyProgram { rooms: ground }];
    for _ in 1..storeys {
        let mut upper = vec![
            request("bed-1", 1.6, false),
            request("bed-2", 1.2, false),
            request("bath", 0.6, false),
        ];
        let mut next = 3;
        while upper.len() < 9 && fits(upper.len(), 11.0) {
            upper.push(request(&format!("bed-{next}"), 1.2, false));
            next += 1;
        }
        programs.push(StoreyProgram { rooms: upper });
    }
    let roof = if family == LotFamily::Rectangle {
        // The two shorter edges are the ends.
        let lengths: Vec<f64> = footprint
            .edges()
            .iter()
            .map(crate::FootprintEdge::length)
            .collect();
        let ends = if lengths[0] >= lengths[1] {
            vec![1, 3]
        } else {
            vec![0, 2]
        };
        RoofSpec::Gable {
            pitch: rng.range(35.0, 45.0).to_radians(),
            ends,
        }
    } else if (seed / 6) % 3 == 2 {
        RoofSpec::Mansard {
            lower: 65_f64.to_radians(),
            run: 1.2,
            upper: 20_f64.to_radians(),
        }
    } else {
        RoofSpec::Hip {
            pitch: rng.range(30.0, 40.0).to_radians(),
        }
    };
    LotSpec {
        id: format!("lot-{seed}"),
        footprint,
        street_edge: None,
        storey_height,
        storeys: programs,
        adjacent: vec![
            ["hall".into(), "kitchen".into()],
            ["hall".into(), "living".into()],
        ],
        roof,
        facade: None,
        materials: std::collections::BTreeMap::new(),
        seed,
        openings: super::OpeningSizes::default(),
        dress: None,
    }
}
