//! A sheer fall: the brink the water leaves, the sheet that falls from it,
//! the rocks that stand in its lip and the rock a world dresses it with.
//!
//! A [`RiverFall`] steeper than one in two is sheer. The bed under it is a
//! step and not a ramp, the water stands at its upper level as far as the
//! brink and at its lower level from there, and between the two hangs a
//! sheet cooked from the fall alone: it leaves the brink level, falls as a
//! thrown thing falls by the speed of the water above, and is parted into
//! tongues by the rocks in the lip.

use ashlar::glam::{DVec2, DVec3};

use super::{PreparedPoly, RiverFall, RiverSpline, RockSite, hash2, smoothstep_f64, value2};

/// Metres of a sheet's along coordinate that pass a point of it each second.
/// A renderer that scrolls its streaks by this draws them falling at the
/// water's speed, since the coordinate is laid out by the time fallen.
pub const SHEET_PACE: f64 = 3.0;

const GRAVITY: f64 = 9.81;

/// What a piece of a fall's rock is, which says how a world poses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FallRockKind {
    /// A stone standing in the lip, which parts the sheet.
    Lip,
    /// The bedded face behind the sheet, as wide as the channel.
    Ledge,
    /// A crag of the cliff either side of the plunge pool.
    Crag,
    /// A shoulder of rock at an end of the lip.
    Outcrop,
    /// A block fallen to the foot.
    Block,
    /// A heap of scree against the foot of the cliff.
    Scree,
}

/// A piece of the rock a sheer fall is dressed with: [`RiverSpline::fall_rocks`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallRock {
    /// What it is.
    pub kind: FallRockKind,
    /// World `[x, z]`: the middle of a stone, a block or an outcrop, and the
    /// middle of the foot of a ledge's or a crag's face.
    pub xz: [f64; 2],
    /// The way a ledge or a crag faces, a unit world `[x, z]`; for the
    /// others a direction to turn them by.
    pub facing: [f64; 2],
    /// Metres across.
    pub size: f64,
    /// World `Y` of its top.
    pub top: f64,
    /// How wet the spray keeps it, `0.0..=1.0`.
    pub wet: f64,
}

impl RiverFall {
    /// A number of its own, for the choices its rocks are made by.
    fn seed(&self) -> u64 {
        self.at.to_bits() ^ self.drop.to_bits().rotate_left(17) ^ 0x5fa1
    }

    /// Metres from the source to the middle of the lip, along a river
    /// `length` metres long.
    pub(crate) fn lip(&self, length: f64) -> f64 {
        (self.at - self.span * 0.5).max(0.0) * length
    }

    /// Metres from the source to where the water leaves the rock, `dist`
    /// metres from the centreline of a channel whose bank stands `half`
    /// from it. The lip is a bow, furthest upstream mid-channel, and past
    /// the banks the cliff it belongs to runs on downstream round the pool.
    pub(crate) fn brink(&self, length: f64, dist: f64, half: f64) -> f64 {
        let half = half.max(0.2);
        let ashore = dist - half;
        let bow = if ashore <= 0.0 {
            0.45 * (dist / half).powi(2)
        } else {
            0.45 + (0.8 * self.drop + 1.2) * smoothstep_f64(0.0, 4.5, ashore)
                + (value2(DVec2::new(ashore * 0.4, 3.5), self.seed()) - 0.5)
                    * 1.4
                    * smoothstep_f64(0.5, 3.0, ashore)
        };
        self.lip(length) + bow
    }

    /// How far through the fall the ground is, 0 above and 1 below: a
    /// step under the brink of a sheer fall, a slope well away from it.
    ///
    /// The step stands `hold` metres past the brink. A height field has a
    /// sample every cell, so its step is a ramp a cell long that starts
    /// anywhere in the cell before it; held out by most of a cell, the ramp
    /// starts under the lip or past it and the lip's water has rock under
    /// it.
    pub(crate) fn fallen_at(
        &self,
        length: f64,
        along: f64,
        dist: f64,
        half: f64,
        hold: f64,
    ) -> f64 {
        if !self.sheer {
            return RiverSpline::fallen(self, along);
        }
        let from = self.brink(length, dist, half) + 0.15 + hold;
        let soft = 0.4 + 6.0 * smoothstep_f64(3.0, 12.0, dist - half);
        smoothstep_f64(from, from + soft, along * length)
    }

