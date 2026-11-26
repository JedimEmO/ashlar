//! The opt-in camera: a camera the scene puts where its shots are, and puts back after.

use bevy::prelude::*;

use crate::SceneView;

/// On a camera a scene drives: while a scene with shots plays, the camera is put where
/// the shot has it, with the shot's field of view, after the game's own systems have
/// moved it; when the scene is over its field of view is put back, and its place too if
/// `restore` says so.
///
/// It does not change how people are drawn: a camera that is also the
/// [`PeopleView`](ashlar_people_bevy::PeopleView) gives a close-up the street detail its
/// distance asks for.
#[derive(Component, Clone, Copy, Debug)]
pub struct SceneCamera {
    /// Whether the camera's transform is put back at the end, for a game that does not
    /// move its camera each frame itself.
    pub restore: bool,
}

impl Default for SceneCamera {
    fn default() -> Self {
        Self { restore: true }
    }
}

/// How a camera stood before a scene took it.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Before {
    transform: Transform,
    fov: Option<f32>,
}

/// Puts each [`SceneCamera`] where [`SceneView`] says, or back where it was.
pub(crate) fn drive_scene_cameras(
    view: Res<SceneView>,
    mut cameras: Query<(
        Entity,
        &SceneCamera,
        &mut Transform,
        &mut Projection,
        Option<&Before>,
    )>,
    mut commands: Commands,
) {
    for (entity, camera, mut transform, mut projection, before) in &mut cameras {
        match (view.0, before) {
            (Some(view), _) => {
                if before.is_none() {
                    let fov = match &*projection {
                        Projection::Perspective(perspective) => Some(perspective.fov),
                        _ => None,
                    };
                    commands.entity(entity).insert(Before {
                        transform: *transform,
                        fov,
                    });
                }
                *transform = Transform::from_translation(view.eye).looking_at(view.target, Vec3::Y);
                if let Projection::Perspective(perspective) = &mut *projection {
                    perspective.fov = view.fov;
                }
            }
            (None, Some(before)) => {
                if camera.restore {
                    *transform = before.transform;
                }
                if let (Projection::Perspective(perspective), Some(fov)) =
                    (&mut *projection, before.fov)
                {
                    perspective.fov = fov;
                }
                commands.entity(entity).remove::<Before>();
            }
            (None, None) => {}
        }
    }
}
