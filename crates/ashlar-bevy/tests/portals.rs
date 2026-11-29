//! Portal culling with spawned pieces: a building root carrying its rooms and
//! portals, room pieces as its children, a camera moved around it, and what
//! Bevy's visibility propagation leaves each piece with.
//!
//! The building is three rooms. A long hall and a long gallery side by side,
//! joined by a door near one end of their shared wall; a store off the far end
//! of the hall, with a back door; a front door from the street into the hall.
//! The root is moved and turned, so every camera is placed in the building's
//! frame and carried into the world.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, and entities the test spawned"
)]
use std::collections::BTreeSet;

use ashlar::{Portal, Pose, Room, ZoneId, glam::DVec3};
use ashlar_bevy::{
    baked::{AshlarBuilding, AshlarPiece, AshlarSpaces, AshlarSpawned},
    portals::{NoPortalCulling, PortalCullingPlugin},
};
use bevy::{
    asset::AssetPlugin,
    camera::visibility::{VisibilityPlugin, VisibilityRangePlugin},
    ecs::entity_disabling::Disabled,
    mesh::skinning::SkinnedMeshInverseBindposes,
    prelude::*,
};

const ROOMS: [&str; 3] = ["hall", "gallery", "store"];

/// A door in a wall of constant `x`, from `z0` to `z1`.
fn door_x(id: &str, x: f64, z0: f64, z1: f64) -> Portal {
    Portal {
        id: id.into(),
        instance: "walls".into(),
        element: "wall".into(),
        corners: [
            DVec3::new(x, 0.0, z0),
            DVec3::new(x, 0.0, z1),
            DVec3::new(x, 2.1, z1),
            DVec3::new(x, 2.1, z0),
        ],
        normal: DVec3::X,
        storey: Some(0),
    }
}

/// A door in a wall of constant `z`, from `x0` to `x1`.
fn door_z(id: &str, z: f64, x0: f64, x1: f64) -> Portal {
    Portal {
        id: id.into(),
        instance: "walls".into(),
        element: "wall".into(),
        corners: [
            DVec3::new(x0, 0.0, z),
            DVec3::new(x1, 0.0, z),
            DVec3::new(x1, 2.1, z),
            DVec3::new(x0, 2.1, z),
        ],
        // The sign carries no meaning.
        normal: DVec3::NEG_Z,
        storey: Some(0),
    }
}

fn spaces(with_store_door: bool) -> AshlarSpaces {
    let rooms = vec![
        Room::new("hall", [4.0, 3.0, 12.0]),
        Room::new("gallery", [4.0, 3.0, 12.0]).placed(Pose::at([4.2, 0.0, 0.0])),
        Room::new("store", [4.0, 3.0, 4.0]).placed(Pose::at([0.0, 0.0, 12.2])),
    ];
    let mut portals = vec![
        door_x("front", 0.0, 5.5, 6.5),
        door_x("hall-gallery", 4.1, 0.5, 1.5),
        // A back door, so the store has a portal even without its hall door:
        // a room no portal reaches is always drawn.
        door_z("store-back", 16.2, 1.5, 2.5),
    ];
    if with_store_door {
        portals.push(door_z("hall-store", 12.1, 1.5, 2.5));
    }
    AshlarSpaces { rooms, portals }
}

/// Where the root stands: moved off the origin and turned a quarter.
fn root_transform() -> Transform {
    Transform::from_xyz(40.0, 2.0, -15.0)
        .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        VisibilityPlugin,
        VisibilityRangePlugin,
        PortalCullingPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<SkinnedMeshInverseBindposes>();
    app
}

struct Fixture {
    root: Entity,
    camera: Entity,
    /// Two pieces per room, in [`ROOMS`] order, then one exterior piece.
    pieces: Vec<(ZoneId, Entity)>,
}

fn piece(zone: ZoneId) -> impl Bundle {
    (
        AshlarPiece {
            level: 0,
            label: "piece".into(),
            storey: Some(0),
            side: ashlar::Side::Interior,
            zone,
            binding: ashlar::Binding::new("test:piece"),
        },
        Transform::IDENTITY,
        Visibility::Inherited,
    )
}

