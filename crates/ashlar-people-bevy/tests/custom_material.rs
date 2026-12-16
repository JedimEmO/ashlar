//! A game's own material on people, through [`AshlarPersonMaterials`], in a headless app
//! that loads their files from disk as a game does.
//!
//! The people are the few triangles `tests/outfits.rs` writes, cut down. What is held is
//! what a game is promised: every part a person draws wears the game's material, the
//! provider is asked once a cooked material and once a variant of a skin, an outfit change
//! or a head swap asks nothing new for a file already loaded, and a provider that gives
//! nothing leaves the people's own shader.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use ashlar_people::{
    BodyRegion, BodyRegionMask, HairClipMode,
    cooked::{
        CookedAlpha, CookedAttach, CookedBody, CookedBone, CookedClip, CookedDistant, CookedDrawn,
        CookedGarment, CookedHead, CookedImage, CookedMaterial, CookedMesh, CookedMorph,
        CookedPart, CookedStandard, MapEncoding, MaterialKind, PartRole, PersonRecipe, Shown,
    },
};
use ashlar_people_bevy::{
    AshlarCustomSurface, AshlarPersonMaterials, CloseUp, ClothMaterial, CustomMaterial,
    DressPlugin, Dressing, EyeMaterial, GarmentAsset, HairMaterial, HeadFeature, MaterialOf,
    Outfit, PartLevels, PersonAsset, PersonFile, PersonMaterialRequest, PersonMaterials,
    PersonPart, PersonReady, PersonSpawned, SkinMaterial, SkinVariant,
};
use bevy::{
    mesh::skinning::SkinnedMeshInverseBindposes, prelude::*, render::render_resource::AsBindGroup,
};

/// The game's material: one colour, which is the cooked base colour it was made from.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct Painted {
    #[uniform(0)]
    color: LinearRgba,
}

impl Material for Painted {}

/// A game's material that reads a map of its own, which it waits for.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct Mapped {
    #[uniform(0)]
    color: LinearRgba,
    #[dependency]
    map: Option<Handle<Image>>,
}

impl Material for Mapped {}

/// What the provider was asked.
#[derive(Clone, Debug, PartialEq)]
struct Call {
    variant: SkinVariant,
    /// `body`, `head`, or the garment's slot.
    of: String,
    kind: &'static str,
    parts: Vec<String>,
    base_color: [f32; 4],
    params: Option<[f32; 4]>,
    base_map: Option<AssetId<Image>>,
    feature: Option<HeadFeature>,
}

const fn kind_of(kind: &MaterialKind) -> &'static str {
    match kind {
        MaterialKind::Standard => "standard",
        MaterialKind::Skin { .. } => "skin",
        MaterialKind::Hair { .. } => "hair",
        MaterialKind::Eye { .. } => "eye",
        MaterialKind::Cloth { .. } => "cloth",
        _ => "other",
    }
}

/// A provider that paints every kind but those in `keep`, and the distant levels when
/// `distant`, and writes down what it is asked.
struct Painter {
    calls: Arc<Mutex<Vec<Call>>>,
    keep: &'static [&'static str],
    distant: bool,
}

