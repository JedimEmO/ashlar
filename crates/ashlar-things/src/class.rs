//! Classes of thing: how far each is drawn, how it coarsens, what casts, what it may cost.
//!
//! Reach and shadows are set per class and not per thing. A bed is seen across a room and
//! casts; a cup changes level at three metres, is gone at twenty and casts nothing, so the
//! sun's cascades and a room light's cube map see the furniture and not the clutter. The
//! class is cooked into a thing file's level ladder, so a renderer needs no per-class rule.

use ashlar::LodPolicy;

/// How a kind of thing is drawn: its levels, how far, what casts, what it may cost.
#[derive(Clone, Debug, PartialEq)]
pub struct ThingClass {
    /// `furniture`, `small`, `outdoor`, `tiny`, or a game's own.
    pub id: String,
    /// Level 0 first. The last level's `until` is the reach: nothing is drawn past it.
    pub levels: Vec<ClassLevel>,
}

/// One level of a class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassLevel {
    /// Metres from the camera at which this level hands over to the next, or stops.
    pub until: f32,
    /// The level's [`LodPolicy::min_feature`]: what is thinner is left out.
    pub min_feature: f64,
    /// The level's [`LodPolicy::segment_scale`].
    pub segment_scale: f64,
    /// Whether things of the class cast shadows at this level.
    pub cast_shadows: bool,
    /// The most triangles one thing of the class may have at this level.
    pub max_triangles: u32,
}

impl ClassLevel {
    const fn new(
        until: f32,
        min_feature: f64,
        segment_scale: f64,
        cast_shadows: bool,
        max_triangles: u32,
    ) -> Self {
        Self {
            until,
            min_feature,
            segment_scale,
            cast_shadows,
            max_triangles,
        }
    }
}

impl ThingClass {
    /// Beds, chests, shelves: 15 m / 40 m / 60 m, casts at every level, 14,000 / 3,500 /
    /// 400 triangles. Feature sizes 0, 1 cm and 5 cm, so a groove goes at level 1 and a
    /// stand-in from 5 cm takes over at level 2.
    #[must_use]
    pub fn furniture() -> Self {
        Self {
            id: "furniture".into(),
            levels: vec![
                ClassLevel::new(15.0, 0.0, 1.0, true, 14_000),
                ClassLevel::new(40.0, 0.01, 0.5, true, 3_500),
                ClassLevel::new(60.0, 0.05, 0.25, true, 400),
            ],
        }
    }

    /// Books, cups, slates: 3 m / 10 m / 20 m, casts nothing, 900 / 150 / 24 triangles.
    /// Feature sizes 0, 3 mm and 2 cm.
    #[must_use]
    pub fn small() -> Self {
        Self {
            id: "small".into(),
            levels: vec![
                ClassLevel::new(3.0, 0.0, 1.0, false, 900),
                ClassLevel::new(10.0, 0.003, 0.5, false, 150),
                ClassLevel::new(20.0, 0.02, 0.25, false, 24),
            ],
        }
    }

    /// Things in the open: 6 m / 25 m / 50 m, casts at level 0 only, 900 / 150 / 24 triangles.
    /// Feature sizes 0, 3 mm and 2 cm. A bucket in a yard is seen from the street and stands
    /// in the sun, where a cup on a shelf is neither.
    #[must_use]
    pub fn outdoor() -> Self {
        Self {
            id: "outdoor".into(),
            levels: vec![
                ClassLevel::new(6.0, 0.0, 1.0, true, 900),
                ClassLevel::new(25.0, 0.003, 0.5, false, 150),
                ClassLevel::new(50.0, 0.02, 0.25, false, 24),
            ],
        }
    }

    /// Cutlery, coins: 1.5 m / 6 m, casts nothing, 300 / 40 triangles. Feature sizes 0 and
    /// 2 mm.
    #[must_use]
    pub fn tiny() -> Self {
        Self {
            id: "tiny".into(),
            levels: vec![
                ClassLevel::new(1.5, 0.0, 1.0, false, 300),
                ClassLevel::new(6.0, 0.002, 0.5, false, 40),
            ],
        }
    }

    /// The ladder a thing file is cooked with, and its shadows, one flag a level. Every
    /// level has its `until`, the last one included, so nothing of the class is drawn past
    /// its reach.
    #[must_use]
    pub fn ladder(&self) -> (Vec<LodPolicy>, Vec<bool>) {
        self.levels
            .iter()
            .map(|level| {
                (
                    LodPolicy {
                        until: Some(level.until),
                        min_feature: level.min_feature,
                        segment_scale: level.segment_scale,
                        drop_interior: false,
                        cell: None,
                    },
                    level.cast_shadows,
                )
            })
            .unzip()
    }

    /// The farthest a thing of the class is drawn, metres: the last level's `until`.
    #[must_use]
    pub fn reach(&self) -> f32 {
        self.levels.last().map_or(0.0, |level| level.until)
    }
}