    /// The same for the water: all of it at once at the brink of a sheer
    /// fall.
    pub(crate) fn poured_at(&self, length: f64, along: f64, dist: f64, half: f64) -> f64 {
        if !self.sheer {
            return RiverSpline::fallen(self, along);
        }
        if along * length < self.brink(length, dist, half) {
            0.0
        } else {
            1.0
        }
    }

    /// How many times its depth the channel has `metres` past the brink
    /// (negative above it): a sill the water thins over, and a pool the
    /// sheet has dug.
    pub(crate) fn depth_gain(&self, metres: f64) -> f64 {
        if !self.sheer {
            return 1.0;
        }
        if metres < 0.0 {
            1.0 - 0.65 * smoothstep_f64(-3.5, -0.4, metres)
        } else {
            1.0 + 0.5 * (-((metres - 1.5) / 3.0).powi(2)).exp()
        }
    }

    /// Seconds the sheet falls before it meets the pool.
    pub(crate) fn fall_seconds(&self) -> f64 {
        (2.0 * self.drop / GRAVITY).sqrt()
    }
}

/// A sheer fall of a river, measured out along its prepared centreline.
///
/// What every sample of it asks the same is worked out once, when it is
/// made: the speed of the reach above and the stones in its lip. A terrain
/// keeps its rivers' sheers for as long as it is sampled.
pub(crate) struct Sheer<'a> {
    pub(crate) fall: &'a RiverFall,
    river: &'a RiverSpline,
    /// Metres of the prepared centreline, source to mouth.
    length: f64,
    /// [`RiverSpline::base_speed`].
    base_speed: f64,
    /// [`Self::lip_stones`].
    stones: Vec<(f64, f64)>,
    /// The middle of the lip.
    pub(crate) origin: DVec2,
    /// The way the river runs there.
    pub(crate) tan: DVec2,
    /// To the right of that.
    pub(crate) right: DVec2,
    /// Half the channel's width there.
    pub(crate) half: f64,
    /// The water's level above and below.
    pub(crate) upper: f64,
    pub(crate) lower: f64,
}

impl<'a> Sheer<'a> {
    /// Every sheer fall of `river`, whose prepared centreline is `poly`.
    pub(crate) fn of(river: &'a RiverSpline, poly: &PreparedPoly) -> Vec<Self> {
        if !river.falls.iter().any(|fall| fall.sheer) {
            return Vec::new();
        }
        let base_speed = river.base_speed_over(poly.length);
        river
            .falls
            .iter()
            .filter(|fall| fall.sheer)
            .map(|fall| {
                let share = fall.lip(poly.length) / poly.length;
                let (origin, tan, _) = poly.at(share);
                let upper = river.level_at((share - 1e-6).max(0.0));
                let half = river.half_width_at(share);
                Self {
                    fall,
                    river,
                    length: poly.length,
                    base_speed,
                    stones: stones_of(river, fall, half),
                    origin,
                    tan,
                    right: DVec2::new(tan.y, -tan.x),
                    half,
                    upper,
                    lower: upper - fall.drop,
                }
            })
            .collect()
    }

    /// World `[x, z]` of the point `down` metres downstream of the middle
    /// of the lip and `across` metres to the right.
    pub(crate) fn point(&self, down: f64, across: f64) -> DVec2 {
        self.origin + self.tan * down + self.right * across
    }

    /// Metres downstream of the middle of the lip at which the water leaves
    /// the rock, `across` metres from the centreline.
    pub(crate) fn bow(&self, across: f64) -> f64 {
        self.fall.brink(self.length, across.abs(), self.half) - self.fall.lip(self.length)
    }

    /// Metres a second the water leaves the lip at, `u` of the half width
    /// from the centreline: the speed of the reach above, never still.
    pub(crate) fn launch(&self, u: f64) -> f64 {
        let squeeze = self.river.width.max(0.4) / (2.0 * self.half).max(0.4);
        let u = u.abs().min(1.0);
        (1.0 + 0.9 * self.base_speed * squeeze * (1.0 - 0.75 * u * u)).min(3.4)
    }

    /// Metres past the brink at which the sheet meets the pool.
    pub(crate) fn throw(&self, u: f64) -> f64 {
        self.launch(u) * self.fall.fall_seconds()
    }