impl PersonMaterials for Painter {
    fn material(&self, request: &mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> {
        let kind = kind_of(&request.cooked.kind);
        self.calls.lock().expect("not poisoned").push(Call {
            variant: request.variant,
            of: match request.of {
                MaterialOf::Body => "body".to_owned(),
                MaterialOf::Head => "head".to_owned(),
                MaterialOf::Garment { slot } => slot.to_owned(),
                _ => "other".to_owned(),
            },
            kind,
            parts: request.parts.iter().map(|part| part.name.clone()).collect(),
            base_color: request.cooked.base.base_color,
            params: match request.cooked.kind {
                MaterialKind::Skin { params } => Some(params),
                _ => None,
            },
            base_map: request.maps.base_color.as_ref().map(Handle::id),
            feature: request.feature(),
        });
        if self.keep.contains(&kind) {
            return None;
        }
        let standard = request.standard_material();
        assert_eq!(
            standard.base_color_texture, request.maps.base_color,
            "the standard material starts from the request's maps"
        );
        Some(request.add(Painted {
            color: standard.base_color.to_linear(),
        }))
    }

    fn distant(&self, server: &AssetServer) -> Option<CustomMaterial> {
        self.distant.then(|| {
            CustomMaterial::new(server.add(Painted {
                color: LinearRgba::WHITE,
            }))
        })
    }
}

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

/// A piece past street detail at both levels, in grey.
fn far(shown: Shown, skin: bool, x: f32, bone: u16) -> CookedDistant {
    let mut mesh = triangle(x, bone);
    mesh.uvs.clear();
    mesh.colors = vec![[0.5, 0.5, 0.5, 1.0]; 3];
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

/// The skin's values on the body.
const BODY_SKIN: [f32; 4] = [0.3, 0.8, 0.6, 1.0];
/// The night watch's colouring and skin values.
const NIGHT_TONE: [f32; 4] = [0.6, 0.5, 0.45, 1.0];
const NIGHT_SKIN: [f32; 4] = [0.7, 0.8, 0.6, 1.0];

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
            far(Shown::Uncovered(rest), true, 0.0, 0),
            far(Shown::Uncovered(legs), true, 0.2, 0),
        ],
    }
}

/// A head for `fits` in the colouring `tone` with the skin's values `skin`: its skin, with
/// no map, and its hair, uncut and under a brim.
fn head(fits: u64, tone: [f32; 4], skin: [f32; 4]) -> CookedHead {
    let mut face = part(
        "human_head",
        0,
        0,
        PartRole::Body,
        Shown::Uncovered(BodyRegionMask::HEAD_AND_NECK),
    );
    face.morph_weights = 1;
    let mut skin_mesh = triangle(0.0, 1);
    skin_mesh.morphs = vec![CookedMorph {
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
            images: vec![map(40)],
            sways: Vec::new(),
        },
        distant: vec![
            far(
                Shown::Uncovered(BodyRegionMask::HEAD_AND_NECK),
                false,
                0.0,
                1,
            ),
            far(Shown::Hair(HairClipMode::Full), false, 0.4, 1),
            far(Shown::Hair(HairClipMode::UnderBrim), false, 0.6, 1),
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
        distant: vec![far(Shown::Always, false, 1.0, 0)],
    }
}

/// A directory of the test's own under the build's scratch directory, with a body, three
/// heads, four garments and two recipes in it: the day watch with the body's own
/// colouring, the night watch with a darker one.
fn write_people(test: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "ashlar-people-custom-material-{test}-{}",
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
        head(fit, [1.0; 4], BODY_SKIN)
            .to_bytes()
            .expect("it encodes"),
    );
    write(
        "night-watch.head",
        head(fit, NIGHT_TONE, NIGHT_SKIN)
            .to_bytes()
            .expect("it encodes"),
    );
    // A head for close-ups, with a colour map of its own.
    let mut close = head(fit, NIGHT_TONE, NIGHT_SKIN);
    close.drawn.images.push(map(200));
    close.drawn.materials[0].base.base_color_texture = Some(1);
    write("close-watch.head", close.to_bytes().expect("it encodes"));
    let garments = [
        ("trousers", BodyRegionMask::UPPER_LEGS, HairClipMode::Full),
        (
            "coat",
            BodyRegion::Abdomen.bit().with(BodyRegion::LowerBack),
            HairClipMode::Full,
        ),
        ("hat", BodyRegionMask::NONE, HairClipMode::UnderBrim),
        ("cloak", BodyRegionMask::NONE, HairClipMode::Full),
    ];
    for (slot, covers, hair) in garments {
        write(
            &format!("watch.{slot}.garment"),
            garment(slot, fit, covers, hair)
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
        "night-watch.person",
        recipe("night-watch", &["trousers", "hat"])
            .to_bytes()
            .expect("it encodes"),
    );
    directory
}

/// The app, with `provider` inserted before the people's plugin when there is one.
fn app(assets: &Path, provider: Option<AshlarPersonMaterials>) -> App {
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
        .init_asset::<Painted>()
        .init_asset::<Mapped>()
        .init_asset::<SkinnedMeshInverseBindposes>();
    if let Some(provider) = provider {
        app.insert_resource(provider);
    }
    app.add_plugins(DressPlugin);
    app
}

/// A painter of every kind but `keep`, and what it is asked.
fn painter(keep: &'static [&'static str], distant: bool) -> (AshlarPersonMaterials, Calls) {
    let calls = Calls::default();
    let provider = AshlarPersonMaterials::new(Painter {
        calls: Arc::clone(&calls.0),
        keep,
        distant,
    });
    (provider, calls)
}

