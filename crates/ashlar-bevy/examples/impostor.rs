//! A tree and its impostor, side by side: the geometry on the left, one quad
//! wearing baked pictures of it on the right.
//!
//! The tree is made here, in code, the way a game hands ashlar a prop it grew
//! itself (ADR 0007): a tapered trunk and a few branches in a procedural bark,
//! and some twelve hundred cut-out leaf cards in a procedural leaf texture.
//! `ashlar-impostor` bakes it into a twelve-by-twelve hemi-octahedral atlas,
//! and `ImpostorMaterial` draws the atlas. Behind the first pair stands a
//! second, both turned a quarter round and scaled down, which is what checks
//! that an instance's own rotation and scale reach the frames it reads.
//!
//! The bake is a content step's job and a game ships its files; baking here
//! keeps the example to one file. `cargo run --release --example impostor -p
//! ashlar-bevy` orbits the pair. `--yaw`, `--pitch` and `--distance` fix the
//! camera, `--screenshot <path>` captures a frame and exits, `--taa` and
//! `--prepass` draw through temporal anti-aliasing and a depth, normal and
//! motion-vector prepass, which is how the impostor's prepass is exercised, and
//! `--atlas <dir>` writes the baked maps' level 0 there as PNGs. `--show mesh`
//! and `--show impostor` stand one or the other alone in the middle, so two
//! screenshots from one camera compare them exactly, and `--no-shadows` takes
//! away the one thing the real tree has and the impostor does not: shadows cast
//! by its own crown.
use std::path::PathBuf;

use ashlar::{TriangleMesh, glam::DVec3};
use ashlar_bevy::impostor::{
    ImpostorMaterial, ImpostorPlugin, impostor_images, impostor_material, impostor_quad,
};
use ashlar_impostor::{
    BackNormal, ImpostorAtlas, ImpostorPiece, ImpostorRequest, PieceMaterial, Rgba8, bake,
};
use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    asset::RenderAssetUsages,
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::WindowResolution,
};

/// Texels across the leaf and bark maps.
const MAP: u32 = 128;

/// Where the camera looks: between the two pairs.
const TARGET: Vec3 = Vec3::new(0.0, 3.2, -3.0);

#[derive(Resource, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "command-line switches, each independent of the others"
)]
struct Options {
    yaw: f32,
    pitch: f32,
    distance: f32,
    screenshot: Option<PathBuf>,
    spin: bool,
    taa: bool,
    prepass: bool,
    atlas: Option<PathBuf>,
    show: Show,
    shadows: bool,
    parallax: bool,
    wait: u32,
}

/// What stands at each spot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    /// The tree on the left and its impostor on the right.
    Both,
    /// The tree alone, in the middle.
    Mesh,
    /// The impostor alone, in the middle: a screenshot of each at one camera
    /// is the closest comparison there is.
    Impostor,
}

fn options() -> Options {
    let mut options = Options {
        yaw: 25.0,
        pitch: 10.0,
        distance: 17.0,
        screenshot: None,
        spin: true,
        taa: false,
        prepass: false,
        atlas: None,
        show: Show::Both,
        shadows: true,
        parallax: true,
        wait: 120,
    };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut number = |fallback: f32| {
            arguments
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(fallback)
        };
        match argument.as_str() {
            "--yaw" => (options.yaw, options.spin) = (number(options.yaw), false),
            "--pitch" => (options.pitch, options.spin) = (number(options.pitch), false),
            "--distance" => options.distance = number(options.distance),
            "--taa" => options.taa = true,
            "--prepass" => options.prepass = true,
            "--atlas" => options.atlas = arguments.next().map(PathBuf::from),
            "--no-shadows" => options.shadows = false,
            "--no-parallax" => options.parallax = false,
            "--show" => {
                options.show = match arguments.next().as_deref() {
                    Some("mesh") => Show::Mesh,
                    Some("impostor") => Show::Impostor,
                    _ => Show::Both,
                };
            }
            "--screenshot" => {
                options.screenshot = arguments.next().map(PathBuf::from);
                options.spin = false;
            }
            other => eprintln!("ignoring {other}"),
        }
    }
    if options.taa {
        // Temporal anti-aliasing converges over frames; give it some.
        options.wait = 240;
    }
    options
}

/// A small deterministic generator, so every run grows the same tree.
struct Random(u64);

