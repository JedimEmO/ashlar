//! The arithmetic of scatter tiles, with no ECS and no GPU in it: how a chunk is
//! cut into tiles, which levels a tile draws and which of them a plant is drawn
//! at, how many of its plants a thinned tile keeps, and the bytes one plant is
//! uploaded as.

use std::ops::Range;

use ashlar::scatter::{ScatterFileLayer, ScatterInstance, encode_normal};
use bevy::math::Vec3;

/// Bytes one plant takes in a tile's instance buffer: see [`pack_instance`].
pub const INSTANCE_BYTES: usize = 24;

/// How a chunk of `chunk_size` metres is cut into tiles for a stratum of
/// `footprint` metres: the tiles along one side, and the side of one tile.
///
/// The side asked for is `footprints` cells, held between `min_side` and the
/// chunk's own side, and then moved to the nearest side that divides the chunk
/// evenly.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a tile count of at least one and at most a few thousand"
)]
pub fn tile_grid(footprint: f64, chunk_size: f64, footprints: f32, min_side: f32) -> (u32, f32) {
    let chunk = chunk_size.max(f64::EPSILON);
    let low = f64::from(min_side).clamp(f64::EPSILON, chunk);
    let wanted = (f64::from(footprints) * footprint).clamp(low, chunk);
    let count = (chunk / wanted).round().clamp(1.0, 4096.0) as u32;
    (count, (chunk / f64::from(count)) as f32)
}

/// The tile `[ix, iz]` a chunk-local position stands in, on a grid of `count`
/// tiles a side over a chunk of `chunk_size` metres centred on its origin.
///
/// A position on the chunk's far edge belongs to the last tile.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the grid before it narrows"
)]
pub fn tile_of(position: [f32; 3], chunk_size: f64, count: u32) -> [u32; 2] {
    let last = f64::from(count.max(1) - 1);
    let index = |v: f32| {
        ((f64::from(v) / chunk_size + 0.5) * f64::from(count))
            .floor()
            .clamp(0.0, last) as u32
    };
    [index(position[0]), index(position[2])]
}

/// The points of one tile of a layer: their indices in the layer's list, in
/// the list's own order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TilePoints {
    /// The tile's place on the grid, `[ix, iz]`.
    pub tile: [u32; 2],
    /// Indices into [`ScatterFileLayer::points`], ascending.
    pub points: Vec<u32>,
}

/// Cuts a layer into tiles on a grid of `count` tiles a side, leaving out the
/// tiles no point stands in.
///
/// A layer's points are in ascending rank, and each tile keeps that order, so
/// a prefix of a tile is an even thinning of the tile.
#[must_use]
pub fn split_layer(layer: &ScatterFileLayer, chunk_size: f64, count: u32) -> Vec<TilePoints> {
    let mut tiles: std::collections::BTreeMap<[u32; 2], Vec<u32>> =
        std::collections::BTreeMap::new();
    for (index, point) in layer.points.iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            break;
        };
        tiles
            .entry(tile_of(point.position, chunk_size, count))
            .or_default()
            .push(index);
    }
    tiles
        .into_iter()
        .map(|(tile, points)| TilePoints { tile, points })
        .collect()
}

/// One rung of a species' ladder, or the distance past all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileLevel {
    /// The mesh level of this index among the species' mesh levels.
    Mesh(usize),
    /// The species' impostor, one camera-facing quad a plant.
    Impostor,
    /// Nothing: past the end of the species' last rung.
    Beyond,
}

/// How a plant is handed from one rung of its species' ladder to the next.
///
/// A plant is drawn at one rung, chosen from its own distance to the camera
/// and not from its tile's. Each plant measures that distance a little long
/// or short, by an amount taken from its seed, so the plants of a stand change
/// rung at different moments and the boundary between two rungs is a band of
/// mixed plants. Neither a line nor a tile's edge shows.
///
/// Where a pass can cut a fragment by a dither pattern, a plant also dissolves
/// from one rung into the next across a short stretch of its own, the two
/// drawn in complementary pixels. Elsewhere it changes at once, half way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handover {
    /// How much a plant's own measure of its distance varies, as a part of
    /// the distance: 0.25 is an eighth either way.
    pub band: f32,
    /// The stretch a plant dissolves across, as a part of the boundary's
    /// distance.
    pub dissolve: f32,
}

