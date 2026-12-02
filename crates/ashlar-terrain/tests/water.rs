//! A river that runs and a lake that is filled.
//!
//! A river's ribbon carries its flow in its vertex normals, faster where the
//! channel narrows and slower at the banks. A lake is carved to a bed under a
//! level, answers `water_height`, draws a surface, and keeps strata off its
//! shore as a river does.

use ashlar::glam::{DVec2, DVec3};
use ashlar_terrain::{
    FLOW_LEAN_SPEED, Lake, RiverSpline, ScatterDensity, ScatterLayer, ScatterStratum, TerrainSpec,
    flow_normal, generate_terrain, normal_flow,
};

const WATER: &str = "showcase:river-water";

/// A river straight down `+X` through the chunk's middle, 6 m wide, falling
/// 0.9 m over 90 m, narrowed to 3 m half way.
fn river() -> RiverSpline {
    RiverSpline::new(
        vec![[-45.0, 0.0], [-15.0, 0.0], [15.0, 0.0], [45.0, 0.0]],
        6.0,
        1.2,
        3.0,
        [2.0, 1.1],
        "showcase:riverbed",
        WATER,
    )
    .with_narrows(0.5, 0.3, 3.0)
}

fn pond() -> Lake {
    Lake::pond([10.0, -8.0], 9.0, 0.2, 5, 1.5, 1.2, WATER).with_shore(3.0, 2.5)
}

#[test]
fn a_flow_goes_into_a_normal_and_comes_back() {
    for velocity in [
        DVec2::ZERO,
        DVec2::new(0.9, 0.0),
        DVec2::new(-1.3, 2.2),
        DVec2::new(0.0, -FLOW_LEAN_SPEED),
    ] {
        let normal = flow_normal(velocity);
        assert!((normal.length() - 1.0).abs() < 1e-12 && normal.y > 0.7);
        assert!(
            (normal_flow(normal) - velocity).length() < 1e-9,
            "{velocity}"
        );
    }
    // Still water is straight up, a flow past the limit is held to it, and a
    // wall's normal carries none.
    assert_eq!(flow_normal(DVec2::ZERO), DVec3::Y);
    let fast = normal_flow(flow_normal(DVec2::new(20.0, 0.0)));
    assert!((fast.x - FLOW_LEAN_SPEED).abs() < 1e-9);
    assert_eq!(normal_flow(DVec3::X), DVec2::ZERO);
}

#[test]
fn a_river_runs_faster_through_its_narrows_and_slower_at_its_banks() {
    let river = river();
    assert!((river.width_at(0.1) - 6.0).abs() < 1e-12);
    assert!((river.width_at(0.5) - 3.0).abs() < 1e-12);
    assert!(river.width_at(0.42) > 3.0 && river.width_at(0.42) < 6.0);
    // 8 * sqrt(0.01) * 1.2^(2/3).
    let base = river.base_speed();
    assert!(
        (base - 0.8 * 1.2_f64.powf(2.0 / 3.0)).abs() < 1e-9,
        "{base}"
    );
    assert!((river.speed_at(0.1, 0.0) - base).abs() < 1e-12);
    assert!((river.speed_at(0.5, 0.0) - 2.0 * base).abs() < 1e-9);
    assert!((river.speed_at(0.1, 1.0) - 0.25 * base).abs() < 1e-12);
    assert!((river.with_flow_speed(1.5).base_speed() - 1.5).abs() < 1e-12);
}

#[test]
fn the_ribbon_carries_the_flow_downstream_in_its_normals() {
    let river = river();
    let spec = TerrainSpec::river_valley("terrain:flow", 7).with_river(river.clone());
    let prop = generate_terrain(&spec).expect("the terrain generates");
    let water = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("a water ribbon");
    let base = river.base_speed();
    let (mut wide, mut narrow) = (0.0_f64, 0.0_f64);
    for (position, normal) in water.mesh.positions.iter().zip(&water.mesh.normals) {
        let flow = normal_flow(*normal);
        // Downstream is +X, and nothing runs across the channel.
        assert!(
            flow.x > 0.0 && flow.y.abs() < 0.05 * flow.x.max(0.1),
            "{flow}"
        );
        if position.z.abs() < 0.2 {
            if position.x.abs() < 2.0 {
                narrow = narrow.max(flow.x);
            } else if position.x < -25.0 {
                wide = wide.max(flow.x);
            }
        }
        // The ribbon is narrower where the channel is.
        if position.x.abs() < 1.0 {
            assert!(position.z.abs() < 1.7, "{position}");
        }
    }
    assert!((wide - base).abs() < 0.02 * base, "{wide} against {base}");
    assert!((narrow - 2.0 * base).abs() < 0.06 * base, "{narrow}");

    // The ground follows: 2 m off the centreline is bed out in the wide
    // reach and dry bank in the narrows.
    assert!(spec.water_height(-30.0, 2.0).is_some());
    assert!(spec.water_height(0.0, 2.0).is_none());
    assert!(spec.sample_height(0.0, 2.0) > spec.sample_height(-30.0, 2.0) + 0.5);
}