impl Random {
    #[allow(
        clippy::cast_precision_loss,
        reason = "53 random bits into a unit float"
    )]
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// Append one mesh's triangles to another.
fn append(into: &mut TriangleMesh, from: &TriangleMesh) {
    let first = u32::try_from(into.positions.len()).expect("a small mesh");
    into.positions.extend(&from.positions);
    into.normals.extend(&from.normals);
    into.uvs.extend(&from.uvs);
    into.indices
        .extend(from.indices.iter().map(|index| index + first));
}

/// A tapered tube from `base` to `top`, UVs in metres.
fn limb(base: DVec3, top: DVec3, radii: [f64; 2], segments: u32) -> TriangleMesh {
    let axis = (top - base).normalize();
    let side = if axis.y.abs() > 0.9 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let u = axis.cross(side).normalize();
    let v = axis.cross(u);
    let length = base.distance(top);
    let mut mesh = TriangleMesh::default();
    for ring in 0..=1 {
        let (at, radius) = if ring == 0 {
            (base, radii[0])
        } else {
            (top, radii[1])
        };
        for segment in 0..=segments {
            let angle = f64::from(segment) / f64::from(segments) * std::f64::consts::TAU;
            let normal = u * angle.cos() + v * angle.sin();
            mesh.positions.push(at + normal * radius);
            mesh.normals.push(normal);
            mesh.uvs
                .push([angle * radii[0], if ring == 0 { 0.0 } else { length }]);
        }
    }
    let stride = segments + 1;
    for segment in 0..segments {
        let (a, b) = (segment, segment + 1);
        mesh.indices
            .extend([a, a + stride, b, b, a + stride, b + stride]);
    }
    mesh
}

/// The tree: bark (trunk and branches) and leaves (cut-out cards).
fn tree() -> (TriangleMesh, TriangleMesh) {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut bark = limb(DVec3::ZERO, DVec3::new(0.1, 5.0, 0.0), [0.28, 0.1], 24);
    let crown = DVec3::new(0.05, 4.9, 0.0);
    for branch in 0..7 {
        let angle = f64::from(branch) / 7.0 * std::f64::consts::TAU + random.next();
        let height = 2.6 + f64::from(branch) * 0.3;
        let base = DVec3::new(0.05, height, 0.0);
        let reach = DVec3::new(angle.cos() * 1.7, 1.2 + random.next(), angle.sin() * 1.7);
        append(&mut bark, &limb(base, base + reach, [0.09, 0.03], 10));
    }
    let mut leaves = TriangleMesh::default();
    for _ in 0..1200 {
        // A point in the crown's ellipsoid, pushed towards its surface.
        let direction = DVec3::new(
            random.next() * 2.0 - 1.0,
            random.next() * 2.0 - 1.0,
            random.next() * 2.0 - 1.0,
        )
        .normalize_or(DVec3::Y);
        let depth = 0.55 + 0.45 * random.next().sqrt();
        let centre = crown + direction * depth * DVec3::new(2.3, 1.7, 2.3);
        let angle = random.next() * std::f64::consts::TAU;
        let size = 0.28 + random.next() * 0.12;
        let across = DVec3::new(angle.cos(), 0.0, angle.sin()) * size;
        let up = DVec3::new(random.next() - 0.5, 0.8, random.next() - 0.5).normalize() * size;
        // Crown normals: out from the middle of the crown, which is how a
        // tree of cards is lit as one mass rather than as confetti.
        let normal = ((centre - crown).normalize_or(DVec3::Y) * 0.8
            + across.cross(up).normalize() * 0.2)
            .normalize();
        let first = u32::try_from(leaves.positions.len()).expect("a small mesh");
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            leaves.positions.push(centre + across * a + up * b);
            leaves.normals.push(normal);
            leaves
                .uvs
                .push([f64::midpoint(a, 1.0), f64::midpoint(1.0, -b)]);
        }
        leaves
            .indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    (bark, leaves)
}

