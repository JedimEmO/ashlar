//! Where the body is at the ends of the clips that open and close a stay, on the bodies the
//! content step cooked: where the hips are from the person's place where sitting down
//! ends, where the sit begins and where getting up begins, so a fade between two of them
//! that slides the hips shows as a number; and where each hand is in the frame it comes
//! lowest in picking a thing up and putting it down.
//!
//! ```text
//! cargo run --release -p ashlar-people-anim --example stay_ends -- \
//!     examples/integration-game/assets/people/*.body
//! ```
//!
//! Everything is in the person's own space, from the place their driver puts them: they
//! face `+Z` and their left is `+X`. Heights are from the ground under the feet.

#![allow(
    clippy::cast_precision_loss,
    clippy::format_push_string,
    clippy::too_many_lines,
    reason = "a probe that prints what it measures"
)]

use std::{env, fs};

use ashlar_people::{
    SocketId,
    cooked::{CookedBody, CookedClip},
};
use ashlar_people_anim::{Clip, Pose, Rig, Side};
use glam::{Quat, Vec3};

fn clip_of(clip: &CookedClip) -> Option<Clip> {
    let bones = usize::from(clip.bones).max(1);
    let frames = clip
        .rotations
        .chunks(bones)
        .zip(&clip.pelvis_offsets)
        .map(|(rotations, offset)| Pose {
            rotations: rotations.iter().copied().map(Quat::from_array).collect(),
            pelvis_offset: Vec3::from_array(*offset),
        })
        .collect();
    Clip::new(clip.name.clone(), frames, clip.speed, clip.looped)
}

/// The point between the ankles.
fn feet(rig: &Rig, pose: &Pose) -> Vec3 {
    let [left, right] = Side::BOTH.map(|side| pose.position(rig, rig.leg(side).end));
    (left + right) * 0.5
}

