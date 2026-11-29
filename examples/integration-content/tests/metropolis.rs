//! The metropolis: its plan and how it is cut into chunks, its doors, and
//! its people's days. Nothing here cooks; the walk over the cooked files is
//! `tools/web-probe/tests/metropolis_walk.rs`.

use ashlar_people_life::Life;
use ashlar_showcase::city::LotKind;
use integration_content::{
    metropolis::{self, village},
    people,
};

#[test]
fn the_district_is_a_chunk_a_node_with_its_streets_and_its_block() {
    let manifest = metropolis::manifest();
    manifest.validate().expect("a manifest that holds together");
    let [across, up] = metropolis::BLOCKS;
    assert_eq!(manifest.chunks.len(), ((across + 1) * (up + 1)) as usize);
    let keys = metropolis::structures().expect("the district builds");
    let mut blocks = 0;
    let mut skylines = 0;
    for chunk in &manifest.chunks {
        let [i, j] = chunk
            .coords
            .map(|c| u32::try_from(c).expect("a chunk of the grid"));
        let (east, north) = (i < across, j < up);
        // The chunk's ground is its streets, laid at its node.
        assert_eq!(
            chunk.terrain_asset,
            metropolis::structure_path(metropolis::streets_key(east, north))
        );
        let [x, z] = metropolis::node(i, j);
        assert_eq!(chunk.terrain_translation, [x, 0.0, z]);
        // Its square holds both carriageways whole and the block.
        let half = manifest.chunk_size / 2.0;
        let low = [chunk.center_xz[0] - half, chunk.center_xz[1] - half];
        assert!((low[0] - (x - metropolis::ROAD / 2.0)).abs() < 1e-9);
        assert!((low[1] - (z - metropolis::ROAD / 2.0)).abs() < 1e-9);
        for placed in &chunk.structures {
            assert!(keys.contains_key(&placed.id), "{} is not built", placed.id);
            if placed.id == metropolis::SKYLINE {
                skylines += 1;
            } else {
                assert_eq!(placed.id, metropolis::block_key([i, j]));
                assert!(east && north, "{} stands past the district", placed.id);
                blocks += 1;
            }
        }
    }
    assert_eq!(blocks, across * up);
    assert_eq!(skylines, 1);
    // A chunk comes whole before the player reaches its kerb from the far
    // side of the carriageway before it, and never the whole district.
    assert!(f64::from(manifest.stream_load_distance) > metropolis::ROAD);
    assert!(f64::from(manifest.stream_load_distance) < metropolis::PITCH);
}

#[test]
fn the_district_builds_the_same_twice_and_every_tower_has_its_doors() {
    let blocks = metropolis::blocks().expect("the district");
    let again = metropolis::blocks().expect("the district");
    assert_eq!(blocks.len(), again.len());
    let lots = metropolis::lots();
    for (block, twin) in blocks.iter().zip(&again) {
        assert_eq!(block.building, twin.building, "{:?}", block.coords);
        let [i, j] = block.coords;
        assert_eq!(block.kind, lots[j as usize][i as usize]);
        let doors = block
            .building
            .recipe()
            .instances
            .iter()
            .filter(|instance| instance.part == "city:lobby-doors")
            .count();
        assert_eq!(doors, block.footprints.len(), "{:?}", block.coords);
        // A tram shelter's back would stand across a tenement's door.
        let stop = block
            .building
            .recipe()
            .instances
            .iter()
            .any(|instance| instance.part == "city:tram-stop");
        assert!(
            !(stop && matches!(block.kind, LotKind::Tenements(_))),
            "a tram stop stands before the door of {:?}",
            block.coords
        );
    }
    // A market, a landmark, two blocks of tenements and five of towers.
    let count = |wanted: fn(&LotKind) -> bool| blocks.iter().filter(|b| wanted(&b.kind)).count();
    assert_eq!(count(|kind| matches!(kind, LotKind::Market)), 1);
    assert_eq!(count(|kind| matches!(kind, LotKind::Landmark(_))), 1);
    assert_eq!(count(|kind| matches!(kind, LotKind::Tenements(_))), 2);
    assert_eq!(count(|kind| matches!(kind, LotKind::Towers(_))), 5);
}

