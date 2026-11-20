//! Loose things through the game path, headless: a building whose cooked
//! file places things by reference to cooked files of their own, loaded
//! through the asset server and spawned by `AshlarPlugin` as roots of their
//! own under the building. No render device and no feature.
//!
//! The house is the bay row of `tests/baked.rs`: two bays of wall with a
//! doorway each, a room behind them that the doorways reach, and an attic room
//! over it that no portal reaches, so the culler always draws it. Two books on
//! one file and a cup on another stand in the room.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, Element, Geometry, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Room, Socket, SocketSurface, Surface,
    ThingLook, ThingMeta, ThingRef,
};
use ashlar_bevy::{
    anti_tiling::{AshlarInstanceOverrides, pack_instance_tag},
    baked::{
        AshlarBuilding, AshlarCache, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawnBeyond,
        AshlarSpawned, BakedBuildingAsset,
    },
    things::{
        AshlarSystems, AshlarThing, AshlarThingSockets, AshlarThingSpawned, AshlarThings, overrides,
    },
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    asset::{AssetPlugin, UntypedAssetId},
    camera::visibility::{VisibilityPlugin, VisibilityRange, VisibilityRangePlugin},
    mesh::{MeshTag, skinning::SkinnedMeshInverseBindposes},
    prelude::*,
};
use tempfile::TempDir;

const LIBRARY: &str = "materials/library.materials.ron";
const HOUSE: &str = "buildings/house.ashlar";
const SHED: &str = "buildings/shed.ashlar";
const BOOK: &str = "things/book.ashlar";
const CUP: &str = "things/cup.ashlar";

/// Where the house root stands: two metres up, so a room's floor is a world
/// height and not zero.
const ROOT: Vec3 = Vec3::new(0.0, 2.0, 0.0);

fn bay() -> Part {
    Part::builder("test:bay")
        .element(
            Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.0, 2.1, 0.5])
                        .placed(Pose::at([1.5, -0.05, -0.1]))
                        .portal("door"),
                ),
                "wall",
            )
            .collision(Collision::Bounds),
        )
        .build()
        .unwrap()
}

fn book_look() -> ThingLook {
    ThingLook {
        tint: [1.15, 0.95, 1.05],
        wear: 0.4,
        seed: 13,
    }
}

fn cup_look() -> ThingLook {
    ThingLook {
        tint: [0.95, 1.05, 1.15],
        wear: 0.0,
        seed: 2,
    }
}

/// The references the house places: two books on one file, one cup on another.
fn references() -> Vec<ThingRef> {
    vec![
        ThingRef::new(
            "table/top/books#0",
            BOOK,
            Pose::at([1.0, 0.9, 1.5]),
            "book",
            "small",
            20.0,
        )
        .in_room("inside")
        .with_look(book_look()),
        ThingRef::new(
            "table/top/books#1",
            BOOK,
            Pose::at([1.3, 0.9, 1.5]),
            "book",
            "small",
            20.0,
        )
        .in_room("inside"),
        {
            let mut cup = ThingRef::new(
                "table/top/cups#0",
                CUP,
                Pose::at([2.0, 0.9, 1.6]),
                "cup",
                "small",
                40.0,
            )
            .in_room("inside")
            .with_look(cup_look());
            cup.tags = vec!["tableware".into()];
            cup
        },
    ]
}

fn house(id: &str, things: Vec<ThingRef>) -> Building {
    let mut builder = Building::builder(id)
        .part(bay())
        .material("wall", "test:plaster")
        .instance(Instance::new("a", "test:bay"))
        .instance(Instance::new("b", "test:bay").placed(Pose::at([4.0, 0.0, 0.0])))
        .room(
            Room::new("inside", [8.0, 3.0, 3.0])
                .placed(Pose::at([0.0, 0.0, 0.3]))
                .portal("door"),
        )
        // No portal reaches it, so the culler always draws it.
        .room(Room::new("attic", [8.0, 2.0, 3.0]).placed(Pose::at([0.0, 3.2, 0.3])));
    for thing in things {
        builder = builder.thing(thing);
    }
    builder.build().unwrap()
}