#[test]
fn a_lake_is_carved_to_its_bed_filled_to_its_level_and_drawn() {
    let lake = pond();
    let dry = TerrainSpec::river_valley("terrain:pond", 3);
    let spec = dry.clone().with_lake(lake.clone());
    let centre = DVec2::new(10.0, -8.0);
    assert!(lake.shore_distance(centre) < -5.0);
    assert_eq!(spec.water_height(10.0, -8.0), Some(1.5));
    assert!((spec.sample_height(10.0, -8.0) - (1.5 - 1.2)).abs() < 1e-9);
    assert_eq!(dry.water_height(10.0, -8.0), None);

    // Round the shore: the bed meets the level at the water's edge, the bank
    // is over the water just outside it, and past the bank the ground is its own.
    for k in 0..36_u8 {
        let turn = f64::from(k) * std::f64::consts::TAU / 36.0;
        let out = DVec2::new(turn.cos(), turn.sin());
        // Walk out from the middle to the shore.
        let mut reach = 0.0;
        while lake.shore_distance(centre + out * reach) < 0.0 {
            reach += 0.01;
        }
        let at = |d: f64| centre + out * (reach + d);
        let height = |d: f64| spec.sample_height(at(d).x, at(d).y);
        assert!(spec.water_height(at(-0.3).x, at(-0.3).y).is_some());
        assert!(spec.water_height(at(0.3).x, at(0.3).y).is_none());
        assert!(
            height(-0.3) < 1.5 && height(-0.3) > 1.5 - 0.2,
            "{}",
            height(-0.3)
        );
        assert!(height(0.3) > 1.5, "the bank at {turn} is {}", height(0.3));
        let far = at(4.0);
        assert!((spec.sample_height(far.x, far.y) - dry.sample_height(far.x, far.y)).abs() < 1e-9);
    }

    let prop = generate_terrain(&spec).expect("the terrain generates");
    let water = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("the lake's surface");
    assert!(water.mesh.positions.len() > 300);
    for (position, normal) in water.mesh.positions.iter().zip(&water.mesh.normals) {
        // Level over the water, and dipping under the bank past the shore.
        let ashore = lake.shore_distance(DVec2::new(position.x, position.z));
        if ashore <= 0.5 {
            assert!((position.y - 1.5).abs() < 1e-12);
        } else {
            assert!(position.y < 1.5 && position.y < spec.sample_height(position.x, position.z));
        }
        assert_eq!(*normal, DVec3::Y, "still water carries no flow");
        // No vertex is farther on land than the cell the surface overlaps by.
        assert!(lake.shore_distance(DVec2::new(position.x, position.z)) < 3.5);
    }
    // The coarser levels draw it too, with fewer triangles.
    let coarse = prop.levels[prop.levels.len() - 1]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("the lake at the last level");
    assert!(coarse.mesh.positions.len() < water.mesh.positions.len());
}