    /// What the fall does to the water at `q`, which lies `along` the
    /// river, `dist` metres from its centreline and `across` its half
    /// width, and would run at `undisturbed`: the white water it adds, how
    /// much of the white the brink leaves (water goes over as glass), and
    /// how the water runs with the fall there.
    pub(crate) fn stir(
        &self,
        along: f64,
        dist: f64,
        across: f64,
        q: DVec2,
        undisturbed: DVec2,
    ) -> (f64, f64, DVec2) {
        let length = self.length;
        let metres = along * length;
        let brink = self.fall.brink(length, dist, self.half);
        let high = (self.fall.drop / 1.5).min(1.0);
        if metres < brink {
            let glass = 1.0 - 0.85 * smoothstep_f64(-5.0, -1.0, metres - brink);
            return (0.0, glass, undisturbed);
        }
        // Churned white where the sheet lands and behind it, thinning on
        // down the pool.
        let below = metres - brink - self.throw(across);
        let reach = 1.0 + 0.9 * self.fall.drop;
        let white = high
            * if below < 0.3 {
                1.0
            } else {
                (-(below - 0.3) / (1.0 + 1.8 * reach)).exp()
            };
        // The pool is slack under the fall, and wells outward from where
        // the sheet lands, which carries its foam out in arcs.
        let out = q - self.point(self.throw(0.0), 0.0);
        // Gently: a renderer carries its foam along the field, and a field
        // that changes by more than a third of a metre a second in a metre
        // tears the foam into smears.
        let well = (out.length() / 2.5).min(1.0) * (-out.length() / (1.5 * reach)).exp();
        let run = undisturbed * (1.0 - 0.75 * (-below.max(0.0) / (2.0 * reach)).exp())
            + out.try_normalize().unwrap_or(self.tan) * (0.7 * high * well);
        (white, 1.0, run)
    }

    /// The stones in the lip: where across, as a share of the half width,
    /// and how wide.
    pub(crate) fn lip_stones(&self) -> &[(f64, f64)] {
        &self.stones
    }

    /// The lip's stones as the rocks the water runs round.
    pub(crate) fn lip_sites(&self) -> Vec<RockSite> {
        self.lip_stones()
            .iter()
            .map(|&(u, radius)| {
                let across = u * self.half;
                RockSite {
                    xz: self.point(self.bow(across) - 0.2, across).to_array(),
                    radius,
                    downstream: self.tan.to_array(),
                }
            })
            .collect()
    }

    /// How much water the sheet has `u` of the half width from the
    /// centreline and `share` of the way down, `0.0..=1.0`: thin at its
    /// edges, parted below each stone in the lip and closing again as it
    /// falls, ragged everywhere.
    pub(crate) fn thickness(&self, u: f64, share: f64) -> f64 {
        let mut thick = 1.0 - smoothstep_f64(0.66, 0.98, u.abs());
        for &(at, radius) in self.lip_stones() {
            let width = radius * (1.35 - 0.55 * share);
            let gap = (-(((u - at) * self.half) / width.max(0.05)).powi(2)).exp();
            thick *= 1.0 - gap * (1.0 - 0.55 * share);
        }
        // No two tongues carry the same water: each has its own share, by
        // which side of each stone it lies.
        let tongue = self
            .lip_stones()
            .iter()
            .filter(|(at, _)| u > *at)
            .fold(0_i64, |tongues, _| tongues + 1);
        let share_of = 0.7 + 0.3 * hash2(tongue, 31, self.fall.seed());
        let ragged = value2(DVec2::new(u * self.half * 1.7, 7.5), self.fall.seed());
        (thick * share_of * (0.75 + 0.25 * ragged)).clamp(0.0, 1.0)
    }

    /// A vertex of the sheet `u` of the half width across and `seconds`
    /// into its fall: where it is, its normal, and how far down it is as a
    /// share of the drop.
    pub(crate) fn sheet_point(&self, u: f64, seconds: f64) -> (DVec3, DVec3, f64) {
        let across = u * self.half * 1.03;
        let speed = self.launch(u);
        // The tongues spread a little as they fall.
        let at = self.point(
            self.bow(across) + speed * seconds,
            across * (1.0 + 0.05 * seconds),
        );
        let fallen = 0.5 * GRAVITY * seconds * seconds;
        let normal = DVec3::new(
            self.tan.x * GRAVITY * seconds,
            speed,
            self.tan.y * GRAVITY * seconds,
        )
        .normalize();
        (
            DVec3::new(at.x, self.upper - fallen, at.y),
            normal,
            (fallen / self.fall.drop).clamp(0.0, 1.0),
        )
    }

