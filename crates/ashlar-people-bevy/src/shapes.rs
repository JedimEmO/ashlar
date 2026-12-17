//! A mesh with shapes is drawn into the motion vectors with the shapes it had the frame
//! before.
//!
//! Bevy makes a mesh's pipelines the first frame a camera sees it, and makes them again
//! only when its mesh or its material changes. Whether the motion vectors are drawn from
//! last frame's shape weights is part of the pipeline, and on a mesh's first frame Bevy
//! holds no weights from the frame before. The pipeline is then made without them and
//! stays so: every vertex is taken to have come from where the mesh rests with no shape
//! on it, and a temporal resolve smears whatever a shape holds away from rest, a lowered
//! lid and the lashes on it, the corner of a mouth that smiles. A mesh whose textures
//! arrive a frame late has its pipelines made twice, the second time rightly, so a face
//! was smeared in some runs and sharp in others.
//!
//! A shaped mesh is marked as changed here once, the second frame in a row it is in some
//! view, when Bevy holds its weights of the frame before. A mesh no view saw for a frame
//! starts over, because Bevy has let its weights go.

use bevy::{
    camera::visibility::VisibilitySystems, ecs::entity::EntityHashMap,
    mesh::morph::MeshMorphWeights, prelude::*,
};

/// The frame in view on which Bevy holds a mesh's shape weights of the frame before.
const KNOWN: u8 = 2;

/// Has the pipelines of every mesh with shapes made again once Bevy holds its weights of
/// the frame before.
#[derive(Default)]
pub struct LastFrameShapesPlugin;

impl Plugin for LastFrameShapesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            remake_shaped.after(VisibilitySystems::MarkNewlyHiddenEntitiesInvisible),
        );
    }
}

/// Counts the frames each shaped mesh has been in view, and marks its mesh as changed on
/// the frame Bevy can make its pipelines right.
fn remake_shaped(
    mut meshes: Query<(Entity, &ViewVisibility, &mut Mesh3d), With<MeshMorphWeights>>,
    mut frames: Local<EntityHashMap<u8>>,
) {
    frames.retain(|mesh, _| meshes.contains(*mesh));
    for (entity, visible, mut mesh) in &mut meshes {
        if !visible.get() {
            frames.remove(&entity);
            continue;
        }
        let seen = frames.entry(entity).or_insert(0);
        if *seen < KNOWN {
            *seen += 1;
            if *seen == KNOWN {
                mesh.set_changed();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{camera::visibility::SetViewVisibility, ecs::change_detection::Tick};

    /// An app with one shaped mesh in it, and the mesh.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(LastFrameShapesPlugin);
        let mesh = app
            .world_mut()
            .spawn((
                Mesh3d::default(),
                MeshMorphWeights::Value { weights: vec![0.0] },
                ViewVisibility::default(),
            ))
            .id();
        (app, mesh)
    }

    /// Shows or hides the mesh, as the visibility check does before `remake_shaped` runs.
    fn show(app: &mut App, mesh: Entity, visible: bool) {
        let mut entity = app.world_mut().entity_mut(mesh);
        let mut seen = entity.get_mut::<ViewVisibility>().expect("a visibility");
        if visible {
            seen.set_visible();
        } else {
            *seen = ViewVisibility::HIDDEN;
        }
    }

    /// When the mesh was last marked as changed.
    fn changed(app: &App, mesh: Entity) -> Tick {
        app.world()
            .entity(mesh)
            .get_ref::<Mesh3d>()
            .expect("a mesh")
            .last_changed()
    }

    #[test]
    fn a_shaped_mesh_is_remade_once_on_its_second_frame_in_view() {
        let (mut app, mesh) = app();
        let spawned = changed(&app, mesh);

        show(&mut app, mesh, true);
        app.update();
        assert_eq!(changed(&app, mesh), spawned, "the first frame is too early");

        app.update();
        let remade = changed(&app, mesh);
        assert_ne!(remade, spawned, "the second frame marks it");

        app.update();
        app.update();
        assert_eq!(changed(&app, mesh), remade, "and no frame after it does");
    }

    #[test]
    fn a_mesh_out_of_every_view_for_a_frame_starts_over() {
        let (mut app, mesh) = app();
        show(&mut app, mesh, true);
        app.update();
        app.update();
        let remade = changed(&app, mesh);

        show(&mut app, mesh, false);
        app.update();
        show(&mut app, mesh, true);
        app.update();
        assert_eq!(
            changed(&app, mesh),
            remade,
            "one frame back in view is too early"
        );
        app.update();
        assert_ne!(changed(&app, mesh), remade, "the second marks it again");
    }
}