#[test]
fn strata_treat_a_lake_s_shore_as_a_river_s() {
    let lake = pond();
    let spec = TerrainSpec::river_valley("terrain:pond", 3).with_lake(lake.clone());
    let strata = vec![
        ScatterStratum::new("shore", 0.4)
            .with_layer(ScatterLayer::new(
                "reeds",
                "plants/reeds",
                ScatterDensity::new(0.7)
                    .with_shore([0.4, 1.5])
                    .with_wade(0.6),
            ))
            .with_layer(ScatterLayer::new(
                "sedge",
                "plants/sedge",
                ScatterDensity::new(0.3).with_shore([1.0, 3.0]),
            )),
        ScatterStratum::new("ground", 0.5).with_layer(ScatterLayer::new(
            "grass",
            "plants/grass",
            ScatterDensity::new(1.0),
        )),
    ];
    let placed = spec
        .place_scatter(&strata, 9)
        .expect("the strata are valid");
    let shore = |point: &ashlar_terrain::ScatterPoint| {
        lake.shore_distance(DVec2::new(point.position[0], point.position[2]))
    };
    let (reeds, sedge, grass) = (&placed[0].points, &placed[1].points, &placed[2].points);
    let wading = reeds.iter().filter(|p| shore(p) < 0.0).count();
    assert!(wading > 40, "{wading} reeds in the water");
    for point in reeds {
        let at = shore(point);
        assert!(
            (-0.6..=1.5 + 1e-9).contains(&at),
            "a reed {at} m from the shore"
        );
    }
    assert!(sedge.len() > 40);
    for point in sedge.iter().chain(grass) {
        assert!(shore(point) >= 0.75, "{} m from the shore", shore(point));
    }
    assert!(grass.len() > 10_000);

    let mut bad = spec.clone();
    bad.lakes[0].outline.truncate(2);
    let refused = generate_terrain(&bad).expect_err("two corners are no lake");
    assert_eq!(refused.path, "lakes[0]");
}

/// The river's chunk: 96 m square about the origin, the river through it.
fn valley(river: RiverSpline) -> TerrainSpec {
    let mut spec = TerrainSpec::river_valley("terrain:water-test", 7);
    spec.size_xz = [96.0, 96.0];
    spec.rivers = vec![river];
    spec
}

#[test]
fn banks_that_wander_move_the_water_s_edge_and_leave_a_steady_stretch_alone() {
    let ruled = valley(river());
    let loose = valley(
        river()
            .with_banks(0.5, 12.0, 0.6, 3)
            .with_steady_banks(0.5, 0.2),
    );
    // Along each bank's ruled line, some of the wandering river's water has
    // gone and some has come: the edge is not where it was.
    let mut moved = 0;
    for step in 0..80 {
        let x = -38.0 + f64::from(step);
        // The ruled edge is 3 m out, and 1.5 m in the narrows.
        for z in [-2.6, 2.6, -3.4, 3.4] {
            let before = ruled.water_height(x, z).is_some();
            let after = loose.water_height(x, z).is_some();
            let steady = x.abs() < 3.0;
            if steady {
                assert_eq!(before, after, "the steady stretch moved at {x}, {z}");
            } else if before != after {
                moved += 1;
            }
        }
    }
    assert!(moved > 30, "only {moved} of 320 edge samples moved");
    // The centreline is water either way, and a river with no banks set is
    // the river it was.
    assert!(loose.water_height(-30.0, 0.0).is_some());
    assert_eq!(river().banks, None);
    generate_terrain(&loose).expect("a wandering river cooks");
    let mut wild = river();
    wild = wild.with_banks(0.9, 12.0, 0.6, 3);
    assert!(generate_terrain(&valley(wild)).is_err());
}

#[test]
fn the_water_parts_round_a_rock_and_is_slack_and_white_behind_it() {
    let river = river().with_flow_speed(1.0).with_rock(0.25, 0.0, 0.6);
    let site = river.rock_sites()[0];
    assert!(
        (site.xz[0] + 22.5).abs() < 0.5 && site.xz[1].abs() < 1e-6,
        "{site:?}"
    );
    assert!((site.downstream[0] - 1.0).abs() < 1e-6);
    let spec = valley(river);
    let [x, z] = site.xz;
    // No water inside the rock, and none ashore.
    assert!(spec.water_flow(x, z).is_none());
    assert!(spec.water_flow(x, 20.0).is_none());
    // Well upstream it runs straight down the channel.
    let open = spec.water_flow(x - 8.0, 0.0).expect("open water");
    assert!(
        open.velocity[0] > 0.9 && open.velocity[1].abs() < 0.05,
        "{open:?}"
    );
    assert!(open.foam < 0.05);
    // Abreast of the rock it runs faster than that, and just upstream and
    // off to one side it turns away from the rock.
    let abreast = spec.water_flow(x, 1.0).expect("beside the rock");
    assert!(abreast.velocity[0] > open.velocity[0] * 0.95, "{abreast:?}");
    assert!((abreast.edge - 0.4).abs() < 0.05, "{abreast:?}");
    let turning = spec.water_flow(x - 0.7, 0.5).expect("before the rock");
    assert!(turning.velocity[1] > 0.1, "{turning:?}");
    // Behind it the water is slack and white.
    let wake = spec.water_flow(x + 1.2, 0.0).expect("behind the rock");
    assert!(wake.velocity[0] < 0.3 * open.velocity[0], "{wake:?}");
    assert!(wake.foam > 0.5, "{wake:?}");
    // At a bank it stands still.
    let bank = spec.water_flow(x - 8.0, 2.9).expect("by the bank");
    assert!(bank.velocity[0] < 0.4 * open.velocity[0], "{bank:?}");
    assert!(bank.edge < 0.2);
}

