//! The light that has gone round a room, on the people in it.
//!
//! A game that lights its rooms with a bounce on its walls, as `ashlar-bevy`'s
//! [`AshlarInteriorLight`] does, leaves the people in those rooms with only the light of
//! their fixtures, and they draw darker than the walls beside them. A wall takes the bounce
//! only as far as its baked sky visibility says it is indoors. People have no such bake, so
//! the game says how much of the bounce they take with [`PeopleInteriorLightShare`]: 1 where
//! its people stand indoors, 0 where they are out under the sky.
//!
//! While the share is above zero every person's material is given the bounce times the
//! share, and their plain parts, a buckle, a boot, and their merged meshes further off, are
//! drawn in an [`IndoorMaterial`] twin of their standard one so they can have it too. At
//! zero, the default, the materials carry no bounce and plain parts keep their standard
//! material; a part already drawn in a twin keeps it, with no bounce on it. Without an
//! [`AshlarInteriorLight`] nothing is touched.
//!
//! A material is written when the light or the share changes, and when it is added, in the
//! frame it is added, so it never draws a frame without the bounce.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use ashlar_bevy::prelude::AshlarInteriorLight;
use bevy::{
    asset::{AssetEventSystems, StrongHandle},
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
};

use crate::{
    ClothExtension, EyeExtension, HairExtension, IndoorExtension, IndoorMaterial, SkinExtension,
    dress::PersonPart,
};

/// How much of [`AshlarInteriorLight`]'s bounce people take, from 0 to 1.
///
/// 1 is the bounce as the walls indoors receive it, for a place where people stand in
/// rooms. 0, the default, is for people out under the sky, whose ambient is the sky's. A
/// game that has people both indoors and out sets it to what most of the people on screen
/// stand in. Values outside `0..=1` are clamped.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct PeopleInteriorLightShare(pub f32);

/// The bounce people's materials carry: the rooms' light times the share.
fn bounce_uniform(light: &AshlarInteriorLight, share: PeopleInteriorLightShare) -> Vec4 {
    let share = share.0.clamp(0.0, 1.0);
    let [r, g, b] = light.bounce.map(|lane| lane.max(0.0) * share);
    Vec4::new(r, g, b, 0.0)
}

/// A material extension that carries the room's light.
trait Indoor: MaterialExtension {
    fn indoor(&mut self) -> &mut Vec4;
    fn indoor_now(&self) -> Vec4;
}

macro_rules! indoor {
    ($($extension:ty),*) => {$(
        impl Indoor for $extension {
            fn indoor(&mut self) -> &mut Vec4 {
                &mut self.uniform.indoor
            }
            fn indoor_now(&self) -> Vec4 {
                self.uniform.indoor
            }
        }
    )*};
}
indoor!(
    SkinExtension,
    HairExtension,
    EyeExtension,
    ClothExtension,
    IndoorExtension
);

pub(crate) struct IndoorPlugin;

impl Plugin for IndoorPlugin {
    fn build(&self, app: &mut App) {
        // The twins are made before this frame's asset events are sent, so the render world
        // prepares them in the frame their parts switch to them. The writes come after, so
        // they see the materials added this frame.
        app.init_resource::<Twins>()
            .init_resource::<PeopleInteriorLightShare>()
            .add_systems(
                PostUpdate,
                (
                    twin_plain_parts.before(AssetEventSystems),
                    (
                        write::<SkinExtension>,
                        write::<HairExtension>,
                        write::<EyeExtension>,
                        write::<ClothExtension>,
                        write::<IndoorExtension>,
                    )
                        .after(AssetEventSystems),
                )
                    .run_if(resource_exists::<AshlarInteriorLight>),
            );
    }
}

/// Writes the bounce into the materials of one kind whose value differs: every one when
/// the light or the share changed, otherwise those added this frame. Only those are
/// touched, since a touched material is prepared again on the GPU.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn write<E: Indoor>(
    light: Res<AshlarInteriorLight>,
    share: Res<PeopleInteriorLightShare>,
    mut events: MessageReader<AssetEvent<ExtendedMaterial<StandardMaterial, E>>>,
    mut materials: ResMut<Assets<ExtendedMaterial<StandardMaterial, E>>>,
) {
    let wanted = bounce_uniform(&light, *share);
    if light.is_changed() || share.is_changed() {
        events.clear();
        let behind: Vec<_> = materials
            .iter()
            .filter(|(_, material)| material.extension.indoor_now() != wanted)
            .map(|(id, _)| id)
            .collect();
        for id in behind {
            if let Some(mut material) = materials.get_mut(id) {
                *material.extension.indoor() = wanted;
            }
        }
        return;
    }
    for event in events.read() {
        if let AssetEvent::Added { id } = event
            && materials
                .get(*id)
                .is_some_and(|material| material.extension.indoor_now() != wanted)
            && let Some(mut material) = materials.get_mut(*id)
        {
            *material.extension.indoor() = wanted;
        }
    }
}