fn fixture(app: &mut App, spaces: AshlarSpaces) -> Fixture {
    let mut zones: Vec<ZoneId> = ROOMS
        .iter()
        .flat_map(|room| [ZoneId::Room((*room).into()), ZoneId::Room((*room).into())])
        .collect();
    zones.push(ZoneId::Exterior);
    let root = app
        .world_mut()
        .spawn((
            AshlarBuilding {
                building: Handle::default(),
                materials: Handle::default(),
            },
            root_transform(),
            spaces,
            AshlarSpawned,
        ))
        .id();
    let pieces = zones
        .into_iter()
        .map(|zone| {
            let entity = app.world_mut().spawn(piece(zone.clone())).id();
            app.world_mut().entity_mut(root).add_child(entity);
            (zone, entity)
        })
        .collect();
    let camera = app
        .world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY))
        .id();
    Fixture {
        root,
        camera,
        pieces,
    }
}

/// Stand the camera at `eye` looking at `target`, both in the building's
/// frame, with a 60 degree, 16:9 perspective.
fn look(app: &mut App, camera: Entity, eye: Vec3, target: Vec3) {
    let root = root_transform();
    let world_eye = root.transform_point(eye);
    let world_target = root.transform_point(target);
    let mut entity = app.world_mut().entity_mut(camera);
    *entity.get_mut::<Transform>().unwrap() =
        Transform::from_translation(world_eye).looking_at(world_target, Vec3::Y);
    entity.get_mut::<Camera>().unwrap().computed.clip_from_view =
        bevy::math::proj::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_3,
            16.0 / 9.0,
            0.1,
        );
}

fn shown(app: &App, entity: Entity) -> bool {
    app.world()
        .entity(entity)
        .get::<InheritedVisibility>()
        .unwrap()
        .get()
}

/// The rooms whose pieces are drawn, asserting a room is drawn whole or not
/// at all, and that the exterior piece is always drawn.
fn rooms_shown(app: &App, fixture: &Fixture) -> BTreeSet<String> {
    let mut drawn = BTreeSet::new();
    for room in ROOMS {
        let states: Vec<bool> = fixture
            .pieces
            .iter()
            .filter(|(zone, _)| *zone == ZoneId::Room(room.into()))
            .map(|(_, entity)| shown(app, *entity))
            .collect();
        assert!(
            states.iter().all(|s| *s == states[0]),
            "{room}'s pieces disagree: {states:?}"
        );
        if states[0] {
            drawn.insert(room.to_owned());
        }
    }
    let exterior = fixture.pieces.last().unwrap().1;
    assert!(shown(app, exterior), "culling never touches the exterior");
    drawn
}

fn set(rooms: &[&str]) -> BTreeSet<String> {
    rooms.iter().map(|room| (*room).to_owned()).collect()
}

fn frames(app: &mut App, count: usize) {
    for _ in 0..count {
        app.update();
    }
}

/// In the hall, near the store end, looking back down the hall at the door
/// into the gallery: the door is near the other end of a long room, so the
/// gallery's box centre lies almost along the wall from it.
const IN_HALL: Vec3 = Vec3::new(2.0, 1.6, 10.0);
const AT_GALLERY_DOOR: Vec3 = Vec3::new(4.1, 1.2, 1.0);

#[test]
fn a_camera_in_a_long_room_sees_the_next_room_through_a_door_near_its_far_end() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "gallery"]));
}

/// What the lights' visibility check would read of each piece: taken by a
/// system in Bevy's own set for that check.
#[derive(Resource, Default)]
struct SeenByLights(Vec<(Entity, bool)>);

fn read_as_a_light_would(
    mut seen: ResMut<SeenByLights>,
    pieces: Query<(Entity, &InheritedVisibility), With<AshlarPiece>>,
) {
    seen.0 = pieces.iter().map(|(e, v)| (e, v.get())).collect();
}