#[test]
fn a_chunk_s_water_field_is_its_flow_on_a_lattice_and_dry_ground_has_none() {
    // A river long enough to cross into the next chunk.
    let river = RiverSpline::new(
        vec![[-45.0, 0.0], [0.0, 0.0], [60.0, 0.0], [120.0, 0.0]],
        6.0,
        1.2,
        3.0,
        [2.0, 1.1],
        "showcase:riverbed",
        WATER,
    )
    .with_flow_speed(1.0)
    .with_rock(0.14, 0.0, 0.6);
    let spec = valley(river);
    let field = spec
        .water_field(0.5)
        .expect("a chunk with a river has a field");
    assert_eq!((field.cols, field.rows), (193, 193));
    assert_eq!(field.origin, [-48.0, -48.0]);
    for at in [[-30.5, 0.0], [-22.5, 1.0], [10.0, 0.5], [0.0, 30.0]] {
        let exact = spec.water_flow(at[0], at[1]).unwrap_or_default();
        let read = field.sample(at);
        assert!(
            (read.velocity[0] - exact.velocity[0]).abs() < 0.06
                && (read.foam - exact.foam).abs() < 0.02
                && (read.edge - exact.edge.min(2.0)).abs() < 0.02,
            "{at:?}: {read:?} against {exact:?}"
        );
    }
    // The next chunk along holds the same samples on the border they share.
    let mut east = spec.clone();
    east.chunk_coords = [1, 0];
    let next = east.water_field(0.5).expect("the river runs on");
    assert_eq!(next.origin, [48.0, -48.0]);
    for row in 0..193 {
        assert_eq!(field.texels[row * 193 + 192], next.texels[row * 193]);
    }
    // A lake is all but still water with an edge, and a chunk with neither has no field.
    let mut still = TerrainSpec::river_valley("terrain:pond-test", 7);
    still.size_xz = [64.0, 64.0];
    still.lakes = vec![pond()];
    let lake = still
        .water_field(0.5)
        .expect("a chunk with a lake has a field");
    let middle = lake.sample([10.0, -8.0]);
    // It turns about its middle slower than a hand's breadth a second.
    assert!(
        middle.velocity[0].hypot(middle.velocity[1]) < 0.12,
        "{middle:?}"
    );
    assert!(middle.edge > 1.9);
    assert!(
        TerrainSpec::river_valley("terrain:dry", 7)
            .water_field(0.5)
            .is_none()
    );
}

