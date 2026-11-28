//! Takes from the motion model, retargeted onto whoever is in the studio.
//!
//! `assets/people/motion` holds each take as an `.npz` file and a `.json` sidecar that names
//! the clip, the slice to keep, optional source take (`from`), and optional predecessor
//! (`follows`) whose end pose shifts this clip seamlessly.

use std::{fs, path::Path};

use ashlar_people_bevy::{
    PersonAnimation, PersonClips, PersonRig,
    anim::{ClipSet, Motion, Retarget, Take, following, retarget},
};
use bevy::prelude::*;

/// Where the takes are, from the workspace root.
const MOTION_DIR: &str = "assets/people/motion";

/// Every take the studio found, with its resolved [`Retarget`] settings and decoded motion.
#[derive(Resource, Default)]
pub(crate) struct Takes(Vec<(String, Retarget, Motion)>);

/// A clip the command line asked for, and the moment of it to hold.
#[derive(Resource, Clone, Debug)]
pub(crate) struct ClipOverride {
    pub(crate) name: String,
    /// Seconds into the clip to hold still at. `None` plays it.
    pub(crate) at: Option<f32>,
}

/// Reads every take in [`MOTION_DIR`], honouring both `take.from` (shared source `.npz`)
/// and `take.follows` (pose-continuation shift chains).
pub(crate) fn load_takes(mut commands: Commands) {
    let Ok(entries) = fs::read_dir(MOTION_DIR) else {
        warn!("no takes: {MOTION_DIR} is not there");
        commands.insert_resource(Takes::default());
        return;
    };
    let mut sidecars: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    sidecars.sort();

    let mut raw: Vec<(String, Retarget, Motion, Option<String>)> = Vec::new();
    for sidecar in sidecars {
        match read_take(&sidecar) {
            Ok(item) => raw.push(item),
            Err(error) => warn!("take {} left out: {error}", sidecar.display()),
        }
    }

    // Resolve `follows` chains topologically so continuation takes (e.g. `sit` following
    // `sit-down`) align seamlessly with their predecessor's end pose.
    let mut placed: Vec<bool> = raw.iter().map(|(_, _, _, f)| f.is_none()).collect();
    while placed.contains(&false) {
        let mut moved = false;
        for index in 0..raw.len() {
            let Some(after) = raw[index].3.clone().filter(|_| !placed[index]) else {
                continue;
            };
            let Some(other) = raw.iter().position(|(name, ..)| *name == after) else {
                warn!(
                    "take `{}` follows missing `{after}`; leaving unshifted",
                    raw[index].0
                );
                placed[index] = true;
                moved = true;
                continue;
            };
            if !placed[other] {
                continue;
            }
            if let Some(shift) =
                following(&raw[index].2, &raw[index].1, &raw[other].2, &raw[other].1)
            {
                raw[index].1.shift = shift;
            }
            placed[index] = true;
            moved = true;
        }
        if !moved {
            warn!("cycle detected in motion `follows` metadata; leaving remaining takes unshifted");
            break;
        }
    }

    let takes: Vec<_> = raw
        .into_iter()
        .map(|(name, how, motion, _)| (name, how, motion))
        .collect();
    info!("{} takes from {MOTION_DIR}", takes.len());
    commands.insert_resource(Takes(takes));
}

fn read_take(sidecar: &Path) -> Result<(String, Retarget, Motion, Option<String>), String> {
    let stem = sidecar
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "invalid take filename".to_owned())?
        .to_owned();
    let text = fs::read_to_string(sidecar).map_err(|error| error.to_string())?;
    let take: Take = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let npz_path = match take.from.as_deref() {
        Some(source) => sidecar.with_file_name(format!("{source}.npz")),
        None => sidecar.with_extension("npz"),
    };
    let bytes = fs::read(&npz_path).map_err(|error| format!("{}: {error}", npz_path.display()))?;
    let motion = Motion::from_npz(&bytes).map_err(|error| error.to_string())?;
    let follows = take.follows.clone();
    Ok((stem, Retarget::from(&take), motion, follows))
}

/// Gives a newly spawned person every take, retargeted onto their own skeleton.
pub(crate) fn give_clips(
    mut commands: Commands,
    takes: Res<Takes>,
    people: Query<(Entity, &PersonRig), Added<PersonRig>>,
) {
    for (person, rig) in &people {
        let mut clips = ClipSet::default();
        for (_, how, motion) in &takes.0 {
            if let Some(clip) = retarget(motion, &rig.0, how) {
                clips.insert(clip);
            }
        }
        commands
            .entity(person)
            .insert(PersonClips::from_set(&clips));
    }
}

/// Holds everyone to the clip the command line asked for.
pub(crate) fn hold_override(
    chosen: Option<Res<ClipOverride>>,
    mut people: Query<&mut PersonAnimation>,
) {
    let Some(chosen) = chosen else {
        return;
    };
    for mut anim in &mut people {
        if anim.clip.as_deref() != Some(chosen.name.as_str()) {
            anim.clip = Some(chosen.name.clone());
        }
        if let Some(at) = chosen.at {
            anim.playing = false;
            anim.time = at;
        }
    }
}