/// The sun came through the ceiling: a room no camera sees was left out of
/// the shadow maps, so a storey above or the next room stopped shading the
/// one the camera stood in. A hidden room is hidden from the cameras only.
#[test]
fn a_hidden_room_is_hidden_from_cameras_and_still_seen_by_lights() {
    use bevy::camera::visibility::VisibilitySystems;
    use bevy::light::SimulationLightSystems;

    let mut app = app();
    app.init_resource::<SeenByLights>().add_systems(
        PostUpdate,
        read_as_a_light_would
            .in_set(SimulationLightSystems::CheckLightVisibility)
            .after(VisibilitySystems::CheckVisibility),
    );
    let fixture = fixture(&mut app, spaces(true));
    // Facing the hall's blank side wall: the gallery and the store are hidden.
    look(
        &mut app,
        fixture.camera,
        Vec3::new(2.0, 1.6, 9.0),
        Vec3::new(-10.0, 1.6, 9.0),
    );
    frames(&mut app, 3);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall"]));
    let seen = &app.world().resource::<SeenByLights>().0;
    assert_eq!(seen.len(), fixture.pieces.len());
    assert!(
        seen.iter().all(|(_, visible)| *visible),
        "a light must see every piece, hidden rooms' too: {seen:?}"
    );

    // A piece the game hid itself stays hidden from the lights as well.
    let store = fixture
        .pieces
        .iter()
        .find(|(zone, _)| *zone == ZoneId::Room("store".into()))
        .unwrap()
        .1;
    app.world_mut().entity_mut(store).insert(Visibility::Hidden);
    frames(&mut app, 2);
    let seen = &app.world().resource::<SeenByLights>().0;
    for (entity, visible) in seen {
        assert_eq!(*visible, *entity != store, "{entity:?}");
    }
    assert!(!shown(&app, store));
}

#[test]
fn a_camera_in_a_room_sees_only_the_rooms_its_view_reaches_through_doors() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    // Down the hall toward the store door, with the gallery door behind.
    look(
        &mut app,
        fixture.camera,
        Vec3::new(2.0, 1.6, 2.5),
        Vec3::new(2.0, 1.6, 30.0),
    );
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "store"]));

    // Facing the hall's blank side wall, every door outside a 60 degree view.
    look(
        &mut app,
        fixture.camera,
        Vec3::new(2.0, 1.6, 9.0),
        Vec3::new(-10.0, 1.6, 9.0),
    );
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall"]));
}

#[test]
fn a_camera_in_the_street_sees_through_the_front_door_and_nothing_else() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(
        &mut app,
        fixture.camera,
        Vec3::new(-6.0, 1.6, 6.0),
        Vec3::new(4.0, 1.2, 6.0),
    );
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall"]));

    // From behind the building, where no portal faces, every room is culled.
    look(
        &mut app,
        fixture.camera,
        Vec3::new(20.0, 1.6, 6.0),
        Vec3::new(4.0, 1.2, 6.0),
    );
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&[]));
}

#[test]
fn a_piece_a_game_hides_stays_hidden_whatever_the_culler_decides() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    // A storey cut, written once the way a game's view system writes it.
    let (cut, kept) = (fixture.pieces[2].1, fixture.pieces[3].1);
    app.world_mut().entity_mut(cut).insert(Visibility::Hidden);
    frames(&mut app, 3);
    assert!(!shown(&app, cut), "the culler undid the game's cut");
    assert!(shown(&app, kept));
    assert_eq!(
        *app.world().entity(cut).get::<Visibility>().unwrap(),
        Visibility::Hidden,
        "the culler wrote the game's component"
    );

    // Turned away the gallery is culled; turned back, the cut piece is still
    // the game's to show.
    look(
        &mut app,
        fixture.camera,
        IN_HALL,
        Vec3::new(-10.0, 1.6, 10.0),
    );
    frames(&mut app, 2);
    assert!(!shown(&app, kept));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    assert!(!shown(&app, cut));
    assert!(shown(&app, kept));

    // And a piece the game shows explicitly in a culled room is still culled.
    let store = fixture.pieces[4].1;
    app.world_mut()
        .entity_mut(store)
        .insert(Visibility::Visible);
    frames(&mut app, 2);
    assert!(!shown(&app, store));
}

#[test]
fn a_camera_or_building_that_opts_out_shows_every_room_and_opting_back_in_culls_again() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "gallery"]));

    app.world_mut()
        .entity_mut(fixture.camera)
        .insert(NoPortalCulling);
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&ROOMS));
    app.world_mut()
        .entity_mut(fixture.camera)
        .remove::<NoPortalCulling>();
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "gallery"]));

    app.world_mut()
        .entity_mut(fixture.root)
        .insert(NoPortalCulling);
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&ROOMS));
    app.world_mut()
        .entity_mut(fixture.root)
        .remove::<NoPortalCulling>();
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "gallery"]));
}