#[test]
fn a_fall_raises_the_water_above_it_and_runs_fast_and_white() {
    let even = river().with_flow_speed(1.0);
    // Two metres in seven: a chute, steep but not sheer.
    let fallen = even.clone().with_fall(0.3, 0.08, 2.0, 12.0);
    assert!(!fallen.falls[0].sheer);
    // Below the fall the water is where it was; above it, the drop higher.
    assert!((fallen.level_at(0.6) - even.level_at(0.6)).abs() < 1e-9);
    assert!((fallen.level_at(0.1) - even.level_at(0.1) - 2.0).abs() < 1e-9);
    assert!((fallen.pace_at(0.3, 90.0) - 3.5).abs() < 1e-9);
    assert!((fallen.pace_at(0.6, 90.0) - 1.0).abs() < 1e-9);
    assert!((even.pace_at(0.3, 90.0) - 1.0).abs() < 1e-9);
    let spec = valley(fallen.clone());
    // `water_height` answers the raised level, and the land beside the
    // channel upstream stands higher than it did.
    let above = spec.water_height(-36.0, 0.0).expect("water above the fall");
    assert!((above - fallen.level_at(0.1)).abs() < 0.05, "{above}");
    let plain = valley(even);
    assert!(spec.sample_height(-36.0, 6.0) > plain.sample_height(-36.0, 6.0) + 1.5);
    assert!((spec.sample_height(20.0, 6.0) - plain.sample_height(20.0, 6.0)).abs() < 1e-9);
    // In the fall the water is fast, and white in tongues with green
    // water between them: the whitest of a line across it is all white and
    // the greenest nearly clear. It is white for a while below.
    let across = |x: f64| {
        (-8..=8)
            .filter_map(|k| spec.water_flow(x, f64::from(k) * 0.3))
            .map(|flow| flow.foam)
            .fold((f32::MAX, f32::MIN), |(low, high), foam| {
                (low.min(foam), high.max(foam))
            })
    };
    let in_fall = spec.water_flow(-18.0, 0.0).expect("water in the fall");
    assert!(in_fall.velocity[0] > 2.5, "{in_fall:?}");
    let (green, white) = across(-18.0);
    assert!(
        white > 0.9 && green < 0.45,
        "{green} to {white} in the fall"
    );
    let far = spec.water_flow(15.0, 0.0).expect("far below");
    assert!(across(-12.0).1 > 0.4 && far.foam < 0.1, "{far:?}");
    // The ribbon has stations down the fall: some of its vertices lie
    // between the two levels.
    let prop = generate_terrain(&spec).expect("a river with a fall cooks");
    let water = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("a water ribbon");
    let (top, foot) = (fallen.level_at(0.25), fallen.level_at(0.35));
    let between = water
        .mesh
        .positions
        .iter()
        .filter(|p| p.y < top - 0.3 && p.y > foot + 0.3)
        .count();
    assert!(between > 20, "{between} vertices in the sheet");
}

#[test]
fn a_sheer_fall_is_a_step_with_a_sheet_hung_from_its_brink_and_rock_round_it() {
    use ashlar::VertexData;

    let even = river().with_flow_speed(1.0);
    // Two metres in three and a half: the water leaves the rock.
    let fallen = even.clone().with_fall(0.3, 0.04, 2.0, 12.0);
    assert!(fallen.falls[0].sheer);
    // The brink is the upstream end of the span, 25.2 m down a 90 m river:
    // the water stands at its upper level as far as that and at its lower
    // level from there.
    assert!((fallen.level_at(0.279) - even.level_at(0.279) - 2.0).abs() < 1e-9);
    assert!((fallen.level_at(0.281) - even.level_at(0.281)).abs() < 1e-9);
    let spec = valley(fallen.clone());
    let above = spec
        .water_height(-20.5, 0.0)
        .expect("water above the brink");
    let below = spec
        .water_height(-19.0, 0.0)
        .expect("water below the brink");
    assert!((above - below - 2.0).abs() < 0.05, "{above} {below}");
    // The bed is a step and not a ramp: a metre and a half on it is at the
    // bottom, under a pool deeper than the channel.
    let lip = spec.sample_height(-20.3, 0.0);
    let pool = spec.sample_height(-18.3, 0.0);
    assert!(
        lip > above - 0.8,
        "a sill under the lip: {lip} under {above}"
    );
    assert!(
        pool < below - 1.2,
        "a pool at the foot: {pool} under {below}"
    );
    // The water quickens to the brink, is churned white where the sheet
    // lands, wells outward there and is clear again well below.
    let brink = spec.water_flow(-21.5, 0.0).expect("water at the brink");
    let reach = spec
        .water_flow(-30.0, 0.0)
        .expect("water in the reach above");
    assert!(
        brink.velocity[0] > 1.25 * reach.velocity[0],
        "{brink:?} {reach:?}"
    );
    let foot = spec.water_flow(-18.6, 0.0).expect("the foot");
    let aside = spec.water_flow(-18.0, 1.2).expect("beside the foot");
    let far = spec.water_flow(5.0, 0.0).expect("far below");
    assert!(foot.foam > 0.9 && far.foam < 0.1, "{foot:?} {far:?}");
    assert!(aside.velocity[1] > 0.2, "it wells out sideways: {aside:?}");
    // The ribbon stops at the brink and starts again in the pool, and the
    // sheet between them is the only water at a height between the two.
    let prop = generate_terrain(&spec).expect("a river with a sheer fall cooks");
    let water = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("a water ribbon");
    let Some(VertexData::F32(pour)) = water.mesh.attributes.get("ashlar:wind_weight") else {
        panic!("the sheet says how much water it has");
    };
    let mut sheet = 0;
    for tri in water.mesh.indices.as_chunks::<3>().0 {
        let corners = tri.map(|i| (water.mesh.positions[i as usize], pour[i as usize]));
        let (low, high) = corners.iter().fold((f64::MAX, f64::MIN), |(low, high), c| {
            (low.min(c.0.y), high.max(c.0.y))
        });
        if corners.iter().all(|c| c.1 > 0.0) {
            sheet += 1;
            assert!(high <= above + 1e-6 && low >= below - 0.35, "{low} {high}");
        } else {
            assert!(
                corners.iter().all(|c| c.1 == 0.0),
                "a sheet shares no triangle"
            );
            assert!(high - low < 0.05, "level water spans {low} to {high}");
        }
    }
    assert!(sheet > 100, "{sheet} triangles in the sheet");
    // It leaves the brink level and lands out from the rock.
    let landed = water
        .mesh
        .positions
        .iter()
        .zip(pour)
        .filter(|(at, pour)| **pour > 0.0 && at.y < below + 0.1)
        .map(|(at, _)| at.x)
        .fold(f64::MIN, f64::max);
    assert!(
        landed > -19.6 && landed < -17.0,
        "the sheet lands at {landed}"
    );
}

