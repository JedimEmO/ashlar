//! The settlement's grass and understory, drawn as instances.
//!
//! The content step places four strata on the settlement and writes a
//! scatter file a chunk: `ground-cover`, grass tufts about every 35 cm of
//! turf, `understory`, the shrubs and ferns, `reeds`, the beds in the
//! river's shallows, and `trees`, the oaks and birches. None is an entity a
//! plant.
//! [`plugin`] adds `ashlar-bevy`'s `ScatterPlugin`, which draws them, with
//! the [`settings`] of the tier the game runs at. The
//! station's garden is drawn by the same strata and settings, with a stratum
//! of its own for the walkway's planters; the metropolis has none, so the
//! plugin loads and draws nothing there.
//!
//! The grass is drawn as the library's ground cover: no shadows, every tuft
//! within 8 m, a quarter of them at twice the width from 40 m, and none past
//! 75 m. A shrub casts a shadow and stands up. A fern lies along the slope
//! it grows on, and neither it nor a clump of reeds casts a shadow: both are
//! low, and a shadow pass draws every plant again for each cascade.
//!
//! The handheld tier, which is `--handheld` and nothing a page's query string
//! asks for (a browser draws the desktop's scatter and water), draws less of
//! both: the grass thins from 5 m and ends at
//! 40 m, the understory thins to two fifths between 12 m and 40 m, and no
//! scatter casts a shadow.
//!
//! The wind that leans the trees leans the grass: the vertex stage reads the
//! surface material's wind, which [`crate::sky`] raises with the storm.
//! Nothing collides with a tuft or a fern, and a walker passes through both.
//! A trunk stops it: [`crate::colliders::collect_scatter`] puts the trees
//! near the walker in the collision world, and `play/felling.rs` fells one.
//!
//! `--no-scatter`, or `?scatter=0` on a page, leaves the plugin out, for a
//! comparison of what it costs.
use ashlar_bevy::scatter::{Reach, ScatterLayerSettings, ScatterPlugin, ScatterSettings, Thinning};
use bevy::prelude::*;

/// The stratum of grass tufts, as the content step names it.
pub const GROUND_COVER: &str = "ground-cover";
/// The stratum of shrubs and ferns, as the content step names it.
pub const UNDERSTORY: &str = "understory";
/// The stratum of oaks and birches, as the content step names it.
pub const TREES: &str = "trees";
/// The stratum of reeds, as the content step names it.
pub const REEDS: &str = "reeds";
/// How far a reed sways, as a multiple of a plant's.
pub const REED_SWAY: f32 = 1.7;
/// How much of a reed moves as heavy wood does, late and slow.
pub const REED_HEAVY_WOOD: f32 = 1.0;
/// The species that lie low and cast no shadow.
pub const LOW_SPECIES: [&str; 3] = ["fern", "reeds-a", "reeds-b"];

/// How the grass is drawn on the handheld tier: every tuft within 5 m, a
/// quarter of them from 22 m, fewer from 24 m and none past 40 m.
#[must_use]
pub const fn handheld_ground_cover() -> ScatterLayerSettings {
    let mut cover = ScatterLayerSettings::ground_cover();
    cover.thinning = Thinning {
        thin_from: 5.0,
        thin_to: 22.0,
        keep: 0.25,
    };
    cover.reach = Reach {
        fade_from: 24.0,
        end: 40.0,
    };
    cover
}

/// How the understory is drawn on the handheld tier: every plant within
/// 12 m, two fifths of them from 40 m.
pub const HANDHELD_UNDERSTORY: Thinning = Thinning {
    thin_from: 12.0,
    thin_to: 40.0,
    keep: 0.4,
};

/// The stretch of a rung's boundary a plant dissolves across, as a part of
/// the boundary's distance: 1.6 m at 40 m. Bevy's dither is a fixed pattern
/// in screen space, which the temporal resolve does not blend away, so a
/// plant part way through shows as a screen door. A short stretch has few
/// plants in it at a time.
pub const DISSOLVE: f32 = 0.04;

