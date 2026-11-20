//! Three loose books on a shelf, cooked in code and loaded back as a game
//! would.
//!
//! A content step would make the book with a family from `ashlar-things` and
//! write the files with `ashlar_content::Content::write_things`; this example
//! cooks a plain book and a one-room shed itself and puts them, with a
//! one-material library, in a temporary asset directory, so it runs with
//! nothing baked beforehand. The shed's cooked file places the three books by
//! reference to the one book file, each with its own tint. [`AshlarPlugin`]
//! loads the shed with the book file as its dependency, spawns it, and adds the
//! books as roots of their own under it. The example logs each
//! [`AshlarThingSpawned`] and the pieces each book then spawns, and exits.
//!
//! It runs headless, with no window and no renderer, so it also runs where
//! there is no GPU:
//!
//! ```text
//! cargo run --example things -p ashlar-bevy
//! ```
use std::collections::BTreeMap;

use ashlar_bevy::{
    ashlar::{
        BakedBuilding, BakedLevel, Building, Element, Geometry, Instance, MaterialDefinition,
        MaterialLibrary, Part, Pose, Room, Surface, ThingLook, ThingMeta, ThingRef,
    },
    prelude::*,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::prelude::*;

/// A book: a block of pages between two boards, standing upright.
fn book() -> Result<BakedBuilding> {
    let part = Part::builder("example:book")
        .element(Element::new(
            "boards",
            Geometry::cuboid([0.03, 0.24, 0.17]).union(Geometry::cuboid([0.002, 0.24, 0.17])),
            "cover",
        ))
        .build()?;
    let building = Building::builder("thing:book")
        .part(part)
        .material("cover", "example:cloth")
        .instance(Instance::new("book", "example:book"))
        .build()?;
    let meshed = mesh_building(&building, &ManifoldMesher::default())?;
    let level = |until| BakedLevel {
        until: Some(until),
        parts: meshed.parts.clone(),
        groups: Vec::new(),
    };
    Ok(BakedBuilding::new(
        meshed.building.clone(),
        // The small class's reach: drawn to 20 m, and casting nothing.
        vec![level(3.0), level(20.0)],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
    .with_thing(ThingMeta {
        family: "example:book".into(),
        kind: "book".into(),
        class: "small".into(),
        bounds: [[0.0; 3], [0.03, 0.24, 0.17]],
        ..ThingMeta::default()
    })
    .with_level_shadows(vec![false, false])?)
}

/// A shed: a floor slab and a room over it, with three books in a row on a
/// shelf at 1.2 m.
fn shed() -> Result<BakedBuilding> {
    let part = Part::builder("example:slab")
        .element(Element::new(
            "slab",
            Geometry::cuboid([3.0, 0.2, 3.0]).placed(Pose::at([0.0, -0.2, 0.0])),
            "cloth",
        ))
        .build()?;
    let tints = [[1.15, 0.85, 0.85], [0.85, 1.05, 0.85], [0.85, 0.85, 1.15]];
    let mut builder = Building::builder("example:shed")
        .part(part)
        .material("cloth", "example:cloth")
        .instance(Instance::new("floor", "example:slab"))
        .room(Room::new("store", [3.0, 2.5, 3.0]));
    for (index, tint) in (0_u8..).zip(tints) {
        let at = 1.0 + 0.04 * f64::from(index);
        builder = builder.thing(
            ThingRef::new(
                format!("shelf/row/books#{index}"),
                "things/book.ashlar",
                Pose::at([at, 1.2, 0.5]),
                "book",
                "small",
                20.0,
            )
            .in_room("store")
            .with_look(ThingLook {
                tint,
                wear: 0.2,
                seed: index,
            }),
        );
    }
    let building = builder.build()?;
    let meshed = mesh_building(&building, &ManifoldMesher::default())?;
    Ok(BakedBuilding::new(
        meshed.building.clone(),
        vec![BakedLevel {
            until: None,
            parts: meshed.parts.clone(),
            groups: Vec::new(),
        }],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    ))
}

fn log_things(
    mut spawned: MessageReader<AshlarThingSpawned>,
    things: Query<(&AshlarThing, &Transform)>,
) {
    for message in spawned.read() {
        if let Ok((thing, at)) = things.get(message.thing) {
            info!(
                "AshlarThingSpawned: {} (a {}, class {}) in {:?} at {}, building {:?}",
                thing.id, thing.kind, thing.class, thing.room, at.translation, message.building
            );
        }
    }
}

fn log_pieces(
    things: Query<(&AshlarThing, &Children), Added<AshlarSpawned>>,
    pieces: Query<&AshlarPiece>,
) {
    for (thing, children) in &things {
        let count = children
            .iter()
            .filter(|child| pieces.contains(*child))
            .count();
        info!(
            "{} spawned {count} pieces from the shared book file",
            thing.id
        );
    }
}

fn main() -> Result {
    let assets = tempfile::tempdir()?;
    let write = |key: &str, bytes: &[u8]| -> std::io::Result<()> {
        let path = assets.path().join(key);
        std::fs::create_dir_all(path.parent().unwrap_or(assets.path()))?;
        std::fs::write(path, bytes)
    };
    let tangents = ashlar_content::mikktspace_tangents;
    write("things/book.ashlar", &book()?.write_cooked(&tangents)?)?;
    write("buildings/shed.ashlar", &shed()?.write_cooked(&tangents)?)?;
    let library = MaterialLibrary {
        materials: BTreeMap::from([(
            "example:cloth".to_owned(),
            MaterialDefinition {
                base_color: [0.6, 0.2, 0.15],
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        )]),
    };
    write(
        "materials/library.materials.ron",
        ron::to_string(&library)?.as_bytes(),
    )?;

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::log::LogPlugin::default(),
        AssetPlugin {
            file_path: assets.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default())
    .add_systems(Update, (log_things, log_pieces).after(AshlarSystems::Spawn));
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut().spawn(AshlarBuilding {
        building: server.load("buildings/shed.ashlar"),
        materials: server.load("materials/library.materials.ron"),
    });
    // Until every book has spawned its own pieces, or a minute of frames.
    for _ in 0..3600 {
        app.update();
        let world = app.world_mut();
        let books = world
            .query_filtered::<(), (With<AshlarThing>, With<AshlarSpawned>)>()
            .iter(world)
            .count();
        if let Some(failed) = world.query::<&AshlarFailed>().iter(world).next() {
            return Err(format!("a cooked file failed: {}", failed.0).into());
        }
        if books == 3 {
            app.update();
            info!("three loose books, one book file, one shed");
            return Ok(());
        }
    }
    Err("the books never spawned".into())
}
