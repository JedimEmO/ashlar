//! Which place the game walks: the settlement, the station or the metropolis.
//!
//! The content step writes each place under its own directory of the asset
//! root, the settlement at the top, the station under `station/` and the
//! metropolis under `metropolis/`, and the game reads one of them. `--place
//! station` picks it natively; a browser has no command line, so a page
//! picks it with `?place=station`
//! ([`crate::page`]), over the place the build was compiled for, `ASHLAR_PLACE`
//! ([`Place::from_build`]).
//!
//! Everything else the game does is the same in both: the walker, the looks,
//! the capture, the tour's machinery and the play layer. What differs is
//! where the files are, where the player starts, which stills the tour takes,
//! and the sky (see [`crate::space`]).
use ashlar_bevy::prelude::MapCopy;
use bevy::prelude::*;

use crate::{capture, landmarks};

/// The place the game walks.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// The river valley, its hamlet and its keep, under a day and a storm.
    #[default]
    Settlement,
    /// The space station: one deck of pressure sections, a planet out of
    /// the viewports.
    Station,
    /// The metropolis: a district of the dark city by night, in the rain.
    Metropolis,
}

impl Place {
    /// Every place, in the order the panel offers them.
    pub const ALL: [Self; 3] = [Self::Settlement, Self::Station, Self::Metropolis];

    /// `"settlement"`, `"station"` or `"metropolis"`; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "settlement" => Some(Self::Settlement),
            "station" => Some(Self::Station),
            "metropolis" => Some(Self::Metropolis),
            _ => None,
        }
    }

    /// The name [`Place::parse`] reads back.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Settlement => "settlement",
            Self::Station => "station",
            Self::Metropolis => "metropolis",
        }
    }

    /// The world manifest, under the asset root.
    #[must_use]
    pub fn manifest(self) -> &'static str {
        match self {
            Self::Settlement => crate::MANIFEST,
            Self::Station => "station/world/manifest.world.ron",
            Self::Metropolis => "metropolis/world/manifest.world.ron",
        }
    }

    /// The library of `copy` of the place's maps, under the asset root.
    #[must_use]
    pub fn library(self, copy: MapCopy) -> &'static str {
        match (self, copy) {
            (Self::Settlement, copy) => crate::library(copy),
            (Self::Station, MapCopy::BlockCompressed) => {
                "station/materials-bc/library.materials.ron"
            }
            (Self::Station, MapCopy::Astc) => "station/materials-astc/library.materials.ron",
            (Self::Station, _) => "station/materials/library.materials.ron",
            (Self::Metropolis, MapCopy::BlockCompressed) => {
                "metropolis/materials-bc/library.materials.ron"
            }
            (Self::Metropolis, MapCopy::Astc) => "metropolis/materials-astc/library.materials.ron",
            (Self::Metropolis, _) => "metropolis/materials/library.materials.ron",
        }
    }

    /// Where the player starts: world `[x, z]`, the yaw, and the deck's
    /// height for a place with no ground under it.
    #[must_use]
    pub fn spawn(self) -> ([f32; 2], f32, Option<f32>) {
        match self {
            Self::Settlement => (landmarks::SPAWN, landmarks::SPAWN_YAW, None),
            Self::Station => (
                landmarks::station::SPAWN,
                landmarks::station::SPAWN_YAW,
                Some(landmarks::station::DECK),
            ),
            Self::Metropolis => (
                landmarks::metropolis::SPAWN,
                landmarks::metropolis::SPAWN_YAW,
                Some(landmarks::metropolis::KERB),
            ),
        }
    }

    /// Where a visit starts that skips the place's way in, world `[x, z]`
    /// and the yaw; `None` where the spawn is already inside. The station's
    /// spawn is shut in the docking collar, facing a door that opens only
    /// from the airlock's panel, which is the right start for a game and a
    /// blank first frame for a visitor. `--inside` and a browser's page
    /// start here.
    #[must_use]
    pub fn inside(self) -> Option<([f32; 2], f32)> {
        match self {
            Self::Station => Some((landmarks::station::INSIDE, landmarks::station::SPAWN_YAW)),
            Self::Settlement | Self::Metropolis => None,
        }
    }

    /// The stills `--tour` takes here.
    #[must_use]
    pub fn tour(self) -> Vec<capture::Shot> {
        match self {
            Self::Settlement => capture::tour(),
            Self::Station => capture::station_tour(),
            Self::Metropolis => capture::metropolis_tour(),
        }
    }

    /// What the look's night bloom is multiplied by here: one, but in the
    /// metropolis, whose night is exposed a stop down and lit by its lamps and
    /// signs, which should halo.
    #[must_use]
    pub fn night_bloom(self) -> f32 {
        match self {
            Self::Metropolis => 2.5,
            _ => 1.0,
        }
    }

    /// The window's title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Settlement => "ashlar — the settlement",
            Self::Station => "ashlar — the station",
            Self::Metropolis => "ashlar — the metropolis",
        }
    }

    /// The place a build was compiled for: `ASHLAR_PLACE` at compile time,
    /// the settlement when it is unset or names no place. A browser page
    /// with no `place` in its query opens this one.
    #[must_use]
    pub fn from_build() -> Self {
        option_env!("ASHLAR_PLACE")
            .and_then(Self::parse)
            .unwrap_or_default()
    }
}