impl Handover {
    /// Every plant changes rung at the boundary's own distance, at once.
    pub const NONE: Self = Self {
        band: 0.0,
        dissolve: 0.0,
    };

    fn held(self) -> Self {
        Self {
            band: self.band.clamp(0.0, 1.0),
            dissolve: self.dissolve.clamp(0.0, 1.0),
        }
    }

    /// The distance a plant with `seed` takes itself to be at when it is
    /// `distance` metres from the camera. `scatter_plant.wesl` does the same
    /// sum.
    #[must_use]
    pub fn own_distance(self, distance: f32, seed: u16) -> f32 {
        let unit = (f32::from(seed) / 65535.0 * SEED_SPREAD).fract();
        distance * (1.0 + self.held().band * (unit - 0.5))
    }

    /// The rung that owns a plant which takes itself to be `own` metres off,
    /// on a ladder whose rungs end at `untils`: the one a pass with no dither
    /// draws it at. `None` past the last rung.
    #[must_use]
    pub fn rung_of(untils: &[Option<f32>], own: f32) -> Option<usize> {
        (0..untils.len()).find(|&rung| untils[rung].is_none_or(|end| own < end))
    }

    /// The rungs a tile has to draw when its plants are between `near` and
    /// `far` metres from a camera: every rung some plant of it may be drawn
    /// at, as a range of indices into `untils`.
    #[must_use]
    pub fn rungs(self, untils: &[Option<f32>], near: f32, far: f32) -> Range<usize> {
        let held = self.held();
        let (short, long) = (1.0 - held.band * 0.5, 1.0 + held.band * 0.5);
        let (early, late) = (1.0 - held.dissolve * 0.5, 1.0 + held.dissolve * 0.5);
        let (near, far) = (near * short, far.max(near) * long);
        let start = |rung: usize| {
            rung.checked_sub(1)
                .and_then(|before| untils[before])
                .unwrap_or(0.0)
        };
        let first = (0..untils.len())
            .find(|&rung| untils[rung].is_none_or(|end| near < end * late))
            .unwrap_or(untils.len());
        let last = (first..untils.len())
            .take_while(|&rung| far >= start(rung) * early)
            .count();
        first..first + last
    }

    /// Whether a plant of a tile between `near` and `far` metres may be part
    /// way through a boundary of `rung`, so the rung's draws need the dither.
    #[must_use]
    pub fn dissolves(self, untils: &[Option<f32>], rung: usize, near: f32, far: f32) -> bool {
        let held = self.held();
        if held.dissolve <= 0.0 {
            return false;
        }
        let (near, far) = (
            near * (1.0 - held.band * 0.5),
            far.max(near) * (1.0 + held.band * 0.5),
        );
        let (early, late) = (1.0 - held.dissolve * 0.5, 1.0 + held.dissolve * 0.5);
        let start = rung
            .checked_sub(1)
            .and_then(|before| untils.get(before).copied().flatten())
            .unwrap_or(0.0);
        let end = untils.get(rung).copied().flatten();
        near < start * late || end.is_some_and(|end| far >= end * early)
    }
}

/// How many times a plant's seed, as a fraction of one, is wound round before
/// its fraction is taken as the plant's place in the band of a boundary. The
/// seed also slides a plant's texture and the phase of its sway, and this
/// keeps the three apart.
pub const SEED_SPREAD: f32 = 251.0;