/// One level of a building as meshed, ending at `until`.
fn baked(building: &Building, untils: &[Option<f32>]) -> BakedBuilding {
    let meshed = mesh_building(building, &ManifoldMesher::default()).unwrap();
    BakedBuilding::new(
        meshed.building.clone(),
        untils
            .iter()
            .map(|&until| BakedLevel {
                until,
                parts: meshed.parts.clone(),
                groups: Vec::new(),
            })
            .collect(),
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
}

fn meta(kind: &str, size: [f64; 3]) -> ThingMeta {
    ThingMeta {
        family: format!("test:{kind}"),
        kind: kind.into(),
        class: "small".into(),
        bounds: [[0.0; 3], size],
        ..ThingMeta::default()
    }
}

/// A thing file: one part of one box, drawn to 3 m and then to `reach`, and
/// casting nothing, as the small class cooks.
fn thing_file(kind: &str, size: [f64; 3], reach: f32, socket: Option<Socket>) -> Vec<u8> {
    let mut part = Part::builder(format!("test:{kind}"))
        .element(Element::new("body", Geometry::cuboid(size), "body").collision(Collision::Bounds));
    if let Some(socket) = socket {
        part = part.socket(socket);
    }
    let building = Building::builder(format!("thing:{kind}"))
        .part(part.build().unwrap())
        .material("body", "test:steel")
        .instance(Instance::new(kind, format!("test:{kind}")))
        .build()
        .unwrap();
    baked(&building, &[Some(3.0), Some(reach)])
        .with_thing(meta(kind, size))
        .with_level_shadows(vec![false, false])
        .unwrap()
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .unwrap()
}

fn cup_rim() -> Socket {
    Socket::surface(
        "rim",
        Pose::at([0.04, 0.1, 0.04]),
        SocketSurface::new([0.06, 0.06]),
    )
}

fn plain(color: [f32; 3]) -> MaterialDefinition {
    MaterialDefinition {
        base_color: color,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

fn library() -> MaterialLibrary {
    MaterialLibrary {
        materials: BTreeMap::from([
            ("test:plaster".to_owned(), plain([0.8, 0.8, 0.75])),
            ("test:steel".to_owned(), plain([0.5, 0.5, 0.5])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn cooked(building: &Building, untils: &[Option<f32>]) -> Vec<u8> {
    baked(building, untils)
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .unwrap()
}

/// The house, a shed that names the book file too, the two thing files and
/// the library.
fn fixture() -> TempDir {
    let root = TempDir::new().unwrap();
    write(
        root.path(),
        HOUSE,
        &cooked(
            &house("test:house", references()),
            &[Some(50.0), Some(400.0)],
        ),
    );
    let shed_book = ThingRef::new(
        "shelf/books#0",
        BOOK,
        Pose::at([0.5, 1.0, 1.0]),
        "book",
        "small",
        20.0,
    );
    write(
        root.path(),
        SHED,
        &cooked(&house("test:shed", vec![shed_book]), &[None]),
    );
    write(
        root.path(),
        BOOK,
        &thing_file("book", [0.15, 0.24, 0.04], 20.0, None),
    );
    write(
        root.path(),
        CUP,
        &thing_file("cup", [0.08, 0.1, 0.08], 40.0, Some(cup_rim())),
    );
    write(
        root.path(),
        LIBRARY,
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    root
}

/// Every message the plugin sent about loose things, in order.
#[derive(Resource, Default)]
struct Heard(Vec<AshlarThingSpawned>);

fn listen(mut heard: ResMut<Heard>, mut messages: MessageReader<AshlarThingSpawned>) {
    heard.0.extend(messages.read().copied());
}

/// The label of every piece ever spawned.
#[derive(Resource, Default)]
struct Labels(Vec<String>);

fn note_pieces(mut labels: ResMut<Labels>, pieces: Query<&AshlarPiece, Added<AshlarPiece>>) {
    labels
        .0
        .extend(pieces.iter().map(|piece| piece.label.clone()));
}

fn app(root: &Path, thing_reach: f32) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
        VisibilityPlugin,
        VisibilityRangePlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .init_asset::<SkinnedMeshInverseBindposes>()
    .add_plugins(AshlarPlugin {
        thing_reach,
        ..AshlarPlugin::default()
    })
    .init_resource::<Heard>()
    .init_resource::<Labels>()
    .add_systems(Update, listen.after(AshlarSystems::Spawn))
    .add_systems(PostUpdate, note_pieces);
    app
}

fn spawn(app: &mut App, building: &str) -> Entity {
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .spawn((
            AshlarBuilding {
                building: server.load(building.to_owned()),
                materials: server.load(LIBRARY.to_owned()),
            },
            Transform::from_translation(ROOT),
        ))
        .id()
}

fn done(app: &App, entity: Entity) -> bool {
    let entity = app.world().entity(entity);
    entity.contains::<AshlarSpawned>() || entity.contains::<AshlarFailed>()
}

/// Run frames until every root and every loose thing is spawned or failed.
fn settle(app: &mut App, roots: &[Entity]) {
    for _ in 0..3000 {
        app.update();
        let world = app.world_mut();
        let things: Vec<Entity> = world
            .query_filtered::<Entity, With<AshlarThing>>()
            .iter(world)
            .collect();
        if roots.iter().chain(&things).all(|root| done(app, *root)) {
            // One more frame for the culler and the tags, which run after
            // the frame a thing's pieces arrive in.
            app.update();
            return;
        }
    }
    panic!("the buildings never finished spawning");
}

/// The house's loose things by id.
fn things(app: &App, root: Entity) -> BTreeMap<String, Entity> {
    app.world()
        .entity(root)
        .get::<AshlarThings>()
        .unwrap_or_else(|| panic!("{:?}", app.world().entity(root).get::<AshlarFailed>()))
        .0
        .clone()
}

/// The pieces under a thing's root.
fn pieces_of(app: &mut App, thing: Entity) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &ChildOf), With<AshlarPiece>>()
        .iter(world)
        .filter(|(_, parent)| parent.parent() == thing)
        .map(|(entity, _)| entity)
        .collect()
}

#[test]
fn a_building_spawns_each_loose_thing_as_a_root_of_its_own() {
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    settle(&mut app, &[house]);

    let placed = things(&app, house);
    let references = references();
    let mut ids: Vec<&String> = references.iter().map(|reference| &reference.id).collect();
    ids.sort();
    assert_eq!(placed.keys().collect::<Vec<_>>(), ids);
    let materials = app
        .world()
        .get::<AshlarBuilding>(house)
        .unwrap()
        .materials
        .clone();
    for reference in &references {
        let entity = placed[&reference.id];
        let world = app.world();
        let thing = world.get::<AshlarThing>(entity).unwrap();
        assert_eq!(
            *thing,
            AshlarThing {
                id: reference.id.clone(),
                kind: reference.kind.clone(),
                class: reference.class.clone(),
                tags: reference.tags.clone(),
                room: reference.room.clone(),
            }
        );
        assert_eq!(world.get::<Name>(entity).unwrap().as_str(), reference.id);
        assert_eq!(world.get::<ChildOf>(entity).unwrap().parent(), house);
        assert_eq!(
            *world.get::<AshlarInstanceOverrides>(entity).unwrap(),
            overrides(&reference.look)
        );
        assert_eq!(
            world.get::<Transform>(entity).unwrap().translation,
            reference.pose.translation.as_vec3()
        );
        let request = world.get::<AshlarBuilding>(entity).unwrap();
        assert_eq!(request.materials, materials, "the building's library");
        assert!(
            world.entity(entity).contains::<AshlarSpawned>(),
            "{:?}",
            world.get::<AshlarFailed>(entity)
        );
        assert!(
            !pieces_of(&mut app, entity).is_empty(),
            "{} has pieces",
            reference.id
        );
    }
    // The look's seed keeps its low three bits.
    assert_eq!(overrides(&book_look()).seed, 5, "13 is 0b1101");

    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard.len(), 3, "one message a thing");
    assert!(heard.iter().all(|message| message.building == house));
    let mut sent: Vec<Entity> = heard.iter().map(|message| message.thing).collect();
    let mut listed: Vec<Entity> = placed.values().copied().collect();
    sent.sort();
    listed.sort();
    assert_eq!(sent, listed);

    // The cup's file has a socket with a surface, and its root says so; the
    // house is not a thing and carries none.
    let cup = placed["table/top/cups#0"];
    let sockets = app.world().get::<AshlarThingSockets>(cup).unwrap();
    assert_eq!(sockets.0.len(), 1);
    assert_eq!(sockets.0[0].0, "rim");
    assert_eq!(sockets.0[0].1.translation, Vec3::new(0.04, 0.1, 0.04));
    assert_eq!(sockets.0[0].2.size, [0.06, 0.06]);
    assert!(!app.world().entity(house).contains::<AshlarThingSockets>());
    assert!(
        app.world()
            .get::<AshlarThingSockets>(placed["table/top/books#0"])
            .is_none()
    );
}

#[test]
fn two_buildings_naming_one_thing_file_share_its_asset_and_its_uploads() {
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    let shed = spawn(&mut app, SHED);
    settle(&mut app, &[house, shed]);

    let in_house = things(&app, house)["table/top/books#0"];
    let in_shed = things(&app, shed)["shelf/books#0"];
    let file = |thing: Entity| {
        app.world()
            .get::<AshlarBuilding>(thing)
            .unwrap()
            .building
            .clone()
    };
    assert_eq!(file(in_house), file(in_shed), "one asset for one file");
    // The building asset holds the handle it loaded, once per file.
    let house_file = app
        .world()
        .get::<AshlarBuilding>(house)
        .unwrap()
        .building
        .clone();
    let assets = app.world().resource::<Assets<BakedBuildingAsset>>();
    let handles = assets.get(&house_file).unwrap().thing_handles();
    assert_eq!(handles.len(), 3);
    assert_eq!(handles[0], handles[1], "two references, one handle");
    assert_ne!(handles[0], handles[2]);
    assert_eq!(handles[0], file(in_shed));

    let drawn = |app: &mut App, thing: Entity| {
        let pieces = pieces_of(app, thing);
        let world = app.world();
        let mut drawn: Vec<(AssetId<Mesh>, UntypedAssetId)> = pieces
            .iter()
            .map(|piece| {
                let entity = world.entity(*piece);
                let mesh = entity.get::<Mesh3d>().unwrap().0.id();
                let material = entity
                    .get::<MeshMaterial3d<ashlar_bevy::anti_tiling::AntiTilingMaterial>>()
                    .unwrap()
                    .0
                    .id()
                    .untyped();
                (mesh, material)
            })
            .collect();
        drawn.sort();
        drawn
    };
    let one = drawn(&mut app, in_house);
    assert_ne!(one.len(), 0);
    assert_eq!(
        one,
        drawn(&mut app, in_shed),
        "the same meshes and materials"
    );
    // House, shed, book and cup, each resolved once against the library.
    assert_eq!(app.world().resource::<AshlarCache>().templates(), 4);
}

#[test]
fn a_thing_despawned_in_the_frame_of_its_message_never_gets_pieces() {
    fn take_cups(
        mut commands: Commands,
        mut messages: MessageReader<AshlarThingSpawned>,
        things: Query<&AshlarThing>,
    ) {
        for message in messages.read() {
            if things
                .get(message.thing)
                .is_ok_and(|thing| thing.kind == "cup")
            {
                commands.entity(message.thing).despawn();
            }
        }
    }
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    app.add_systems(Update, take_cups.after(AshlarSystems::Spawn));
    let house = spawn(&mut app, HOUSE);
    settle(&mut app, &[house]);
    for _ in 0..5 {
        app.update();
    }

    let cup = things(&app, house)["table/top/cups#0"];
    assert!(app.world().get_entity(cup).is_err(), "the cup was taken");
    let labels = &app.world().resource::<Labels>().0;
    assert!(
        labels.iter().any(|label| label.starts_with("book/")),
        "the books spawned: {labels:?}"
    );
    assert!(
        !labels.iter().any(|label| label.starts_with("cup/")),
        "a cup piece was spawned: {labels:?}"
    );
}

#[test]
fn a_changed_building_respawns_its_things_and_says_so_again() {
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    settle(&mut app, &[house]);
    let before = things(&app, house);
    let pieces: Vec<Entity> = before
        .values()
        .flat_map(|thing| pieces_of(&mut app, *thing))
        .collect();

    let id = app
        .world()
        .get::<AshlarBuilding>(house)
        .unwrap()
        .building
        .id();
    {
        let mut buildings = app.world_mut().resource_mut::<Assets<BakedBuildingAsset>>();
        // Any change at all is a `Modified`, and a respawn.
        let mut asset = buildings.get_mut(id).unwrap();
        asset.cooked_mut().levels[0].until = Some(60.0);
    }
    app.update();
    settle(&mut app, &[house]);

    let after = things(&app, house);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (id, entity) in &before {
        assert!(
            app.world().get_entity(*entity).is_err(),
            "{id}'s old root is still in the world"
        );
        assert_ne!(after[id], *entity);
        assert!(app.world().entity(after[id]).contains::<AshlarSpawned>());
    }
    for piece in pieces {
        assert!(
            app.world().get_entity(piece).is_err(),
            "an old thing piece survived"
        );
    }
    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard.len(), 6, "three messages a spawn");
}

#[test]
fn a_far_root_skips_a_thing_that_does_not_reach_it() {
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    app.world_mut()
        .entity_mut(house)
        .insert(AshlarSpawnBeyond(30.0));
    settle(&mut app, &[house]);

    let placed = things(&app, house);
    assert_eq!(
        placed.keys().collect::<Vec<_>>(),
        ["table/top/cups#0"],
        "the books reach 20 m, the cup 40 m"
    );
    let cup = placed["table/top/cups#0"];
    assert_eq!(
        app.world().get::<AshlarSpawnBeyond>(cup),
        Some(&AshlarSpawnBeyond(30.0)),
        "the far root hands its distance on"
    );
    assert_eq!(app.world().resource::<Heard>().0.len(), 1);
}

/// The bands of a thing's pieces, sorted.
fn bands(app: &mut App, thing: Entity) -> Vec<(f32, f32, f32, f32)> {
    let pieces = pieces_of(app, thing);
    let mut bands: Vec<_> = pieces
        .iter()
        .filter_map(|piece| app.world().get::<VisibilityRange>(*piece))
        .map(|range| {
            (
                range.start_margin.start,
                range.start_margin.end,
                range.end_margin.start,
                range.end_margin.end,
            )
        })
        .collect();
    bands.sort_by(|a, b| a.partial_cmp(b).unwrap());
    bands
}

#[test]
fn thing_reach_scales_a_things_bands_and_nothing_else() {
    let root = fixture();
    let mut full = app(root.path(), 1.0);
    let house = spawn(&mut full, HOUSE);
    settle(&mut full, &[house]);
    let book = things(&full, house)["table/top/books#0"];
    // Two identical levels are one piece whose band runs on to the second's
    // end: 20 m, and a tenth of it to fade.
    assert_eq!(bands(&mut full, book), [(0.0, 0.0, 20.0, 22.0)]);

    let mut near = app(root.path(), 0.5);
    let house = spawn(&mut near, HOUSE);
    settle(&mut near, &[house]);
    let book = things(&near, house)["table/top/books#0"];
    assert_eq!(bands(&mut near, book), [(0.0, 0.0, 10.0, 11.0)]);
    // The house's own pieces are drawn as cooked.
    let world = near.world_mut();
    let house_bands: Vec<f32> = world
        .query::<(&ChildOf, &VisibilityRange)>()
        .iter(world)
        .filter(|(parent, _)| parent.parent() == house)
        .map(|(_, range)| range.end_margin.start)
        .collect();
    assert_ne!(house_bands.len(), 0);
    // Its walls do not change between levels, so they draw on to 400 m.
    assert!(
        house_bands.iter().all(|end| *end == 400.0),
        "{house_bands:?}"
    );
}

/// Stand the camera at `eye` looking at `target`, both in the house's frame.
fn look(app: &mut App, camera: Entity, eye: Vec3, target: Vec3) {
    let mut entity = app.world_mut().entity_mut(camera);
    *entity.get_mut::<Transform>().unwrap() =
        Transform::from_translation(eye + ROOT).looking_at(target + ROOT, Vec3::Y);
    entity.get_mut::<Camera>().unwrap().computed.clip_from_view =
        Mat4::perspective_infinite_reverse_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1);
}

fn shown(app: &App, entity: Entity) -> bool {
    app.world()
        .get::<InheritedVisibility>(entity)
        .unwrap()
        .get()
}

/// Outside the door, eight metres out in the street.
const STREET: Vec3 = Vec3::new(2.0, 1.6, -8.0);
/// The doorway of the first bay.
const DOOR: Vec3 = Vec3::new(2.0, 1.0, 0.15);
/// Down the street, away from the house.
const AWAY: Vec3 = Vec3::new(2.0, 1.6, -30.0);

/// What the lights' visibility check reads of each thing piece.
#[derive(Resource, Default)]
struct SeenByLights(Vec<(Entity, bool)>);

fn read_as_a_light_would(
    mut seen: ResMut<SeenByLights>,
    pieces: Query<(Entity, &InheritedVisibility), With<AshlarPiece>>,
) {
    seen.0 = pieces.iter().map(|(e, v)| (e, v.get())).collect();
}

#[test]
fn the_culler_hides_a_things_pieces_with_its_room_and_shows_them_in_another() {
    use bevy::camera::visibility::VisibilitySystems;
    use bevy::light::SimulationLightSystems;

    let root = fixture();
    let mut app = app(root.path(), 1.0);
    app.init_resource::<SeenByLights>().add_systems(
        PostUpdate,
        read_as_a_light_would
            .in_set(SimulationLightSystems::CheckLightVisibility)
            .after(VisibilitySystems::CheckVisibility),
    );
    let camera = app
        .world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY))
        .id();
    look(&mut app, camera, STREET, AWAY);
    let house = spawn(&mut app, HOUSE);
    settle(&mut app, &[house]);
    let placed = things(&app, house);
    let (book, cup) = (placed["table/top/books#0"], placed["table/top/cups#0"]);
    let book_pieces = pieces_of(&mut app, book);
    let cup_pieces = pieces_of(&mut app, cup);
    assert!(!book_pieces.is_empty() && !cup_pieces.is_empty());

    // Facing away: the room behind the doors is out of view, and so is all
    // that stands in it.
    for piece in book_pieces.iter().chain(&cup_pieces) {
        assert!(!shown(&app, *piece), "a thing in a hidden room was drawn");
    }
    // But a light still sees them, as it sees the room's own pieces.
    let seen = &app.world().resource::<SeenByLights>().0;
    for piece in book_pieces.iter().chain(&cup_pieces) {
        assert!(
            seen.iter()
                .any(|(entity, visible)| entity == piece && *visible),
            "a light must see a hidden room's things"
        );
    }

    // Facing the doorway: the room is seen, and its things with it.
    look(&mut app, camera, STREET, DOOR);
    app.update();
    app.update();
    for piece in book_pieces.iter().chain(&cup_pieces) {
        assert!(shown(&app, *piece), "a thing in a room in view was hidden");
    }

    // Away again, and the game moves the cup up into the attic, which the
    // culler always draws: the cup is drawn and the book is not.
    look(&mut app, camera, STREET, AWAY);
    app.update();
    app.update();
    assert!(book_pieces.iter().all(|piece| !shown(&app, *piece)));
    app.world_mut().get_mut::<AshlarThing>(cup).unwrap().room = Some("attic".into());
    app.update();
    app.update();
    assert!(
        cup_pieces.iter().all(|piece| shown(&app, *piece)),
        "the cup moved rooms"
    );
    assert!(book_pieces.iter().all(|piece| !shown(&app, *piece)));

    // Out of doors, it is never hidden.
    app.world_mut().get_mut::<AshlarThing>(book).unwrap().room = None;
    app.update();
    app.update();
    assert!(
        book_pieces.iter().all(|piece| shown(&app, *piece)),
        "outdoors"
    );
}

#[test]
fn a_things_pieces_are_tagged_from_its_rooms_floor() {
    let root = fixture();
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    settle(&mut app, &[house]);
    app.update();
    let cup = things(&app, house)["table/top/cups#0"];
    let look = overrides(&cup_look());
    let tags = |app: &mut App| -> Vec<u32> {
        pieces_of(app, cup)
            .iter()
            .map(|piece| app.world().get::<MeshTag>(*piece).unwrap().0)
            .collect()
    };
    // The room's floor is at the root's height: the room stands at y = 0 in
    // the house's frame. The cup stands 0.9 m over it.
    let floor = pack_instance_tag(Some(ROOT.y), true, Some(&look));
    let own = pack_instance_tag(Some(ROOT.y + 0.9), true, Some(&look));
    assert_ne!(floor, own);
    let found = tags(&mut app);
    assert_ne!(found.len(), 0);
    assert!(found.iter().all(|tag| *tag == floor), "{found:?} {floor}");

    // Moved into the attic, it takes the attic's floor.
    app.world_mut().get_mut::<AshlarThing>(cup).unwrap().room = Some("attic".into());
    app.update();
    let attic = pack_instance_tag(Some(ROOT.y + 3.2), true, Some(&look));
    assert!(tags(&mut app).iter().all(|tag| *tag == attic));

    // Out of doors, it is measured from its own pieces.
    app.world_mut().get_mut::<AshlarThing>(cup).unwrap().room = None;
    app.update();
    assert!(tags(&mut app).iter().all(|tag| *tag == own));
}

#[test]
fn a_version_4_file_is_refused_with_ashlar_failed() {
    let root = fixture();
    // The same files with the version field rewritten to 4.
    for key in [CUP, SHED] {
        let path = root.path().join(key);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[12..16].copy_from_slice(&4_u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
    }
    let mut app = app(root.path(), 1.0);
    let house = spawn(&mut app, HOUSE);
    let shed = spawn(&mut app, SHED);
    settle(&mut app, &[house, shed]);

    let failed = |app: &App, entity: Entity| {
        app.world()
            .get::<AshlarFailed>(entity)
            .map(|failed| failed.0.clone())
    };
    let shed_failure = failed(&app, shed).expect("a version 4 building fails");
    assert!(shed_failure.contains("version"), "{shed_failure}");
    // The house is version 5 and spawns; its cup's file is not, and only the
    // cup fails.
    assert!(failed(&app, house).is_none());
    let placed = things(&app, house);
    let cup_failure = failed(&app, placed["table/top/cups#0"]).expect("the cup fails");
    assert!(cup_failure.contains("version"), "{cup_failure}");
    assert!(failed(&app, placed["table/top/books#0"]).is_none());
}
