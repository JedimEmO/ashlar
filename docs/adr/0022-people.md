# ADR 0022: People

Status: accepted, 2026-11-25. The game's side of it is a first step, and the record says where it stops.

## Context

The settlement had houses, lamps, a well and nobody in it.
The owner asked for people in the slice, varied ones, with proper animation,
and set three terms:
the generator that makes them becomes part of ashlar,
its crates take `ashlar-` names,
and nobody animates by hand: "animations should use rigs so that we can use ai models to animate."

The generator existed as a sibling workspace.
It makes a body from a phenotype, fits a skeleton to it, bakes skin, eyes and hair,
and tailors clothes onto that one body.
Its walk was a set of sines over bone angles, which is the thing we were told not to ship.

## Decision

### The crates

Eight members joined the workspace. Their history was not carried over.

| Crate | What it holds |
| --- | --- |
| `ashlar-people` | The body pack, the phenotype, the fitted skeleton and the baked mesh |
| `ashlar-people-skin` | Skin, eye, lash, brow, hair and beard maps and meshes, and the fabric synthesiser |
| `ashlar-people-wardrobe` | Garments tailored to a body, folds, footwear and the cloth simulation |
| `ashlar-people-anim` | The rig, poses, clips, and retargeting a take onto a rig |
| `ashlar-people-cast` | A person from a seed and a role |
| `ashlar-people-gltf` | Export to glTF |
| `ashlar-people-bevy` | The Bevy adapter: materials, spawning, the animation component |
| `ashlar-people-packer` | The tool that builds the body pack from upstream data |

`examples/people-studio` is the viewer they came with.

None of them uses the solid kernel or the material graph, and `ashlar-bevy` does not depend on them.
A game that wants buildings and no people links nothing new.

### The body pack is built, not committed

A body is evaluated from a pack of blend shapes, about 5.4 MB.
`ashlar-people-packer pack-anny` builds it from `naver/anny`, which is Apache-2.0,
and the MakeHuman data it reads, which is CC0.
The pack is in `.gitignore`, like everything else ashlar cooks.

### Motion is a take from a model, retargeted onto a rig

A clip starts as a take from NVIDIA's ARDY, a text-to-motion model:
27 joints, 20 frames a second, world rotations and positions in an `.npz`.
`ashlar-people-anim` reads the file itself, with no Python at run time.

Retargeting is per person, because every skeleton is fitted to its own body:

- Both rests are world-aligned, so a bone's world rotation is the take's rotation
  times the arc from our bone's bind direction to the take's.
- The legs are solved again by two-bone IK to the take's ankles, scaled by leg length.
  Without that, a short person's feet slide and a tall one's sink.
- A looped clip stays in place and reports the speed it travelled at.
  The game moves the person at that speed, so feet and ground agree.
- The take is resampled to 30 frames a second, and a loop's seam is closed over a short blend.

The fingers are not in the take; they hold a resting curl.

### Takes are committed, with their provenance

A take cannot be made again without the model, the checkpoint and a 16 GB GPU.
So the promoted takes are in `assets/people/motion`, about 460 kB each,
each with a sidecar naming the prompt, the seed, the sample, the model and the revision of its code.
This is an exception to "nothing cooked is committed", and it is the owner's call.

ARDY's code is Apache-2.0.
Its checkpoints are under the NVIDIA Open Model Agreement; the model card says they are
"ready for commercial or non-commercial use" and names game animation as an intended use.
We read the model card. We read the licence only in summary, and it should be read in full before a release.

Twelve takes are in: `walk`, `jog`, `sprint` and `idle` from July,
and `talk`, `listen`, `look`, `wave`, `arms-crossed`, `hands-on-hips`, `stroll` and `walk-elegant`, made on 2026-11-25.
The eight were picked from forty, four samples of ten prompts.

A walking take stops and starts, so the clip is one cycle cut from its steady part.
`find_loop` searches every start and length for the pair of ends that match best,
in pose, in velocity and in steadiness, above a least speed.
Without the least speed, the best loop of a walk that pauses is the pause.
The prompt for an old person's walk gave nothing above 0.35 m/s that loops, and was not kept.

### A person is a seed and a role

