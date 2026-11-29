//! `SkyMaterial`: a painted sky on a dome round the camera.

use bevy::{
    asset::embedded_asset,
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

/// How far the dome is, metres. The projection has no far plane.
const RADIUS: f32 = 900.0;

/// Registers the sky material and its shader.
pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sky.wesl");
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default());
    }
}

/// A vertical gradient from a warm haze at the horizon to blue overhead, with
/// a few soft clouds. Unlit; it writes depth and normals like any surface, so
/// the frame pass draws a line where the land meets it.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct SkyMaterial {
    /// The colour overhead, linear.
    #[uniform(0)]
    pub zenith: Vec4,
    /// The colour at the horizon, linear.
    #[uniform(1)]
    pub horizon: Vec4,
    /// The clouds' lit colour, linear, and in w how much of the sky they cover.
    #[uniform(2)]
    pub cloud: Vec4,
}

impl Default for SkyMaterial {
    fn default() -> Self {
        Self {
            zenith: Vec4::new(0.06, 0.2, 0.8, 1.0),
            horizon: Vec4::new(0.62, 0.66, 0.66, 1.0),
            cloud: Vec4::new(1.0, 0.94, 0.84, 0.45),
        }
    }
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://painterly/sky.wesl".into()
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // The camera is inside.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The dome, as a child of `camera`.
pub fn spawn_dome(
    commands: &mut Commands,
    camera: Entity,
    meshes: &mut Assets<Mesh>,
    skies: &mut Assets<SkyMaterial>,
) {
    let dome = commands
        .spawn((
            Mesh3d(meshes.add(Sphere::new(RADIUS).mesh().uv(48, 24))),
            MeshMaterial3d(skies.add(SkyMaterial::default())),
            NotShadowCaster,
            NotShadowReceiver,
        ))
        .id();
    commands.entity(camera).add_child(dome);
}
