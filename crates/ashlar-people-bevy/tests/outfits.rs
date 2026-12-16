//! People on one body, each with a head of their own, dressed differently and changing
//! clothes, in a headless app that loads their files from disk as a game does.
//!
//! The body, the heads and the garments here are a few triangles each, written by the
//! test. What is held is what a game is promised: two people on one body hold one set of
//! its meshes, maps and materials and a head each, a head two people have is held once, a
//! garment two people wear is held once, and a change of clothes adds and removes only the
//! clothes, never leaving a frame with neither the old nor the new, and never touching the
//! skeleton or the clip.
//!
//! Past street detail a person is one mesh a level, which two people alike share and a
//! change of clothes changes; and a person spawned only near comes and goes with their
//! distance, holding nothing while away and coming back in what they wore.

use std::path::{Path, PathBuf};

use ashlar_people::{
    BodyRegion, BodyRegionMask, HairClipMode,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedClip, CookedDistant, CookedDrawn,
        CookedGarment, CookedHead, CookedImage, CookedMaterial, CookedMesh, CookedPart,
        CookedStandard, MapEncoding, MaterialKind, PartRole, PersonRecipe, Shown,
    },
};
use ashlar_people_bevy::{
    AnimatePlugin, AshlarPerson, CloseUp, ClothMaterial, DressPlugin, Dressing, DrivePlugin,
    EyeMaterial, GarmentAsset, HairMaterial, HeadAsset, Outfit, PeopleView, PersonAnimation,
    PersonAsset, PersonClips, PersonDrive, PersonFile, PersonNear, PersonPart, PersonSpawned,
    PresencePlugin, PresenceSettings, SkinMaterial, Unposed,
};
use bevy::{
    ecs::relationship::RelationshipTarget, mesh::skinning::SkinnedMeshInverseBindposes, prelude::*,
};

fn standard(texture: Option<u32>) -> CookedStandard {
    CookedStandard {
        base_color: [1.0; 4],
        base_color_texture: texture,
        emissive: [0.0; 4],
        emissive_texture: None,
        perceptual_roughness: 0.5,
        metallic: 0.0,
        metallic_roughness_texture: None,
        reflectance: 0.5,
        specular_tint: [1.0; 4],
        diffuse_transmission: 0.0,
        specular_transmission: 0.0,
        thickness: 0.0,
        ior: 1.5,
        attenuation_distance: f32::INFINITY,
        attenuation_color: [1.0; 4],
        normal_map_texture: None,
        flip_normal_map_y: false,
        occlusion_texture: None,
        clearcoat: 0.0,
        clearcoat_perceptual_roughness: 0.5,
        anisotropy_strength: 0.0,
        anisotropy_rotation: 0.0,
        double_sided: false,
        cull: 2,
        unlit: false,
        fog_enabled: true,
        alpha: CookedAlpha::Opaque,
        depth_bias: 0.0,
        uv_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    }
}

/// A triangle skinned wholly to `bone`, a little way along `x`.
fn triangle(x: f32, bone: u16) -> CookedMesh {
    CookedMesh {
        positions: vec![[x, 0.0, 0.0], [x + 0.1, 0.0, 0.0], [x, 0.1, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0; 2]; 3],
        joint_indices: vec![[bone, 0, 0, 0]; 3],
        joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
        indices: vec![0, 1, 2],
        ..CookedMesh::default()
    }
}

/// A piece past street detail: a triangle at `x` on `bone` at each of the two levels, in a
/// grey of `shade`.
fn far(shown: Shown, skin: bool, x: f32, bone: u16, shade: f32) -> CookedDistant {
    let mut mesh = triangle(x, bone);
    mesh.uvs.clear();
    mesh.colors = vec![[shade, shade, shade, 1.0]; 3];
    CookedDistant {
        shown,
        skin,
        levels: vec![mesh.clone(), mesh],
    }
}

fn part(name: &str, mesh: u32, material: u32, role: PartRole, shown: Shown) -> CookedPart {
    CookedPart {
        name: name.to_owned(),
        mesh,
        material,
        attach: CookedAttach::Skin,
        casts_shadows: true,
        visible_to: None,
        morph_weights: 0,
        role,
        shown,
    }
}

fn map(texel: u8) -> CookedImage {
    CookedImage::inline(
        4,
        4,
        true,
        1,
        MapEncoding::Rgba8,
        vec![texel; 64],
        true,
        true,
        true,
        1,
    )
}

/// The skin's values on a body whose own colouring is `skin`.
const BODY_SKIN: [f32; 4] = [0.3, 0.8, 0.6, 1.0];