    /// The rock this fall is dressed with.
    fn rocks(&self) -> Vec<FallRock> {
        let seed = self.fall.seed() ^ 0x77;
        let draw = |k: i64, stream: i64| hash2(k, stream, seed);
        let turned = |k: i64| {
            let angle = draw(k, 9) * std::f64::consts::TAU;
            [angle.cos(), angle.sin()]
        };
        let mut rocks = Vec::new();
        for (site, k) in self.lip_sites().into_iter().zip(0_i64..) {
            rocks.push(FallRock {
                kind: FallRockKind::Lip,
                xz: site.xz,
                facing: turned(k),
                size: site.radius * 2.6,
                top: self.upper + 0.22 + 0.5 * site.radius,
                wet: 1.0,
            });
        }
        // The face behind the sheet, its top under the water of the lip.
        rocks.push(FallRock {
            kind: FallRockKind::Ledge,
            xz: self.point(0.95, 0.0).to_array(),
            facing: self.tan.to_array(),
            size: 2.0 * self.half * 1.3,
            top: self.upper - 0.3,
            wet: 1.0,
        });
        let mut k = 10_i64;
        for side in [-1.0, 1.0] {
            self.flank(side, &mut k, &mut rocks);
        }
        rocks
    }

    /// The rock down one side of the fall, `flank` being 1 to the right of
    /// the way the river runs: a shoulder, the cliff's crags, scree and
    /// blocks. `k` numbers the rocks for the choices each is made by.
    fn flank(&self, flank: f64, k: &mut i64, rocks: &mut Vec<FallRock>) {
        let seed = self.fall.seed() ^ 0x77;
        let draw = |k: i64, stream: i64| hash2(k, stream, seed);
        let drop = self.fall.drop;
        let side = flank;
        let turned = |k: i64| {
            let angle = draw(k, 9) * std::f64::consts::TAU;
            [angle.cos(), angle.sin()]
        };

        // A shoulder at the end of the lip, which the sheet's edge
        // tucks in behind.
        let across = side * (self.half + 1.25);
        rocks.push(FallRock {
            kind: FallRockKind::Outcrop,
            xz: self.point(self.bow(across) - 0.35, across).to_array(),
            facing: turned(*k),
            size: 2.3 + 0.35 * drop + 0.5 * draw(*k, 1),
            top: self.upper + 0.75 + 0.25 * drop * draw(*k, 2),
            // It stands clear of the water and is wet where spray reaches
            // it. A rock kept wet all over is one sheen, whatever it is of.
            wet: 0.3,
        });
        *k += 1;
        // The cliff, round the pool.
        // Each further out is smaller, lower and drier, and a low
        // fall has no third.
        for (out, share, lower, wet) in [
            (1.9, 1.0, 0.0, 0.5),
            (5.2, 0.88, 0.3, 0.2),
            (9.0, 0.76, 0.6, 0.0),
        ] {
            if out > 6.0 && drop < 3.0 {
                continue;
            }
            let across = side * (self.half + out + 0.6 * draw(*k, 1));
            let (near, far) = (self.bow(across - side * 0.5), self.bow(across + side * 0.5));
            let facing = (self.tan - self.right * (side * (far - near)))
                .try_normalize()
                .unwrap_or(self.tan);
            rocks.push(FallRock {
                kind: FallRockKind::Crag,
                xz: (self.point(self.bow(across), across) + facing * 0.5).to_array(),
                facing: facing.to_array(),
                size: (3.4 + 0.7 * drop) * share,
                top: self.upper + 1.5 - lower + 0.4 * draw(*k, 2),
                wet,
            });
            *k += 1;
        }
        // Scree lies along the foot of the cliff and hides where the
        // ground's step meets the bank.
        for out in [3.4, 7.4] {
            let across = side * (self.half + out + 0.8 * (draw(*k, 1) - 0.5));
            rocks.push(FallRock {
                kind: FallRockKind::Scree,
                xz: self
                    .point(self.bow(across) + 1.3 + 0.6 * draw(*k, 3), across)
                    .to_array(),
                facing: turned(*k),
                size: 2.2 + 1.2 * draw(*k, 2),
                top: self.lower + 1.25 + 0.5 * draw(*k, 4),
                wet: if out < 4.0 { 0.25 } else { 0.0 },
            });
            *k += 1;
        }
        // Blocks at the foot: in the pool's edge beside the landing,
        // on down the bank, and under the cliff.
        let throw = self.throw(0.8);
        for (down, out, girth, lift, wet) in [
            (throw + 0.1, -0.15, 1.25, 0.34, 1.0),
            (throw + 1.7, 0.45, 0.85, 0.45, 0.6),
            (throw + 1.2, 2.6, 1.05, 1.1, 0.3),
            // Broken from the cliff and lying against it, one on
            // another.
            (0.9, 1.1, 1.7, 0.95, 0.55),
            (0.7, 2.9, 1.35, 1.75, 0.3),
            (1.5, 3.6, 1.5, 0.8, 0.15),
        ] {
            let across = side * (self.half + out + 0.5 * (draw(*k, 1) - 0.5));
            let girth = girth * (0.6 + 0.9 * draw(*k, 2)) * (drop / 2.4).clamp(0.7, 1.5);
            rocks.push(FallRock {
                kind: FallRockKind::Block,
                xz: self
                    .point(self.bow(across) + down + (draw(*k, 3) - 0.5), across)
                    .to_array(),
                facing: turned(*k),
                size: girth,
                top: self.lower + lift * girth.max(0.8),
                wet,
            });
            *k += 1;
        }
    }
}