fn main() {
    println!(
        "body: hips (x z y) at sit-down's end, sit's start, get-up's start, and the feet \
         (x z) at each; hands at the lowest frame"
    );
    let (mut sums, mut bodies) = ([Vec3::ZERO; 2], 0.0_f32);
    for path in env::args().skip(1) {
        let body = CookedBody::from_bytes(&fs::read(&path).expect("read")).expect("a body");
        let name = std::path::Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_owned();
        let rig = Rig::from_cooked(&body.bones).expect("a rig");
        let clips: Vec<Clip> = body.clips.iter().filter_map(clip_of).collect();
        let clip = |name: &str| clips.iter().find(|clip| clip.name == name);
        // The ground is the lowest an ankle comes in the clip less the rig's ankle height.
        let ground = |clip: &Clip| {
            clip.frames()
                .iter()
                .map(|pose| feet(&rig, pose).y)
                .fold(f32::MAX, f32::min)
                - rig.ankle_height()
        };
        let hips = |clip: &Clip, pose: &Pose| {
            let at = pose.position(&rig, rig.pelvis);
            Vec3::new(at.x, at.y - ground(clip), at.z)
        };
        let mut line = format!("{name}:");
        for (clip_name, last) in [("sit-down", true), ("sit", false), ("get-up", false)] {
            if let Some(clip) = clip(clip_name) {
                let frames = clip.frames();
                let pose = if last {
                    &frames[frames.len() - 1]
                } else {
                    &frames[0]
                };
                let at = hips(clip, pose);
                let stand = feet(&rig, pose);
                line += &format!(
                    " {clip_name} {:+.3} {:+.3} {:.3} feet {:+.3} {:+.3}",
                    at.x, at.z, at.y, stand.x, stand.z
                );
            }
        }
        println!("{line}");
        for clip_name in ["pick-up", "put-down"] {
            let Some(clip) = clip(clip_name) else {
                continue;
            };
            let time = clip.lowest_hand(&rig);
            let pose = clip.sample(time);
            let floor = ground(clip);
            let mut line = format!("  {clip_name} lowest at {time:.2} s, grips:");
            // Where the grips of the right hand and the left are: each a socket on a bone.
            for (index, id) in [SocketId::HandGripR, SocketId::HandGripL]
                .into_iter()
                .enumerate()
            {
                let Some(socket) = body.sockets.iter().find(|socket| socket.id == Some(id)) else {
                    continue;
                };
                let bone = usize::from(socket.bone);
                let at = pose.position(&rig, bone)
                    + pose.world(&rig, bone) * Vec3::from_array(socket.translation);
                let at = Vec3::new(at.x, at.y - floor, at.z);
                line += &format!(" {:?} {:+.3} {:+.3} {:.3}", id, at.x, at.z, at.y);
                if clip_name == "put-down" {
                    sums[index] += at;
                }
            }
            if clip_name == "put-down" {
                bodies += 1.0;
            }
            println!("{line}");
        }
        // The work held in both hands: which hand is further from the chest, and how far
        // along the line from the near hand's grip through the far one's the ground is.
        for clip_name in ["hoe", "sweep", "chop", "hammer", "put-down"] {
            let Some(clip) = clip(clip_name) else {
                continue;
            };
            let [left, right] = clip.reaches(&rig);
            let far = clip.far_hand(&rig);
            let floor = ground(clip);
            let grip = |pose: &Pose, id: SocketId| {
                body.sockets
                    .iter()
                    .find(|socket| socket.id == Some(id))
                    .map(|socket| {
                        let bone = usize::from(socket.bone);
                        pose.position(&rig, bone)
                            + pose.world(&rig, bone) * Vec3::from_array(socket.translation)
                    })
            };
            let (near_id, far_id) = match far {
                Side::Right => (SocketId::HandGripL, SocketId::HandGripR),
                Side::Left => (SocketId::HandGripR, SocketId::HandGripL),
            };
            // How far past the near grip, along the handle, the ground is in each pose.
            let mut reach: Vec<f32> = clip
                .frames()
                .iter()
                .filter_map(|pose| {
                    let (near, far) = (grip(pose, near_id)?, grip(pose, far_id)?);
                    let along = (far - near).normalize_or_zero();
                    (along.y < -0.05).then(|| (near.y - floor) / -along.y)
                })
                .collect();
            // Where a head `r` metres past the near grip would be, over the clip: the mean
            // of how far it is off the ground either way, its lowest, and how often it is in
            // the ground.
            if matches!(clip_name, "hoe" | "sweep") {
                let mut line = format!(
                    "  {clip_name} head r m past the near grip (r: off mean / lowest / under):"
                );
                for r in [0.8_f32, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5] {
                    let tips: Vec<f32> = clip
                        .frames()
                        .iter()
                        .filter_map(|pose| {
                            let (near, far) = (grip(pose, near_id)?, grip(pose, far_id)?);
                            Some(near.y + (far - near).normalize_or_zero().y * r - floor)
                        })
                        .collect();
                    let count = tips.len().max(1) as f32;
                    let off = tips.iter().map(|tip| tip.abs()).sum::<f32>() / count;
                    let lowest = tips.iter().copied().fold(f32::MAX, f32::min);
                    let under = tips.iter().filter(|tip| **tip < 0.0).count() as f32 / count;
                    line += &format!(" {r:.1}: {off:.2}/{lowest:+.2}/{:.0}%", under * 100.0);
                }
                println!("{line}");
            }
            reach.sort_by(f32::total_cmp);
            let (nearest, middle) = (
                reach.first().copied().unwrap_or(f32::NAN),
                reach.get(reach.len() / 2).copied().unwrap_or(f32::NAN),
            );
            println!(
                "  {clip_name}: hands from the chest left {left:.3} right {right:.3}, far {far:?}; \
                 the ground {nearest:.2} m past the near grip at the nearest, {middle:.2} at the median, \
                 pointing down in {} of {} poses",
                reach.len(),
                clip.frames().len()
            );
        }
    }
    if bodies > 0.0 {
        let [right, left] = sums.map(|sum| sum / bodies);
        println!(
            "the mean of {bodies} bodies putting down: right grip {:+.3} {:+.3} {:.3}, left grip {:+.3} {:+.3} {:.3}",
            right.x, right.z, right.y, left.x, left.z, left.y
        );
    }
}