#[test]
fn a_piece_a_level_hold_brings_back_comes_back_culled_or_shown_as_its_room_is() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    let (store, gallery) = (fixture.pieces[4].1, fixture.pieces[2].1);
    for entity in [store, gallery] {
        app.world_mut().entity_mut(entity).insert(Disabled);
    }
    frames(&mut app, 2);
    // What `AshlarLevelHold` does when a level comes back into reach.
    for entity in [store, gallery] {
        let mut piece = app.world_mut().entity_mut(entity);
        piece.remove::<Disabled>();
        piece.insert((Transform::IDENTITY, Visibility::Inherited));
    }
    frames(&mut app, 1);
    assert!(!shown(&app, store), "the store is behind the camera");
    assert!(shown(&app, gallery));
}

#[test]
fn new_spaces_on_a_root_are_culled_with_from_the_next_frame() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(false));
    let toward_store = Vec3::new(2.0, 1.2, 14.0);
    look(
        &mut app,
        fixture.camera,
        Vec3::new(2.0, 1.6, 6.0),
        toward_store,
    );
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall"]));
    app.world_mut()
        .entity_mut(fixture.root)
        .insert(spaces(true));
    frames(&mut app, 1);
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "store"]));
}

#[test]
fn a_piece_in_a_room_the_building_does_not_declare_is_never_culled() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    let stray = app
        .world_mut()
        .spawn(piece(ZoneId::Room("attic".into())))
        .id();
    app.world_mut().entity_mut(fixture.root).add_child(stray);
    look(
        &mut app,
        fixture.camera,
        Vec3::new(20.0, 1.6, 6.0),
        Vec3::new(4.0, 1.2, 6.0),
    );
    frames(&mut app, 2);
    assert_eq!(rooms_shown(&app, &fixture), set(&[]));
    assert!(shown(&app, stray));
}

#[test]
fn a_piece_added_under_a_root_after_it_was_filed_is_culled_with_its_room() {
    let mut app = app();
    let fixture = fixture(&mut app, spaces(true));
    look(&mut app, fixture.camera, IN_HALL, AT_GALLERY_DOOR);
    frames(&mut app, 2);
    let late = app
        .world_mut()
        .spawn(piece(ZoneId::Room("store".into())))
        .id();
    app.world_mut().entity_mut(fixture.root).add_child(late);
    frames(&mut app, 1);
    assert!(!shown(&app, late));
    assert_eq!(rooms_shown(&app, &fixture), set(&["hall", "gallery"]));
}

/// A window in a wall of constant `z`, from `x0` to `x1`, sill to head.
fn window_z(id: &str, z: f64, x0: f64, x1: f64) -> Portal {
    let mut portal = door_z(id, z, x0, x1);
    portal.corners = [
        DVec3::new(x0, 0.9, z),
        DVec3::new(x1, 0.9, z),
        DVec3::new(x1, 2.2, z),
        DVec3::new(x0, 2.2, z),
    ];
    portal
}

/// A window in a wall of constant `x`, from `z0` to `z1`, sill to head.
fn window_x(id: &str, x: f64, z0: f64, z1: f64) -> Portal {
    let mut portal = door_x(id, x, z0, z1);
    portal.corners = [
        DVec3::new(x, 0.9, z0),
        DVec3::new(x, 0.9, z1),
        DVec3::new(x, 2.2, z1),
        DVec3::new(x, 2.2, z0),
    ];
    portal
}

/// An L room 8 by 8 m with the 4 by 4 m quarter at `+X`, `+Z` cut away: its
/// box covers the notch, its outline does not.
fn l_room(id: &str) -> Room {
    Room::new(id, [8.0, 3.0, 8.0]).with_outline([
        [0.0, 0.0],
        [8.0, 0.0],
        [8.0, 4.0],
        [4.0, 4.0],
        [4.0, 8.0],
        [0.0, 8.0],
    ])
}

/// The rooms one camera at `eye` looking at `target` sees, both in the
/// building's frame, with a 60 degree, 16:9 perspective.
fn seen_from(spaces: &AshlarSpaces, eye: Vec3, target: Vec3, shut: &[bool]) -> BTreeSet<String> {
    let clip_from_local = bevy::math::proj::perspective_infinite_reverse(
        std::f32::consts::FRAC_PI_3,
        16.0 / 9.0,
        0.1,
    ) * Transform::from_translation(eye)
        .looking_at(target, Vec3::Y)
        .to_matrix()
        .inverse();
    ashlar_bevy::portals::visible_rooms_with_shut(spaces, eye, &clip_from_local, shut)
        .into_iter()
        .collect()
}

