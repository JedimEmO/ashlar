//! The photo studio the character stands in: a cove backdrop, three lights and the camera.

use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr},
    light::{
        CascadeShadowConfigBuilder, DirectionalLightShadowMap, GeneratedEnvironmentMapLight,
        NotShadowCaster, ShadowFilteringMethod,
    },
    mesh::{Indices, PrimitiveTopology},
    pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel},
    post_process::bloom::Bloom,
    prelude::*,
    render::view::Tonemapping,
    ui::IsDefaultUiCamera,
};

use ashlar_people_bevy::{STUDIO_FILL_DIRECTION, STUDIO_KEY_DIRECTION, STUDIO_RIM_DIRECTION};

use crate::OrbitCamera;

/// Vertical field of view of the studio lens. A long lens keeps a face in proportion.
pub(crate) const LENS_FOV: f32 = 0.42;

/// Adds the studio's render settings.
pub(crate) fn configure(app: &mut App) {
    app.insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.024)))
        // The environment map is the only ambient light.
        .insert_resource(GlobalAmbientLight {
            brightness: 0.0,
            ..default()
        })
        .insert_resource(DirectionalLightShadowMap { size: 4096 });
}

/// A floor that sweeps up into a wall with no visible corner, as in a photo studio.
fn cove_mesh() -> Mesh {
    const FLOOR_RADIUS: f32 = 6.0;
    const SWEEP_RADIUS: f32 = 3.0;
    const WALL_HEIGHT: f32 = 9.0;
    const SEGMENTS: usize = 96;

    // The profile from the centre of the floor to the top of the wall: (radius, height, shade).
    let mut profile: Vec<(f32, f32, f32)> = Vec::new();
    for i in 0..=12 {
        let r = FLOOR_RADIUS * i as f32 / 12.0;
        profile.push((r, 0.0, 1.0));
    }
    for i in 1..=16 {
        let a = std::f32::consts::FRAC_PI_2 * i as f32 / 16.0;
        profile.push((
            FLOOR_RADIUS + SWEEP_RADIUS * a.sin(),
            SWEEP_RADIUS * (1.0 - a.cos()),
            1.0,
        ));
    }
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        let y = SWEEP_RADIUS + (WALL_HEIGHT - SWEEP_RADIUS) * t;
        // The wall falls off into darkness above the set.
        profile.push((FLOOR_RADIUS + SWEEP_RADIUS, y, 1.0 - 0.85 * t));
    }

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut colors = Vec::new();
    let mut uvs = Vec::new();
    for (ring, &(r, y, shade)) in profile.iter().enumerate() {
        let before = profile[ring.saturating_sub(1)];
        let after = profile[(ring + 1).min(profile.len() - 1)];
        let slope = Vec2::new(after.0 - before.0, after.1 - before.1).normalize();
        // The inward-facing normal of the profile, turned around the vertical axis below.
        let normal_rz = Vec2::new(-slope.y, slope.x);
        for seg in 0..=SEGMENTS {
            let angle = std::f32::consts::TAU * seg as f32 / SEGMENTS as f32;
            let (sin, cos) = angle.sin_cos();
            positions.push([r * cos, y, r * sin]);
            normals.push([normal_rz.x * cos, normal_rz.y, normal_rz.x * sin]);
            colors.push([shade, shade, shade, 1.0]);
            uvs.push([
                seg as f32 / SEGMENTS as f32,
                ring as f32 / profile.len() as f32,
            ]);
        }
    }
    let mut indices = Vec::new();
    let stride = SEGMENTS as u32 + 1;
    for ring in 0..profile.len() as u32 - 1 {
        for seg in 0..SEGMENTS as u32 {
            let a = ring * stride + seg;
            let b = a + stride;
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

/// Key, fill and rim, aimed at `subject`.
fn spawn_lights(commands: &mut Commands, subject: Vec3) {
    // The lights sit where the environment map draws its panels, so a highlight
    // and the shading under it agree.
    // Key: high and to camera right, the only light that models the face.
    commands.spawn((
        Name::new("key_light"),
        DirectionalLight {
            illuminance: 3_400.0,
            color: Color::srgb(1.0, 0.955, 0.90),
            shadow_maps_enabled: true,

            shadow_depth_bias: 0.012,
            shadow_normal_bias: 0.6,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 2,
            minimum_distance: 0.2,
            first_cascade_far_bound: 3.5,
            maximum_distance: 16.0,
            ..default()
        }
        .build(),
        Transform::from_translation(subject + STUDIO_KEY_DIRECTION.normalize() * 5.0)
            .looking_at(subject, Vec3::Y),
    ));
    // Fill: low and cool from camera left, well under the key so shadows keep their shape.
    commands.spawn((
        Name::new("fill_light"),
        SpotLight {
            intensity: 30_000.0,
            color: Color::srgb(0.90, 0.94, 1.0),
            range: 12.0,
            radius: 0.5,
            outer_angle: 1.1,
            inner_angle: 0.7,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(subject + STUDIO_FILL_DIRECTION.normalize() * 4.2)
            .looking_at(subject, Vec3::Y),
    ));
    // Rim: behind and above, lifting hair and shoulders off the backdrop.
    commands.spawn((
        Name::new("rim_light"),
        SpotLight {
            intensity: 340_000.0,
            color: Color::srgb(1.0, 0.93, 0.84),
            range: 14.0,
            radius: 0.2,
            outer_angle: 1.0,
            inner_angle: 0.6,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_translation(subject + STUDIO_RIM_DIRECTION.normalize() * 4.2)
            .looking_at(subject, Vec3::Y),
    ));
}

/// Spawns the backdrop, the lights and the camera framed on a subject of `height_m`.
pub(crate) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    environment: Handle<Image>,
    height_m: f32,
) {
    commands.spawn((
        Name::new("studio_cove"),
        Mesh3d(meshes.add(cove_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.115, 0.118, 0.125),
            perceptual_roughness: 0.92,
            reflectance: 0.3,
            ..default()
        })),
        // The wall stands between the lights and the subject.
        NotShadowCaster,
    ));

    let subject = Vec3::new(0.0, height_m * 0.6, 0.0);

    spawn_lights(commands, subject);

    let orbit = OrbitCamera::full_body(height_m);
    commands.spawn((
        Name::new("studio_camera"),
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: LENS_FOV,
            near: 0.05,
            ..default()
        }),
        orbit.transform(),
        orbit,
        IsDefaultUiCamera,
        // Colour and exposure.
        (
            Hdr,
            Exposure { ev100: 9.7 },
            Tonemapping::TonyMcMapface,
            Bloom {
                intensity: 0.05,
                ..Bloom::NATURAL
            },
        ),
        // Edges and small-scale shadowing; both need MSAA off. Screen-space contact
        // shadows are left out: on a face they draw hard blocks under the brows.
        (
            Msaa::Off,
            TemporalAntiAliasing::default(),
            ShadowFilteringMethod::Temporal,
            ScreenSpaceAmbientOcclusion {
                quality_level: ScreenSpaceAmbientOcclusionQualityLevel::Ultra,
                radius: 0.35,
                ..default()
            },
        ),
        GeneratedEnvironmentMapLight {
            environment_map: environment,
            intensity: 150.0,
            ..default()
        },
    ));
}
