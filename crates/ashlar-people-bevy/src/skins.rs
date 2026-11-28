//! A skin drawn for the first time moves with its joints from its first frame.
//!
//! Bevy keeps the joint matrices of each skin of the frame before beside this frame's,
//! to draw the motion of a skinned mesh from. A skin that has just become visible is given
//! a place in those buffers, and last frame's matrices at that place are another skin's,
//! or none. For its first frame it moves from wherever those put it, and a temporal
//! resolve reprojects what it saw last frame from there: a garment put on, a head changed
//! for a close-up or a person come into view was drawn dark for that frame. The matrices
//! of the frame before are written here, as this frame's, for each skin new to its place.

use bevy::{
    mesh::skinning::SkinnedMesh,
    pbr::{SkinUniforms, prepare_skins},
    platform::collections::HashMap,
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderSystems, renderer::RenderQueue,
        sync_world::MainEntity,
    },
};

/// Writes the previous frame's joints of a skin new to its place in Bevy's buffers.
#[derive(Default)]
pub struct FirstFrameSkinsPlugin;

impl Plugin for FirstFrameSkinsPlugin {
    fn build(&self, app: &mut App) {
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render
            .init_resource::<SkinJoints>()
            .add_systems(ExtractSchedule, count_joints)
            .add_systems(
                Render,
                settle_new_skins
                    .in_set(RenderSystems::PrepareResources)
                    .after(prepare_skins),
            );
    }
}

/// How many joints each skinned mesh has, by its entity in the main world.
#[derive(Resource, Default)]
struct SkinJoints(HashMap<MainEntity, usize>);

fn count_joints(mut joints: ResMut<SkinJoints>, skins: Extract<Query<(Entity, &SkinnedMesh)>>) {
    joints.0.clear();
    for (entity, skin) in &skins {
        joints.0.insert(MainEntity::from(entity), skin.joints.len());
    }
}

/// The bytes of `matrices`, as the GPU holds them.
fn bytes(matrices: &[Mat4]) -> Vec<u8> {
    matrices
        .iter()
        .flat_map(Mat4::to_cols_array)
        .flat_map(f32::to_ne_bytes)
        .collect()
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn settle_new_skins(
    uniforms: Res<SkinUniforms>,
    queue: Res<RenderQueue>,
    joints: Res<SkinJoints>,
    mut placed: Local<HashMap<MainEntity, u32>>,
) {
    let mut now = HashMap::default();
    for skin in uniforms.all_skins() {
        let Some(at) = uniforms.skin_index(*skin) else {
            continue;
        };
        now.insert(*skin, at);
        if placed.get(skin) == Some(&at) {
            continue;
        }
        let count = joints.0.get(skin).copied().unwrap_or(0);
        let start = at as usize;
        let Some(matrices) = uniforms.current_staging_buffer.get(start..start + count) else {
            continue;
        };
        let offset = (start * size_of::<Mat4>()) as u64;
        queue.write_buffer(&uniforms.prev_buffer, offset, &bytes(matrices));
    }
    *placed = now;
}