/// A body of two bones, its skin below the neck in two pieces, the legs one of them.
fn body() -> CookedBody {
    let bone = |name: &str, parent| CookedBone {
        name: name.to_owned(),
        parent,
        translation: [0.0, 0.9, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        relaxed: [0.0, 0.0, 0.0, 1.0],
        relaxed_offset: [0.0; 3],
        role: None,
        twist: None,
    };
    let legs = BodyRegionMask::UPPER_LEGS;
    let rest = BodyRegionMask(((1 << 24) - 1) & !legs.0 & !BodyRegionMask::HEAD_AND_NECK.0);
    CookedBody {
        bones: vec![bone("pelvis", None), bone("head", Some(0))],
        inverse_bindposes: vec![Mat4::IDENTITY.to_cols_array(); 2],
        sockets: Vec::new(),
        envelope_hash: 0,
        drawn: CookedDrawn {
            parts: vec![
                part("human_body", 0, 0, PartRole::Other, Shown::Uncovered(rest)),
                part(
                    "human_body_hips",
                    1,
                    0,
                    PartRole::Other,
                    Shown::Uncovered(legs),
                ),
            ],
            meshes: vec![triangle(0.0, 0), triangle(0.2, 0)],
            materials: vec![CookedMaterial {
                kind: MaterialKind::Skin { params: BODY_SKIN },
                base: standard(Some(0)),
            }],
            images: vec![map(180)],
            sways: Vec::new(),
        },
        clips: vec![CookedClip {
            name: "idle".into(),
            duration: 1.0,
            speed: 0.0,
            looped: true,
            bones: 2,
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; 4],
            pelvis_offsets: vec![[0.0; 3]; 2],
            travel: Vec::new(),
            contacts: Vec::new(),
            shapes: Vec::new(),
        }],
        distant: vec![
            far(Shown::Uncovered(rest), true, 0.0, 0, 0.5),
            far(Shown::Uncovered(legs), true, 0.2, 0, 0.5),
        ],
    }
}

/// A head for `fits` in the colouring `tone` with the skin's values `skin`: its skin, which
/// has no map, its face's one shape, and its hair cut uncut and under a brim in a colour
/// of its own, `hair`.
fn head(fits: u64, tone: [f32; 4], skin: [f32; 4], hair: u8) -> CookedHead {
    let mut face = part(
        "human_head",
        0,
        0,
        PartRole::Body,
        Shown::Uncovered(BodyRegionMask::HEAD_AND_NECK),
    );
    face.morph_weights = 1;
    let mut skin_mesh = triangle(0.0, 1);
    skin_mesh.morphs = vec![ashlar_people::cooked::CookedMorph {
        name: "eyeBlinkLeft".into(),
        positions: vec![[0.0, 0.01, 0.0]; 3],
        normals: vec![[0.0; 3]; 3],
    }];
    // The lower teeth, which drop with the jaw.
    let mut teeth = part("teeth", 3, 1, PartRole::Other, Shown::Always);
    teeth.morph_weights = 1;
    let mut teeth_mesh = triangle(0.8, 1);
    teeth_mesh.morphs = vec![ashlar_people::cooked::CookedMorph {
        name: "jawOpen".into(),
        positions: vec![[0.0, -0.01, 0.0]; 3],
        normals: vec![[0.0; 3]; 3],
    }];
    let mut base = standard(None);
    base.base_color = tone;
    CookedHead {
        fits,
        bones: 2,
        morph_names: vec!["eyeBlinkLeft".into()],
        drawn: CookedDrawn {
            parts: vec![
                face,
                part(
                    "human_hair",
                    1,
                    1,
                    PartRole::Other,
                    Shown::Hair(HairClipMode::Full),
                ),
                part(
                    "human_hair",
                    2,
                    1,
                    PartRole::Other,
                    Shown::Hair(HairClipMode::UnderBrim),
                ),
                teeth,
            ],
            meshes: vec![skin_mesh, triangle(0.4, 1), triangle(0.6, 1), teeth_mesh],
            materials: vec![
                CookedMaterial {
                    kind: MaterialKind::Skin { params: skin },
                    base,
                },
                CookedMaterial {
                    kind: MaterialKind::Hair {
                        params: [0.8; 4],
                        tint: [0.1, 0.05, 0.02, 1.0],
                    },
                    base: standard(Some(0)),
                },
            ],
            images: vec![map(hair)],
            sways: Vec::new(),
        },
        distant: vec![
            far(
                Shown::Uncovered(BodyRegionMask::HEAD_AND_NECK),
                false,
                0.0,
                1,
                tone[0],
            ),
            far(Shown::Hair(HairClipMode::Full), false, 0.4, 1, 0.1),
            far(Shown::Hair(HairClipMode::UnderBrim), false, 0.6, 1, 0.1),
        ],
    }
}

/// A garment of one triangle cut for `fits`, in a cloth of its own.
fn garment(slot: &str, fits: u64, covers: BodyRegionMask, hair: HairClipMode) -> CookedGarment {
    let mut piece = part(slot, 0, 0, PartRole::Other, Shown::Always);
    piece.name = format!("{slot}_piece");
    CookedGarment {
        slot: slot.to_owned(),
        layer_order: 0,
        fits,
        bones: 2,
        covers,
        hair,
        drawn: CookedDrawn {
            parts: vec![piece],
            meshes: vec![triangle(1.0, 0)],
            materials: vec![CookedMaterial {
                kind: MaterialKind::Cloth { params: [0.4; 4] },
                base: standard(Some(0)),
            }],
            images: vec![map(u8::try_from(slot.len()).unwrap_or(1))],
            sways: Vec::new(),
        },
        distant: vec![far(Shown::Always, false, 1.0, 0, 0.3)],
    }
}

