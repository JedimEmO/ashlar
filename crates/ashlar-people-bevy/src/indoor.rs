//! Unified room bounce lighting for people, driven directly by `ashlar-bevy`'s
//! [`AshlarInteriorLight`].
//!
//! Reacts only when [`AshlarInteriorLight`] changes or a new material arrives
//! (`AssetEvent::Added`), eliminating per-frame full-store material scans, and stores
//! [`IndoorMaterial`] twins via [`Weak<StrongHandle>`] so unloaded materials are freed.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use ashlar_bevy::prelude::AshlarInteriorLight;
use bevy::{
    asset::StrongHandle,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
};

use crate::{
    ClothExtension, EyeExtension, HairExtension, IndoorExtension, IndoorMaterial, SkinExtension,
    dress::PersonPart,
};

/// A material extension that carries the room's bounce light inside its packed UBO.
trait Indoor: MaterialExtension {
    fn indoor(&mut self) -> &mut Vec4;
    fn indoor_now(&self) -> Vec4;
}

impl Indoor for SkinExtension {
    fn indoor(&mut self) -> &mut Vec4 {
        &mut self.uniform.indoor
    }
    fn indoor_now(&self) -> Vec4 {
        self.uniform.indoor
    }
}

impl Indoor for HairExtension {
    fn indoor(&mut self) -> &mut Vec4 {
        &mut self.uniform.indoor
    }
    fn indoor_now(&self) -> Vec4 {
        self.uniform.indoor
    }
}

impl Indoor for EyeExtension {
    fn indoor(&mut self) -> &mut Vec4 {
        &mut self.uniform.indoor
    }
    fn indoor_now(&self) -> Vec4 {
        self.uniform.indoor
    }
}

impl Indoor for ClothExtension {
    fn indoor(&mut self) -> &mut Vec4 {
        &mut self.uniform.indoor
    }
    fn indoor_now(&self) -> Vec4 {
        self.uniform.indoor
    }
}

impl Indoor for IndoorExtension {
    fn indoor(&mut self) -> &mut Vec4 {
        &mut self.uniform.indoor
    }
    fn indoor_now(&self) -> Vec4 {
        self.uniform.indoor
    }
}

fn bounce_uniform(light: &AshlarInteriorLight) -> Vec4 {
    let [r, g, b] = light.bounce.map(|lane| lane.max(0.0));
    Vec4::new(r, g, b, 0.0)
}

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
                .run_if(resource_exists::<AshlarInteriorLight>),
        );
    }
}

/// Writes [`AshlarInteriorLight`] into materials of type `E` ONLY when the resource
/// changed or a brand-new material asset was added (`AssetEvent::Added`).
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn write<E: Indoor>(
    light: Res<AshlarInteriorLight>,
    mut events: MessageReader<AssetEvent<ExtendedMaterial<StandardMaterial, E>>>,
    mut materials: ResMut<Assets<ExtendedMaterial<StandardMaterial, E>>>,
) {
    let wanted = bounce_uniform(&light);
    if light.is_changed() {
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
            && let Some(material) = materials.get(*id)
            && material.extension.indoor_now() != wanted
            && let Some(mut material) = materials.get_mut(*id)
        {
            *material.extension.indoor() = wanted;
        }
    }
}

/// Weak-handle cache of [`IndoorMaterial`] twins created for plain `StandardMaterial` parts,
/// so despawned garments/people release GPU materials instead of leaking forever.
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
/// [`IndoorMaterial`] twin of its standard material when [`AshlarInteriorLight`] is active.
#[allow(
    clippy::needless_pass_by_value,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
fn twin_plain_parts(
    mut commands: Commands,
    light: Res<AshlarInteriorLight>,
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
    let wanted = bounce_uniform(&light);
    for (entity, material, name, part) in &parts {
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
            let mut ext = IndoorExtension::default();
            ext.uniform.indoor = wanted;
            let handle = indoor.add(ExtendedMaterial {
                base: base.clone(),
                extension: ext,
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
