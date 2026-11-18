//! The doors and breakables of the scene on screen: a toggle for every hinge
//! and slider, a button for every element that breaks, and a burst that
//! throws a broken element's shards out and down to the ground.
//!
//! The plugin drives every joint and swaps the pieces on a break; this module
//! only asks it to. A game would put a physics body on each shard the moment
//! [`AshlarBroken`] names it. The demo has no physics engine, so the burst
//! stands in for one: each new shard moves 0.4 m out from its element's
//! centre and down to the ground over half a second, easing out, and stays
//! there.
//!
//! `doors=open|shut` and `break=all` in the query string set the joints and
//! break everything as a scene spawns, so a capture shows the scene in that
//! state. A capture's breaks settle at once instead of bursting.
use std::collections::{BTreeMap, BTreeSet};

use ashlar_bevy::prelude::{AshlarBreak, AshlarBreakables, AshlarJoint, AshlarJoints, AshlarShard};
use bevy::{ecs::system::SystemParam, prelude::*};
use bevy_egui::egui;

use crate::{Doors, scenes::SceneRoot};

/// How far a burst throws a shard out from its element's centre, in metres.
const THROW: f32 = 0.4;

/// How long a burst takes, in seconds.
const BURST: f32 = 0.5;

/// Registers the doors and breakables, starting each scene with its doors as
/// `doors` says and, with `break_all`, every breakable broken.
pub(crate) fn plugin(
    doors: Option<Doors>,
    break_all: bool,
) -> impl Fn(&mut App) + Send + Sync + 'static {
    move |app: &mut App| {
        app.insert_resource(Start { doors, break_all })
            .init_resource::<Settle>()
            .add_systems(Update, (start, burst, fly).chain());
    }
}

/// What the options ask of a scene as it spawns.
#[derive(Resource, Clone, Copy, Debug)]
struct Start {
    doors: Option<Doors>,
    break_all: bool,
}

/// Elements whose shards go straight to where a burst would leave them: the
/// ones the start broke, so a capture shows them settled.
#[derive(Resource, Default)]
struct Settle(BTreeSet<(Entity, String)>);

/// A shard on its way from where it broke off to where it lands.
#[derive(Component)]
struct Burst {
    from: Vec3,
    to: Vec3,
    elapsed: f32,
}

/// Set the doors and break everything as the options say, once a scene's
/// joints and breakables arrive. A reload arrives again and is set again.
fn start(
    start: Res<Start>,
    mut settle: ResMut<Settle>,
    roots: Query<(Entity, &AshlarJoints, &AshlarBreakables), Added<AshlarJoints>>,
    mut joints: Query<&mut AshlarJoint>,
    mut breaks: MessageWriter<AshlarBreak>,
) {
    for (building, index, breakables) in &roots {
        if let Some(doors) = start.doors {
            for (_, entity) in index.iter() {
                let Ok(mut joint) = joints.get_mut(entity) else {
                    continue;
                };
                if !joint.kind.shuts() {
                    continue;
                }
                match doors {
                    Doors::Open => joint.open(),
                    Doors::Shut => joint.close(),
                }
                // Stand it there now rather than swing it.
                joint.position = joint.target;
            }
        }
        if start.break_all {
            for element in &breakables.intact {
                settle.0.insert((building, element.clone()));
                breaks.write(AshlarBreak {
                    building,
                    element: element.clone(),
                });
            }
        }
    }
}