/// The scatter settings of a tier: the desktop's, or with `handheld` the
/// lighter ones the module documentation gives.
#[must_use]
pub fn settings(handheld: bool) -> ScatterSettings {
    let mut settings = ScatterSettings::default();
    settings.handover.dissolve = DISSOLVE;
    let cover = if handheld {
        handheld_ground_cover()
    } else {
        ScatterLayerSettings::ground_cover()
    };
    settings.strata.insert(GROUND_COVER.into(), cover);
    let mut understory = ScatterLayerSettings::PLANTS;
    if handheld {
        understory.thinning = HANDHELD_UNDERSTORY;
        settings.shadows = false;
    }
    settings.strata.insert(UNDERSTORY.into(), understory);
    // A tree leans all the way to the normal it was planted with, which is
    // its prop's own up, so it stands as it stood as a prop. No tier thins trees.
    // A chunk's trees of one species are one tile: ten trees to a 32 m tile
    // would be two a tile, and a draw a tile for every piece and cascade.
    settings.strata.insert(
        TREES.into(),
        ScatterLayerSettings {
            follow_slope: 1.0,
            min_tile_side: Some(64.0),
            ..ScatterLayerSettings::PLANTS
        },
    );
    // A cattail's stalk stands free of the blades round it and carries
    // its head, so it answers a gust after them and nods. A reed is 2 m
    // of soft blade, and at a twig's sway it stood nearly still in a
    // breeze: at 1.7 its tip goes 20 cm in a gust and 30 cm in the storm.
    let reeds = ScatterLayerSettings {
        shadows: false,
        follow_slope: 0.0,
        heavy_wood: REED_HEAVY_WOOD,
        sway: REED_SWAY,
        ..understory
    };
    settings.strata.insert(REEDS.into(), reeds);
    // A species' entry is read before its stratum's
    // (`ScatterSettings::layer_of`), so a reed's is the reeds' own and not
    // the understory's: spread from the understory, it hid the sway above.
    for species in LOW_SPECIES {
        let layer = if species == "fern" {
            ScatterLayerSettings {
                shadows: false,
                follow_slope: 1.0,
                ..understory
            }
        } else {
            reeds
        };
        settings.species.insert(species.into(), layer);
    }
    settings
}

/// `ScatterPlugin` with the [`settings`] of the tier, or with `on` false
/// nothing at all: the app then has no scatter system, loads no scatter file
/// and creates none of scatter's pipelines.
pub fn plugin(on: bool, handheld: bool) -> impl Fn(&mut App) {
    move |app: &mut App| {
        if on {
            app.add_plugins(ScatterPlugin)
                .insert_resource(settings(handheld));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_draws_the_grass_as_the_librarys_ground_cover() {
        let settings = settings(false);
        assert_eq!(
            settings.layer_of("meadow-tuft", GROUND_COVER),
            ScatterLayerSettings::ground_cover()
        );
        // A shrub is drawn as any plant; a fern lies on the slope and casts nothing.
        assert_eq!(
            settings.layer_of("shrub", UNDERSTORY),
            ScatterLayerSettings::PLANTS
        );
        let fern = settings.layer_of("fern", UNDERSTORY);
        assert!(!fern.shadows && fern.follow_slope > 0.99);
        let reeds = settings.layer_of("reeds-a", REEDS);
        assert!(!reeds.shadows && reeds.follow_slope < 0.01);
        // The reeds sway as reeds and not as the understory: a species'
        // entry is read before its stratum's, and must carry the same.
        for species in ["reeds-a", "reeds-b"] {
            let reed = settings.layer_of(species, REEDS);
            assert!(
                (reed.sway - REED_SWAY).abs() < 1e-6,
                "{species} sways {}",
                reed.sway
            );
            assert!((reed.heavy_wood - REED_HEAVY_WOOD).abs() < 1e-6);
            assert_eq!(reed, settings.strata[REEDS]);
        }
        assert!(
            (settings.layer_of("shrub", UNDERSTORY).sway - REED_SWAY).abs() > 0.1,
            "the test cannot tell a reed's sway from a shrub's"
        );
        assert!(settings.shadows);
        // A tree casts, stands by its own normal, and has a tile a chunk.
        let oak = settings.layer_of("oak", TREES);
        assert!(oak.shadows && oak.follow_slope > 0.99);
        assert!((settings.min_tile_side_of(TREES) - 64.0).abs() < 1e-6);
    }

    #[test]
    fn the_handheld_tier_draws_less_grass_nearer_and_no_scatter_shadows() {
        let (full, light) = (settings(false), settings(true));
        let cover = |settings: &ScatterSettings| settings.layer_of("meadow-tuft", GROUND_COVER);
        assert!(cover(&light).reach.end < cover(&full).reach.end);
        for distance in [6.0, 15.0, 30.0, 50.0] {
            assert!(
                cover(&light).share(distance) < cover(&full).share(distance),
                "as much grass at {distance} m"
            );
        }
        // Underfoot the field is whole on both.
        assert!((cover(&light).share(2.0) - 1.0).abs() < 1e-6);
        assert!(!light.shadows);
        assert!(light.layer_of("shrub", UNDERSTORY).share(40.0) < 0.5);
        assert!(light.layer_of("fern", UNDERSTORY).share(40.0) < 0.5);
        // No tier thins the trees.
        assert!((light.layer_of("oak", TREES).share(60.0) - 1.0).abs() < 1e-6);
    }
}
