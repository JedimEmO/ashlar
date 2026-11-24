//! Takes from the motion model, retargeted onto whoever is in the studio.
//!
//! `assets/people/motion` holds each take as the `.npz` the model wrote and a `.json`
//! beside it that names the clip, the part of the take to keep and where it came from.

use std::{fs, path::Path};

use ashlar_people_bevy::{
    PersonClips, PersonRig, ProceduralTestAnim,
    anim::{ClipSet, Motion, Retarget, Take, retarget},
};
use bevy::prelude::*;

/// Where the takes are, from the workspace root.
const MOTION_DIR: &str = "assets/people/motion";

/// Every take the studio found, with what to make of it.
#[derive(Resource, Default)]
pub(crate) struct Takes(Vec<(Take, Motion)>);

/// A clip the command line asked for, and the moment of it to hold.
#[derive(Resource, Clone, Debug)]
pub(crate) struct ClipOverride {
    pub(crate) name: String,
    /// Seconds into the clip to hold still at. `None` plays it.
    pub(crate) at: Option<f32>,
}

impl ClipOverride {
    /// Reads `--clip NAME` and `--clip-time SECONDS`.
    pub(crate) fn from_args() -> Option<Self> {
        let args: Vec<String> = std::env::args().collect();
        let value = |flag: &str| {
            args.iter()
                .position(|arg| arg == flag)
                .and_then(|at| args.get(at + 1))
        };
        Some(Self {
            name: value("--clip")?.clone(),
            at: value("--clip-time").and_then(|seconds| seconds.parse().ok()),
        })
    }
}

/// Reads every take in [`MOTION_DIR`]. A take that does not read is reported and left out.
pub(crate) fn load_takes(mut commands: Commands) {
    let mut takes = Vec::new();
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
    for sidecar in sidecars {
        match read_take(&sidecar) {
            Ok(take) => takes.push(take),
            Err(error) => warn!("take {} left out: {error}", sidecar.display()),
        }
    }
    info!("{} takes from {MOTION_DIR}", takes.len());
    commands.insert_resource(Takes(takes));
}

fn read_take(sidecar: &Path) -> Result<(Take, Motion), String> {
    let text = fs::read_to_string(sidecar).map_err(|error| error.to_string())?;
    let take: Take = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let bytes = fs::read(sidecar.with_extension("npz")).map_err(|error| error.to_string())?;
    let motion = Motion::from_npz(&bytes).map_err(|error| error.to_string())?;
    Ok((take, motion))
}

/// Gives a newly spawned person every take, retargeted onto their own skeleton.
pub(crate) fn give_clips(
    mut commands: Commands,
    takes: Res<Takes>,
    people: Query<(Entity, &PersonRig), Added<PersonRig>>,
) {
    for (person, rig) in &people {
        let mut clips = ClipSet::default();
        for (take, motion) in &takes.0 {
            if let Some(clip) = retarget(motion, &rig.0, &Retarget::from(take)) {
                clips.insert(clip);
            }
        }
        commands.entity(person).insert(PersonClips(clips));
    }
}

/// Holds everyone to the clip the command line asked for.
pub(crate) fn hold_override(
    chosen: Option<Res<ClipOverride>>,
    mut people: Query<&mut ProceduralTestAnim>,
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