#[derive(Clone, Default)]
struct Calls(Arc<Mutex<Vec<Call>>>);

impl Calls {
    fn all(&self) -> Vec<Call> {
        self.0.lock().expect("not poisoned").clone()
    }

    fn of(&self, variant: SkinVariant) -> Vec<Call> {
        self.all()
            .into_iter()
            .filter(|call| call.variant == variant)
            .collect()
    }

    fn cooked_in(&self, of: &str) -> usize {
        self.of(SkinVariant::Cooked)
            .iter()
            .filter(|call| call.of == of)
            .count()
    }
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

fn spawned(world: &World, people: &[Entity]) -> bool {
    people
        .iter()
        .all(|person| world.get::<PersonSpawned>(*person).is_some())
}

/// Every entity under `person` with a material on it, by name, with the game's material
/// when it is in one.
fn drawn(world: &World, person: Entity) -> Vec<(String, Option<AssetId<Painted>>)> {
    let mut found = Vec::new();
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        let Some(name) = world.get::<Name>(entity) else {
            continue;
        };
        let painted = world
            .get::<MeshMaterial3d<Painted>>(entity)
            .map(|m| m.0.id());
        let own = world
            .get::<MeshMaterial3d<StandardMaterial>>(entity)
            .is_some()
            || world.get::<MeshMaterial3d<SkinMaterial>>(entity).is_some()
            || world.get::<MeshMaterial3d<HairMaterial>>(entity).is_some()
            || world.get::<MeshMaterial3d<EyeMaterial>>(entity).is_some()
            || world.get::<MeshMaterial3d<ClothMaterial>>(entity).is_some();
        if painted.is_none() && !own {
            continue;
        }
        assert!(
            !(own && painted.is_some()),
            "{name} wears two materials at once"
        );
        assert_eq!(
            painted.is_some(),
            world.get::<AshlarCustomSurface>(entity).is_some(),
            "{name}: the marker goes with the game's material"
        );
        found.push((name.as_str().to_owned(), painted));
    }
    found.sort();
    found
}

/// The entity under `person` called `name`.
fn named(world: &World, person: Entity, name: &str) -> Entity {
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        if world
            .get::<Name>(entity)
            .is_some_and(|found| found.as_str() == name)
        {
            return entity;
        }
    }
    panic!("{name} is not there");
}

