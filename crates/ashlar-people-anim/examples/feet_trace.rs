//! Frame by frame, one walk's feet: how far down each is, whether the lock holds it, and
//! how far its ankle moves over the ground, with the lock and without.
//!
//! ```text
//! cargo run --release -p ashlar-people-anim --example feet_trace -- body.body stroll
//! ```

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::format_push_string,
    reason = "a probe that counts frames in floats and prints what it measures"
)]

use std::{env, fs};

use ashlar_people::cooked::CookedBody;
use ashlar_people_anim::{Clip, Contacts, FootLock, Pose, Rig, Side, feet};
use glam::{Quat, Vec3};

fn main() {
    let mut args = env::args().skip(1);
    let path = args.next().expect("a body");
    let name = args.next().unwrap_or_else(|| "walk".to_owned());
    let body = CookedBody::from_bytes(&fs::read(path).expect("read")).expect("a body");
    let rig = Rig::from_cooked(&body.bones).expect("a rig");
    let cooked = body
        .clips
        .iter()
        .find(|c| c.name == name)
        .expect("the clip");
    let bones = usize::from(cooked.bones);
    let frames = cooked
        .rotations
        .chunks(bones)
        .zip(&cooked.pelvis_offsets)
        .map(|(r, o)| Pose {
            rotations: r.iter().copied().map(Quat::from_array).collect(),
            pelvis_offset: Vec3::from_array(*o),
        })
        .collect();
    let clip = Clip::new(name, frames, cooked.speed, cooked.looped).expect("a clip");
    let contacts = Contacts::of(&rig, &clip);
    let mut lock = FootLock::default();
    let mut last: [Option<(Vec3, Vec3)>; 2] = [None; 2];
    for frame in 0..(clip.duration * 60.0 * 2.0) as usize {
        let t = frame as f32 / 60.0;
        let root = Vec3::Z * clip.speed * t;
        let free = clip.sample(t);
        let mut held = free.clone();
        let down = contacts.at(t);
        lock.hold(&rig, &mut held, (root, 0.0), down, 1.0 / 60.0);
        let mut line = format!("{frame:4}");
        for (index, side) in Side::BOTH.into_iter().enumerate() {
            let f = feet::foot(&rig, &free, side);
            let h = feet::foot(&rig, &held, side);
            let fa = feet::world(root, 0.0, f.tread_point());
            let ha = feet::world(root, 0.0, h.tread_point());
            let (df, dh) = last[index].map_or((0.0, 0.0), |(pf, ph)| {
                (
                    (fa - pf).with_y(0.0).length(),
                    (ha - ph).with_y(0.0).length(),
                )
            });
            last[index] = Some((fa, ha));
            line += &format!(
                " | {} down {:.2} {:?} ankle {:.3} held {} moved free {:.1} held {:.1} mm",
                if index == 0 { "L" } else { "R" },
                down[index],
                f.tread,
                f.ankle.y,
                u8::from(lock.holds(side)),
                df * 1000.0,
                dh * 1000.0
            );
        }
        println!("{line}");
    }
}
