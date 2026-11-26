//! People on one body, each with a head of their own, dressed differently and changing
//! clothes, in a headless app that loads their files from disk as a game does.
//!
//! The body, the heads and the garments here are a few triangles each, written by the
//! test. What is held is what a game is promised: two people on one body hold one set of
//! its meshes, maps and materials and a head each, a head two people have is held once, a
//! garment two people wear is held once, and a change of clothes adds and removes only the
//! clothes, never leaving a frame with neither the old nor the new, and never touching the
//! skeleton or the clip.

use std::path::{Path, PathBuf};

use ashlar_people::{
    BodyRegion, BodyRegionMask, HairClipMode,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedClip, CookedDrawn, CookedGarment,
        CookedHead, CookedImage, CookedMaterial, CookedMesh, CookedPart, CookedStandard,
        MapEncoding, MaterialKind, PartRole, PersonRecipe, Shown,
    },
};
use ashlar_people_bevy::{
    AshlarPerson, ClothMaterial, DressPlugin, Dressing, EyeMaterial, GarmentAsset, HairMaterial,
    Outfit, PersonAnimation, PersonAsset, PersonFile, PersonSpawned, SkinMaterial,
};
use bevy::{mesh::skinning::SkinnedMeshInverseBindposes, prelude::*};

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
    CookedImage {
        width: 4,
        height: 4,
        srgb: true,
        mip_levels: 1,
        encoding: MapEncoding::Rgba8,
        data: vec![texel; 64],
        repeat_u: true,
        repeat_v: true,
        filtered: true,
        anisotropy: 1,
    }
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
    };
    let legs = BodyRegionMask::UPPER_LEGS;
    let rest = BodyRegionMask(((1 << 24) - 1) & !legs.0 & !BodyRegionMask::HEAD_AND_NECK.0);
    CookedBody {
        bones: vec![bone("pelvis", None), bone("head", Some(0))],
        inverse_bindposes: vec![Mat4::IDENTITY.to_cols_array(); 2],
        sockets: Vec::new(),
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
        },
        clips: vec![CookedClip {
            name: "idle".into(),
            duration: 1.0,
            speed: 0.0,
            looped: true,
            bones: 2,
            rotations: vec![[0.0, 0.0, 0.0, 1.0]; 4],
            pelvis_offsets: vec![[0.0; 3]; 2],
        }],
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
            ],
            meshes: vec![skin_mesh, triangle(0.4, 1), triangle(0.6, 1)],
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
        },
    }
}

/// A garment of one triangle cut for `fits`, in a cloth of its own.
fn garment(slot: &str, fits: u64, covers: BodyRegionMask, hair: HairClipMode) -> CookedGarment {
    let mut piece = part(slot, 0, 0, PartRole::Other, Shown::Always);
    piece.name = format!("{slot}_piece");
    CookedGarment {
        slot: slot.to_owned(),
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
        },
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
        head: format!("{head}.head"),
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
fn run_until(app: &mut App, done: impl Fn(&mut World) -> bool) {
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

    // The body's two meshes, three a head for two heads, and one each for the trousers,
    // the coat and the hat.
    assert_eq!(loaded::<Mesh>(world), 2 + 3 + 3 + 3);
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
    assert_eq!(night_skin.extension.params.x, 0.7);

    // Under the trousers the hips are hidden, and under the hat the hair is cut for it.
    assert_eq!(shown(&day_parts, "human_body_hips"), 0);
    assert_eq!(shown(&day_parts, "human_body"), 1);
    assert_eq!(shown(&day_parts, "human_head"), 1);
    assert_eq!(shown(&day_parts, "human_hair"), 1);
    assert_eq!(shown(&night_parts, "human_hair"), 1);
    let person = world.get::<AshlarPerson>(night).expect("a person");
    assert_eq!(person.morph_names, ["eyeBlinkLeft"]);
    let face = person.body_entity;
    assert_eq!(
        world.get::<Name>(face).map(Name::as_str),
        Some("human_head"),
        "the face's shapes are the head's"
    );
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