/// A directory of the test's own, with a body, two heads, its garments and two recipes in
/// it: the day watch with the body's own head, the night watch with a darker one.
fn write_people(test: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "ashlar-people-outfits-{test}-{}",
        std::process::id()
    ));
    let people = directory.join("people");
    std::fs::create_dir_all(&people).expect("a directory of its own");
    let body = body();
    let fit = body.fit();
    let write = |name: &str, bytes: Vec<u8>| {
        std::fs::write(people.join(name), bytes).expect("the file writes");
    };
    write("watch.body", body.to_bytes().expect("it encodes"));
    write(
        "day-watch.head",
        head(fit, [1.0; 4], BODY_SKIN, 40)
            .to_bytes()
            .expect("it encodes"),
    );
    write(
        "misfit.head",
        head(fit ^ 1, [1.0; 4], BODY_SKIN, 40)
            .to_bytes()
            .expect("it encodes"),
    );
    write(
        "night-watch.head",
        head(fit, [0.6, 0.5, 0.45, 1.0], [0.7, 0.8, 0.6, 1.0], 90)
            .to_bytes()
            .expect("it encodes"),
    );
    // The night watch's head for close-ups, with a colour map of its own.
    let mut close = head(fit, [0.6, 0.5, 0.45, 1.0], [0.7, 0.8, 0.6, 1.0], 90);
    close.drawn.images.push(map(200));
    close.drawn.materials[0].base.base_color_texture = Some(1);
    write("close-watch.head", close.to_bytes().expect("it encodes"));
    let garments = [
        (
            "trousers",
            BodyRegionMask::UPPER_LEGS,
            HairClipMode::Full,
            fit,
        ),
        (
            "coat",
            BodyRegion::Abdomen.bit().with(BodyRegion::LowerBack),
            HairClipMode::Full,
            fit,
        ),
        ("hat", BodyRegionMask::NONE, HairClipMode::UnderBrim, fit),
        ("cloak", BodyRegionMask::NONE, HairClipMode::Full, fit),
        ("misfit", BodyRegionMask::NONE, HairClipMode::Full, fit ^ 1),
    ];
    for (slot, covers, hair, fits) in garments {
        write(
            &format!("watch.{slot}.garment"),
            garment(slot, fits, covers, hair)
                .to_bytes()
                .expect("it encodes"),
        );
    }
    let recipe = |head: &str, garments: &[&str]| PersonRecipe {
        body: "watch.body".into(),
        head: Some(format!("{head}.head")),
        garments: garments
            .iter()
            .map(|slot| format!("watch.{slot}.garment"))
            .collect(),
    };
    write(
        "day-watch.person",
        recipe("day-watch", &["trousers", "coat"])
            .to_bytes()
            .expect("it encodes"),
    );
    write(
        "misfit.person",
        recipe("misfit", &["trousers"])
            .to_bytes()
            .expect("it encodes"),
    );
    write(
        "night-watch.person",
        recipe("night-watch", &["trousers", "hat"])
            .to_bytes()
            .expect("it encodes"),
    );
    directory
}

fn app(assets: &Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: assets.to_string_lossy().into_owned(),
            ..default()
        },
        bevy::image::ImagePlugin::default(),
        bevy::mesh::MeshPlugin,
    ));
    app.init_asset::<StandardMaterial>()
        .init_asset::<SkinMaterial>()
        .init_asset::<HairMaterial>()
        .init_asset::<EyeMaterial>()
        .init_asset::<ClothMaterial>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .add_plugins(DressPlugin);
    app
}

