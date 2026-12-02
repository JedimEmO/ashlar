//! The rock a world stands round a river's sheer fall.

use ashlar_organic::RockSpec;
use ashlar_terrain::RiverSpline;
use ashlar_world::{
    WorldBiome, WorldPropArchetype, WorldSpec,
    falls::{FALL_BLOCK, FALL_CRAG, FALL_LEDGE, FALL_OUTCROP, FALL_SCREE},
    generate_world,
};

const KEYS: [&str; 5] = [FALL_BLOCK, FALL_CRAG, FALL_LEDGE, FALL_OUTCROP, FALL_SCREE];

fn river() -> RiverSpline {
    RiverSpline::new(
        vec![[0.0, 60.0], [0.0, 20.0], [0.0, -20.0], [0.0, -60.0]],
        5.0,
        1.2,
        3.0,
        [2.0, 1.2],
        "test:bed",
        "test:water",
    )
}

fn world(river: RiverSpline) -> WorldSpec {
    WorldSpec::new("test:falls", 5, 32.0, WorldBiome::RiverValley)
        .with_rect_chunks(-1..=0, -2..=1)
        .with_river(river)
}

#[test]
fn a_sheer_fall_is_dressed_with_rock_and_a_river_without_one_is_not() {
    // Two metres in under three: sheer.
    let fallen = river().with_fall(0.5, 0.02, 2.0, 10.0);
    assert!(fallen.falls[0].sheer);
    let made = generate_world(&world(fallen.clone().with_fall_rock("test:rock")))
        .expect("a world with a waterfall generates");
    // The four archetypes are in the catalog, in the rock the river names.
    for key in KEYS {
        let prop = made.prop_catalog.get(key).expect("a fall archetype");
        assert!(
            prop.levels[0]
                .pieces
                .iter()
                .all(|piece| piece.material == "test:rock"),
            "{key}"
        );
    }
    // Every rock the fall asks for is placed, within reach of the fall, the
    // ones in the spray wet and some of the others dry.
    let placed: Vec<_> = made
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.props)
        .filter(|prop| KEYS.contains(&prop.asset.as_str()))
        .collect();
    assert_eq!(placed.len(), fallen.fall_rocks().len());
    assert!(
        placed
            .iter()
            .all(|prop| { prop.translation[0].abs() < 20.0 && prop.translation[2].abs() < 20.0 })
    );
    assert!(placed.iter().any(|prop| prop.wet > 0.9));
    assert!(placed.iter().any(|prop| prop.wet <= 0.0));
    // No two rocks are one grey: each has a tint and a wear of its own.
    let shades: Vec<f64> = placed.iter().map(|prop| prop.tint[1]).collect();
    let (dark, light) = shades
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), shade| {
            (low.min(*shade), high.max(*shade))
        });
    assert!(light - dark > 0.2, "{dark} to {light}");
    assert!(placed.iter().any(|prop| prop.wear > 0.2));
    assert!(placed.iter().any(|prop| prop.wear < 0.0));
    // The loose stone is in the material the river names for it, and the
    // faces stay in the rock.
    let stony = generate_world(&world(
        fallen
            .clone()
            .with_fall_rock("test:rock")
            .with_fall_stone("test:stone"),
    ))
    .expect("generates");
    for key in KEYS {
        let wanted = if [FALL_BLOCK, FALL_SCREE].contains(&key) {
            "test:stone"
        } else {
            "test:rock"
        };
        let prop = stony.prop_catalog.get(key).expect("a fall archetype");
        assert!(
            prop.levels[0]
                .pieces
                .iter()
                .all(|piece| piece.material == wanted),
            "{key} in {wanted}"
        );
    }
    // A stone in the lip stands out of the water above the fall.
    let upper = fallen.level_at(0.4);
    let lip = placed
        .iter()
        .filter(|prop| prop.asset == FALL_BLOCK)
        .map(|prop| prop.translation[1])
        .fold(f64::MIN, f64::max);
    assert!(lip > upper - 1.0 && lip < upper + 0.6, "{lip} by {upper}");
    // With no rock named, it is the bed's material.
    let plain = generate_world(&world(fallen)).expect("generates");
    assert_eq!(
        plain.prop_catalog[FALL_CRAG].levels[0].pieces[0].material,
        "test:bed"
    );
    // A river with no fall, and one with a chute, bring no rock.
    // Nor does a river that leaves its falls bare.
    for river in [
        river(),
        river().with_fall(0.5, 0.2, 2.0, 10.0),
        river().with_fall(0.5, 0.02, 2.0, 10.0).without_fall_rocks(),
    ] {
        let made = generate_world(&world(river)).expect("generates");
        assert!(KEYS.iter().all(|key| !made.prop_catalog.contains_key(*key)));
    }
}

#[test]
fn a_world_s_own_archetype_under_a_fall_s_key_stands_in_its_place() {
    let own = RockSpec::river_boulder("test:own-block", 9).with_material("test:own");
    let spec = world(river().with_fall(0.5, 0.02, 2.0, 10.0))
        .with_archetype(WorldPropArchetype::rock(FALL_BLOCK, own));
    let made = generate_world(&spec).expect("generates");
    assert_eq!(
        made.prop_catalog[FALL_BLOCK].levels[0].pieces[0].material,
        "test:own"
    );
    assert_eq!(
        made.prop_catalog[FALL_LEDGE].levels[0].pieces[0].material,
        "test:bed"
    );
}
