# ADR 0022: People

Status: accepted, 2026-11-25. What the people of the slice do, under "In the slice", is replaced by ADR 0023.
How a person is cooked and loaded, as one `.person` file, is amended by ADR 0025 and ADR 0026.
What a person far off costs, the shadow cut and lighter people under "What is still short", are amended by ADR 0027.
Amended 2026-11-27 by ADR 0029: feet and ground agree only on average; a foot that is down is held there by IK.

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

Nine members joined the workspace. Their history was not carried over.

| Crate | What it holds |
| --- | --- |
| `ashlar-people` | The body pack, the phenotype, the fitted skeleton, the baked mesh, and the cooked person's file |
| `ashlar-people-skin` | Skin, eye, lash, brow, hair and beard maps and meshes, and the fabric synthesiser |
| `ashlar-people-wardrobe` | Garments tailored to a body, folds, footwear and the cloth simulation |
| `ashlar-people-anim` | The rig, poses, clips, and retargeting a take onto a rig |
| `ashlar-people-cast` | A person from a seed and a role |
| `ashlar-people-gltf` | Export to glTF |
| `ashlar-people-bake` | A recipe to a spawned person or to a cooked file; the cloth simulation's systems |
| `ashlar-people-bevy` | What a game links: the four materials, the `.person` loader, the spawn and the animation |
| `ashlar-people-packer` | The tool that builds the body pack from upstream data |

`examples/people-studio` is the viewer they came with.

None of them uses the solid kernel or the material graph, and `ashlar-bevy` does not depend on them.
A game that wants buildings and no people links nothing new.
A game that wants people links `ashlar-people-bevy`, which depends on the core and the animation crate
and on none of the crates that make a person.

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

### A person is cooked, and the game loads the file

Making a person takes the body pack, the skin bake, the tailor and a retarget.
The content step does all of it and writes a `.person` file:
a skeleton, meshes, maps with their mips, materials, and the clips that person plays.
The file is a header and a Zstandard frame of the `postcard` encoding of one struct.
Reading it needs no C library.

Cooking does not repeat how a person is put together.
It runs the same spawn the studio uses into an empty world and reads the result back,
entity by entity and asset by asset.
A test holds that no value a part sets on its material is lost on the way:
it compares the debug print of every material made with the one read back.

In the game, an entity with a `PersonFile` gets the person spawned under it when the file has loaded.
Simulated cloth cannot be cooked, and the cook refuses it by name.

Since ADR 0025 a person is several files in this layout: a `.body`, a `.garment` for each slot of their clothes,
and a `.person` that is only a recipe naming them. The skin is no longer cut under the clothes; it is cooked whole, in pieces the game hides.
Since ADR 0026 the head and the neck, the face, the hair and the colouring are a `.head` of the person's own, which the recipe names too.

### In the slice

The template game has eight people:
five walk the hamlet's road to and fro, keeping right, each on one of three walks,
and three stand on the green and go through a list of clips.
The content step cooks them in under three seconds, and keeps a file whose pack, takes, seed and role have not changed.

Where a person is, and which clip they are in, is a function of `AshlarClock` alone.
A still taken at one moment shows the same street each time, which the tour depends on.
A change of clip fades over 0.45 s.
A person within two metres turns their head to the player, and is a capsule the walker cannot pass.
The loading screen waits for the people as it waits for chunks.
Three of the tour's 72 stills are of them, and two takes of each differ by a mean of 0.02 of 255.

Without the body pack the content step cooks nobody and says why, and the game runs with an empty street.

The road they walk is a landmark, held equal to the content step's by the test that holds the others.
The same test holds that the game's cast is the content step's, and that each file has every clip its day plays.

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

### Small parts are drawn only near

A cooked part can carry a distance past which it is not drawn.
At street detail the lashes, brows, tear line and the mouth's inside stop at 12 m,
buttons, buckles and laces at 22 m, and the hair cards at 30 m, where the hair's volume under them reads the same.
That takes a far person from about 18 draws to about 10 and from about 90,000 triangles to about 60,000.
Since ADR 0027 a person past about 10 m is one merged mesh, and these distances only matter nearer than that.
It saved 0.6 ms of the frame at `spawn` and nothing we could measure in the other three shots.
So the draws of the small parts are not where a person's half millisecond goes.

One binary, timed with all eight files, with one and with none, says what is known:

| People | `spawn` | `far-view` |
| --- | --- | --- |
| none | 14.59 ms | 8.40 |
| one, on the green | 15.04 | 8.34 |
| eight | 19.44 | 9.41 |

The plugin with nobody to draw costs nothing.
A person costs about 0.5 ms at `spawn`, and about 0.13 ms when hidden altogether, as all eight are in `far-view`.
Being out of the picture saves little: inside the cottage, where the walls hide all eight, they cost 4 ms of the frame.
With every shadow of theirs off, an earlier measurement gave back 2.8 ms of eight people's 6.3.
What is left points at the shadow cascades, which reach 150 m and take every person in range,
and at skinning, where each of a person's parts carries its own copy of the skeleton's joints.
Neither has been measured apart.

