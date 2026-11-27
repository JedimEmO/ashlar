# ADR 0029: Feet on the ground, and the frames between

Status: accepted, 2026-11-27.
Amended 2026-11-27: a drive more than a step up or down is put there, not eased, and a still lets go of the feet,
poses everybody and settles the clouds before its history restarts; see "Since".
Amended 2026-11-27 by ADR 0030: a tool is picked up and put down, a sitter sits down and gets up, and a company turns to its speaker.
Amended 2026-11-27 by ADR 0031: a walk sets out and stops in clips of its own, a tool lies where the hands come down for it, and an actor is not shown before the ground under them is known.

## Context

The people of ADRs 0022 to 0028 were checked by stills.
A still shows framing, clipping and colour.
It cannot show a foot that slides, a clip cut to another with no fade,
or a frame where somebody is drawn in a pose that is not theirs.
Those live between frames, and nobody had looked between frames.

So we filmed the game.
`--film <dir>` takes the shot a still would, waits for it as a still does,
and then runs the game on at a fixed step of a sixtieth of a second with the day running,
writing every Nth frame and a log of every person each frame:
where their feet are, which way they face, their clip and the one they are leaving,
their level of detail, whether they were posed and drawn,
how far their head is turned, and where their ankles and the balls of their feet are.
A film can follow a person, move the camera, bring a storm in,
step the player out of a walker's way, or leave the feet unheld.
The frames are the game's own sequence, so a crossfade is filmed as it plays.

The log is read by scripts in `target/people/motion`, never in git:
`analyze.py` lists what jumps between two frames, `soles.py` measures how far a foot that is down slides,
and `prints.py` draws the feet from above, a blot where a foot holds the ground and a smear where it slides.
`cargo run -p ashlar-people-anim --example foot_slide` measures the same slide on the cooked bodies
with no renderer, for every walk in the cases the driver blends.

What the films showed, worst first.

- **The feet skated.** A clip that travels is played as far into it as its walker has walked,
  so on average its feet keep up with the ground. Within a step they do not:
  the take's hips speed up and slow down and its loop is closed over its last poses.
  At its own pace a planted foot slid up to 16 cm in a step.
  Between clips nothing held a foot at all: 30 to 80 cm when a walk started, stopped,
  stopped for the player or broke into a run, and the feet arced round the body as it turned where it stood.
- **A garment put on was drawn dark for a frame.** The watchman's tunic and cloak went near black
  the frame the storm put them on. Without the temporal resolve the frame was right.
- **A spawned person was drawn in a pose that was not theirs.** The merchant stepped out of his door
  standing in no clip for a frame, then in his walk. At mid and far detail a spawned person is posed every few frames,
  and the log showed one unposed for three frames after spawning, in their bones' rest.
- **A walk cut to a run.** Sent home by the storm mid-walk, the weaver cut from her walk to a run
  with no fade, and turned 52 degrees in one frame.
  The driver faded out of the run itself, at another time into it.
- **People walked over the well.** Running home, the traveller went up onto the well's wall, 0.7 m up, and off it in a frame.
  Walking from her bench to the well, the weaver went over it.
- **People stood up onto benches.** Getting up, the elder rose 0.4 m onto the bench's seat for a third of a second.
- **A step was a leap.** The woodcutter rose the 26 cm onto his porch in one frame.
- **A clip changed with no fade** when company broke up, from a talk to a look,
  and leaving company came out of the look rather than the talk or the listening.

## Decision

We hold a foot that is down where it was put down, with two-bone leg IK, at street detail.
Every other fix is to an order, a clock or a rule that was wrong.

### Which feet a clip has down

`ashlar_people_anim::feet::Contacts::of(rig, clip)` works out, for each pose of a clip,
which feet are down: the heel or the ball within 2 cm of where it rests in that clip,
and moving slower than 0.6 m/s with the clip travelling at its speed.
Where it rests is the clip's tenth lowest share of heights and not the skeleton's,
because a take puts the ankle a centimetre or two off the rig's own.
The ball takes the weight once the ankle stands 1.5 cm higher over it than it rests.

### Holding a foot

