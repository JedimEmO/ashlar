# ashlar-people-anim

Motion for ashlar's people: takes read from files, retargeted onto one body's skeleton,
compressed, and corrected so feet hold the ground.
It is for the cook, which makes a body's clips, and for a runtime that plays them.

A take is recorded for one skeleton, and every body has its own.
Legs differ in length, so a foot that was on the ground in the take
would float or sink on anybody else.
The crate measures a body as a `Rig`, and `retarget` solves the legs with two-bone inverse kinematics,
so a foot goes where the take put it.

```rust,ignore
use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};
use ashlar_people_anim::{ClipSet, Motion, MotionBank, Retarget, Rig, retarget};

let pack = build_synthetic_pack();
let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)?;
let rig = Rig::new(&person.skeleton).expect("rig");

let npz = std::fs::read("assets/people/motion/walk.npz")?;
let motion = Motion::from_npz(&npz)?;
let clip = retarget(&motion, &rig, &Retarget::looping("walk")).expect("clip");

let mut set = ClipSet::default();
set.insert(clip);
let bank = MotionBank::from_clip_set(&set);
```

Notice that `Rig::new` returns an `Option`.
A skeleton with two arms and two legs has a rig, and so foot lock, reach and gaze.
One without plays its clips bone for bone and no more.

## Which half it belongs to

Both. `ashlar-people-bake` retargets takes at cook time,
and `ashlar-people-bevy` samples the bank and holds the feet at runtime.
It links `ashlar-people` and nothing else of ashlar: no Bevy, no renderer, no solid kernel.

## The types to know

- `Motion` is a take from the ARDY motion model, read from its `.npz` archive by `Motion::from_npz`.
  A `Take` is the sidecar that says how it is cut, and `Retarget` is how it is played on a body.
- `from_bvh` and `from_gltf` read clips from other tools as `GenericMotionClip`s.
  `onto_skeleton` plays one on the skeleton it was made for, by name;
  `retarget_generic` puts any other on a body's `Rig`.
- `Clip` is poses at even intervals for one body, `FRAMES_PER_SECOND` of them a second.
  `MotionBank` holds a body's clips as `CompressedClip`s, in the codes a cooked `.body` stores,
  and `MotionBank::sample_into` reads a `Pose` back.
- `FootLock` holds a foot that is down where it was put down.
  `FootLock::hold` is for level ground, and `FootLock::hold_on_ground` takes the ground's height and normal.
  `Contacts` says which feet a clip has down.
- `Pose::reach_hand` puts a hand at a point with the same two-bone solve.
  `Rig::apply_twist_bones` and `Rig::apply_eye_gaze` do the forearms and the eyes.
- `InertialBlend` eases one pose into the next without sampling both clips.
- `find_loop` finds the window of a take that loops, and `stand::relaxed` is the stance a `Gait` rests in.

## What it is not

It draws nothing and decides nothing.
Which clip a person is in, and when, is a driver's to say; see `ashlar-people-bevy`.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0029](../../docs/adr/0029-feet-on-the-ground.md) for foot lock, and
  [ADR 0031](../../docs/adr/0031-the-ends-of-a-walk.md) for setting out and stopping.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for clips from BVH and glTF.
- The examples under `examples/` measure things: `foot_slide`, `feet_trace`, `find_loop` and `stay_ends`.