#[test]
fn a_sheer_fall_asks_for_rock_unless_the_river_leaves_it_bare() {
    use ashlar::VertexData;
    use ashlar_terrain::FallRockKind;

    let even = river().with_flow_speed(1.0);
    let fallen = even.clone().with_fall(0.3, 0.04, 2.0, 12.0);
    let prop = generate_terrain(&valley(fallen.clone())).expect("a sheer fall cooks");
    let water = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .expect("a water ribbon");
    // Rock for a world to stand round it: stones in the lip, the face
    // behind, a shoulder and crags either side, blocks at the foot. A chute
    // and a river with no fall have none.
    let rocks = fallen.fall_rocks();
    for kind in [
        FallRockKind::Lip,
        FallRockKind::Ledge,
        FallRockKind::Crag,
        FallRockKind::Outcrop,
        FallRockKind::Block,
    ] {
        assert!(rocks.iter().any(|rock| rock.kind == kind), "no {kind:?}");
    }
    assert!(rocks.iter().all(|rock| (rock.xz[0] + 20.0).abs() < 16.0));
    assert_eq!(even.fall_rocks(), []);
    // A river can leave its falls bare: no rock, and a sheet that falls
    // whole, as thick mid-channel under where a stone stood as beside it.
    let bare = fallen.clone().without_fall_rocks();
    assert_eq!(bare.fall_rocks(), []);
    let whole = generate_terrain(&valley(bare)).expect("a bare fall cooks");
    let Some(VertexData::F32(pour)) = whole.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == WATER)
        .and_then(|piece| piece.mesh.attributes.get("ashlar:wind_weight"))
    else {
        panic!("a bare fall has its sheet");
    };
    let thinnest = |pour: &[f32]| {
        pour.iter()
            .copied()
            .filter(|p| *p > 0.0)
            .fold(f32::MAX, f32::min)
    };
    let Some(VertexData::F32(parted)) = water.mesh.attributes.get("ashlar:wind_weight") else {
        panic!("the sheet says how much water it has");
    };
    assert!(
        thinnest(parted) < 0.05,
        "a stone parts the sheet to nothing"
    );
    assert!(
        pour.iter().filter(|p| **p > 0.3).count() > parted.iter().filter(|p| **p > 0.3).count()
    );
    assert_eq!(even.with_fall(0.3, 0.08, 2.0, 12.0).fall_rocks(), []);
    // A river with no sheer fall cooks no such attribute.
    let chute = generate_terrain(&valley(river().with_fall(0.3, 0.08, 2.0, 12.0))).expect("cooks");
    assert!(
        chute.levels[0]
            .pieces
            .iter()
            .all(|piece| { !piece.mesh.attributes.contains_key("ashlar:wind_weight") })
    );
}