/// Runs the app until `done` holds, and fails after a few seconds of frames.
fn run_until(app: &mut App, mut done: impl FnMut(&mut World) -> bool) {
    for _ in 0..2000 {
        app.update();
        if done(app.world_mut()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the app did not get there");
}

/// The parts drawn under `person` by name, with whether each is hidden.
fn parts(world: &mut World, person: Entity) -> Vec<(String, bool, AssetId<Mesh>)> {
    let mut found = Vec::new();
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        if let (Some(name), Some(mesh)) = (world.get::<Name>(entity), world.get::<Mesh3d>(entity)) {
            let hidden = world.get::<Visibility>(entity) == Some(&Visibility::Hidden);
            found.push((name.as_str().to_owned(), hidden, mesh.0.id()));
        }
    }
    found.sort();
    found
}

fn shown(parts: &[(String, bool, AssetId<Mesh>)], name: &str) -> usize {
    parts
        .iter()
        .filter(|(part, hidden, _)| part == name && !hidden)
        .count()
}

/// How many assets of a kind were loaded from the people's files.
fn loaded<A: Asset>(world: &World) -> usize {
    let server = world.resource::<AssetServer>();
    world
        .resource::<Assets<A>>()
        .ids()
        .filter(|id| {
            server
                .get_path(*id)
                .is_some_and(|path| path.path().starts_with("people"))
        })
        .count()
}

fn spawned(world: &mut World, people: &[Entity]) -> bool {
    people
        .iter()
        .all(|person| world.get::<PersonSpawned>(*person).is_some())
}

/// The skin material of the part of `person` called `name`.
fn skin_of(world: &mut World, person: Entity, name: &str) -> AssetId<SkinMaterial> {
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        if world
            .get::<Name>(entity)
            .is_some_and(|found| found.as_str() == name)
        {
            return world
                .get::<MeshMaterial3d<SkinMaterial>>(entity)
                .expect("drawn in skin")
                .0
                .id();
        }
    }
    panic!("{name} is not there");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "three people, and everything they share and do not"
)]
fn people_on_one_body_hold_it_once_a_head_each_and_a_garment_they_both_wear_once() {
    let assets = write_people("share");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let day = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    let night = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    let relief = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[day, night, relief]));
    let world = app.world_mut();

    // The body's two meshes, four a head for two heads, and one each for the trousers,
    // the coat and the hat.
    assert_eq!(loaded::<Mesh>(world), 2 + 4 + 4 + 3);
    // The body's map, a head's hair, and one a garment.
    assert_eq!(loaded::<Image>(world), 1 + 2 + 3);
    assert_eq!(loaded::<SkinMaterial>(world), 1, "the heads' skin has none");
    assert_eq!(loaded::<HairMaterial>(world), 2);
    assert_eq!(loaded::<ClothMaterial>(world), 3);
    assert_eq!(loaded::<SkinnedMeshInverseBindposes>(world), 1);
    // The night watch's colouring is one material more, over the body's map, for both
    // who have it.
    assert_eq!(world.resource::<Assets<SkinMaterial>>().len(), 2);

    let (day_parts, night_parts) = (parts(world, day), parts(world, night));
    let mesh_of = |parts: &[(String, bool, AssetId<Mesh>)], name: &str| {
        parts
            .iter()
            .find(|(part, ..)| part == name)
            .map(|(_, _, mesh)| *mesh)
            .expect("the part is there")
    };
    for name in ["human_body", "human_body_hips", "trousers_piece"] {
        assert_eq!(
            mesh_of(&day_parts, name),
            mesh_of(&night_parts, name),
            "{name} is one mesh for both"
        );
    }
    assert_ne!(
        mesh_of(&day_parts, "human_head"),
        mesh_of(&night_parts, "human_head"),
        "a head each"
    );
    assert_eq!(
        mesh_of(&night_parts, "human_head"),
        mesh_of(&parts(world, relief), "human_head"),
        "one head for two who have it"
    );

    // The day watch is in the body's own colouring, and the night watch in his own, over
    // the same map, on his head and on the body's skin alike.
    let body_skin = skin_of(world, day, "human_body");
    assert_eq!(skin_of(world, day, "human_head"), body_skin);
    let night_skin = skin_of(world, night, "human_body");
    assert_ne!(night_skin, body_skin);
    assert_eq!(skin_of(world, night, "human_head"), night_skin);
    assert_eq!(skin_of(world, relief, "human_body_hips"), night_skin);
    let skins = world.resource::<Assets<SkinMaterial>>();
    let (body_skin, night_skin) = (
        skins.get(body_skin).expect("the body's skin"),
        skins.get(night_skin).expect("the night watch's skin"),
    );
    assert_eq!(
        night_skin.base.base_color_texture,
        body_skin.base.base_color_texture
    );
    assert_eq!(
        night_skin.base.base_color.to_linear(),
        LinearRgba::new(0.6, 0.5, 0.45, 1.0)
    );
    assert_eq!(night_skin.extension.uniform.params.x, 0.7);

    // Under the trousers the hips are hidden, and under the hat the hair is cut for it.
    assert_eq!(shown(&day_parts, "human_body_hips"), 0);
    assert_eq!(shown(&day_parts, "human_body"), 1);
    assert_eq!(shown(&day_parts, "human_head"), 1);
    assert_eq!(shown(&day_parts, "human_hair"), 1);
    assert_eq!(shown(&night_parts, "human_hair"), 1);
    let person = world.get::<AshlarPerson>(night).expect("a person");
    assert_eq!(person.morph_names, ["eyeBlinkLeft"]);
    let [(teeth, shapes)] = person.shaped_parts.as_slice() else {
        panic!(
            "one part with shapes besides the skin: {:?}",
            person.shaped_parts
        );
    };
    assert_eq!(world.get::<Name>(*teeth).map(Name::as_str), Some("teeth"));
    assert_eq!(shapes, &["jawOpen"], "the teeth drop with the jaw");
    let face = person.body_entity;
    assert_eq!(
        world.get::<Name>(face).map(Name::as_str),
        Some("human_head"),
        "the face's shapes are the head's"
    );

    // Everybody on the body plays its clips from one bank, held once.
    let clips = |person| world.get::<PersonClips>(person).expect("clips").0.clone();
    let shared = clips(day);
    assert!(shared.get("idle").is_some(), "the body's clip is there");
    for person in [night, relief] {
        assert!(
            std::sync::Arc::ptr_eq(&clips(person), &shared),
            "one bank for all on the body"
        );
    }
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one change of clothes, watched frame by frame, and one more"
)]
fn a_change_of_clothes_changes_the_clothes_and_nothing_else() {
    let assets = write_people("swap");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    {
        let mut animation = app
            .world_mut()
            .get_mut::<PersonAnimation>(person)
            .expect("animated");
        animation.clip = Some("idle".to_owned());
        animation.time = 3.25;
    }
    let before = parts(app.world_mut(), person);
    let bones = app
        .world()
        .get::<AshlarPerson>(person)
        .expect("a person")
        .bone_entities
        .clone();
    assert_eq!(shown(&before, "coat_piece"), 1);
    assert_eq!(shown(&before, "human_body_hips"), 0);

    // The coat comes off and a hat and a cloak go on, both still on disk: the trousers are
    // the same handle and stay as they are.
    let outfit = {
        let recipes = app.world().resource::<Assets<PersonAsset>>();
        let day = recipes
            .iter()
            .next()
            .map(|(_, recipe)| recipe.garments.clone())
            .expect("the recipe");
        Outfit(vec![
            day[0].clone(),
            server.load::<GarmentAsset>("people/watch.hat.garment"),
            server.load::<GarmentAsset>("people/watch.cloak.garment"),
        ])
    };
    let trousers = before
        .iter()
        .find(|(name, ..)| name == "trousers_piece")
        .cloned()
        .expect("trousers");
    app.world_mut().entity_mut(person).insert(outfit);
    run_until(&mut app, |world| {
        let now = parts(world, person);
        let dressing = world.get::<Dressing>(person).is_some();
        // In no frame is the coat gone before the cloak is on.
        assert_eq!(
            shown(&now, "coat_piece") + shown(&now, "cloak_piece"),
            1,
            "{now:?}"
        );
        assert!(now.contains(&trousers), "the trousers were touched");
        !dressing && shown(&now, "cloak_piece") == 1
    });
    let after = parts(app.world_mut(), person);
    assert_eq!(shown(&after, "hat_piece"), 1);
    assert_eq!(shown(&after, "coat_piece"), 0);
    assert_eq!(
        after
            .iter()
            .filter(|(name, ..)| name == "coat_piece")
            .count(),
        0,
        "the coat is despawned, not hidden"
    );
    assert_eq!(
        shown(&after, "human_body_hips"),
        0,
        "still under the trousers"
    );
    let hair = |parts: &[(String, bool, AssetId<Mesh>)]| {
        parts
            .iter()
            .find(|(part, hidden, _)| part == "human_hair" && !hidden)
            .map(|(_, _, mesh)| *mesh)
    };
    assert_ne!(
        hair(&after),
        hair(&before),
        "the hair is cut for the hat now"
    );
    let world = app.world();
    let animation = world.get::<PersonAnimation>(person).expect("animated");
    assert_eq!(animation.clip.as_deref(), Some("idle"));
    assert!(animation.time >= 3.25, "the clip went on from where it was");
    assert_eq!(
        world
            .get::<AshlarPerson>(person)
            .expect("a person")
            .bone_entities,
        bones,
        "the skeleton is the one it was"
    );

    // Trousers off: the hips show again.
    app.world_mut()
        .entity_mut(person)
        .get_mut::<Outfit>()
        .expect("an outfit")
        .0
        .remove(0);
    run_until(&mut app, |world| {
        shown(&parts(world, person), "human_body_hips") == 1
    });
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_garment_cut_for_another_body_is_not_put_on() {
    let assets = write_people("misfit");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let misfit = server.load::<GarmentAsset>("people/watch.misfit.garment");
    app.world_mut()
        .entity_mut(person)
        .get_mut::<Outfit>()
        .expect("an outfit")
        .0
        .push(misfit.clone());
    run_until(&mut app, |world| {
        world.resource::<Assets<GarmentAsset>>().contains(&misfit)
            && world.get::<Dressing>(person).is_none()
    });
    app.update();
    let now = parts(app.world_mut(), person);
    assert_eq!(shown(&now, "misfit_piece"), 0);
    assert_eq!(shown(&now, "coat_piece"), 1, "the rest is worn as it was");
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_head_cut_for_another_body_is_not_put_on() {
    let assets = write_people("misfit-head");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/misfit.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let now = parts(app.world_mut(), person);
    assert_eq!(shown(&now, "human_head"), 0);
    assert_eq!(shown(&now, "human_hair"), 0);
    assert_eq!(
        shown(&now, "human_body"),
        1,
        "the body is spawned without it"
    );
    let world = app.world();
    let animated = world.get::<AshlarPerson>(person).expect("a person");
    assert_eq!(animated.body_entity, person, "no face to drive");
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_close_up_head_is_put_on_and_taken_off_and_nothing_else_of_the_person_changes() {
    let assets = write_people("close-up");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let before = parts(app.world_mut(), person);
    let face = |world: &mut World| {
        parts(world, person)
            .into_iter()
            .find(|(name, hidden, _)| name == "human_head" && !hidden)
            .map(|(_, _, mesh)| mesh)
    };
    let own = face(app.world_mut()).expect("a face");

    // Another head cut for the body, for a close-up: once it loads it is the one drawn,
    // with its face's shapes driven, and the body and the clothes are as they were.
    app.world_mut()
        .entity_mut(person)
        .insert(CloseUp(server.load("people/night-watch.head")));
    run_until(&mut app, |world| {
        face(world).is_some_and(|mesh| mesh != own)
    });
    let now = parts(app.world_mut(), person);
    for name in ["human_body", "trousers_piece", "coat_piece"] {
        let pick = |parts: &[(String, bool, AssetId<Mesh>)]| {
            parts
                .iter()
                .filter(|(part, ..)| part == name)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(pick(&before), pick(&now), "{name}");
    }
    assert_eq!(shown(&now, "human_head"), 1, "one head");
    assert_eq!(shown(&now, "human_hair"), 1, "one cut of hair");
    let world = app.world();
    let animated = world.get::<AshlarPerson>(person).expect("a person");
    assert_ne!(animated.body_entity, person);
    assert!(
        world
            .get::<Mesh3d>(animated.body_entity)
            .is_some_and(|mesh| mesh.0.id() != own),
        "the face driven is the close-up's"
    );
    let [(teeth, _)] = animated.shaped_parts.as_slice() else {
        panic!("the close-up's teeth: {:?}", animated.shaped_parts);
    };
    assert!(
        world.get_entity(*teeth).is_ok() && world.get::<ChildOf>(*teeth).is_some(),
        "the teeth driven are the close-up's, which are there"
    );
    assert_eq!(loaded::<HeadAsset>(world), 2);

    // Taken off, their own is back, and the close-up's head is let go.
    app.world_mut().entity_mut(person).remove::<CloseUp>();
    run_until(&mut app, |world| {
        face(world) == Some(own) && loaded::<HeadAsset>(world) == 1
    });
    assert_eq!(parts(app.world_mut(), person), before);

    // One cut for another body is not put on.
    app.world_mut()
        .entity_mut(person)
        .insert(CloseUp(server.load("people/misfit.head")));
    run_until(&mut app, |world| loaded::<HeadAsset>(world) == 2);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(face(app.world_mut()), Some(own));
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_close_up_head_with_a_map_of_its_own_is_drawn_in_it_over_the_body_s_other_maps() {
    let assets = write_people("own-map");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let body_skin = skin_of(app.world_mut(), person, "human_body");
    app.world_mut()
        .entity_mut(person)
        .insert(CloseUp(server.load("people/close-watch.head")));
    run_until(&mut app, |world| {
        skin_of(world, person, "human_head") != body_skin
    });
    let world = app.world_mut();
    assert_eq!(
        skin_of(world, person, "human_body"),
        body_skin,
        "the skin below the neck is as it was"
    );
    let face = skin_of(world, person, "human_head");
    let skins = world.resource::<Assets<SkinMaterial>>();
    let (face, body) = (
        skins.get(face).expect("the face's skin"),
        skins.get(body_skin).expect("the body's skin"),
    );
    let map = face.base.base_color_texture.as_ref().expect("a map");
    assert_ne!(Some(map), body.base.base_color_texture.as_ref());
    let server = world.resource::<AssetServer>();
    assert_eq!(
        server.get_path(map).map(|path| path.to_string()),
        Some("people/close-watch.head#skin-map".to_owned()),
        "the face is drawn in the head's own map"
    );
    assert_eq!(
        face.base.base_color.to_linear(),
        LinearRgba::WHITE,
        "the map is in the person's colouring already"
    );
    assert_eq!(face.base.normal_map_texture, body.base.normal_map_texture);
    assert_eq!(face.extension.uniform.params, body.extension.uniform.params);
    let _ = std::fs::remove_dir_all(assets);
}

/// The mesh of `person`'s level `name`, `far:mid`, `far:far` or `far:faint`, and its
/// triangles, once they are dressed.
fn level_of(world: &mut World, person: Entity, name: &str) -> Option<(AssetId<Mesh>, u32)> {
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        if world
            .get::<Name>(entity)
            .is_some_and(|found| found.as_str() == name)
        {
            let mesh = world.get::<Mesh3d>(entity)?.0.id();
            let part = world.get::<PersonPart>(entity)?;
            return Some((mesh, part.triangles));
        }
    }
    None
}

#[test]
fn past_street_detail_a_person_is_one_mesh_and_two_alike_share_it() {
    let assets = write_people("far-share");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let day = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    let night = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    let relief = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[day, night, relief]));
    app.update();
    let world = app.world_mut();
    let (day_mid, day_triangles) = level_of(world, day, "far:mid").expect("a mid level");
    let (night_mid, _) = level_of(world, night, "far:mid").expect("a mid level");
    let (relief_mid, _) = level_of(world, relief, "far:mid").expect("a mid level");
    assert_eq!(
        night_mid, relief_mid,
        "one body, one head, one outfit: one mesh"
    );
    assert_ne!(day_mid, night_mid, "another head is another mesh");
    // The skin not under the trousers, the head, the hair as it is uncut, the trousers
    // and the coat: five pieces of a triangle each.
    assert_eq!(day_triangles, 5);
    let (far, _) = level_of(world, day, "far:far").expect("a far level");
    let (faint, _) = level_of(world, day, "far:faint").expect("a far level with no shadow");
    assert_eq!(far, faint, "the far level's two entities draw one mesh");
    assert!(
        world.resource::<Assets<StandardMaterial>>().iter().count() == 1,
        "everybody past street detail is drawn in one material"
    );
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_change_of_clothes_is_seen_from_far_off_too() {
    let assets = write_people("far-swap");
    let mut app = app(&assets);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    app.update();
    let (before, triangles) = level_of(app.world_mut(), person, "far:mid").expect("a mid level");
    assert_eq!(triangles, 5);
    // The coat off, a hat and a cloak on: the hair is cut for the hat, and there is one
    // garment more.
    let outfit = {
        let recipes = app.world().resource::<Assets<PersonAsset>>();
        let day = recipes
            .iter()
            .next()
            .map(|(_, recipe)| recipe.garments.clone())
            .expect("the recipe");
        Outfit(vec![
            day[0].clone(),
            server.load::<GarmentAsset>("people/watch.hat.garment"),
            server.load::<GarmentAsset>("people/watch.cloak.garment"),
        ])
    };
    app.world_mut().entity_mut(person).insert(outfit);
    run_until(&mut app, |world| {
        world.get::<Dressing>(person).is_none()
            && level_of(world, person, "far:mid").is_some_and(|(mesh, _)| mesh != before)
    });
    let (hatted, triangles) = level_of(app.world_mut(), person, "far:mid").expect("a mid level");
    assert_eq!(
        triangles, 6,
        "skin, head, hair under the hat, trousers, hat, cloak"
    );
    // The trousers off: the skin under them is drawn far off as it is near.
    app.world_mut()
        .entity_mut(person)
        .get_mut::<Outfit>()
        .expect("an outfit")
        .0
        .remove(0);
    run_until(&mut app, |world| {
        level_of(world, person, "far:mid")
            .is_some_and(|(mesh, triangles)| mesh != hatted && triangles == 6)
            && shown(&parts(world, person), "human_body_hips") == 1
    });
    let _ = std::fs::remove_dir_all(assets);
}

/// The app, with people spawned only near, seen from the origin.
fn app_near(assets: &Path) -> App {
    let mut app = app(assets);
    app.add_plugins((DrivePlugin, PresencePlugin));
    app.world_mut()
        .spawn((PeopleView, GlobalTransform::IDENTITY, Transform::IDENTITY));
    app
}

/// Somebody driven to stand at `x` metres along the ground, spawned only near.
fn standing(app: &mut App, recipe: &str, x: f32) -> Entity {
    app.world_mut()
        .spawn((
            PersonNear::new(recipe.to_owned()),
            PersonDrive {
                at: Vec3::new(x, 0.0, 0.0),
                seen: true,
                ..default()
            },
        ))
        .id()
}

fn move_to(app: &mut App, person: Entity, x: f32) {
    app.world_mut()
        .get_mut::<PersonDrive>(person)
        .expect("driven")
        .at
        .x = x;
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "a person who comes and goes, watched frame by frame"
)]
fn a_person_comes_when_near_goes_when_far_and_holds_nothing_while_away() {
    let assets = write_people("near");
    let mut app = app_near(&assets);
    let person = standing(&mut app, "people/day-watch.person", 200.0);
    for _ in 0..30 {
        app.update();
    }
    let world = app.world_mut();
    assert!(
        world.get::<PersonFile>(person).is_none(),
        "far: not asked for"
    );
    assert_eq!(loaded::<Mesh>(world), 0, "and nothing of theirs is held");
    assert!(!world.get::<PersonNear>(person).expect("near").is_near());

    // Between the two distances one who is away stays away.
    move_to(&mut app, person, 85.0);
    for _ in 0..10 {
        app.update();
    }
    assert!(app.world().get::<PersonFile>(person).is_none());

    // Within it they come, and are dressed.
    move_to(&mut app, person, 10.0);
    run_until(&mut app, |world| spawned(world, &[person]));
    assert!(loaded::<Mesh>(app.world()) > 0);
    // A hat on, in play.
    let hat = server_of(&app).load::<GarmentAsset>("people/watch.hat.garment");
    app.world_mut()
        .get_mut::<Outfit>(person)
        .expect("an outfit")
        .0
        .push(hat);
    run_until(&mut app, |world| {
        shown(&parts(world, person), "hat_piece") == 1 && world.get::<Dressing>(person).is_none()
    });

    // Between the two distances one who is near stays.
    move_to(&mut app, person, 85.0);
    for _ in 0..10 {
        app.update();
    }
    assert!(app.world().get::<PersonSpawned>(person).is_some());

    // Past it they go, and everything of theirs goes with them.
    move_to(&mut app, person, 120.0);
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_none() && loaded::<Mesh>(world) == 0
    });
    let world = app.world_mut();
    assert!(world.get::<PersonFile>(person).is_none());
    assert!(world.get::<AshlarPerson>(person).is_none());
    assert!(parts(world, person).is_empty(), "no part is left");
    assert!(
        world
            .get::<Children>(person)
            .is_none_or(RelationshipTarget::is_empty),
        "no bone is left"
    );
    assert!(
        world.get::<PersonDrive>(person).is_some(),
        "the drive is the driver's"
    );

    // Back near, they are in their hat again.
    move_to(&mut app, person, 5.0);
    run_until(&mut app, |world| {
        spawned(world, &[person]) && shown(&parts(world, person), "hat_piece") == 1
    });

    // A close-up head a scene put on them is the scene's to take off: it stays on their
    // root while they are away.
    let close = server_of(&app).load::<HeadAsset>("people/night-watch.head");
    app.world_mut()
        .entity_mut(person)
        .insert(CloseUp(close.clone()));
    for _ in 0..10 {
        app.update();
    }
    move_to(&mut app, person, 120.0);
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(person).is_none()
    });
    assert_eq!(
        app.world().get::<CloseUp>(person).map(|close| close.0.id()),
        Some(close.id())
    );
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn one_not_seen_for_a_while_goes_and_a_crowd_comes_a_few_a_frame() {
    let assets = write_people("crowd");
    let mut app = app_near(&assets);
    app.insert_resource(PresenceSettings {
        unseen_for: 0.0,
        per_frame: 2,
        ..PresenceSettings::default()
    });
    let crowd: Vec<Entity> = (0..6)
        .map(|index| {
            #[allow(clippy::cast_precision_loss, reason = "six people")]
            let x = 4.0 + index as f32;
            standing(&mut app, "people/night-watch.person", x)
        })
        .collect();
    let mut most = 0;
    let mut before = 0;
    run_until(&mut app, |world| {
        let now = crowd
            .iter()
            .filter(|person| world.get::<PersonSpawned>(**person).is_some())
            .count();
        most = most.max(now - before);
        before = now;
        now == crowd.len()
    });
    assert!(most <= 2, "{most} came in one frame");

    // Indoors, they go.
    app.world_mut()
        .get_mut::<PersonDrive>(crowd[0])
        .expect("driven")
        .seen = false;
    run_until(&mut app, |world| {
        world.get::<PersonSpawned>(crowd[0]).is_none()
    });
    assert!(app.world().get::<PersonSpawned>(crowd[1]).is_some());
    let _ = std::fs::remove_dir_all(assets);
}