/// How a layer is thinned with distance.
///
/// The share of a layer's plants that is drawn falls from one at `thin_from`
/// metres to `keep` at `thin_to`. The share is worked out for each plant from
/// its own distance, in the vertex stage: a plant is drawn while its place in
/// its tile's rank order is under the share, and each plant drawn is
/// `1 / sqrt(share)` wider, so the ground a stand covers stays about the
/// same. A tile does not thin as one, so thinning shows no tile's outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thinning {
    /// Metres within which every plant is drawn.
    pub thin_from: f32,
    /// Metres from which the share is `keep`.
    pub thin_to: f32,
    /// The share drawn at `thin_to` and past it, in `0.0..=1.0`.
    pub keep: f32,
}

impl Thinning {
    /// Thins nothing at any distance.
    pub const NONE: Self = Self {
        thin_from: f32::MAX,
        thin_to: f32::MAX,
        keep: 1.0,
    };

    /// The share of a layer drawn at `distance`.
    #[must_use]
    pub fn share(&self, distance: f32) -> f32 {
        let keep = self.keep.clamp(0.0, 1.0);
        if distance <= self.thin_from {
            return 1.0;
        }
        if distance >= self.thin_to || self.thin_to <= self.thin_from {
            return keep;
        }
        let along = (distance - self.thin_from) / (self.thin_to - self.thin_from);
        1.0 + (keep - 1.0) * along
    }

    /// The widest a plant of this layer is ever drawn, as a multiple of its
    /// own width: what a tile's box allows for.
    #[must_use]
    pub fn widest(&self) -> f32 {
        widen(self.keep.clamp(0.0, 1.0))
    }
}

impl Default for Thinning {
    fn default() -> Self {
        Self::NONE
    }
}

/// How far a layer is drawn.
///
/// Every plant the layer's [`Thinning`] keeps is drawn out to `fade_from`
/// metres. From there the share drawn falls in a line to nothing at `end`,
/// and past `end` the layer is not drawn and its tiles queue no draw. The
/// plants that go are not made up for by widening the rest, so the layer
/// gets sparser until it is gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// Metres from which plants start to go.
    pub fade_from: f32,
    /// Metres past which nothing is drawn.
    pub end: f32,
}

impl Reach {
    /// Drawn at any distance.
    pub const NONE: Self = Self {
        fade_from: f32::MAX,
        end: f32::MAX,
    };

    /// The share of the plants [`Thinning`] keeps that is drawn at `distance`.
    #[must_use]
    pub fn share(&self, distance: f32) -> f32 {
        if distance <= self.fade_from {
            return 1.0;
        }
        if distance >= self.end || self.end <= self.fade_from {
            return 0.0;
        }
        1.0 - (distance - self.fade_from) / (self.end - self.fade_from)
    }
}

impl Default for Reach {
    fn default() -> Self {
        Self::NONE
    }
}

/// The width of the edge of a share, as a part of the share.
///
/// A plant whose rank is just under the share is drawn at full size, and one
/// up to this much over it is drawn smaller, down to nothing. So a plant
/// grows out of the ground as the camera nears and does not appear at once.
pub const SHARE_EDGE: f32 = 0.12;

/// The steps a plant's rank in its tile is held in: fourteen bits, which a
/// plant's instance has room for.
pub const RANK_STEPS: u16 = 16384;

/// The rank of the plant at `place` among the `count` plants of its tile that
/// are drawn, in rank order, as one of [`RANK_STEPS`] steps.
///
/// A tile's buffer is not in rank order, so each plant carries its rank. The
/// vertex stage draws a plant while its rank is under its layer's share.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a place under a count that fits a u32, scaled to fourteen bits"
)]
pub fn rank_step(place: u32, count: u32) -> u16 {
    let rank = (place as f32 + 0.5) / count.max(1) as f32;
    ((rank * f32::from(RANK_STEPS)) as u16).min(RANK_STEPS - 1)
}

