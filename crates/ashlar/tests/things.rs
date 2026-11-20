//! Things in the recipe and the cooked file: loose things by reference, sockets with surfaces,
//! a thing file's metadata and its levels' shadows. Built by hand, with no kernel.
#![allow(
    clippy::cast_precision_loss,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand, and a tangent generator with the signature the cook asks for"
)]
use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedError, BakedLevel, Building, BuildingRecipe, COOKED_VERSION,
    CookedBuilding, Element, ElementMesh, FaceSource, Geometry, Instance, LodPolicy, Part, Pose,
    Room, Side, Socket, SocketSurface, TangentInput, ThingLook, ThingMeta, ThingRef, TriangleMesh,
    ValidationError,
};
use glam::{DQuat, DVec3};

/// One quad facing +Z, UVs its XY metres.
fn quad(size: f64) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let corners = [
        DVec3::ZERO,
        DVec3::new(size, 0.0, 0.0),
        DVec3::new(size, size, 0.0),
        DVec3::new(0.0, size, 0.0),
    ];
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|k| corners[k]);
        mesh.push_triangle(
            points,
            [DVec3::Z; 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// A shelf part: a body, a `top` socket with a surface and a `back` socket without one.
fn shelf() -> Part {
    Part::builder("fixture:shelf")
        .element(Element::new(
            "body",
            Geometry::cuboid([1.0, 1.0, 0.4]),
            "oak",
        ))
        .socket(Socket::surface(
            "top",
            Pose::at([0.5, 1.0, 0.2]),
            SocketSurface::new([0.96, 0.36])
                .clear(0.4)
                .holding(["book"]),
        ))
        .socket(Socket::new("back", Pose::at([0.5, 0.5, 0.0])))
        .build()
        .expect("a part")
}

fn book(id: &str, at: [f64; 3]) -> ThingRef {
    ThingRef::new(
        id,
        "things/village-book/00000000000000aa.ashlar",
        Pose::at(at),
        "book",
        "small",
        20.0,
    )
    .in_room("parlour")
    .with_look(ThingLook {
        tint: [1.05, 0.95, 1.15],
        wear: 0.25,
        seed: 3,
    })
}

/// Two shelves in a parlour, a book loose on each.
fn building(things: Vec<ThingRef>) -> Result<Building, ValidationError> {
    let mut builder = Building::builder("fixture:parlour")
        .part(shelf())
        .instance(Instance::new("shelf-0", "fixture:shelf"))
        .instance(Instance::new("shelf-1", "fixture:shelf").placed(Pose {
            translation: DVec3::new(3.0, 0.0, 1.0),
            rotation: DQuat::from_rotation_y(0.5),
        }))
        .room(Room::new("parlour", [5.0, 3.0, 4.0]))
        .material("oak", "fixture:oak");
    for thing in things {
        builder = builder.thing(thing);
    }
    builder.build()
}

fn two_books() -> Vec<ThingRef> {
    vec![
        book("shelf-0/top/shelf-books#0", [0.5, 1.0, 0.2]),
        book("shelf-1/top/shelf-books#0", [3.4, 1.0, 1.2]),
    ]
}

fn refused_at(result: Result<Building, ValidationError>) -> String {
    result.expect_err("refused").path
}

#[test]
fn thing_refs_and_socket_surfaces_are_validated_by_path() {
    assert!(building(two_books()).is_ok());

    let twice = vec![book("a", [0.0; 3]), book("a", [1.0, 0.0, 0.0])];
    assert_eq!(refused_at(building(twice)), "things[a].id");

    let blank = ThingRef {
        id: " ".into(),
        ..book("x", [0.0; 3])
    };
    assert_eq!(refused_at(building(vec![blank])), "things[ ].id");

    for asset in [
        "",
        "/abs/book.ashlar",
        "things/../book.ashlar",
        "things//book.ashlar",
        "c:\\b",
    ] {
        let thing = ThingRef {
            asset: asset.into(),
            ..book("x", [0.0; 3])
        };
        assert_eq!(
            refused_at(building(vec![thing])),
            "things[x].asset",
            "{asset:?}"
        );
    }

    let skewed = ThingRef {
        pose: Pose::at([0.0; 3]).rotated(DQuat::from_xyzw(0.0, 0.5, 0.0, 0.5)),
        ..book("x", [0.0; 3])
    };
    assert_eq!(refused_at(building(vec![skewed])), "things[x].pose");
    let far = ThingRef {
        pose: Pose::at([f64::NAN, 0.0, 0.0]),
        ..book("x", [0.0; 3])
    };
    assert_eq!(refused_at(building(vec![far])), "things[x].pose");

    let elsewhere = book("x", [0.0; 3]).in_room("cellar");
    assert_eq!(refused_at(building(vec![elsewhere])), "things[x].room");
    let outdoors = ThingRef {
        room: None,
        ..book("x", [0.0; 3])
    };
    assert!(building(vec![outdoors]).is_ok());

    for reach in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let thing = ThingRef {
            reach,
            ..book("x", [0.0; 3])
        };
        assert_eq!(
            refused_at(building(vec![thing])),
            "things[x].reach",
            "{reach}"
        );
    }

    let unlit = book("x", [0.0; 3]).with_look(ThingLook {
        tint: [0.0, 1.0, 1.0],
        ..ThingLook::default()
    });
    assert_eq!(refused_at(building(vec![unlit])), "things[x].look");

    let surface = |surface: SocketSurface| {
        Part::builder("fixture:shelf")
            .element(Element::new("body", Geometry::cuboid([1.0; 3]), "oak"))
            .socket(Socket::surface("top", Pose::default(), surface))
            .build()
            .expect_err("refused")
            .path
    };
    assert_eq!(
        surface(SocketSurface::new([-1.0, 0.3])),
        "parts[fixture:shelf].sockets[top].surface.size"
    );
    assert_eq!(
        surface(SocketSurface::new([1.0, f64::NAN])),
        "parts[fixture:shelf].sockets[top].surface.size"
    );
    assert_eq!(
        surface(SocketSurface::new([1.0, 0.3]).clear(0.0)),
        "parts[fixture:shelf].sockets[top].surface.clear"
    );
    assert_eq!(
        surface(SocketSurface::new([1.0, 0.3]).clear(f64::INFINITY)),
        "parts[fixture:shelf].sockets[top].surface.clear"
    );
}

/// A recipe with no things and no surfaces, as RON, held here as text.
///
/// Both new fields are skipped when empty, so this is what a recipe wrote before either
/// existed, and a file written then reads unchanged.
const PLAIN: &str = r#"(
    version: 1,
    id: "fixture:plain",
    grid: Some(0.5),
    parts: [
        (
            id: "fixture:post",
            elements: [
                (
                    id: "body",
                    geometry: (
                        shape: Cuboid(
                            size: (0.2, 2.0, 0.2),
                        ),
                        pose: (
                            translation: (0.0, 0.0, 0.0),
                            rotation: (0.0, 0.0, 0.0, 1.0),
                        ),
                    ),
                    material_slot: "oak",
                    cut_material_slot: None,
                    uv: Planar,
                    collision: r#None,
                ),
            ],
            sockets: [
                (
                    id: "top",
                    pose: (
                        translation: (0.1, 2.0, 0.1),
                        rotation: (0.0, 0.0, 0.0, 1.0),
                    ),
                ),
            ],
        ),
    ],
    instances: [
        (
            id: "post",
            part: "fixture:post",
            pose: (
                translation: (0.0, 0.0, 0.0),
                rotation: (0.0, 0.0, 0.0, 1.0),
            ),
            attach: None,
            materials: {},
        ),
    ],
    materials: {
        "oak": "fixture:oak",
    },
)"#;