#[test]
fn a_camera_in_an_l_rooms_notch_is_outside_it() {
    // The L, with a window from its notch, and a shed across the yard to
    // `+X` with a window facing the notch.
    let spaces = AshlarSpaces {
        rooms: vec![
            l_room("hall"),
            Room::new("shed", [3.0, 3.0, 4.0]).placed(Pose::at([10.0, 0.0, 4.0])),
        ],
        portals: vec![
            window_x("hall-yard", 4.0, 5.0, 7.0),
            window_x("shed-yard", 10.0, 5.0, 7.0),
        ],
    };
    let in_notch = Vec3::new(6.0, 1.6, 6.0);
    // Toward the shed: the walk starts outdoors, and the shed's window shows
    // the shed. A culler that took the notch for the hall started in the hall
    // and never reached the yard.
    assert_eq!(
        seen_from(&spaces, in_notch, Vec3::new(12.0, 1.4, 6.0), &[]),
        set(&["shed"])
    );
    // Back toward the hall's own window: the hall is seen through it.
    assert_eq!(
        seen_from(&spaces, in_notch, Vec3::new(0.0, 1.4, 6.0), &[]),
        set(&["hall"])
    );
}

#[test]
fn a_window_portal_joins_its_own_room_and_not_its_neighbour() {
    // A study in the L's notch, its box inside the L's box. Its window on the
    // building's east face lies in both boxes and in the study's room alone.
    let spaces = AshlarSpaces {
        rooms: vec![
            l_room("hall"),
            Room::new("study", [3.8, 3.0, 3.8]).placed(Pose::at([4.2, 0.0, 4.2])),
        ],
        portals: vec![
            window_x("study-east", 8.0, 5.5, 6.5),
            window_z("hall-south", 0.0, 1.5, 2.5),
        ],
    };
    // From the east, through the study's window: the study, and not the
    // hall, which the window was joined to when the boxes stood for the rooms.
    assert_eq!(
        seen_from(
            &spaces,
            Vec3::new(14.0, 1.6, 6.0),
            Vec3::new(6.0, 1.4, 6.0),
            &[]
        ),
        set(&["study"])
    );
    // From inside the study, the yard and nothing of the hall's.
    assert_eq!(
        seen_from(
            &spaces,
            Vec3::new(6.0, 1.6, 6.0),
            Vec3::new(14.0, 1.4, 6.0),
            &[]
        ),
        set(&["study"])
    );
}

#[test]
fn rooms_seen_through_windows_stay_drawn() {
    // A two-room plan: the L hall with a window onto the yard in its notch,
    // and a parlour off its east end through a door, with a window south.
    let spaces = AshlarSpaces {
        rooms: vec![
            Room::new("hall", [8.0, 3.0, 8.0]).with_outline([
                [0.0, 0.0],
                [8.0, 0.0],
                [8.0, 3.0],
                [3.0, 3.0],
                [3.0, 8.0],
                [0.0, 8.0],
            ]),
            Room::new("parlour", [3.8, 3.0, 3.0]).placed(Pose::at([8.2, 0.0, 0.0])),
        ],
        portals: vec![
            window_z("hall-yard", 3.0, 5.0, 7.0),
            door_x("hall-parlour", 8.1, 1.0, 2.0),
            window_z("parlour-south", 0.0, 9.5, 10.5),
        ],
    };
    // The door between is shut.
    let shut = [false, true, false];
    // From the yard through the hall's window. The hall's box centre lies on
    // the yard's side of that window, so the window's sides must come from
    // the outline, or the walk takes the yard for the hall's side and skips it.
    assert_eq!(
        seen_from(
            &spaces,
            Vec3::new(6.0, 1.6, 12.0),
            Vec3::new(6.0, 1.4, 2.0),
            &shut
        ),
        set(&["hall"])
    );
    // From the street through the parlour's window: the parlour alone.
    assert_eq!(
        seen_from(
            &spaces,
            Vec3::new(10.0, 1.6, -6.0),
            Vec3::new(10.0, 1.4, 2.0),
            &shut
        ),
        set(&["parlour"])
    );
}