/// How many of the plants whose ranks are `ranks`, ascending, are handed to
/// the GPU when the nearest of them draws `share` of the layer: the prefix of
/// that length. It holds every plant the vertex stage may draw at any size,
/// the ones on the [`SHARE_EDGE`] included. A share of nothing is no plant.
#[must_use]
pub fn kept(ranks: &[u16], share: f32) -> usize {
    if share <= 0.0 {
        return 0;
    }
    let reach = share * (1.0 + SHARE_EDGE);
    ranks.partition_point(|&rank| (f32::from(rank) + 0.5) / f32::from(RANK_STEPS) < reach)
}

/// How much wider a kept plant is drawn when `share` of its tile is drawn,
/// held to four times so a tile's last plant does not become a wall.
#[must_use]
pub fn widen(share: f32) -> f32 {
    if share >= 1.0 {
        1.0
    } else {
        (1.0 / share.max(1.0 / 16.0).sqrt()).min(4.0)
    }
}

/// Appends one plant to an instance buffer as [`INSTANCE_BYTES`] bytes: its
/// position as three floats, its turn and its seed as sixteen-bit fractions of
/// a full turn and of one, its scale as a float, the ground's normal as the
/// two signed bytes of [`encode_normal`], and `rank`, a [`rank_step`], as its
/// high and its low seven bits in a byte each.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a fraction in 0..1 scaled to sixteen bits"
)]
pub fn pack_instance(bytes: &mut Vec<u8>, instance: &ScatterInstance, rank: u16) {
    for value in instance.position {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let turn = (instance.yaw / std::f32::consts::TAU).rem_euclid(1.0);
    bytes.extend_from_slice(&((turn * 65535.0).round() as u16).to_le_bytes());
    bytes.extend_from_slice(&instance.seed.to_le_bytes());
    bytes.extend_from_slice(&instance.scale.to_le_bytes());
    let [u, v] = encode_normal(instance.normal);
    let rank = rank.min(RANK_STEPS - 1);
    bytes.extend_from_slice(&[
        u.to_le_bytes()[0],
        v.to_le_bytes()[0],
        (rank >> 7) as u8,
        (rank & 127) as u8,
    ]);
}

/// Distance from `point` to the nearest point of the box from `min` to `max`,
/// zero inside it.
#[must_use]
pub fn distance_to_box(point: Vec3, min: Vec3, max: Vec3) -> f32 {
    point.distance(point.clamp(min, max))
}

/// Distance from `point` to the farthest point of the box from `min` to `max`,
/// which is one of its corners.
#[must_use]
pub fn farthest_in_box(point: Vec3, min: Vec3, max: Vec3) -> f32 {
    (point - min).abs().max((point - max).abs()).length()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_side_divides_the_chunk_and_stays_in_its_bounds() {
        // 8 cells of 4 m is 32 m: two tiles a side of a 64 m chunk.
        assert_eq!(tile_grid(4.0, 64.0, 8.0, 8.0), (2, 32.0));
        // The default floor of 32 m holds a 1 m lattice to the same two.
        assert_eq!(tile_grid(1.0, 64.0, 8.0, 32.0), (2, 32.0));
        // 8 cells of 1 m is the 8 m floor.
        assert_eq!(tile_grid(1.0, 64.0, 8.0, 8.0), (8, 8.0));
        // Finer than the floor is held to it.
        assert_eq!(tile_grid(0.25, 64.0, 8.0, 8.0), (8, 8.0));
        // Wider than the chunk is the chunk.
        assert_eq!(tile_grid(20.0, 64.0, 8.0, 8.0), (1, 64.0));
        // 24 m does not divide 64 m: three tiles of 21.3 m do.
        let (count, side) = tile_grid(3.0, 64.0, 8.0, 8.0);
        assert_eq!(count, 3);
        assert!((side * 3.0 - 64.0).abs() < 1e-4);
    }

    #[test]
    fn a_tile_draws_every_rung_one_of_its_plants_may_be_at() {
        let untils = [Some(30.0), Some(90.0), Some(200.0)];
        let sharp = Handover::NONE;
        // Inside one rung a tile draws that rung alone.
        assert_eq!(sharp.rungs(&untils, 0.0, 29.0), 0..1);
        assert_eq!(sharp.rungs(&untils, 31.0, 80.0), 1..2);
        // Across a boundary it draws both sides, and across two all three.
        assert_eq!(sharp.rungs(&untils, 20.0, 40.0), 0..2);
        assert_eq!(sharp.rungs(&untils, 20.0, 95.0), 0..3);
        // Past the last rung it draws nothing.
        assert_eq!(sharp.rungs(&untils, 250.0, 280.0), 3..3);
        assert_eq!(sharp.rungs(&untils, 150.0, 280.0), 2..3);
        // A last rung with no end is drawn at any distance.
        assert_eq!(sharp.rungs(&[Some(30.0), None], 1.0e6, 2.0e6), 1..2);
        assert_eq!(sharp.rungs(&[], 1.0, 2.0), 0..0);

        // A band and a dissolve widen what a tile near a boundary draws: a
        // plant 27 m off may take itself to be past 30 m.
        let soft = Handover {
            band: 0.25,
            dissolve: 0.1,
        };
        assert_eq!(soft.rungs(&untils, 0.0, 24.0), 0..1);
        assert_eq!(soft.rungs(&untils, 0.0, 27.0), 0..2);
        assert_eq!(soft.rungs(&untils, 34.0, 60.0), 0..2);
        assert_eq!(soft.rungs(&untils, 37.0, 60.0), 1..2);
        // Only the draws of a tile that may hold a plant part way through a
        // boundary need the dither.
        assert!(!soft.dissolves(&untils, 0, 0.0, 24.0));
        assert!(soft.dissolves(&untils, 0, 0.0, 27.0));
        assert!(soft.dissolves(&untils, 1, 34.0, 60.0));
        assert!(!soft.dissolves(&untils, 1, 37.0, 60.0));
        assert!(!sharp.dissolves(&untils, 0, 0.0, 40.0));
    }

    #[test]
    fn every_plant_has_one_rung_and_a_stand_changes_across_a_band() {
        let untils = [Some(30.0), Some(90.0)];
        let soft = Handover {
            band: 0.25,
            dissolve: 0.1,
        };
        // No seed moves a plant more than an eighth of its distance.
        let mut spread = (f32::INFINITY, f32::NEG_INFINITY);
        for seed in (0..=u16::MAX).step_by(7) {
            let own = soft.own_distance(100.0, seed);
            spread = (spread.0.min(own), spread.1.max(own));
        }
        assert!(
            spread.0 >= 87.5 && spread.0 < 88.5,
            "nearest is {}",
            spread.0
        );
        assert!(
            spread.1 <= 112.5 && spread.1 > 111.5,
            "farthest is {}",
            spread.1
        );
        // At the boundary's own distance about half of a stand is on each
        // side of it, well before it none has changed and well past it all.
        let share_past = |distance: f32| {
            let seeds = (0..=u16::MAX).step_by(13);
            let all = seeds.clone().count();
            let past = seeds
                .filter(|&seed| {
                    Handover::rung_of(&untils, soft.own_distance(distance, seed)) == Some(1)
                })
                .count();
            #[expect(clippy::cast_precision_loss, reason = "a few thousand seeds")]
            let share = past as f32 / all as f32;
            share
        };
        assert!(share_past(26.0).abs() < f32::EPSILON);
        assert!((share_past(30.0) - 0.5).abs() < 0.03);
        assert!((share_past(32.0) - 0.75).abs() < 0.05);
        assert!((share_past(35.0) - 1.0).abs() < f32::EPSILON);
        assert_eq!(Handover::rung_of(&untils, 95.0), None);
        assert_eq!(Handover::rung_of(&[Some(30.0), None], 1.0e6), Some(1));
    }

    #[test]
    fn thinning_keeps_a_share_and_widens_what_it_keeps() {
        let none = Thinning::default();
        assert!((none.share(1.0e6) - 1.0).abs() < f32::EPSILON);
        let thin = Thinning {
            thin_from: 20.0,
            thin_to: 60.0,
            keep: 0.25,
        };
        assert!((thin.share(10.0) - 1.0).abs() < f32::EPSILON);
        assert!((thin.share(40.0) - 0.625).abs() < 1e-6);
        assert!((thin.share(60.0) - 0.25).abs() < 1e-6);
        assert!((thin.share(500.0) - 0.25).abs() < 1e-6);
        assert!((widen(0.25) - 2.0).abs() < 1e-6);
        assert!((widen(1.0) - 1.0).abs() < f32::EPSILON);
        assert!((thin.widest() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_reach_fades_a_layer_to_nothing() {
        let none = Reach::default();
        assert!((none.share(1.0e6) - 1.0).abs() < f32::EPSILON);
        let reach = Reach {
            fade_from: 40.0,
            end: 60.0,
        };
        assert!((reach.share(10.0) - 1.0).abs() < f32::EPSILON);
        assert!((reach.share(50.0) - 0.5).abs() < 1e-6);
        assert!(reach.share(60.0).abs() < f32::EPSILON);
        assert!(reach.share(500.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_prefix_of_ranks_holds_the_share_and_its_edge() {
        let ranks: Vec<u16> = (0..100).map(|place| rank_step(place, 100)).collect();
        assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(kept(&ranks, 1.0), 100);
        // A quarter and the edge of it: 28 of a hundred.
        assert_eq!(kept(&ranks, 0.25), 28);
        assert_eq!(kept(&ranks, 0.95), 100);
        assert_eq!(kept(&ranks, 0.0), 0);
        assert_eq!(kept(&[], 1.0), 0);
        // A few plants of a tile of a hundred, as one of its cells holds them:
        // the ones under the share are kept, wherever they are in the tile.
        let cell = [ranks[3], ranks[20], ranks[30], ranks[90]];
        assert_eq!(kept(&cell, 0.25), 2);
        assert_eq!(kept(&cell, 0.5), 3);
        // The last plant of a tile has the last step, not one past it.
        assert_eq!(rank_step(0, 1), RANK_STEPS / 2);
        assert_eq!(rank_step(49_999, 50_000), RANK_STEPS - 1);
    }

    #[test]
    fn a_plant_is_twenty_four_bytes() {
        let mut bytes = Vec::new();
        pack_instance(
            &mut bytes,
            &ScatterInstance {
                position: [1.0, 2.0, 3.0],
                yaw: std::f32::consts::PI,
                scale: 1.5,
                rank: 0.0,
                seed: 513,
                normal: [0.6, 0.8, 0.0],
            },
            5 * 128 + 9,
        );
        assert_eq!(bytes.len(), INSTANCE_BYTES);
        assert_eq!(&bytes[12..14], &32768_u16.to_le_bytes());
        assert_eq!(&bytes[14..16], &513_u16.to_le_bytes());
        assert_eq!(&bytes[16..20], &1.5_f32.to_le_bytes());
        // 0.6 and 0.8 over their sum of 1.4 is 3/7 on both axes of the pair.
        assert_eq!(&bytes[20..24], &[54, 54, 5, 9]);
    }

    #[test]
    fn the_distance_to_a_box_is_zero_inside_it() {
        let (min, max) = (Vec3::ZERO, Vec3::splat(2.0));
        assert!(distance_to_box(Vec3::ONE, min, max).abs() < f32::EPSILON);
        assert!((distance_to_box(Vec3::new(5.0, 1.0, 1.0), min, max) - 3.0).abs() < 1e-6);
        // The farthest point from (5, 1, 1) is a corner at x = 0.
        let far = farthest_in_box(Vec3::new(5.0, 1.0, 1.0), min, max);
        assert!((far - 27.0_f32.sqrt()).abs() < 1e-6);
    }
}