fn plain() -> BuildingRecipe {
    Building::builder("fixture:plain")
        .grid(0.5)
        .part(
            Part::builder("fixture:post")
                .element(Element::new(
                    "body",
                    Geometry::cuboid([0.2, 2.0, 0.2]),
                    "oak",
                ))
                .socket(Socket::new("top", Pose::at([0.1, 2.0, 0.1])))
                .build()
                .expect("a part"),
        )
        .instance(Instance::new("post", "fixture:post"))
        .material("oak", "fixture:oak")
        .build()
        .expect("a building")
        .into_recipe()
}

#[test]
fn a_recipe_with_neither_writes_as_before() {
    let pretty = ron::ser::PrettyConfig::default();
    let written = ron::ser::to_string_pretty(&plain(), pretty.clone()).expect("serialises");
    assert_eq!(written, PLAIN);
    let read: BuildingRecipe = ron::from_str(PLAIN).expect("reads");
    assert_eq!(read, plain());

    // And one with both writes them, and reads them back.
    let mut recipe = building(two_books()).expect("a building").into_recipe();
    let written = ron::ser::to_string_pretty(&recipe, pretty).expect("serialises");
    assert!(written.contains("things:") && written.contains("surface:"));
    let read: BuildingRecipe = ron::from_str(&written).expect("reads");
    assert_eq!(read, recipe);
    recipe.things.clear();
    assert!(
        !ron::to_string(&recipe)
            .expect("serialises")
            .contains("things")
    );
}

#[test]
fn things_survive_simplified_at_every_ladder_level() {
    let full = building(two_books()).expect("a building");
    let mut kept = 0;
    for (level, policy) in LodPolicy::ladder().iter().enumerate() {
        // A level that keeps no instance is no building at all; one that keeps any keeps
        // every thing, since a reference has no geometry to simplify.
        if let Some(simplified) = full.simplified(policy).expect("simplifies") {
            assert_eq!(simplified.things(), full.things(), "level {level}");
            kept += 1;
        }
    }
    assert!(kept >= 2, "the shelves last past level zero: {kept}");
}