fn server_of(app: &App) -> AssetServer {
    app.world().resource::<AssetServer>().clone()
}

#[test]
fn a_driven_person_is_not_drawn_until_their_driver_has_posed_them() {
    let assets = write_people("first-frame");
    let mut app = app_near(&assets);
    app.add_plugins(AnimatePlugin);
    let person = standing(&mut app, "people/day-watch.person", 5.0);
    run_until(&mut app, |world| spawned(world, &[person]));
    // The frame they are spawned their drive has not been applied with their clips: they
    // are hidden, and wait to be posed.
    let world = app.world();
    assert_eq!(world.get::<Visibility>(person), Some(&Visibility::Hidden));
    assert!(world.get::<Unposed>(person).is_some());
    // The frame after they are shown, and posed whatever their level says.
    app.update();
    let world = app.world();
    assert_eq!(
        world.get::<Visibility>(person),
        Some(&Visibility::Inherited)
    );
    assert!(
        world.get::<Unposed>(person).is_none(),
        "posed when first drawn"
    );
    // Hidden by their driver, they are posed afresh when they are drawn again.
    app.world_mut()
        .get_mut::<PersonDrive>(person)
        .expect("driven")
        .seen = false;
    app.update();
    assert!(app.world().get::<Unposed>(person).is_some());
    app.world_mut()
        .get_mut::<PersonDrive>(person)
        .expect("driven")
        .seen = true;
    app.update();
    assert!(app.world().get::<Unposed>(person).is_none());
    let _ = std::fs::remove_dir_all(assets);
}