/// Three leaves on one card, each an ellipse around its own midrib, on
/// transparent black.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "texel coordinates of a small map, and colours clamped into bytes"
)]
fn leaf_map() -> Rgba8 {
    let size = MAP as usize;
    let mut texels = vec![0_u8; size * size * 4];
    let leaves = [
        ([0.5, 0.55], 0.0_f32, 0.42),
        ([0.3, 0.45], -0.7, 0.3),
        ([0.7, 0.42], 0.75, 0.32),
    ];
    for y in 0..size {
        for x in 0..size {
            let texel = [
                (x as f32 + 0.5) / size as f32,
                (y as f32 + 0.5) / size as f32,
            ];
            for (index, (centre, tilt, length)) in leaves.iter().enumerate() {
                let (sin, cos) = tilt.sin_cos();
                let offset = [texel[0] - centre[0], texel[1] - centre[1]];
                // Along the midrib, and across it.
                let along = offset[0] * sin - offset[1] * cos;
                let across = offset[0] * cos + offset[1] * sin;
                let reach = along / length;
                let half_width = 0.4 * length * (1.0 - reach * reach).max(0.0).sqrt();
                if reach.abs() >= 1.0 || across.abs() > half_width {
                    continue;
                }
                let rib = (across.abs() / 0.012).min(1.0);
                let shade = 0.75 + 0.25 * rib + 0.08 * index as f32;
                let at = (y * size + x) * 4;
                let colour = [0.16 * shade, 0.42 * shade, 0.1 * shade];
                for (lane, value) in colour.into_iter().enumerate() {
                    texels[at + lane] = (value.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                }
                texels[at + 3] = 255;
            }
        }
    }
    Rgba8 {
        width: MAP,
        height: MAP,
        texels,
    }
}

/// Vertical furrows of brown.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "texel coordinates of a small map, and colours clamped into bytes"
)]
fn bark_map() -> Rgba8 {
    let size = MAP as usize;
    let mut texels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32 * std::f32::consts::TAU;
            let v = y as f32 / size as f32 * std::f32::consts::TAU;
            let furrow = 0.5 + 0.5 * (u * 6.0 + (v * 2.0).sin() * 0.8).sin();
            let shade = 0.55 + 0.45 * furrow;
            for base in [0.3_f32, 0.2, 0.13] {
                texels.push(((base * shade).powf(1.0 / 2.2) * 255.0) as u8);
            }
            texels.push(255);
        }
    }
    Rgba8 {
        width: MAP,
        height: MAP,
        texels,
    }
}

/// A map as a repeating sRGB image for the real tree's materials.
fn image(map: &Rgba8) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: map.width,
            height: map.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        map.texels.clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        min_filter: ImageFilterMode::Linear,
        mag_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Bake the tree with the same maps, repeat, cut-out and sides its real
/// materials have, and write the atlas out as PNGs when asked.
fn impostor_of(
    bark: &TriangleMesh,
    leaves: &TriangleMesh,
    bark_map: &Rgba8,
    leaf_map: &Rgba8,
    dump: Option<&std::path::Path>,
) -> Result<ImpostorAtlas> {
    let bark_piece = PieceMaterial {
        base_color: bark_map.clone(),
        ..PieceMaterial::solid([1.0; 4])
    };
    let leaf_piece = PieceMaterial {
        base_color: leaf_map.clone(),
        alpha_cutoff: Some(0.5),
        double_sided: true,
        // `ashlar_bevy::mesh` gives the real cards tangents and they have no
        // normal map, so Bevy lights both sides with the crown normal.
        back_normal: BackNormal::Keep,
        ..PieceMaterial::solid([1.0; 4])
    };
    let started = std::time::Instant::now();
    let atlas = bake(&ImpostorRequest {
        pieces: &[
            ImpostorPiece {
                mesh: bark,
                material: &bark_piece,
            },
            ImpostorPiece {
                mesh: leaves,
                material: &leaf_piece,
            },
        ],
        frames: 12,
        frame_px: 256,
        hemispherical: true,
        threads: None,
        grade: None,
    })?;
    if let Some(directory) = dump {
        // Level 0 of both maps as PNGs, for looking at.
        std::fs::create_dir_all(directory)?;
        for (name, bytes) in [
            ("albedo", &atlas.albedo),
            ("normal-depth", &atlas.normal_depth),
        ] {
            image::save_buffer(
                directory.join(format!("{name}.png")),
                bytes,
                atlas.size(),
                atlas.size(),
                image::ExtendedColorType::Rgba8,
            )?;
        }
    }
    info!(
        "baked {} triangles into a {}-texel impostor in {:?}",
        (bark.indices.len() + leaves.indices.len()) / 3,
        atlas.size(),
        started.elapsed()
    );
    Ok(atlas)
}

