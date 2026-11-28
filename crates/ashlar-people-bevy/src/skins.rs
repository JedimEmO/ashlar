//! Crowd-safe skin motion-vector preservation across first frames AND skin buffer slot shifts.
//!
//! Bevy stores previous-frame joint matrices alongside current-frame matrices in a packed
//! GPU buffer (`SkinUniforms`). When a skin spawns or becomes visible for the first time,
//! its previous-frame slot contains stale matrices from another entity (causing a dark TAA
//! reprojection flash). Equally, when ANOTHER entity despawns or hides in a crowd, Bevy
//! compacts slots so existing moving skins shift indices — writing `current` into `prev`
//! on a slot shift would zero their motion vector and cause a 1-frame TAA smear!
//!
//! This plugin caches each active skin's last uploaded matrices by [`MainEntity`]:
//! - Brand-new skin → seeds `prev_buffer` with `current` (zero false motion on frame 1).
//! - Existing skin that shifted to a new slot → copies its **true previous-frame matrices**
//!   into the new slot of `prev_buffer` (preserving accurate TAA motion vectors!).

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

/// Preserves accurate previous-frame skin matrices on first-frame spawns and crowd slot shifts.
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

struct LastSkinState {
    slot: u32,
    matrices: Vec<Mat4>,
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn settle_new_skins(
    uniforms: Res<SkinUniforms>,
    queue: Res<RenderQueue>,
    joints: Res<SkinJoints>,
    mut placed: Local<HashMap<MainEntity, LastSkinState>>,
) {
    let mut now = HashMap::with_capacity(placed.len());
    for skin in uniforms.all_skins() {
        let Some(at) = uniforms.skin_index(*skin) else {
            continue;
        };
        let count = joints.0.get(skin).copied().unwrap_or(0);
        let start = at as usize;
        let Some(current) = uniforms.current_staging_buffer.get(start..start + count) else {
            continue;
        };
        match placed.remove(skin) {
            Some(mut prev) if prev.slot == at => {
                // Same slot as last frame: Bevy's own buffer swap already preserved `prev`.
                prev.matrices.clear();
                prev.matrices.extend_from_slice(current);
                now.insert(*skin, prev);
            }
            Some(mut prev) => {
                // Slot shifted because another crowd member spawned/despawned!
                // Write this skin's TRUE previous-frame matrices to its new `prev_buffer` slot.
                let offset = (start * size_of::<Mat4>()) as u64;
                let source = if prev.matrices.len() == count {
                    &prev.matrices[..]
                } else {
                    current
                };
                queue.write_buffer(&uniforms.prev_buffer, offset, &bytes(source));
                prev.slot = at;
                prev.matrices.clear();
                prev.matrices.extend_from_slice(current);
                now.insert(*skin, prev);
            }
            None => {
                // Brand-new skin on its first visible frame: seed `prev` with `current`.
                let offset = (start * size_of::<Mat4>()) as u64;
                queue.write_buffer(&uniforms.prev_buffer, offset, &bytes(current));
                now.insert(
                    *skin,
                    LastSkinState {
                        slot: at,
                        matrices: current.to_vec(),
                    },
                );
            }
        }
    }
    *placed = now;
}