`Person::cast(seed, role)` gives a body, a face, colouring, hair, clothes and a gait.
The roles are farmer, villager, merchant, guard, traveller and elder.
The body stays inside what people span, hair greys with age,
and cloth is dyed from ten colours a village could own.
The same seed and role give the same person.

### In the slice, behind a feature

With the `people` feature, the template game makes eight people as it loads:
five walk the hamlet's road to and fro, keeping right,
and three stand on the green and go through a list of clips.
`just people` runs it.

Where a person is, and which clip they are in, is a function of `AshlarClock` alone.
A still taken at one moment shows the same street each time, which the tour depends on.
A change of clip fades over 0.45 s.
The loading screen waits for the people as it waits for chunks.

The road they walk is a landmark, held equal to the content step's by the test that holds the others.

## What was measured

Eight people, release build, 1280 by 800, 300 frames a shot, against the same shots without them:

| Shot | Without | First cut | Now |
| --- | --- | --- | --- |
| `spawn` | 14.81 ms | 31.67 | 19.88 |
| `green` | 15.91 | 31.56 | 19.68 |
| `cottage-inside` | 15.53 | 31.89 | 19.73 |
| `far-view` | 8.94 | 19.04 | 9.96 |

The first cut simulated every skirt on the CPU and uploaded its mesh each frame.
That was two thirds of the cost.
At street detail a skirt is now skinned like any garment,
the small parts are left out of the shadow passes,
and a person nobody sees keeps the pose they had.

A person is about 90,000 triangles in some 18 skinned meshes: 19,000 in the body,
19,000 in a folded tunic, and 24,000 to 39,000 in hair cards.
Each mesh is a draw in the prepass, the main pass and every shadow cascade it falls in.
With shadows off altogether the eight cost 3.6 ms; hidden, 1.3 ms.

Video memory was the other cost.
The game peaks at 2,074 MiB without people. With the first cut's eight it peaked at 3,587.
Garment maps at 256 pixels in place of 1,024 brought that to 2,829,
and keeping only the two blink shapes of the face's 52 brought it to 2,230.
The shapes were the larger half: each is a table over every vertex of the body.
A street person is now about 20 MiB.

## What it costs

- **Half a millisecond and 20 MiB a person, on a desktop GPU.** Eight is affordable there. Thirty is not, and a phone is out of the question.
- **The feature is off, and native only.** The game makes its people at run time,
  from the pack and the takes on disk. Everything else it draws was cooked by the content step,
  and the game without the feature still links `ashlar-bevy` and `bevy` and nothing else.
  The browser build has no people.
- **Loading is longer.** A person's maps are baked as the game starts, one person a frame.
- **Lint debt.** Each moved crate opens with an allowance for numeric casts, with a reason. The rest of the workspace has none.
- **A model we do not control.** New motion needs ARDY, its checkpoints and a large GPU. The takes we keep do not.
- **5.2 MB of binary takes in the repository,** and more with every motion added.

## What is still short

- **Cooked people.** The content step should bake a person to a file, with merged meshes and levels of detail,
  and the game should load it as it loads a building. That removes the feature, the run-time bake and most of the draws.
- People walk only where the ground is known, within about 100 m of the player; further off they are hidden.
- They do not collide with the player, open doors, go indoors or cross the bridge.
- There are three walks, given to a person by hand. A person's `Gait` shapes how they stand at rest; no clip reads it yet.
- The take's foot contacts are not used. A loop's window is found by `find_loop` and copied into the sidecar by hand.
- The hands read as open paddles in some poses.
- Nothing in the gate runs the `people` feature: its tests and lints were run by hand.
- The file format is still called `.mhpack`.

## Alternatives

- **Keep the generator apart and hand over `.glb` files.** Turned down by the owner before the Bevy bump (ADR 0021).
- **Bevy's `AnimationPlayer` and animation graph.** It would give blending and events for free.
  It advances on Bevy's time, and a tour still needs the pose as a function of `AshlarClock`.
  Sampling a clip ourselves is one short function.
- **A motion library in place of a model.** No model to run, but the licence terms vary by clip,
  and the owner asked for generated motion.
- **Keep the cloth simulation for everyone.** It is the nicest thing a skirt does and it cost 11 ms for eight people.
  It stays for portraits.
