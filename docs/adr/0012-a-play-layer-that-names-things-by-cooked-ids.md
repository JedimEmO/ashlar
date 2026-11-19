# ADR 0012: A play layer that names things by the ids the cooked file already carries

Status: accepted, 2026-11-19.

## Context

The slice (ADR 0009) walked well and played badly.
The walker's collision was careful, and everything a hand feels was missing.
You could not jump.
On the ground the velocity was the wish every step, so a run started and stopped in one frame.
The camera was the capsule's eye, so every riser, kerb and porch step popped it up.
The default gait was a stroll in a settlement 320 m across.
`E` toggled whichever hinge had the nearest pivot, wherever you looked, so at the keep gate it opened one leaf a press,
and beside a wall it could reach a door on the other side.
There was no crosshair, and the prompt was the ninth field of a debug line that named raw joint ids.
There was nothing to carry, open, read or rest for, and the first view was a still picture until you clicked it.

Fixing the movement is a walker change.
The rest wants the game to know what a thing is, and a cooked file says very little:
an instance id, an element id, a joint id, and a structure's asset path.
We had to decide where that knowledge lives, and how a game that copies the template keeps its own things when it swaps the content.

## Decision

The template's game crate gains two things, both with no library change and no new dependency:
a walker and a camera that feel like a body, and a play layer that names what the crosshair is on.

### The walker jumps, accelerates and is fenced

A walker jumps 0.95 m under a gravity of 13 m/s², which leaves the ground at 4.97 m/s and lands on flat ground at 0.77 s.
Earth's gravity on a one-metre jump hangs for 0.9 s and feels floaty; this is a hop with weight.
A press is kept for 0.10 s before landing, and a walker that has just walked off an edge may still jump for 0.12 s.
On the ground the speed carries between steps and rises at 30 m/s² and falls at 40 m/s²; in the air it steers at 3 m/s², which is too little to turn round.
Gravity is integrated exactly, so a jump reaches its height at 20 Hz as it does at 144 Hz.

A jump may step up one riser before it lands, once per airborne spell.
Reach is the jump plus the step height, 0.95 + 0.40 = 1.35 m.
That is a ledge assist, and it is what lets a walker clear the keep yard's 1.2 m wall.
It is one per spell so that stacked ledges cannot be chained, and every eave and parapet in the settlement stays out of reach from the ground.
`tools/web-probe/tests/slice_jump.rs` holds that against the cooked files.

Running is the default and `Shift` walks.
The settlement is 320 m across and the keep is 250 m from the spawn, so a walk by default is two minutes with a finger held down.
`Caps Lock` toggles always-walk, as a flag of our own, because a browser delivers it as a key press and not as the lock's state.
An invisible fence at the chunks' bounds keeps the walker where there is ground,
because the wait rule holds a walker still wherever nothing lies below it, and a jump off the edge would hang there.

### The eye is not the feet

`view.rs` adds to the walker's eye and never changes the walker.
A step's lift becomes an offset the eye glides out of, with a time constant of 0.06 s, so a stair is a slope to the eye.
The offset is clamped under the capsule's crown, because an eye above it could sit inside a lintel the capsule clears and start the crosshair's ray inside it.
A landing at 2 m/s or faster dips the eye, a stride bobs it a little, and a strike kicks the view down.
`B` turns the bob off.
Every effect is off while the player is not controlled or flies, which is how every still places the camera, so the stills the slice already had come out as they did.

### A ray against the collision proxies finds the thing

The crosshair casts a ray from the camera against the walker's collision world, to 2.6 m, and `E` acts on the nearest thing it hits.
We use the collision proxies and not the render meshes.
Pieces are merged and collated per material slot, so a render mesh does not map back to an element,
and mesh picking needs CPU-side mesh data the plugin does not keep.
The proxies carry `(instance, element)`, shut door leaves are among them, and a ray against them is honest:
you cannot use what you cannot reach.
A door leaf is a moving shape owned by its joint, so a ray finds the leaf and the joint with it, and a shut door hides the chest behind it.

### Names and uses come from ids the file already has, through a table and rules

The play layer is `src/play/` and one block in `main.rs`.
A structure is named by its asset path's file stem, `timber-cottage`, and a thing by `(instance, element)` or `(instance, joint)`.
A table in `play/things.rs` names the slice's own things, and rules name the rest:
any hinge or slider is a door, any `chest_body` is a chest, and any element the plugin reports as breakable can be struck.
So a chest or a door the generators make gets a name and a use with no row of its own.

State is keyed by placement, `"<structure>@<x>,<z>/<instance>"`, with the root's world position rounded to the metre.
One structure asset placed twice keeps two chests.
What a game would save is six resources: `Inventory`, `Containers`, `Locks`, `Broken`, `Fatigue` and the `DayCycle`.