/// The game's material of `person`'s part `name`.
fn painted(world: &World, person: Entity, name: &str) -> AssetId<Painted> {
    drawn(world, person)
        .into_iter()
        .find(|(part, _)| part == name)
        .and_then(|(_, painted)| painted)
        .unwrap_or_else(|| panic!("{name} is not in the game's material"))
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "two people, every part they draw, and every request the provider saw"
)]
fn every_part_and_the_far_levels_wear_the_game_s_material_asked_once_a_file() {
    let assets = write_people("every");
    let (provider, calls) = painter(&[], true);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let day = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    let night = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[day, night]));
    app.update();
    let world = app.world();
    for person in [day, night] {
        let parts = drawn(world, person);
        for name in [
            "human_body",
            "human_head",
            "human_hair",
            "trousers_piece",
            "far:mid",
            "far:far",
            "far:faint",
        ] {
            assert!(
                parts.iter().any(|(part, _)| part == name),
                "{name} is drawn: {parts:?}"
            );
        }
        assert!(
            parts.iter().all(|(_, painted)| painted.is_some()),
            "every part is in the game's material: {parts:?}"
        );
    }
    assert_eq!(
        painted(world, day, "far:mid"),
        painted(world, night, "far:far"),
        "everybody past street detail is in one material"
    );
    // The far levels are drawn: each carries its merged mesh, which the game's material
    // reads by its vertex colours, with no UVs.
    for person in [day, night] {
        for (name, levels) in [
            ("far:mid", PartLevels::Mid),
            ("far:far", PartLevels::Far),
            ("far:faint", PartLevels::Faint),
        ] {
            let entity = named(world, person, name);
            let part = world.get::<PersonPart>(entity).expect("a level drawn");
            assert_eq!(part.levels, levels, "{name}");
            assert!(part.triangles > 0, "{name} has triangles");
            let mesh = world
                .resource::<Assets<Mesh>>()
                .get(&world.get::<Mesh3d>(entity).expect("a merged mesh").0)
                .expect("the merged mesh is in its store");
            assert!(mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some(), "{name}");
            assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_none(), "{name}");
            assert!(world.get::<MeshMaterial3d<Painted>>(entity).is_some());
        }
    }
    assert_eq!(
        world.resource::<Assets<StandardMaterial>>().len(),
        0,
        "the people's own distant material is not made"
    );
    for (what, count) in [
        ("skin", world.resource::<Assets<SkinMaterial>>().len()),
        ("hair", world.resource::<Assets<HairMaterial>>().len()),
        ("cloth", world.resource::<Assets<ClothMaterial>>().len()),
    ] {
        assert_eq!(count, 0, "no {what} material of the people's is made");
    }

    // Once a material a file: the body's skin, a head's hair for two heads, and the
    // trousers, which both wear, the coat and the hat once each.
    assert_eq!(calls.cooked_in("body"), 1);
    assert_eq!(calls.cooked_in("head"), 2);
    for slot in ["trousers", "coat", "hat"] {
        assert_eq!(calls.cooked_in(slot), 1, "{slot}");
    }
    let skin = calls
        .of(SkinVariant::Cooked)
        .into_iter()
        .find(|call| call.of == "body")
        .expect("the body's skin");
    assert_eq!(skin.kind, "skin");
    assert_eq!(skin.feature, Some(HeadFeature::Skin));
    assert_eq!(skin.parts, ["human_body", "human_body_hips"]);
    assert!(skin.base_map.is_some(), "the body's map is loaded for it");
    let hair = calls
        .of(SkinVariant::Cooked)
        .into_iter()
        .find(|call| call.of == "head")
        .expect("a head's hair");
    assert_eq!(hair.kind, "hair");
    assert_eq!(hair.feature, Some(HeadFeature::Hair));
    assert!(
        calls
            .of(SkinVariant::Cooked)
            .iter()
            .filter(|call| call.of == "trousers")
            .all(|call| call.feature.is_none()),
        "a garment's material is no feature of a head"
    );
    assert_eq!(hair.parts, ["human_hair", "human_hair"], "both cuts");
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_change_of_clothes_keeps_the_game_s_material_and_asks_only_for_what_is_new() {
    let assets = write_people("outfit");
    let (provider, calls) = painter(&[], true);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let trousers = painted(app.world(), person, "trousers_piece");
    let asked = calls.all().len();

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
        drawn(world, person)
            .iter()
            .any(|(part, _)| part == "cloak_piece")
    });
    let world = app.world();
    assert_eq!(painted(world, person, "trousers_piece"), trousers);
    painted(world, person, "hat_piece");
    painted(world, person, "cloak_piece");
    assert!(
        drawn(world, person)
            .iter()
            .all(|(_, painted)| painted.is_some())
    );
    let new: Vec<String> = calls.all()[asked..]
        .iter()
        .map(|call| call.of.clone())
        .collect();
    assert_eq!(
        new.len(),
        2,
        "the hat and the cloak, nothing for the trousers: {new:?}"
    );
    assert!(new.contains(&"hat".to_owned()) && new.contains(&"cloak".to_owned()));
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_person_s_colouring_is_asked_once_and_shared_by_everybody_in_it() {
    let assets = write_people("tone");
    let (provider, calls) = painter(&[], false);
    let mut app = app(&assets, Some(provider));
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
    let world = app.world();

    let toned = calls.of(SkinVariant::Toned);
    let [toned] = toned.as_slice() else {
        panic!("one colouring besides the body's own: {toned:?}");
    };
    assert_eq!(toned.of, "body");
    assert_eq!(toned.kind, "skin");
    assert_eq!(toned.base_color, NIGHT_TONE);
    assert_eq!(toned.params, Some(NIGHT_SKIN));
    assert_eq!(
        toned.base_map,
        calls
            .of(SkinVariant::Cooked)
            .iter()
            .find(|call| call.of == "body")
            .and_then(|call| call.base_map),
        "over the body's own map"
    );

    // The day watch is in the body's own colouring, which is the cooked material.
    let own = painted(world, day, "human_body");
    assert_eq!(painted(world, day, "human_head"), own);
    let theirs = painted(world, night, "human_body");
    assert_ne!(theirs, own);
    assert_eq!(painted(world, night, "human_head"), theirs);
    assert_eq!(painted(world, relief, "human_body_hips"), theirs);
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_close_up_head_s_map_is_asked_once_and_let_go_of_with_it() {
    let assets = write_people("close-up");
    let (provider, calls) = painter(&[], false);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let people: Vec<Entity> = (0..2)
        .map(|_| {
            app.world_mut()
                .spawn(PersonFile(server.load("people/day-watch.person")))
                .id()
        })
        .collect();
    run_until(&mut app, |world| spawned(world, &people));
    for _ in 0..5 {
        app.update();
    }
    let body = painted(app.world(), people[0], "human_body");
    let face = painted(app.world(), people[0], "human_head");
    assert_eq!(face, body);
    let before = app.world().resource::<Assets<Painted>>().len();

    let close = server.load("people/close-watch.head");
    for person in &people {
        app.world_mut()
            .entity_mut(*person)
            .insert(CloseUp(close.clone()));
    }
    run_until(&mut app, |world| {
        people
            .iter()
            .all(|person| painted(world, *person, "human_head") != body)
    });
    let world = app.world();
    let head_map = calls.of(SkinVariant::HeadMap);
    let [head_map] = head_map.as_slice() else {
        panic!("one skin for the close-up's map, for both: {head_map:?}");
    };
    assert_eq!(head_map.base_color, [1.0; 4], "the map is the colouring");
    assert_eq!(
        head_map.params,
        Some(BODY_SKIN),
        "the skin's values are the person's"
    );
    assert_eq!(
        head_map
            .base_map
            .and_then(|map| server.get_path(map))
            .map(|path| path.to_string()),
        Some("people/close-watch.head#skin-map".to_owned()),
        "the close-up's own map"
    );
    let close_face = painted(world, people[0], "human_head");
    assert_eq!(painted(world, people[1], "human_head"), close_face);
    assert_eq!(
        painted(world, people[0], "human_body"),
        body,
        "the skin below the neck is as it was"
    );

    // Taken off, each has their own face again, and what was made for the close-up goes.
    for person in &people {
        app.world_mut().entity_mut(*person).remove::<CloseUp>();
    }
    drop(close);
    run_until(&mut app, |world| {
        people
            .iter()
            .all(|person| painted(world, *person, "human_head") == face)
            && world.resource::<Assets<Painted>>().len() == before
    });
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_kind_the_provider_gives_nothing_for_keeps_the_people_s_shader() {
    let assets = write_people("keep");
    let (provider, calls) = painter(&["hair"], false);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let world = app.world();
    let parts = drawn(world, person);
    for (name, painted) in &parts {
        let hair = name == "human_hair";
        let far = name.starts_with("far:");
        assert_eq!(
            painted.is_none(),
            hair || far,
            "{name}: only the hair and the distant levels keep the people's own"
        );
    }
    assert_eq!(world.resource::<Assets<HairMaterial>>().len(), 1);
    assert_eq!(world.resource::<Assets<StandardMaterial>>().len(), 1);
    assert!(
        calls.all().iter().any(|call| call.kind == "hair"),
        "the hair was asked for"
    );
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_provider_inserted_after_the_plugin_is_built_is_not_used() {
    let assets = write_people("late");
    let (provider, calls) = painter(&[], true);
    let mut app = app(&assets, None);
    app.insert_resource(provider);
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let world = app.world();
    assert!(
        drawn(world, person)
            .iter()
            .all(|(_, painted)| painted.is_none()),
        "everything in the people's own"
    );
    assert_eq!(
        calls.all(),
        Vec::<Call>::new(),
        "the provider was not asked"
    );
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn an_unannotated_closure_is_a_provider_and_names_the_kind_through_this_crate() {
    use ashlar_people_bevy::materials::MaterialKind as Kind;
    let assets = write_people("closure");
    let provider = AshlarPersonMaterials::from_fn(|request| {
        matches!(request.cooked.kind, Kind::Skin { .. }).then(|| {
            request.add(Painted {
                color: request.standard_material().base_color.to_linear(),
            })
        })
    });
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_until(&mut app, |world| spawned(world, &[person]));
    let world = app.world();
    for (name, painted) in drawn(world, person) {
        let skin = name.starts_with("human_body") || name == "human_head";
        assert_eq!(painted.is_some(), skin, "{name}");
    }
    let _ = std::fs::remove_dir_all(assets);
}

/// Whether every part `person` draws has its mesh and its material in their stores.
fn in_store(world: &World, person: Entity) -> bool {
    fn has<M: Material>(world: &World, entity: Entity) -> Option<bool> {
        let material = world.get::<MeshMaterial3d<M>>(entity)?;
        Some(world.resource::<Assets<M>>().contains(&material.0))
    }
    let mut pending = vec![person];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        if world.get::<PersonPart>(entity).is_none() {
            continue;
        }
        let mesh = world.get::<Mesh3d>(entity).expect("a part has a mesh");
        if !world.resource::<Assets<Mesh>>().contains(&mesh.0) {
            return false;
        }
        let material = has::<Painted>(world, entity)
            .or_else(|| has::<Mapped>(world, entity))
            .or_else(|| has::<StandardMaterial>(world, entity))
            .or_else(|| has::<SkinMaterial>(world, entity))
            .or_else(|| has::<HairMaterial>(world, entity))
            .or_else(|| has::<EyeMaterial>(world, entity))
            .or_else(|| has::<ClothMaterial>(world, entity))
            .expect("a part has a material");
        if !material {
            return false;
        }
    }
    true
}

/// Runs the app until `done` holds, failing if anybody in `people` is ever ready with
/// something they draw not in its store, and answers whether any of `watched` was
/// spawned and not ready in some frame.
fn run_ready(
    app: &mut App,
    people: &[Entity],
    watched: &[Entity],
    mut done: impl FnMut(&mut World) -> bool,
) -> bool {
    let mut waited = false;
    run_until(app, |world| {
        for person in people {
            if world.get::<PersonReady>(*person).is_some() {
                assert!(
                    in_store(world, *person),
                    "ready with something not in its store"
                );
            }
        }
        waited |= watched.iter().any(|person| {
            world.get::<PersonSpawned>(*person).is_some()
                && world.get::<PersonReady>(*person).is_none()
        });
        done(world)
    });
    waited
}

fn ready(world: &World, people: &[Entity]) -> bool {
    people
        .iter()
        .all(|person| world.get::<PersonReady>(*person).is_some())
}

#[test]
fn a_person_is_ready_once_everything_they_draw_is_in_its_store() {
    let assets = write_people("ready");
    let (provider, _) = painter(&[], true);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let day = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    let night = app
        .world_mut()
        .spawn(PersonFile(server.load("people/night-watch.person")))
        .id();
    let people = [day, night];
    let waited = run_ready(&mut app, &people, &[night], |world| ready(world, &people));
    assert!(
        waited,
        "the night watch's colouring reaches its store after they spawn, and is waited for"
    );
    let world = app.world();
    for person in people {
        assert!(in_store(world, person));
        let far = drawn(world, person);
        assert!(
            far.iter().any(|(name, _)| name == "far:far"),
            "the far levels are covered from the start"
        );
    }
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_person_in_the_people_s_own_materials_is_ready_too() {
    let assets = write_people("ready-own");
    let mut app = app(&assets, None);
    let server = app.world().resource::<AssetServer>().clone();
    let people: Vec<Entity> = ["day-watch", "night-watch"]
        .iter()
        .map(|name| {
            app.world_mut()
                .spawn(PersonFile(server.load(format!("people/{name}.person"))))
                .id()
        })
        .collect();
    run_ready(&mut app, &people, &[], |world| ready(world, &people));
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn the_ready_marker_stays_through_a_change_of_clothes_and_waits_for_a_close_up_s_skin() {
    let assets = write_people("ready-change");
    let (provider, _) = painter(&[], true);
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_ready(&mut app, &[person], &[], |world| ready(world, &[person]));

    // While a new outfit loads they draw the old one, which is all there: still ready.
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
    let mut dressing = false;
    run_ready(&mut app, &[person], &[], |world| {
        if world.get::<Dressing>(person).is_some() {
            dressing = true;
            assert!(
                world.get::<PersonReady>(person).is_some(),
                "ready while the new outfit loads"
            );
        }
        drawn(world, person)
            .iter()
            .any(|(part, _)| part == "cloak_piece")
            && ready(world, &[person])
    });
    assert!(dressing, "the outfit took a frame or more to load");

    // A close-up head whose skin the game's provider makes: not ready until it is in.
    app.world_mut()
        .entity_mut(person)
        .insert(CloseUp(server.load("people/close-watch.head")));
    let body = painted(app.world(), person, "human_body");
    let waited = run_ready(&mut app, &[person], &[person], |world| {
        painted(world, person, "human_head") != body && ready(world, &[person])
    });
    assert!(waited, "the close-up's skin was waited for");
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_map_a_game_s_material_waits_for_counts_as_done_when_it_fails() {
    let assets = write_people("ready-missing");
    let maps = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&maps);
    let provider = AshlarPersonMaterials::from_fn(move |request| {
        let map = request.load::<Image>("people/no-such-brush.png");
        seen.lock().expect("not poisoned").push(map.id());
        Some(request.add(Mapped {
            color: LinearRgba::WHITE,
            map: Some(map),
        }))
    });
    let mut app = app(&assets, Some(provider));
    // A game's renderer registers the image loader; with none a `.png` waits for it.
    app.register_asset_loader(bevy::image::ImageLoader::new(
        bevy::image::CompressedImageFormats::empty(),
    ));
    let server = app.world().resource::<AssetServer>().clone();
    let person = app
        .world_mut()
        .spawn(PersonFile(server.load("people/day-watch.person")))
        .id();
    run_ready(&mut app, &[person], &[], |world| ready(world, &[person]));
    let maps = maps.lock().expect("not poisoned");
    assert!(!maps.is_empty());
    assert!(
        maps.iter().all(|map| server.load_state(*map).is_failed()),
        "the brush is not on disk"
    );
    let _ = std::fs::remove_dir_all(assets);
}

#[test]
fn a_closure_provider_gives_the_distant_levels_a_material_from_the_people_s_own() {
    let assets = write_people("with-distant");
    let asked = Arc::new(Mutex::new(0));
    let count = Arc::clone(&asked);
    let provider = AshlarPersonMaterials::from_fn(|_request| None).with_distant(move |request| {
        *count.lock().expect("not poisoned") += 1;
        let standard = request.standard_material();
        assert!(standard.double_sided, "the people's own is double sided");
        assert!(
            ashlar_people_bevy::materials::DISTANT_ATTRIBUTES.contains(&Mesh::ATTRIBUTE_COLOR)
                && !ashlar_people_bevy::materials::DISTANT_ATTRIBUTES
                    .contains(&Mesh::ATTRIBUTE_UV_0)
        );
        Some(request.add(Painted {
            color: standard.base_color.to_linear(),
        }))
    });
    let mut app = app(&assets, Some(provider));
    let server = app.world().resource::<AssetServer>().clone();
    let people: Vec<Entity> = (0..2)
        .map(|_| {
            app.world_mut()
                .spawn(PersonFile(server.load("people/night-watch.person")))
                .id()
        })
        .collect();
    run_ready(&mut app, &people, &[], |world| ready(world, &people));
    let world = app.world();
    assert_eq!(
        *asked.lock().expect("not poisoned"),
        1,
        "asked once for everybody"
    );
    for person in &people {
        for (name, painted) in drawn(world, *person) {
            assert_eq!(painted.is_some(), name.starts_with("far:"), "{name}");
        }
    }
    let _ = std::fs::remove_dir_all(assets);
}