`FootLock::hold` is given the blended pose, where the feet are in the world,
which way the body faces and how far down each foot is: the clips' contacts, blended as the pose is.
A foot that comes down is held where it is drawn.
While it stays down the leg is turned to reach it and the height is left to the clip.
It lets go when the clip lifts it, when the body has moved 30 cm from it or turned 0.6 rad,
and then catches up with the clip over about 0.12 s, lifted 35 cm for each metre it has to go, 5 cm at most,
so a foot let go steps rather than slides.
A body that moves a metre in a frame was put there, and its feet are let go.

`ashlar-people-bevy` measures the rig from the cooked skeleton when a body loads,
works out every clip's contacts once a body,
and puts `PersonRig` and `PersonFeet` on each person it spawns.
`animate_people` holds the feet of everybody at street detail each frame.
A clip a game put in `PersonClips` itself has no contacts, and its feet are where the clip has them.

### The first frames

The dressing runs after the drives are applied.
A driven person is hidden in the frame they are spawned, before their driver has had them in a clip,
and carries `Unposed` until they are posed in a frame they are drawn.
One hidden by their driver gets it again.
One just come into the camera's view is posed that frame, whatever their level says.
`AnimatePlugin` poses people, so a test with no renderer can hold all this.
A still lets go of every held foot where it rewinds its clocks,
so the feet are put down again from the same frames whatever the loading took.

### A skin's first frame

Bevy keeps each skin's joint matrices of the frame before, to draw motion from.
A skin that becomes visible is given a place in those buffers, and last frame's matrices there are another skin's or none.
The people's plugin writes such a skin's own matrices as the frame before's, after Bevy's `prepare_skins`.
This is Bevy's to fix; we work round it in `ashlar-people-bevy`, which has every skinned mesh of ours.

### Fading from what was shown

The life driver fades out of the clip of the step before as that step ended,
asked of the plan a moment before this step began:
the walk or the run it was walked at, the talk or the listening it was in company.
A walk ends where it ended and runs on no further; the stand fades in over a stride held still, the feet where they were put down.
A clip that changes with nothing planned to fade it, as when company breaks up,
comes in over the one the villager was in the frame before, while the day runs.
A day that is stopped does not fade: a still is of its hour, and a fade begun as its loading ended
stood half done in it, on a clock the still holds.

### Turning for home

A walker the storm sends home finishes their walk as before, then stands where it ends for the time a turn takes,
facing the way they came, and turns as anybody does before a walk.
The plan stays a pure function of the village, the resident, the day and what was asked of it.

### Ways past the well

A walk from a spot that lies past its node joins the way where the way comes nearest the spot.
It used to go straight from the spot to the next node, which crossed whatever the way went round.
The content step marks the two nodes beside the well narrow, so no lane takes a walker over its wall,
and its test walks every spot to every other in both lanes and holds them a metre from the well's middle.

### Steps and seats

`apply_drives` takes a person up or down to the height they are driven to at 2 m/s,
when they were drawn last frame and stand within a metre of it; one put somewhere is put there.
The game's footing for people looks through a bench for the floor under it.

## What was measured

The slide, from the probe on the nine cooked bodies, the worst of any body,
as the most one foot slid in one spell down:

| Walk | At its pace | Setting out | Stopping | Round a right angle | Stopped for the player | Into a run |
| --- | --- | --- | --- | --- | --- | --- |
| `walk` free | 15.6 cm | 34.4 cm | 43.2 cm | 33.2 cm | 81.7 cm | 34.5 cm |
| `walk` held | 1.1 cm | 0.6 cm | 1.0 cm | 1.2 cm | 1.0 cm | 0.7 cm |
| `stroll` free | 11.1 cm | 36.3 cm | 47.9 cm | 31.7 cm | 89.8 cm | 30.3 cm |
| `stroll` held | 0.9 cm | 0.6 cm | 0.9 cm | 0.9 cm | 0.6 cm | 0.5 cm |
| `walk-elegant` free | 14.2 cm | 72.1 cm | 46.4 cm | 32.7 cm | 68.7 cm | 16.8 cm |
| `walk-elegant` held | 0.9 cm | 0.9 cm | 0.6 cm | 0.9 cm | 0.8 cm | 0.6 cm |
| `jog` free | 8.5 cm | 81.7 cm | 50.6 cm | 24.1 cm | 88.3 cm | |
| `jog` held | 0.5 cm | 0.2 cm | 0.5 cm | 0.5 cm | 0.5 cm | |