fn level(until: Option<f32>) -> BakedLevel {
    BakedLevel {
        until,
        parts: BTreeMap::from([(
            "fixture:shelf".to_owned(),
            vec![ElementMesh {
                id: "body".into(),
                material_slot: "oak".into(),
                is_cut: false,
                side: Side::Exterior,
                zone: ashlar::ZoneId::Exterior,
                mesh: quad(1.0),
            }],
        )]),
        groups: Vec::new(),
    }
}

fn meta() -> ThingMeta {
    ThingMeta {
        family: "village:shelf".into(),
        kind: "shelf".into(),
        tags: vec!["wood".into()],
        class: "furniture".into(),
        bounds: [[0.0, 0.0, 0.0], [1.0, 1.0, 0.4]],
        holds: vec!["top".into()],
        state: BTreeMap::from([("state".to_owned(), "dusty".to_owned())]),
    }
}

#[test]
fn cooked_version_5_round_trips_things_sockets_and_thing() {
    assert_eq!(COOKED_VERSION, 5);
    let full = building(two_books()).expect("a building");
    let baked = BakedBuilding::new(
        full.clone(),
        vec![level(Some(15.0)), level(None)],
        BTreeMap::new(),
        BTreeMap::new(),
    )
    .with_thing(meta());
    let bytes = baked.write_cooked(&tangents).expect("cooks");
    assert_eq!(
        u32::from_le_bytes(bytes[12..16].try_into().expect("four bytes")),
        5
    );
    let cooked = CookedBuilding::read(&bytes).expect("reads");

    assert_eq!(cooked.things, full.things());
    assert_eq!(cooked.thing, Some(meta()));
    // One socket a placement: `top` has a surface, `back` has none.
    assert_eq!(cooked.sockets.len(), 2);
    for (socket, instance) in cooked.sockets.iter().zip(&full.recipe().instances) {
        assert_eq!(socket.id, "top");
        let at = cooked.instances[socket.instance as usize].id.as_str();
        assert_eq!(at, instance.id);
        let expected = instance.pose.compose(Pose::at([0.5, 1.0, 0.2]));
        assert!(socket.pose.translation.distance(expected.translation) < 1e-12);
        assert!(socket.pose.rotation.angle_between(expected.rotation) < 1e-6);
        assert_eq!(
            socket.surface,
            shelf().sockets[0].surface.clone().expect("a surface")
        );
    }

    // A file that is not a thing and places none writes none of the three.
    let bare = BakedBuilding::new(
        Building::builder("fixture:bare")
            .part(
                Part::builder("fixture:shelf")
                    .element(Element::new("body", Geometry::cuboid([1.0; 3]), "oak"))
                    .build()
                    .expect("a part"),
            )
            .instance(Instance::new("one", "fixture:shelf"))
            .material("oak", "fixture:oak")
            .build()
            .expect("a building"),
        vec![level(None)],
        BTreeMap::new(),
        BTreeMap::new(),
    );
    let cooked =
        CookedBuilding::read(&bare.write_cooked(&tangents).expect("cooks")).expect("reads");
    assert!(cooked.things.is_empty() && cooked.sockets.is_empty() && cooked.thing.is_none());
}

#[test]
fn a_version_4_file_is_refused_by_version() {
    let baked = BakedBuilding::new(
        building(two_books()).expect("a building"),
        vec![level(None)],
        BTreeMap::new(),
        BTreeMap::new(),
    );
    let mut bytes = baked.write_cooked(&tangents).expect("cooks");
    bytes[12..16].copy_from_slice(&4_u32.to_le_bytes());
    assert!(!CookedBuilding::is_cooked(&bytes));
    let error = CookedBuilding::read(&bytes).expect_err("refused");
    assert!(matches!(error, BakedError::Version(4)), "{error}");
}

#[test]
fn with_level_shadows_sets_each_levels_cast_shadows() {
    let baked = || {
        BakedBuilding::new(
            building(Vec::new()).expect("a building"),
            vec![level(Some(3.0)), level(Some(10.0)), level(Some(20.0))],
            BTreeMap::new(),
            BTreeMap::new(),
        )
    };
    let cooked = |baked: BakedBuilding| {
        CookedBuilding::read(&baked.write_cooked(&tangents).expect("cooks")).expect("reads")
    };
    let casting: Vec<bool> = cooked(baked())
        .levels
        .iter()
        .map(|l| l.cast_shadows)
        .collect();
    assert_eq!(casting, [true, true, true], "every level casts by default");

    let shadowed = baked()
        .with_level_shadows(vec![true, false, false])
        .expect("one flag a level");
    let casting: Vec<bool> = cooked(shadowed)
        .levels
        .iter()
        .map(|l| l.cast_shadows)
        .collect();
    assert_eq!(casting, [true, false, false]);

    let error = baked()
        .with_level_shadows(vec![false])
        .expect_err("one flag for three levels");
    assert!(
        matches!(&error, BakedError::Recipe(ValidationError { path, .. }) if path == "shadows"),
        "{error}"
    );
}
