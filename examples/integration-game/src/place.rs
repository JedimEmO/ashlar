//! Which place the game walks: the settlement, or the station.
//!
//! The content step writes each place under its own directory of the asset
//! root, the settlement at the top and the station under `station/`, and the
//! game reads one of them. `--place station` picks it natively; a browser has
//! no command line, so a browser build picks its place when it is compiled,
//! from `ASHLAR_PLACE` ([`Place::from_build`]).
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
}

impl Place {
    /// `"settlement"` or `"station"`; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "settlement" => Some(Self::Settlement),
            "station" => Some(Self::Station),
            _ => None,
        }
    }

    /// The name [`Place::parse`] reads back.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Settlement => "settlement",
            Self::Station => "station",
        }
    }

    /// The world manifest, under the asset root.
    #[must_use]
    pub fn manifest(self) -> &'static str {
        match self {
            Self::Settlement => crate::MANIFEST,
            Self::Station => "station/world/manifest.world.ron",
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
        }
    }

    /// The stills `--tour` takes here.
    #[must_use]
    pub fn tour(self) -> Vec<capture::Shot> {
        match self {
            Self::Settlement => capture::tour(),
            Self::Station => capture::station_tour(),
        }
    }

    /// The window's title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Settlement => "ashlar — the settlement",
            Self::Station => "ashlar — the station",
        }
    }

    /// The place a build was compiled for: `ASHLAR_PLACE` at compile time,
    /// the settlement when it is unset or names no place. A browser build
    /// picks its place this way.
    #[must_use]
    pub fn from_build() -> Self {
        option_env!("ASHLAR_PLACE")
            .and_then(Self::parse)
            .unwrap_or_default()
    }
}