A foot the lock has let go and lifted to catch up is stepping, and is not counted as down while it is lifted.
A villager catching up at 115% goes as far into their clip for each metre as at 100%, so the slide a metre is the same.

In the game, the watchman's walk from the first lamp to the second, 1,096 frames at street detail
from a turn where he stood to a stop at the next lamp:
his feet slid 145 and 214 cm in all, 42 and 60 cm in the worst spell down, with the feet free,
and 17 and 20 cm in all, 1.9 and 2.0 cm in the worst spell, held.

The four standard shots, median and 95th percentile, three runs each, before and after:
`spawn` 14.1 to 15.1 and 16.3 to 17.5 ms before, 14.0 to 14.5 and 16.3 to 16.4 ms after;
`green` 15.1 to 15.8 and 17.2 to 18.1 before, 14.9 to 15.3 and 17.0 to 17.5 after;
`cottage-inside` 16.3 to 16.7 and 19.1 to 19.5 before, 16.1 to 16.3 and 18.5 to 19.1 after;
`far-view` 8.1 to 8.8 and 9.0 to 10.0 before, 8.0 to 8.2 and 9.0 to 9.2 after.
The lock costs less than the runs differ by.

The seventeen stills of the people, taken twice by each build and held to the repeat ceiling:
before, `road` and `watch-night-storm` differed between the two runs;
after, `road`, `watch-night-storm`, `walk-storm` and `watch-day`.
`watch-day` differed at the watchman's boots, by one pixel past a level of eight,
and it and `walk-storm` came out the same in five runs more.
We did not find what moved them in the one run.

## What it costs

A foot held is not a step taken.
When the body moves 30 cm from a held foot or turns from it, the foot lets go and is carried to the clip in a lifted arc of a tenth of a second,
which reads as a quick step and is not one any take made.
Setting out at a run, the body is at full speed at once, so the arcs come fast.

A held foot keeps its height from the clip, so on a slope it rises and sinks with the body by the slope over the length of a step, 3 cm on a 10% slope.

The skin workaround writes a skin's matrices twice in the frame it becomes visible.
It reads Bevy's `SkinUniforms` through its public offsets, and goes when Bevy fills the buffer itself.

The film tool is the example's, and the scripts that read its log are not in the repository.

## Alternatives

- **Ease the body into a walk and out of it**, so the plan's walker gathers pace over half a second.
  The probe measured it: held feet slid no less than without it, and the plan would have changed in every walk. Dropped.
- **Cut start and stop clips from the takes.** The takes do hold them: `walk` and `walk-elegant` set out from a stand over their first two seconds, `walk-elegant` and `stroll` come to one at their end, and `jog` stops and goes on in its middle. A walk that starts or ends in a clip of its own needs the driver to choose it and the plan to time the walk to it, which is a design of its own. The lock was needed for the steps in between anyway.
- **Use the take's own contacts.** Each `.npz` carries the model's `foot_contacts`, and the retarget drops them. The cooked clips would have to carry them, every body cooked again, and a blend of two clips would still need its contacts worked out; the poses give them for any clip.
- **Lock the ankle alone.** A foot rolling over its ball then drags its ball back. The lock holds whichever part takes the weight.
- **Take contacts from the skeleton's rest heights.** The guard's stroll stands its ankle 2 cm above the rig's, and its contacts flickered on and off at the edge. Each clip's own heights are used.

## What is still short

