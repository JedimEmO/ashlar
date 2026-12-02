//! The probe draws the settlement's scatter as the template game draws it.
//!
//! `world-frames` does not link the game, so `ashlar_web_probe::scatter_census`
//! writes the game's scatter settings out again. This holds the copy to the
//! original, and both to the ids the content step gives its strata.
use ashlar_web_probe::scatter_census::settlement_scatter;
use integration_content::settlement;
use integration_game::scatter;

#[test]
fn the_probe_and_the_game_draw_the_settlements_strata_alike() {
    assert_eq!(scatter::GROUND_COVER, settlement::GROUND_COVER);
    assert_eq!(scatter::UNDERSTORY, settlement::UNDERSTORY);
    assert_eq!(scatter::REEDS, settlement::REEDS);
    assert_eq!(scatter::TREES, settlement::TREES);
    let placed: Vec<(String, String)> = [
        settlement::ground_cover(),
        settlement::understory(),
        settlement::reeds(),
    ]
    .into_iter()
    .flat_map(|stratum| {
        stratum
            .layers
            .into_iter()
            .map(move |layer| (layer.species, stratum.id.clone()))
    })
    .collect();
    assert_eq!(placed.len(), 6);
    let placed: Vec<(String, String)> = placed
        .into_iter()
        .chain(["oak", "birch"].map(|tree| (tree.to_owned(), settlement::TREES.to_owned())))
        .collect();
    // A species the game names is one the content step places.
    for species in scatter::LOW_SPECIES {
        assert!(placed.iter().any(|(placed, _)| placed == species));
    }
    for handheld in [false, true] {
        let (game, probe) = (scatter::settings(handheld), settlement_scatter(handheld));
        for (species, stratum) in &placed {
            assert_eq!(
                game.layer_of(species, stratum),
                probe.layer_of(species, stratum),
                "{species} of {stratum}, handheld {handheld}"
            );
            assert!(
                (game.min_tile_side_of(stratum) - probe.min_tile_side_of(stratum)).abs() < 1e-6
            );
        }
        assert_eq!(game.shadows, probe.shadows);
        assert_eq!(game.handover, probe.handover);
        // Every entry, read or not: a stratum's that a species' entry hides
        // is still held to the game's, and neither side has one the other
        // lacks.
        assert_eq!(game.strata, probe.strata, "handheld {handheld}");
        assert_eq!(game.species, probe.species, "handheld {handheld}");
        // And the reeds get what the game gives reeds, through whichever
        // entry is read.
        for species in ["reeds-a", "reeds-b"] {
            let reed = probe.layer_of(species, scatter::REEDS);
            assert!((reed.sway - scatter::REED_SWAY).abs() < 1e-6);
            assert!((reed.heavy_wood - scatter::REED_HEAVY_WOOD).abs() < 1e-6);
        }
    }
}

/// The game floats its log on the pond the content step digs, at its level
/// and on its waves.
#[test]
fn the_game_s_pond_is_the_content_step_s() {
    use integration_game::afloat;
    assert_eq!(afloat::POND.map(f64::from), settlement::POND);
    assert!((f64::from(afloat::POND_LEVEL) - settlement::POND_LEVEL).abs() < 1e-6);
    assert_eq!(afloat::waves(), integration_content::pond_waves());
    let pond = settlement::pond();
    let berth = ashlar_bevy::ashlar::glam::DVec2::new(
        f64::from(afloat::BERTH[0]),
        f64::from(afloat::BERTH[1]),
    );
    // The log floats over the deep, clear of the shelf.
    assert!(pond.shore_distance(berth) < -pond.shelf);
}

/// The game's budget lights every grow lamp the arboretum hangs: the count
/// it is written for is the content step's.
#[test]
fn the_game_s_canopy_count_is_the_arboretum_s() {
    assert_eq!(
        integration_game::lights::station::CANOPIES,
        integration_content::station::arboretum::lamps().len()
    );
    let budget = integration_game::lights::RoomLights::station(false);
    assert_eq!(budget.canopies, integration_game::lights::station::CANOPIES);
    assert_eq!(budget.lamp_pool, budget.lamps + budget.canopies);
    // The handheld tier's lamps and canopies together are its five.
    let handheld = integration_game::lights::RoomLights::station(true);
    assert_eq!(handheld.lamp_pool, handheld.lamps);
    assert!(handheld.canopies >= 2 && handheld.canopies < handheld.lamps);
}