/// The [`IndoorMaterial`] made for each standard material of a person's, held weakly so
/// a twin is freed with the last part drawn in it.
#[derive(Resource, Default)]
struct Twins(HashMap<AssetId<StandardMaterial>, Weak<StrongHandle>>);

impl Twins {
    fn get(&self, id: AssetId<StandardMaterial>) -> Option<Handle<IndoorMaterial>> {
        self.0.get(&id).and_then(Weak::upgrade).map(Handle::Strong)
    }

    fn insert(&mut self, id: AssetId<StandardMaterial>, handle: &Handle<IndoorMaterial>) {
        self.0.retain(|_, weak| weak.strong_count() > 0);
        if let Handle::Strong(strong) = handle {
            self.0.insert(id, Arc::downgrade(strong));
        }
    }
}

/// Draws each plain part of a person, and each of their merged meshes, in an
/// [`IndoorMaterial`] twin of its standard material while the share is above zero: the
/// parts whose material changed, and every part in the frame the share changes.
#[allow(
    clippy::needless_pass_by_value,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
fn twin_plain_parts(
    mut commands: Commands,
    light: Res<AshlarInteriorLight>,
    share: Res<PeopleInteriorLightShare>,
    parts: Query<(
        Entity,
        Ref<MeshMaterial3d<StandardMaterial>>,
        Option<&Name>,
        Has<PersonPart>,
    )>,
    standard: Res<Assets<StandardMaterial>>,
    mut indoor: ResMut<Assets<IndoorMaterial>>,
    mut twins: ResMut<Twins>,
) {
    if share.0 <= 0.0 {
        return;
    }
    let rescan = share.is_changed();
    let wanted = bounce_uniform(&light, *share);
    for (entity, material, name, part) in &parts {
        if !rescan && !material.is_changed() {
            continue;
        }
        let merged = name.is_some_and(|name| name.as_str().starts_with("far:"));
        if !part && !merged {
            continue;
        }
        let Some(base) = standard.get(&material.0) else {
            continue;
        };
        let twin = if let Some(existing) = twins.get(material.0.id()) {
            existing
        } else {
            let mut extension = IndoorExtension::default();
            extension.uniform.indoor = wanted;
            let handle = indoor.add(ExtendedMaterial {
                base: base.clone(),
                extension,
            });
            twins.insert(material.0.id(), &handle);
            handle
        };
        commands
            .entity(entity)
            .try_remove::<MeshMaterial3d<StandardMaterial>>()
            .try_insert(MeshMaterial3d(twin));
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]
mod tests {
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::{PartLevels, PersonLevel, SkinMaterial};

    const ROOMS: [f32; 3] = [32.0, 28.0, 24.0];

    /// The indoor systems on their own, over the assets they read and write.
    fn app(share: Option<f32>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<StandardMaterial>()
            .init_asset::<SkinMaterial>()
            .init_asset::<crate::HairMaterial>()
            .init_asset::<crate::EyeMaterial>()
            .init_asset::<crate::ClothMaterial>()
            .init_asset::<IndoorMaterial>()
            .insert_resource(AshlarInteriorLight {
                bounce: ROOMS,
                ..default()
            })
            .add_plugins(IndoorPlugin);
        if let Some(share) = share {
            app.insert_resource(PeopleInteriorLightShare(share));
        }
        app
    }

    fn skin(app: &mut App) -> Handle<SkinMaterial> {
        app.world_mut()
            .resource_mut::<Assets<SkinMaterial>>()
            .add(ExtendedMaterial {
                base: StandardMaterial::default(),
                extension: SkinExtension::new(Vec4::new(0.3, 0.8, 0.5, 1.0)),
            })
    }

    /// A plain part of a person: a buckle in a standard material.
    fn buckle(app: &mut App) -> Entity {
        let material = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        app.world_mut()
            .spawn((
                MeshMaterial3d(material),
                PersonPart {
                    triangles: 12,
                    levels: PartLevels::Near {
                        to: PersonLevel::Street,
                        reach: None,
                    },
                },
            ))
            .id()
    }

    fn bounce_of(app: &App, handle: &Handle<SkinMaterial>) -> Vec4 {
        app.world()
            .resource::<Assets<SkinMaterial>>()
            .get(handle)
            .unwrap()
            .extension
            .uniform
            .indoor
    }

    fn twin_of(app: &App, part: Entity) -> Option<Vec4> {
        let handle = app.world().get::<MeshMaterial3d<IndoorMaterial>>(part)?;
        Some(
            app.world()
                .resource::<Assets<IndoorMaterial>>()
                .get(&handle.0)
                .unwrap()
                .extension
                .uniform
                .indoor,
        )
    }

    #[test]
    fn out_of_doors_people_take_no_bounce_and_keep_their_standard_material() {
        for share in [None, Some(0.0)] {
            let mut app = app(share);
            let face = skin(&mut app);
            let part = buckle(&mut app);
            app.update();
            app.update();
            assert_eq!(bounce_of(&app, &face), Vec4::ZERO, "share {share:?}");
            assert!(
                app.world()
                    .get::<MeshMaterial3d<StandardMaterial>>(part)
                    .is_some()
                    && twin_of(&app, part).is_none(),
                "share {share:?}: a plain part was twinned out of doors"
            );
        }
    }

    #[test]
    fn indoors_people_take_the_bounce_in_the_frame_their_material_is_added() {
        let mut app = app(Some(1.0));
        app.update();
        let face = skin(&mut app);
        let part = buckle(&mut app);
        app.update();
        assert_eq!(bounce_of(&app, &face), Vec4::new(32.0, 28.0, 24.0, 0.0));
        assert_eq!(twin_of(&app, part), Some(Vec4::new(32.0, 28.0, 24.0, 0.0)));
        assert!(
            app.world()
                .get::<MeshMaterial3d<StandardMaterial>>(part)
                .is_none()
        );
    }

    /// A game's own material.
    #[derive(Asset, TypePath, bevy::render::render_resource::AsBindGroup, Clone, Debug)]
    struct Painted {
        #[uniform(0)]
        color: LinearRgba,
    }

    impl Material for Painted {}

    #[test]
    fn a_part_in_a_game_s_material_is_left_alone_indoors() {
        let mut app = app(Some(1.0));
        app.init_asset::<Painted>();
        let material = ashlar_bevy::CustomMaterial::new(
            app.world_mut()
                .resource_mut::<Assets<Painted>>()
                .add(Painted {
                    color: LinearRgba::RED,
                }),
        );
        let mut parts = Vec::new();
        {
            let world = app.world_mut();
            for name in ["coat_piece", "far:mid"] {
                let mut commands = world.commands();
                let mut entity = commands.spawn((
                    Name::new(name),
                    PersonPart {
                        triangles: 12,
                        levels: PartLevels::Mid,
                    },
                ));
                material.insert(&mut entity);
                parts.push(entity.id());
            }
            world.flush();
        }
        app.update();
        app.insert_resource(PeopleInteriorLightShare(0.5));
        app.update();
        app.update();
        for part in parts {
            let world = app.world();
            assert_eq!(
                world.get::<MeshMaterial3d<Painted>>(part).map(|m| m.0.id()),
                material.typed::<Painted>().map(|handle| handle.id()),
                "the game's material stays"
            );
            assert!(
                world
                    .get::<ashlar_bevy::AshlarCustomSurface>(part)
                    .is_some()
            );
            assert!(twin_of(&app, part).is_none(), "and is not twinned");
        }
    }

    #[test]
    fn the_share_scales_the_bounce_and_follows_the_game() {
        let mut app = app(Some(0.0));
        let face = skin(&mut app);
        let part = buckle(&mut app);
        app.update();
        assert_eq!(bounce_of(&app, &face), Vec4::ZERO);

        // The share rises after the people are dressed: every part already there is
        // twinned, and every material takes its part of the bounce.
        app.insert_resource(PeopleInteriorLightShare(0.5));
        app.update();
        app.update();
        assert_eq!(bounce_of(&app, &face), Vec4::new(16.0, 14.0, 12.0, 0.0));
        assert_eq!(twin_of(&app, part), Some(Vec4::new(16.0, 14.0, 12.0, 0.0)));

        app.insert_resource(PeopleInteriorLightShare(0.0));
        app.update();
        assert_eq!(bounce_of(&app, &face), Vec4::ZERO);
        assert_eq!(twin_of(&app, part), Some(Vec4::ZERO));
    }
}