#[test]
fn the_ways_are_a_ring_a_block_joined_at_the_crossings() {
    let blocks = metropolis::blocks().expect("the district");
    let streets = village::streets(&blocks);
    let ring = usize::from(village::RING);
    assert_eq!(streets.rings, blocks.len() * ring);
    // A ring closes, and every node of it stands on its block's pavement.
    for (k, block) in blocks.iter().enumerate() {
        let [x, z] = village::block_corner(block.coords);
        for node in &streets.nodes[k * ring..(k + 1) * ring] {
            let (dx, dz) = (node[0] - x, node[1] - z);
            let inset = dx
                .min(dz)
                .min(metropolis::BLOCK - dx)
                .min(metropolis::BLOCK - dz);
            assert!(
                (village::LINE - 1e-9..=village::CORNER + 1e-9).contains(&inset),
                "{node:?} is {inset} m in from the kerb of {:?}",
                block.coords
            );
        }
    }
    // Every node can be walked to from the first.
    let mut reached = vec![false; streets.nodes.len()];
    let mut next = vec![0_u16];
    reached[0] = true;
    while let Some(at) = next.pop() {
        for [a, b] in &streets.ways {
            for (from, to) in [(a, b), (b, a)] {
                if *from == at && !reached[usize::from(*to)] {
                    reached[usize::from(*to)] = true;
                    next.push(*to);
                }
            }
        }
    }
    let stranded: Vec<_> = reached.iter().enumerate().filter(|(_, r)| !**r).collect();
    assert!(stranded.is_empty(), "no way leads to {stranded:?}");
    // A crossing is a carriageway's width and the two insets long.
    let crossing = metropolis::ROAD + 2.0 * village::CORNER;
    let crossings = streets
        .ways
        .iter()
        .filter(|[a, b]| {
            let (a, b) = (
                streets.nodes[usize::from(*a)],
                streets.nodes[usize::from(*b)],
            );
            ((a[0] - b[0]).hypot(a[1] - b[1]) - crossing).abs() < 1e-6
                && usize::from(streets.nearest(a)) / ring != usize::from(streets.nearest(b)) / ring
        })
        .count();
    // Two for each pair of neighbours: twelve pairs on a grid of three by three.
    assert_eq!(crossings, 24);
}

#[test]
fn everybody_in_the_city_has_a_home_a_day_and_somebody_is_out_all_night() {
    let blocks = metropolis::blocks().expect("the district");
    let village = village::village(&blocks, |_| [1.3, 2.8]).expect("the city's village");
    // The cast and the village name the same sixteen.
    assert_eq!(village.residents.len(), people::CITIZENS.len());
    for citizen in &people::CITIZENS {
        assert!(
            village.residents.iter().any(|r| r.name == citizen.name),
            "{} has no day",
            citizen.name
        );
        assert!(citizen.role.is_city(), "{}", citizen.name);
        // Two on one body are cast from different seeds.
        let body = citizen.body_of();
        assert!(
            body.name == citizen.name || body.seed != citizen.seed || body.role != citizen.role
        );
    }
    for resident in &village.residents {
        let home = &village.places[usize::from(resident.home)];
        assert!(
            home.name.contains("Lantern Court") || home.name.contains("Ash Court"),
            "{} lives at {}",
            resident.name,
            home.name
        );
        // Whoever has work has somewhere to do it.
        let works = resident.routine.tasks.iter().any(|task| {
            matches!(
                task.at,
                ashlar_people_life::Where::Work | ashlar_people_life::Where::Round
            )
        });
        assert_eq!(works, !resident.work.is_empty(), "{}", resident.name);
    }
    // Every tower has a shop behind its lobby and every tenement a bar, each
    // with a keeper's spot and two before the counter.
    let behind_a_lobby = |word: &str| {
        village
            .places
            .iter()
            .filter(|place| place.name.contains(word) && place.spots.len() == 3)
            .count()
    };
    assert_eq!(behind_a_lobby(" bar on "), 4);
    assert!(behind_a_lobby("pantry") + behind_a_lobby("noodle shop") >= 18);
    // The market has a keeper's spot behind each counter, come to from behind.
    let stalls: Vec<_> = village
        .places
        .iter()
        .filter(|place| place.name.contains("at the night market") && place.offers(&"sell".into()))
        .collect();
    assert!(stalls.len() >= 6, "{} stalls", stalls.len());
    for stall in &stalls {
        if !stall.name.contains("newsstand") {
            assert!(stall.spots[0].node.is_some(), "{}", stall.name);
        }
    }
    let count = village.residents.len();
    let mut life = Life::new(village).expect("the village holds together");
    for resident in 0..count {
        let noon = life.time_of(2, 12.0);
        let diary = life.diary(resident, noon);
        assert!(diary.len() >= 4, "{resident}: {diary:?}");
    }
    // At every half hour of the second day and night somebody is seen on
    // the street, and from dusk to two in the morning at least four are.
    for half in 0..48_u8 {
        let hour = f32::from(half) * 0.5;
        let time = life.time_of(2, hour);
        let mut seen = 0;
        for resident in 0..count {
            if life.moment(resident, time).seen {
                seen += 1;
            }
        }
        assert!(seen >= 1, "nobody is out at {hour}");
        if !(2.0..18.0).contains(&hour) {
            assert!(seen >= 4, "{seen} are out at {hour}");
        }
    }
}