/// Give every shard that just broke off a burst: out from the centre of the
/// element it came from, and down until its lowest hull point is on the
/// ground, which is the building's `y = 0`.
fn burst(
    mut commands: Commands,
    mut settle: ResMut<Settle>,
    mut shards: Query<(Entity, &AshlarShard, &ChildOf, &mut Transform), Added<AshlarShard>>,
) {
    // The element's centre is the volume-weighted mean of its shards'
    // centroids, which is where each shard's origin stands.
    let mut centres: BTreeMap<(Entity, &str), (Vec3, f32)> = BTreeMap::new();
    for (_, shard, parent, transform) in &shards {
        let entry = centres
            .entry((parent.parent(), shard.element.as_str()))
            .or_default();
        entry.0 += transform.translation * shard.volume;
        entry.1 += shard.volume;
    }
    let centres: BTreeMap<(Entity, String), Vec3> = centres
        .into_iter()
        .map(|((building, element), (sum, volume))| {
            (
                (building, element.to_owned()),
                sum / volume.max(f32::EPSILON),
            )
        })
        .collect();
    for (entity, shard, parent, mut transform) in &mut shards {
        let key = (parent.parent(), shard.element.clone());
        let centre = centres.get(&key).copied().unwrap_or(transform.translation);
        let from = transform.translation;
        let mut out = from - centre;
        out.y = 0.0;
        let out = out.try_normalize().unwrap_or(Vec3::X) * THROW;
        let lowest = shard
            .hull
            .iter()
            .map(|point| (transform.rotation * *point).y)
            .fold(f32::INFINITY, f32::min);
        let lowest = if lowest.is_finite() { lowest } else { 0.0 };
        let to = Vec3::new(from.x + out.x, -lowest, from.z + out.z);
        if settle.0.contains(&key) {
            transform.translation = to;
        } else {
            commands.entity(entity).insert(Burst {
                from,
                to,
                elapsed: 0.0,
            });
        }
    }
    // A capture's breaks have landed; the next break of the same element is
    // a visitor's.
    if !shards.is_empty() {
        settle.0.retain(|key| !centres.contains_key(key));
    }
}

/// Move every bursting shard along its way, easing out, and stop it where it
/// lands.
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    mut shards: Query<(Entity, &mut Burst, &mut Transform)>,
) {
    for (entity, mut burst, mut transform) in &mut shards {
        burst.elapsed += time.delta_secs();
        let t = (burst.elapsed / BURST).min(1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        transform.translation = burst.from.lerp(burst.to, eased);
        if t >= 1.0 {
            commands.entity(entity).remove::<Burst>();
        }
    }
}

/// What the panel's section reads and writes.
#[derive(SystemParam)]
pub(crate) struct Articulated<'w, 's> {
    roots:
        Query<'w, 's, (Entity, &'static AshlarJoints, &'static AshlarBreakables), With<SceneRoot>>,
    joints: Query<'w, 's, &'static mut AshlarJoint>,
    breaks: MessageWriter<'w, AshlarBreak>,
}

/// The "Doors and breakables" section of the panel: every hinge and slider
/// with a toggle, and every breakable element with a button. Draws nothing
/// for a scene with neither.
pub(crate) fn section(ui: &mut egui::Ui, articulated: &mut Articulated) {
    let Ok((building, index, breakables)) = articulated.roots.single() else {
        return;
    };
    let doors: Vec<(String, Entity)> = index
        .iter()
        .filter(|(_, entity)| {
            articulated
                .joints
                .get(*entity)
                .is_ok_and(|joint| joint.kind.shuts())
        })
        .map(|(id, entity)| (id.to_owned(), entity))
        .collect();
    let intact: Vec<String> = breakables.intact.iter().cloned().collect();
    let broken = breakables.broken.len();
    if doors.is_empty() && intact.is_empty() && broken == 0 {
        return;
    }
    crate::ui::heading(ui, "DOORS AND BREAKABLES");
    if !doors.is_empty() {
        ui.horizontal(|ui| {
            for (label, open) in [("Open all", true), ("Shut all", false)] {
                if ui.button(label).clicked() {
                    for (_, entity) in &doors {
                        if let Ok(mut joint) = articulated.joints.get_mut(*entity) {
                            if open {
                                joint.open();
                            } else {
                                joint.close();
                            }
                        }
                    }
                }
            }
        });
        for (id, entity) in &doors {
            let Ok(mut joint) = articulated.joints.get_mut(*entity) else {
                continue;
            };
            let mut open = joint.target != 0.0;
            if ui
                .checkbox(&mut open, id.as_str())
                .on_hover_text(if joint.is_shut() {
                    "Shut: it blocks the way and closes its doorway to the culler"
                } else {
                    "Open"
                })
                .changed()
            {
                joint.toggle();
            }
        }
    }
    if !intact.is_empty() || broken > 0 {
        ui.horizontal_wrapped(|ui| {
            for element in &intact {
                if ui
                    .button(format!("Break {element}"))
                    .on_hover_text("Swap its pieces for the shards the content step cut")
                    .clicked()
                {
                    articulated.breaks.write(AshlarBreak {
                        building,
                        element: element.clone(),
                    });
                }
            }
        });
        if broken > 0 {
            ui.label(
                egui::RichText::new(format!(
                    "{broken} broken; switch scenes and back to mend them."
                ))
                .small()
                .weak(),
            );
        }
    }
}
