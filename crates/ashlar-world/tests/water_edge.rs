//! A world places things by the water the terrain carved.
//!
//! A river's edge moves with a narrows and with banks that wander, its water
//! stands higher above a fall, and a lake has a level of its own. A rule's
//! clearance and a prop seated at the water's surface go by those, and not by
//! the river's ruled width and even fall.

use ashlar::{
    FaceSource, Pose, TriangleMesh,
    glam::{DVec2, DVec3},
    prop::{Prop, PropLevel, PropPiece},
    world::PlacedWorldAsset,
};
use ashlar_terrain::RiverSpline;
use ashlar_world::{
    BiomeScatterRule, GeneratedWorld, Lake, WorldBiome, WorldHeroProp, WorldPropArchetype,
    WorldPropSource, WorldSpec, falls, generate_world,
};

/// One triangle that faces sideways: a prop with no underside.
fn card() -> Prop {
    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
    mesh.push_triangle(
        points,
        [DVec3::Z; 3],
        points.map(|p| [p.x, p.y]),
        FaceSource::BODY,
    );
    Prop::new(
        "test:card",
        vec![PropLevel {
            pieces: vec![PropPiece {
                mesh,
                material: "library:glass".into(),
            }],
            ..PropLevel::default()
        }],
        Vec::new(),
    )
}

fn marker(key: &str, at_water: bool) -> WorldPropArchetype {
    WorldPropArchetype {
        key: key.into(),
        source: WorldPropSource::Custom(card()),
        footprint_radius: 0.3,
        sink: 0.1,
        slope_align: 0.0,
        seat_at_water_surface: at_water,
        ground_clearing: None,
        settle: false,
    }
}

/// A river down `-Z` along `x = 0`, 5 m wide, falling 0.8 m over 120 m.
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

fn world() -> WorldSpec {
    WorldSpec::new("test:water-edge", 5, 32.0, WorldBiome::RiverValley)
        .with_rect_chunks(-1..=0, -2..=1)
        .with_archetype(marker("stone", false))
        .with_archetype(marker("reed", true))
}

fn props(world: &GeneratedWorld) -> impl Iterator<Item = ([i32; 2], &PlacedWorldAsset)> {
    world
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| chunk.props.iter().map(|prop| (chunk.coords, prop)))
}

/// What the chunk's terrain answers under a prop: how far its water's edge is
/// and how high its water stands.
fn water_at(
    world: &GeneratedWorld,
    coords: [i32; 2],
    prop: &PlacedWorldAsset,
) -> (f64, Option<f64>) {
    let size = world.manifest.chunk_size;
    let spec = &world.chunk_specs[&coords];
    let lx = prop.translation[0] - f64::from(coords[0]) * size;
    let lz = prop.translation[2] - f64::from(coords[1]) * size;
    (spec.shore_distance(lx, lz), spec.water_height(lx, lz))
}

#[test]
fn a_rule_keeps_its_clearance_from_the_edge_of_a_widened_channel() {
    // Half way down, the 5 m channel is 14 m wide.
    let spec = world()
        .with_river(river().with_narrows(0.5, 0.3, 14.0))
        .with_scatter(BiomeScatterRule::new("s", vec!["stone".into()], 1.5, 4000));
    let clearance = spec.scatter_rules[0].river_clearance;
    let world = generate_world(&spec).expect("the world generates");
    let mut near = 0;
    for (coords, prop) in props(&world) {
        let (ashore, _) = water_at(&world, coords, prop);
        assert!(
            ashore >= clearance - 1e-9,
            "{} stands {ashore} m from the water's edge",
            prop.id
        );
        // Within the ruled channel's clearance of the widened one's edge.
        near += u32::from(prop.translation[0].abs() < 12.0);
    }
    assert!(near > 50, "{near} props near the river");
}

#[test]
fn a_reed_is_seated_at_the_water_above_a_fall_and_in_a_lake() {
    // The brink is 57.6 m down the river, at z = 2.4: z = 20 is above it.
    let spec = world()
        .with_river(river().with_fall(0.5, 0.04, 2.0, 6.0))
        .with_lake(Lake::pond(
            [-30.0, -50.0],
            8.0,
            0.0,
            1,
            6.0,
            1.0,
            "test:water",
        ))
        .with_hero_prop(WorldHeroProp::new("above", "reed", [0.0, 20.0], 0.0, 1.0))
        .with_hero_prop(WorldHeroProp::new("below", "reed", [0.0, -20.0], 0.0, 1.0))
        .with_hero_prop(WorldHeroProp::new("pond", "reed", [-30.0, -50.0], 0.0, 1.0));
    let world = generate_world(&spec).expect("the world generates");
    let mut seen = 0;
    for (coords, prop) in props(&world).filter(|(_, prop)| prop.asset == "reed") {
        let (ashore, level) = water_at(&world, coords, prop);
        let level = level.expect("the reed stands in water");
        assert!(ashore < 0.0);
        assert!(
            (prop.translation[1] - (level - 0.1)).abs() < 1e-9,
            "{} is at {} in water at {level}",
            prop.id,
            prop.translation[1]
        );
        seen += 1;
    }
    assert_eq!(seen, 3);
    let y = |id: &str| {
        props(&world)
            .find(|(_, prop)| prop.id == id)
            .expect("placed")
            .1
            .translation[1]
    };
    // The fall is 2 m, and the even fall between the two reeds a quarter of a metre.
    assert!(y("above") - y("below") > 2.2);
    assert!((y("pond") - 5.9).abs() < 1e-9);
}

#[test]
fn a_prop_with_no_underside_hangs_over_nothing() {
    let pose = Pose {
        translation: DVec3::new(3.0, 1.0, -2.0),
        ..Pose::default()
    };
    assert!(falls::hang(&card(), &pose, 1.0, 0.85, |_: DVec2| 0.0).abs() < f64::EPSILON);

    // Settled in a river, such a prop stays where it was seated.
    let mut settled = marker("reed", true);
    settled.settle = true;
    let mut spec = world().with_river(river());
    spec.archetypes[1] = settled;
    let spec = spec.with_hero_prop(WorldHeroProp::new("card", "reed", [0.0, 20.0], 0.0, 1.0));
    let world = generate_world(&spec).expect("the world generates");
    let (coords, prop) = props(&world)
        .find(|(_, prop)| prop.id == "card")
        .expect("placed");
    let (_, level) = water_at(&world, coords, prop);
    let level = level.expect("in the river");
    assert!(
        (prop.translation[1] - level).abs() < 2.0,
        "the card is at {} in water at {level}",
        prop.translation[1]
    );
}