The shadows answered to a cut. A person more than 45 m from the player casts none, and casts again within 40 m.
(Since ADR 0027 the cut is the library's, by a person's size on screen, and the game's is gone.)
That gave back 2.3 ms inside the cottage, where everyone is far, 0.7 ms at `spawn`, and nothing on the green, where they are near:

| Shot | Without people | With eight |
| --- | --- | --- |
| `spawn` | 14.81 ms | 18.55 |
| `green` | 15.91 | 19.57 |
| `cottage-inside` | 15.53 | 17.23 |
| `far-view` | 8.94 | 9.72 |

### Maps in BC7

A map as baked is four bytes a texel, and a street person has 37 to 47 of them: 31 MB once read.
Built with `bc`, the content step writes every person a second time under `people-bc`, with each map as BC7.
(Since ADR 0025, every body and garment, and the recipes beside them; since ADR 0026, every head too.)
That is a byte a texel, 7.7 MB a person, on disk and on the GPU.
The game asks for that copy where the adapter samples BC and the files are there, and for the plain one otherwise;
in a browser, where it cannot look first, a copy that does not load is asked for again plain.

The game's video memory with eight people fell from about 1,200 MiB to about 940.
Without people the same run read between 910 and 1,060, so the eight now sit inside what that reading can tell apart.
The frame did not change: the maps were never what a person costs to draw.
The three stills of the people differ from the plain copy's by a mean of 0.02 of 255, and by 28 at the worst pixel.

On disk the gain is small, 67 MB to 54.
Zstandard already packed the plain maps well, and BC7 does not pack further.
Six of a person's seven megabytes are now their meshes.

Encoding the eight takes 12 s on this machine, once; a person whose key has not changed is kept.

### What the browser refused

Chrome's compiler takes a derivative only in uniform control flow, and the native one does not mind.
The hair shader took one inside the branch for masked cards, and its pipeline did not build in the browser.
The derivative is now taken before the branch.
The probe, `smoke.mjs`, logs a refused shader's own compilation errors with the lines they point at;
before, the page said only that a module was invalid.

## What it costs

- **Half a millisecond and 20 MiB a person, on a desktop GPU.** Eight is affordable there. Thirty is not, and a phone is out of the question.
- **The game links a third crate.** It linked `ashlar-bevy` and `bevy`. It now links `ashlar-people-bevy` too.
  The boundary test forbids it the crates that make a person.
- **54 MB of people on disk with BC7 maps, 67 without, and both copies when the step is built with `bc`.**
  Most of a person's file is now meshes, which are written plain.
  Nothing has measured the browser build's download.
- **No ASTC copy.** A phone gets the plain maps, four times the memory.
- **The cooked file's key does not see code.** A change to how people are made needs the `people` directory deleted.
- **Lint debt.** Each moved crate opens with an allowance for numeric casts, with a reason. The rest of the workspace has none.
- **A person needs a pack the repository does not hold.** A checkout without `assets/people/canonical.bodypack` has no people, in the game or in the gate.
- **A model we do not control.** New motion needs ARDY, its checkpoints and a large GPU. The takes we keep do not.
- **5.2 MB of binary takes in the repository,** and more with every motion added.

## What is still short

- **Lighter people.** Merged meshes, levels of detail and a mesh codec.
  The cook is the place for all three. The maps are done, for adapters that sample BC.
  ADR 0027 gives a person a mid and a far level, each one merged mesh; the mesh codec is not done.
- The browser build draws with people in headless Chrome: no validation error, and frames after loading.
  Nobody has looked at it, since this machine's Chrome puts no WebGPU canvas in a screenshot, and nothing has timed it.
- People walk only where the ground is known, within about 100 m of the player; further off they are hidden.
- A person keeps to their day whatever the player does. The player cannot walk through them,
  but a walker walks through a player who stands in the road.
- They do not open doors, go indoors or cross the bridge.
- There are three walks, given to a person by hand. A person's `Gait` shapes how they stand at rest; no clip reads it yet.
- The take's foot contacts are not used. A loop's window is found by `find_loop` and copied into the sidecar by hand.
- The hands read as open paddles in some poses.
- The body pack's file is `canonical.bodypack` and its type `BodyPack`, but its first four bytes are still `MHPK`, so packs built before the rename read.

## Alternatives

- **Keep the generator apart and hand over `.glb` files.** Turned down by the owner before the Bevy bump (ADR 0021).
- **Bevy's `AnimationPlayer` and animation graph.** It would give blending and events for free.
  It advances on Bevy's time, and a tour still needs the pose as a function of `AshlarClock`.
  Sampling a clip ourselves is one short function.
- **A motion library in place of a model.** No model to run, but the licence terms vary by clip,
  and the owner asked for generated motion.
- **Keep the cloth simulation for everyone.** It is the nicest thing a skirt does and it cost 11 ms for eight people.
  It stays for portraits.