/// The tree twice, its impostor twice.
fn setup(
    mut commands: Commands,
    options: Res<Options>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut impostors: ResMut<Assets<ImpostorMaterial>>,
) -> Result {
    let (bark, leaves) = tree();
    let bark_map = bark_map();
    let leaf_map = leaf_map();

    let atlas = impostor_of(
        &bark,
        &leaves,
        &bark_map,
        &leaf_map,
        options.atlas.as_deref(),
    )?;
    let maps = atlas.mips();

    let bark_material = standard.add(StandardMaterial {
        base_color_texture: Some(images.add(image(&bark_map))),
        perceptual_roughness: 0.9,
        reflectance: 0.3,
        ..default()
    });
    let leaf_material = standard.add(StandardMaterial {
        base_color_texture: Some(images.add(image(&leaf_map))),
        perceptual_roughness: 0.9,
        reflectance: 0.3,
        alpha_mode: AlphaMode::Mask(0.5),
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let bark_mesh = meshes.add(ashlar_bevy::mesh(&bark)?);
    let leaf_mesh = meshes.add(ashlar_bevy::mesh(&leaves)?);

    let pictures = impostor_images(atlas.size(), &maps.albedo.mips, &maps.normal_depth.mips);
    let mut material = impostor_material(
        &atlas.layout,
        images.add(pictures.albedo),
        images.add(pictures.normal_depth),
    );
    if !options.parallax {
        material.extension.uniform.shading.y = 0.0;
    }
    let impostor = impostors.add(material);
    let quad = meshes.add(impostor_quad(&atlas.layout));

    let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let (left, right) = match options.show {
        Show::Both => (Some(-3.2), Some(3.2)),
        Show::Mesh => (Some(0.0), None),
        Show::Impostor => (None, Some(0.0)),
    };
    for (z, rotation, scale) in [(0.0, Quat::IDENTITY, 1.0), (-7.0, turned, 0.8)] {
        if let Some(x) = left {
            commands
                .spawn((
                    Transform::from_xyz(x, 0.0, z)
                        .with_rotation(rotation)
                        .with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                ))
                .with_children(|tree| {
                    tree.spawn((
                        Mesh3d(bark_mesh.clone()),
                        MeshMaterial3d(bark_material.clone()),
                    ));
                    tree.spawn((
                        Mesh3d(leaf_mesh.clone()),
                        MeshMaterial3d(leaf_material.clone()),
                    ));
                });
        }
        if let Some(x) = right {
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(impostor.clone()),
                Transform::from_xyz(x, 0.0, z)
                    .with_rotation(rotation)
                    .with_scale(Vec3::splat(scale)),
            ));
        }
    }

    Ok(())
}

/// The ground, the sun and the camera.
fn stage(
    mut commands: Commands,
    options: Res<Options>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 60.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.33, 0.36, 0.28),
            perceptual_roughness: 1.0,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            shadow_maps_enabled: options.shadows,
            ..default()
        },
        Transform::from_xyz(8.0, 14.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight {
        brightness: 600.0,
        ..default()
    });
    let mut camera = commands.spawn((Camera3d::default(), orbit(&options, 0.0)));
    if options.taa {
        camera.insert((TemporalAntiAliasing::default(), Msaa::Off));
    }
    if options.prepass {
        camera.insert((DepthPrepass, NormalPrepass, MotionVectorPrepass));
    }
}

/// Where the camera stands, `spin` degrees round from its starting yaw.
fn orbit(options: &Options, spin: f32) -> Transform {
    let yaw = (options.yaw + spin).to_radians();
    let pitch = options.pitch.to_radians();
    let offset = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    Transform::from_translation(TARGET + offset * options.distance).looking_at(TARGET, Vec3::Y)
}

fn turn(
    options: Res<Options>,
    time: Res<Time>,
    mut cameras: Query<&mut Transform, With<Camera3d>>,
) {
    if !options.spin {
        return;
    }
    for mut transform in &mut cameras {
        *transform = orbit(&options, time.elapsed_secs() * 12.0);
    }
}

fn capture(mut commands: Commands, options: Res<Options>, mut frames: Local<u32>) {
    let Some(path) = options.screenshot.clone() else {
        return;
    };
    *frames += 1;
    if *frames == options.wait {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
}

fn main() {
    let options = options();
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "ashlar impostor".into(),
                    resolution: WindowResolution::new(1280, 720),
                    ..default()
                }),
                ..default()
            }),
            ImpostorPlugin,
        ))
        .insert_resource(options)
        .insert_resource(ClearColor(Color::srgb(0.62, 0.72, 0.84)))
        .add_systems(Startup, (setup, stage))
        .add_systems(Update, (turn, capture))
        .run();
}