/// A sheer fall's upper level is the river upstream of its brink, so a fall
/// whose span starts at the source has none and is refused. A rapid there is
/// a ramp from the source and is taken.
#[test]
fn a_sheer_fall_at_the_source_is_refused() {
    let at_source = river().with_fall(0.01, 0.04, 2.0, 0.0);
    assert!(at_source.falls[0].sheer);
    let err = generate_terrain(&valley(at_source)).expect_err("no water above the brink");
    assert_eq!(err.path, "rivers[0].falls[0]");
    assert!(err.reason.contains("source"), "{}", err.reason);

    let rapid = river().with_fall(0.03, 0.08, 0.4, 0.0);
    assert!(!rapid.falls[0].sheer);
    generate_terrain(&valley(rapid)).expect("a rapid from the source cooks");
    generate_terrain(&valley(river().with_fall(0.3, 0.04, 2.0, 0.0))).expect("a fall midway cooks");
}

/// A `RiverCourse` answers the edge and the level the terrain carved, for a
/// river with a narrows, banks that wander, a rapid and a sheer fall.
#[test]
fn a_river_course_measures_the_river_the_terrain_carved() {
    let river = river()
        .with_banks(0.5, 14.0, 0.4, 9)
        .with_fall(0.3, 0.04, 2.0, 6.0)
        .with_fall(0.7, 0.1, 0.5, 0.0);
    let spec = valley(river.clone());
    let course = ashlar_terrain::RiverCourse::new(&river);
    let (mut wet, mut raised) = (0, 0);
    for iz in -40..=40 {
        for ix in -80..=80 {
            let (x, z) = (f64::from(ix) * 0.5, f64::from(iz) * 0.5);
            let ashore = course.shore_distance([x, z]);
            assert!((ashore - spec.shore_distance(x, z)).abs() < 1e-9, "{x} {z}");
            match spec.water_height(x, z) {
                Some(level) => {
                    assert!(ashore <= 0.0, "{x} {z}");
                    assert!((course.water_level([x, z]) - level).abs() < 1e-9, "{x} {z}");
                    wet += 1;
                    // Above the fall the water stands over the even fall's.
                    raised += u32::from(level > 3.5);
                }
                None => assert!(ashore > 0.0, "{x} {z}"),
            }
        }
    }
    assert!(wet > 500 && raised > 100, "{wet} wet, {raised} raised");
}

/// The ribbon stands at the level the terrain answers under it, at every
/// level of detail, down a rapid below a bend: it is drawn on the line the
/// bed is carved along and measures how far along the river it is as the
/// bed does. Measured on a line of its own, a bend upstream made its line a
/// few millimetres longer or shorter than the bed's, and down the rapid
/// that put its water off the carved water's by up to a centimetre.
#[test]
fn the_ribbon_stands_at_the_carved_water_s_level_at_every_level_of_detail() {
    let bent = RiverSpline::new(
        vec![
            [-45.0, 30.0],
            [-25.0, 8.0],
            [-5.0, 0.0],
            [15.0, 0.0],
            [45.0, 0.0],
        ],
        6.0,
        1.2,
        3.0,
        [3.0, 1.1],
        "showcase:riverbed",
        WATER,
    )
    // A metre and a half over ten metres: a rapid, on the straight below
    // the bend.
    .with_fall(0.82, 0.1, 1.5, 0.0);
    assert!(!bent.falls[0].sheer);
    let spec = valley(bent);
    let prop = generate_terrain(&spec).expect("a bent river with a rapid cooks");
    let mut levels = 0;
    for level in &prop.levels {
        let Some(water) = level.pieces.iter().find(|piece| piece.material == WATER) else {
            continue;
        };
        levels += 1;
        let mut checked = 0;
        for p in &water.mesh.positions {
            // The straight below the bend, where a station's row runs
            // square across the line.
            if !(17.0..=43.0).contains(&p.x) {
                continue;
            }
            let Some(carved) = spec.water_height(p.x, p.z) else {
                continue;
            };
            assert!(
                (p.y - carved).abs() < 1e-6,
                "the ribbon at {p} stands at {} and the water at {carved}",
                p.y
            );
            checked += 1;
        }
        assert!(checked > 20, "{checked} ribbon vertices on the straight");
    }
    assert!(levels >= 2, "{levels} levels drew water");
}