/// The stones in the lip of `fall`, a sheer fall of `river` whose channel
/// is `half` metres from centreline to bank there: where across, as a share
/// of the half width, and how wide.
fn stones_of(river: &RiverSpline, fall: &RiverFall, half: f64) -> Vec<(f64, f64)> {
    if river.bare_falls {
        return Vec::new();
    }
    let width = 2.0 * half;
    let seed = fall.seed();
    let draw = |k: i64, stream: i64| hash2(k, stream, seed);
    let places: &[f64] = if width < 2.6 {
        &[0.1]
    } else if width < 6.5 {
        &[-0.44, 0.24]
    } else {
        &[-0.52, 0.02, 0.5]
    };
    places
        .iter()
        .zip(0_i64..)
        .map(|(&u, k)| {
            (
                u + (draw(k, 1) - 0.5) * 0.16,
                (0.16 + 0.2 * draw(k, 2)) * (width / 4.4).clamp(0.8, 1.6),
            )
        })
        .collect()
}

impl RiverSpline {
    /// The level the channel is cut to and how many times its depth it
    /// has, at a point `dist` metres from the centreline of a river
    /// `length` metres long whose bank stands `half` from it. The level is
    /// the water's, but that the bed of a sheer fall holds its upper level
    /// `hold` metres past the brink ([`RiverFall::fallen_at`]); the depth
    /// is less over the sill above a sheer fall and more in its pool.
    pub(crate) fn cut_at(
        &self,
        length: f64,
        along: f64,
        dist: f64,
        half: f64,
        hold: f64,
    ) -> (f64, f64) {
        let even =
            self.water_elevation[0] + (self.water_elevation[1] - self.water_elevation[0]) * along;
        let level = self.falls.iter().fold(even, |level, fall| {
            level + fall.drop * (1.0 - fall.fallen_at(length, along, dist, half, hold))
        });
        let gain = self
            .falls
            .iter()
            .map(|fall| fall.depth_gain(along * length - fall.brink(length, dist, half) - hold))
            .product();
        (level, gain)
    }

    /// The rock that belongs to each sheer fall of the river: stones in the
    /// lip that part the sheet, the bedded face behind it, a shoulder at
    /// each end of the lip, crags of the cliff down both sides of the plunge
    /// pool and blocks fallen to the foot.
    ///
    /// The terrain cooks none of it. A world places a rock at each
    /// (`ashlar-world` does for every river it is given), as it places a
    /// boulder at each of [`Self::rock_sites`]. A rapid has none.
    #[must_use]
    pub fn fall_rocks(&self) -> Vec<FallRock> {
        if self.bare_falls || !self.falls.iter().any(|fall| fall.sheer) {
            return Vec::new();
        }
        let course = PreparedPoly::from_points(&self.points, 0.0);
        Sheer::of(self, &course)
            .iter()
            .flat_map(Sheer::rocks)
            .collect()
    }
}
