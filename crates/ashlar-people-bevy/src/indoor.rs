//! The light that has gone round a room, on the people in it.
//!
//! A game that lights its rooms with a bounce on its walls, as `ashlar-bevy`'s
//! `AshlarInteriorLight` does, leaves the people in those rooms with only the light of
//! their fixtures, and they draw darker than the walls beside them. [`PeopleIndoorLight`]
//! is the same light for people. While it is there every person's material is given it,
//! and their plain parts, a buckle, a boot, and their merged meshes further off, are drawn
//! in an [`IndoorMaterial`] twin of their standard one so they can have it too. Without it
//! nothing is touched, and people draw as they always did.

use std::collections::HashMap;

use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
};

use crate::{
    ClothExtension, EyeExtension, HairExtension, IndoorExtension, IndoorMaterial, SkinExtension,
    dress::PersonPart,
};

/// The light that has gone round the room people stand in: linear RGB, cd/m², on their
/// diffuse albedo under its occlusion, as the walls round them receive it. A game inserts
/// it where its people stand indoors and keeps it as its rooms' light; zero adds nothing.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct PeopleIndoorLight {
    /// The light, linear RGB, cd/m².
    pub bounce: [f32; 3],
}

impl PeopleIndoorLight {
    fn uniform(self) -> Vec4 {
        let [r, g, b] = self.bounce.map(|lane| lane.max(0.0));
        Vec4::new(r, g, b, 0.0)
    }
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
                &mut self.indoor
            }
            fn indoor_now(&self) -> Vec4 {
                self.indoor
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
        app.init_resource::<Twins>().add_systems(
            PostUpdate,
            (
                twin_plain_parts,
                write::<SkinExtension>,
                write::<HairExtension>,
                write::<EyeExtension>,
                write::<ClothExtension>,
                write::<IndoorExtension>,
            )
                .chain()
                .run_if(resource_exists::<PeopleIndoorLight>),
        );
    }
}

/// Writes the light into every material of one kind whose value differs. Only those are
/// touched, since a touched material is prepared again on the GPU.
fn write<E: Indoor>(
    light: Res<PeopleIndoorLight>,
    mut materials: ResMut<Assets<ExtendedMaterial<StandardMaterial, E>>>,
) {
    let wanted = light.uniform();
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
}

/// The [`IndoorMaterial`] made for each standard material of a person's.
#[derive(Resource, Default)]
struct Twins(HashMap<AssetId<StandardMaterial>, Handle<IndoorMaterial>>);

/// Draws each plain part of a person, and each of their merged meshes, in an
/// [`IndoorMaterial`] twin of its standard material.
#[allow(
    clippy::needless_pass_by_value,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
fn twin_plain_parts(
    mut commands: Commands,
    parts: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            Option<&Name>,
            Has<PersonPart>,
        ),
        Changed<MeshMaterial3d<StandardMaterial>>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut indoor: ResMut<Assets<IndoorMaterial>>,
    mut twins: ResMut<Twins>,
) {
    for (entity, material, name, part) in &parts {
        let merged = name.is_some_and(|name| name.as_str().starts_with("far:"));
        if !part && !merged {
            continue;
        }
        let Some(base) = standard.get(&material.0) else {
            continue;
        };
        let twin = twins
            .0
            .entry(material.0.id())
            .or_insert_with(|| {
                indoor.add(ExtendedMaterial {
                    base: base.clone(),
                    extension: IndoorExtension::default(),
                })
            })
            .clone();
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(twin));
    }
}