### What the layer does, lightly

- `E` opens and shuts doors, searches containers into a panel, reads books off shelves, and unlocks the keep.
- The keep starts locked: both gate leaves and the postern.
  The key is in the cottage's chamber chest, and a book on the landing shelf says so.
  That is one hint, one key and one reward, and it turns the chests from clutter into a reason.
- A left click strikes a crate twice or the loose wall five times, and the last strike breaks it.
  Shards fly with a seeded speed and spin, fall at the walker's gravity, bounce once and come to rest on whatever a ray down from their centre meets.
  They do not collide with each other or with the walker.
  What a broken crate held goes straight into the inventory.
- A jump spends 12 of 100 fatigue when it leaves the ground, and a walker with less cannot jump.
  Standing or walking recovers 6 a second, running 3, and the air nothing.
- Holding `Z` rests: the walker freezes, the clock runs an hour a second whether or not the day is paused, and fatigue fills by 25 an hour.
- A panel frees the mouse and freezes the walker and does not pause the world; the day, the storm and the doors run on.
- The HUD is a crosshair, a label that names the target and its key, the clock with a day count, a fatigue bar, message lines and the panels.
  The old debug line stays behind `F3`.
- `--play-tour DIR` takes eight stills of those states.

### The layer can be deleted

The walker, `colliders.rs` and `view.rs` know nothing of `play/`.
It talks to them through three things `colliders.rs` defines: `WalkerGate`, `MouseLook` and `Walker::events`.
Delete `src/play/`, `pub mod play;` in `lib.rs`, the block in `main.rs` between `// play: begin` and `// play: end`,
and `tests/play.rs` and `tests/hud.rs`, and what is left is the slice with better movement, where `E` opens the nearest door.
A test reads the sources and fails if anything outside that block names the layer.

## Alternatives we did not take

- **A library hook that names things, `AshlarPlacement`.**
  A placement id on every spawned root would be cleaner than a position key, and it would survive two placements within a metre.
  We kept the library unchanged, because no placement in the settlement needs it.
  The position key is the thing to replace if one does.
- **Picking against render meshes.** Covered above; they do not map to elements.
- **Sound.** Audio is available with no new dependency, and the quality is the problem.
  A footstep is filtered noise and a creak is a resonance, and each needs tuning by ear or it reads as a toy and makes the slice feel *more* awkward.
  A browser also starts audio only after a gesture.
  The layer leaves two seams for a module to hang sound on, `view::Footfall` and `play::Say`.
- **Smoothing the mouse.** It adds latency to first person.
  The mouse keeps its raw 0.0022 rad a pixel, and `-` and `=` change it between 0.0005 and 0.01.
- **A jog by default and `Shift` to sprint.** It would need another speed field and reopen the walker's kerb and wedge tests at a new speed.
- **Health and fall damage.** Nothing in the settlement hurts you, and a bar that never moves is noise.
  `StepEvents::landed` carries the impact speed for whoever adds it.
- **Loose items in the world and road signs.** The cooked content has no small-item or sign meshes, and a primitive cube labelled "apple" is worse than none.
  Items come out of containers, and books stand on the cottage's and the keep's shelves.

## What this does not do

- Sound, saving and loading, health, combat, dialogue, crouching, swimming and ladders.
- Save the state it keeps in six resources; there is no format and no file or browser storage for it.
- Shard-to-shard or shard-to-walker contact.
  A shard whose centre comes down over a neighbouring intact crate rests on it.
- Tell two placements of one structure apart when they stand within a metre of each other.
- Fence a world that does not fill its bounding rectangle.
  The fence is the chunks' bounds, not their union, and the settlement's five by three grid is full.
- Reach a roof from a floor far from its stair in `slice_jump`.
  Its rule for what a walker can stand on looks one level down, so the keep's wall walk, which has no stair, is left out as it should be.

## Consequences

- A walker that jumps changes the walker's tests: the rules of ADR 0009's walker hold, and the speed now outlives a step,
  so a riser met at an angle takes its push out of the speed.
  The step-up takes its direction from the wish when that points forward of the move, and the walker's two earlier tests pass unchanged.
- The text of the HUD is ASCII.
  Bevy's default font has the 95 printable ASCII characters and nothing else, so the clock reads `Day 2, 21:30` and a count reads `x3`.
- The HUD's texts sit on small dark plates, because bare text over a white wall, grass or a dusk sky was hard to read.
- `slice_jump` is `#[ignore]`d with the walks and is not in `just slice-check`.
  It has not been run since the last change to the ray.
- A game that copies the template either keeps `play/` and writes its own table rows, or deletes it, and both build.
- ADR 0009's lists of what the slice does not do named jumping and breaking; this record takes them up.