- **A tool jumps into the hands.** The clerk's broom leaves the ground for her hands in one frame, and goes back the same way. There is no take of picking a tool up. (Amended 2026-11-27 by ADR 0030: a worker bends to pick it up and put it down, and it goes to the hand at the frame the hand is lowest; it still jumps there from where it lies. Amended 2026-11-27 by ADR 0031: it lies where the hands come down, and goes into them over 0.15 s from 3 to 15 cm off.)
- **People appear and vanish in a doorway.** A person is seen from 2.7 m inside their door, and the merchant stepped out of nothing in his open doorway, at 6 m from the street. Going in, he vanished in the hall. A fade, or a door shut behind them, is a design of its own.
- **A walker at mid detail glides between poses.** Posed every second frame while placed every frame, a planted foot moves with the body on the frames between, 1.5 cm at 0.9 m/s, which is a pixel or two at 10 to 24 m.
- **The stroll's toe scrapes the ground.** In its swing the ball of the foot comes down to the ground moving at over 3 m/s, which the take does.
- **The company does not look at whoever speaks.** People in company face the middle of the others, and turn their heads to the player and no one else. (Done 2026-11-27, ADR 0030.)
- **Setting out and stopping are blends.** The stand fades into the walk over 0.45 s with the body at full pace from the first frame, and out of it with the stride held. The takes hold real starts and stops, unused. (Still so after ADR 0030. Done 2026-11-27, ADR 0031: a walk long enough sets out and stops in clips of its own, timed by the plan; the jog still blends.)
- **Turning where one stands is two quick steps.** With no take of a turn on the spot, a person turning for a walk lets each foot go once and catches it up.
- **A still with people in it could differ, now and then, at their feet.** Two of the seventeen did in one run of two, by a few levels; see "Since" for what it was.
- **A head swapped for a close-up changes its hair.** The close-up head's hair is cut otherwise, and the change shows at a metre in the frame it is put on, a second into the scene.

## Consequences

- `ashlar_people_anim` has `feet`: `Contacts`, `FootLock`, `foot`, `slide`, `world`, and `Rig::from_cooked`.
- `ashlar_people_bevy` has `PersonFeet`, `BodyFeet`, `Unposed`, `AnimatePlugin` and `drive::STEP_RATE`, and inserts `PersonRig` on a person it spawns.
- The dressing runs after `DrivePeople::Apply`.
- A walk to a spot past its node is a different line, so the day's timings differ, and so do where people stand in a still at a given hour. The stills still repeat.

## Since

On 2026-11-27 we filmed what three reports had in common: the day watchman sunk to his knees in a scene held for a still,
his close-up showing the river where his face should be, and four stills that did not repeat.

**The sunk watchman was the step easing.** A scene puts somebody far off at their entrance at the ground's height,
and where the game does not know the ground yet, at the height their drive had, which for the day watchman was nought.
The frame after, the ground known, the scene drove him at 3.3 m; standing where he stood, he was taken for one going up a step,
and raised at 2 m/s. In six held stills at 32.1 s he stood 0.55 m low in two; in ten close-ups at 36.2 s, in one,
which put his face below the frame and left the river.
`apply_drives` now puts there anybody driven more than 0.75 m up or down in a frame, as it puts anybody moved a metre.
In twenty held scenes after, ten at each time, he stood on the ground in all twenty.
The scene still drives him at the made-up height for the frames before the ground arrives, under the bridge where nobody sees him;
`SceneStage::ground` answers `None` both for ground not known and for ground that is level, so the scene cannot tell the two apart.
(Since 2026-11-27, ADR 0031: it answers `Ground`, and nobody is shown on ground not known; in twelve entrances filmed after, nobody was driven or drawn at height 0.)
Played, not held, the scene showed nobody low in three films.

**The stills that did not repeat were three things.** Each was found by filming the still ten to twenty times and setting apart the runs that drew otherwise.

- The clouds drifted by the frames' own time, which depends on how long the loading took. They drift on the particles' clock now, which a still settles to the same steps, and from nothing at the settle.
- A still let go of the held feet in the frame it threw the resolve's history away, so the legs moved from where the loading left them in the first frame of the new history. It lets go a frame earlier.
- Somebody far off is posed every few frames, on frames their place in the spawning picks, and could be left in a pose from before the clocks were held. A still has everybody posed afresh with `Unposed` in the frame it lets go of the feet.

Runs that failed the repeat check, each held to the one most runs drew alike:

| Still | Before ADR 0029 | After ADR 0029 | Now |
| --- | --- | --- | --- |
| `road` | 1 of 10 failed | 0 of 10 | 0 of 30 |
| `watch-night-storm` | 3 of 10 | 1 of 10 | 0 of 30 |
| `walk-storm` | 3 of 10 | 0 of 10 | 0 of 24 |
| `watch-day` | 1 of 10 | 2 of 10 | 0 of 30 |

`traveller` still differs in five runs of twelve by three pixels on a roof's edge, as it did before ADR 0029; we did not chase it.

