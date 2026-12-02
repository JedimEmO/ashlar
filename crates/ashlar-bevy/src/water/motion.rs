//! How the water's surface moved, written for a temporal resolve.
//!
//! [`WaterMaterial`](super::WaterMaterial) is drawn after the opaque scene
//! and takes no part in the prepass, so a pixel of water has the motion vector
//! of the bed under it. Bevy's TAA trusts its history most where nothing
//! moves: under a still camera it keeps 98.5 % of the last frame, and foam
//! that crosses four pixels a frame is drawn out into a streak down the
//! current.
//!
//! [`WaterPlugin`](super::WaterPlugin) therefore gives each water piece a
//! child in [`WaterMotionMaterial`], which draws the same mesh in the prepass
//! after everything opaque and writes the motion alone: no depth, no normal,
//! and nothing in the main pass. The resolve then takes the history of a
//! fragment from where its foam was. The children are hidden while no camera
//! has a [`MotionVectorPrepass`], so a game without a temporal resolve draws
//! none of them.

use bevy::asset::uuid::Uuid;
use bevy::{
    core_pipeline::prepass::MotionVectorPrepass,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{Material, MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::render_resource::{
        AsBindGroup, ColorWrites, CompareFunction, RenderPipelineDescriptor, ShaderType,
        SpecializedMeshPipelineError,
    },
    shader::{Shader, ShaderRef},
};

/// The shader's asset id.
const MOTION_SHADER: Uuid = Uuid::from_u128(0x2b7c_41de_83f0_4a6b_9c15_d0e2_57a8_6e31);

pub(super) fn shader_handle() -> Handle<Shader> {
    Handle::Uuid(MOTION_SHADER, std::marker::PhantomData)
}

/// The shader's text, every stage in one module.
pub const MOTION_WESL: &str = include_str!("motion.wesl");

/// On the child of a water piece that writes the water's motion vectors.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarWaterMotion;

/// The uniform of a [`WaterMotionMaterial`], `AshlarWaterMotion` in the
/// shader: where the flow field lies, as
/// [`WaterUniform`](super::WaterUniform) has it.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct WaterMotionUniform {
    /// `[field origin x, origin z, texels a metre, 1 when a field is bound]`.
    pub field: Vec4,
    /// `[field cols, rows, spare, spare]`.
    pub field_size: Vec4,
}

impl Default for WaterMotionUniform {
    /// No field bound.
    fn default() -> Self {
        Self {
            field: Vec4::ZERO,
            field_size: Vec4::ONE,
        }
    }
}

/// Writes how a water piece's surface moved into the motion vector prepass,
/// and draws nothing else.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct WaterMotionMaterial {
    /// Where the field lies.
    #[uniform(0)]
    pub uniform: WaterMotionUniform,
    /// The chunk's [`WaterField`](ashlar::water::WaterField), or one dry texel.
    #[texture(1)]
    #[sampler(2)]
    pub field: Handle<Image>,
}

impl Material for WaterMotionMaterial {
    fn vertex_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    /// Masked, because the prepass draws its masked meshes after its opaque
    /// ones. The bed is in the depth buffer by then, and nothing opaque comes
    /// after to write its own motion over the water's.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.5)
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let compact = layout.0.contains(crate::ATTRIBUTE_ASHLAR_FRAME)
            && layout.0.contains(crate::ATTRIBUTE_ASHLAR_SURFACE);
        descriptor.vertex.buffers = if compact {
            descriptor
                .vertex
                .shader_defs
                .push("WATER_COMPACT_VERTEX".into());
            vec![layout.0.get_layout(&[
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
                crate::ATTRIBUTE_ASHLAR_FRAME.at_shader_location(8),
                crate::ATTRIBUTE_ASHLAR_SURFACE.at_shader_location(9),
            ])?]
        } else {
            vec![layout.0.get_layout(&[
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            ])?]
        };
        let prepass = descriptor
            .vertex
            .shader_defs
            .iter()
            .any(|def| *def == "PREPASS_PIPELINE".into());
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            // The water reads the bed's depth behind itself.
            depth_stencil.depth_write_enabled = Some(false);
            if !prepass {
                depth_stencil.depth_compare = Some(CompareFunction::Never);
            }
        }
        if let Some(fragment) = descriptor.fragment.as_mut() {
            // Slot 1 of the prepass is the motion vectors. The normal in
            // slot 0 stays the bed's, and the main pass gets no colour.
            for (slot, target) in fragment.targets.iter_mut().enumerate() {
                if let Some(target) = target
                    && !(prepass && slot == 1)
                {
                    target.write_mask = ColorWrites::empty();
                }
            }
        }
        Ok(())
    }
}

/// Shows the motion children while some camera has a motion vector prepass
/// and hides them while none has.
pub(super) fn show_water_motion(
    cameras: Query<(), (With<Camera3d>, With<MotionVectorPrepass>)>,
    mut children: Query<&mut Visibility, With<AshlarWaterMotion>>,
) {
    let visibility = if cameras.is_empty() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut child in &mut children {
        child.set_if_neq(visibility);
    }
}
