# ADR 0030: Gestures, and the ends of a stay

Status: accepted, 2026-11-27.
Amended 2026-11-27 by ADR 0029: the day watchman sunk at the post and lost from his close-up were one thing, the easing up a step taking a drive from a made-up height for a step, and are gone.
Amended 2026-11-27 by ADR 0031: a tool is picked up with `put-down` played backwards and lies where the hands come down, sitting follows sitting down so the hips do not slide, and a walk's starts and stops are clips.

## Context

The people of ADRs 0022 to 0029 moved only in loops and walks.
There was one take that played once, `wave`, and nothing in a planned day played it.
So the watch at the bridge (ADR 0028) was three people who stood, talked and listened
in the same loops as the green, with the hands on the hips and a look round over the shoulder.
ADR 0028 listed the takes a scene wants, and none of them existed.

The planned day had three gaps of the same kind, which ADR 0029's films showed.
A tool went from the ground into the hands in one frame, and back.
Somebody walked up to a bench, stood on its seat, and was faded into sitting;
getting up was the same fade the other way.
And a company faced the middle of the others whoever was speaking.

We do not animate by hand. Every one of these is a take from ARDY, or nothing.

## Decision

Fifteen takes came from ARDY, the same model and revision as before.
They are played by name, as every clip is, by a scene's `Play` and `Say` and by the planned day.
A stay can open with a clip played once and close with another,
which is how a villager sits down and gets up, and picks a tool up and puts it down.
A sitting take is placed by its feet, not its hips.
And a company turns to whoever is speaking.

### The takes

Each was swept with the opus repository's `ardy_sweep.py`, 16 to 48 samples a prompt,
4 to 10 s long, and picked by number and by looking.
A one-shot has to start and end in the standing pose the loops stand in, so it blends in and out.
We measured that as the mean distance of every joint, the body turned to face forward and stood on its lowest foot,
to the nearest frame of `idle`'s loop. `idle`'s own first and last frames are 0.03 and 0.05 m from it.

| Clip | Prompt | Samples of the prompts tried | Start, end | Window |
| --- | --- | --- | --- | --- |
| `nod` | A person nods their head yes. | 304 of 9 prompts | 0.047, 0.048 m | 0.3 to 1.8 s |
| `point` | A person points ahead with their right arm outstretched. | 48 of 3 | 0.053, 0.053 | 0 to 3.95 |
| `shrug` | A person shrugs their shoulders with their palms up. | 32 of 2 | 0.041, 0.045 | 0 to 2.05 |
| `beckon` | A person beckons someone to come over. | 32 of 2 | 0.058, 0.063 | 0 to 1.95 |
| `bow` | A person bows. | 48 of 3 | 0.060, 0.056 | 0 to 2.65 |
| `hand-up` | A person holds up their right hand, palm forward. | 32 of 2 | 0.039, 0.036 | 0 to 3.4 |
| `give` | A person reaches out with their right hand and gives an object. | 32 of 2 | 0.051, 0.053 | 0 to 2.0 |
| `take` | A person receives an object with their right hand. | 128 of 5 | 0.042, 0.037 | 0 to 2.6 |
| `sit-down` | A person sits down on a bench. | 32 of 2 | 0.058 to `idle`, 0.038 to `sit` | 0 to 2.15 |
| `get-up` | A person stands up from a chair. | 32 of 2 | 0.058 to `sit`, 0.038 to `idle` | 0 to 2.0 |
| `pick-up` | A person picks up an object from the floor. | 32 of 2 | 0.038, 0.034 | 0 to 3.2 |
| `put-down` | A person bends down and sets something on the ground. | 96 of 4 | 0.051, 0.037 | 0 to 2.95 |
| `stand`, a loop | A person stands and shifts their weight from foot to foot. | 144 of 6 | 0.054, 0.053 | 1.0 to 9.35 |
| `attend`, a loop | A person stands still and nods now and then. | 256 of 9 | 0.037, 0.038 | 1.0 to 9.0 |
| `talk-quiet`, a loop | A person talks, gesturing slightly with their hands. | 112 of 5 | 0.049, 0.052 | 0.3 to 9.9 |

The seeds and samples are in each sidecar. None of the fifteen drifts more than 3 cm, bar the two of sitting, whose hips move 0.5 m over the feet,
and none ends turned more than 8 degrees from where it began.
Every one was drawn in the studio on a person; the raised hand, the point, the bow, sitting and the tools were filmed in the game too.
The strips are in `target/people/takes/`.

What the numbers did not catch, the strips did.
The nod's take nods twice, and its second nod rolls the head 37 degrees onto a shoulder; we kept the first.
The first `hand-up` held the arm out level, which read as pointing; the one kept holds the forearm up beside the head.
Its body turns 26 degrees towards the hand and comes back to 8.

Three things ARDY did not give, and we left them out:

- **A shake of the head.** 640 samples of twelve prompts: "shakes their head", "quickly", "left and right", "no", "in disagreement" and others.
  The best turns the head 56 degrees one way and 41 the other, half a second apart, and settles turned 12 degrees.
  In the scene, at 10 m, the elder doing it looked away and back. That is not a shake, and a bad take is worse than none.
- **Listening with the hands down, as asked.** Every take with "listens" in its prompt cupped a hand to the ear, 96 of them.
  `attend` came from "stands still and nods now and then": hands at the sides and the head tipped down now and then.
  It is quieter than a listen, and its nods are slow.
- **Standing still.** "A person stands still" is a statue, as the opus notes say: 0.003 m of motion.
  `stand` shifts its weight instead, 0.015 m, and turns its head 10 degrees at most where `idle` turns it 140.

`give` and `take` are each an arm out and back, and at 10 m they look alike.

### A take placed by its feet

A clip that stands is placed by its hips, which are over its feet.
A clip that sits is not: `sit`'s hips are half a metre behind its feet.
So a sitter's place was the seat, and the person standing there before they sat was standing on it.
Sitting down from standing has to start with the hips over the feet and end with them on the seat,
and the three clips have to agree where the person is for the clip of sitting to follow the clip of sitting down.

`Take::anchor`, from a sidecar's `"anchor": "feet"`, places a take by the point between its ankles in its first frame.
`sit`, `sit-down` and `get-up` are anchored at the feet, and a sitter's spot is where their feet are,
half a metre out from the seat: the content step's `SEAT_REACH`.
The feet do not move while sitting down; the hips go back and down onto the bench.
`sit-down` ends with the hips 0.42 m behind the feet and `sit` sits them 0.52 m behind, so the hips settle back 10 cm over the fade.
(Amended 2026-11-27 by ADR 0031: `sit` follows `sit-down` and `get-up` follows `sit`, placed where the hips of the clip before end; the feet move 8 cm instead, and the spot is 0.40 m out.)

### Clips that open and close a stay

`LifeSettings::brackets` says, for what somebody is doing and whether the place has a tool for it,
a clip to open the stay with and one to close it with.
The default, `brackets_for`, gives sitting `sit-down` and `get-up`, and any work with a tool `pick-up` and `put-down`.

Nothing triggers them. The driver reads them from how far into the stay the plan has the person, as it reads everything else.
While they turn in from their walk they stand in the first frame of the opening clip.
Then it plays once, and the stay's own clip comes in over its last frame.
The closing clip comes in over the stay so that it ends as they turn to walk out, and the walk comes in over its last frame.
`Moment::turn_in` and `turn_out` say how long the turns take.
A stay too short for both clips and a fade either side has neither, and plays as before.
So a still is of its hour, the clock can jump, and the plan is still a function of the village, the resident and the day.

The tool of the work is in the hands from the frame the hand is lowest in picking it up until the frame it is lowest in putting it down.
`Clip::lowest_hand` finds that frame, on each person's own rig when they are spawned, and `Villager::holding` says whether the tool is held.
The tool still jumps between the ground and the hand in that frame: it is laid where the content step put it,
and the hand at its lowest is somewhere else. (Amended 2026-11-27 by ADR 0031: it lies where the hands come down, and is taken up over 0.15 s.)
At the stall the broom lies out of the frame we filmed the keeper in, and comes into her hands from there.

### A one-shot in a scene

A scene's `Play` plays a clip once for its length, and what comes after fades in over the clip held at its end,
as `Motion::Play` holds a one-shot's last pose for any time past it. That was so already, and a test now holds it.
`Say` with a `clip` plays a gesture with the line: the day watchman points down the road while he says the carter went by.

The watch at the bridge was rewritten with the takes, the same scene with a shot more.
The day watchman holds up a hand to the night watchman coming up the road, and points back down it at the carter.
The night watchman nods before he answers, and bows to the elder after her line.
She shrugs when the day watchman laughs at her.
A line said in a close-up is said in `talk-quiet`, and everybody waits in `stand`.
It is 52.4 s where it was 46.2: the bow has a shot of its own, and the night watchman turns to the elder and back for it.

### Company turns to the speaker

ADR 0023 had a company face the middle of the others. Now a listener turns half way from the middle to whoever is speaking,
and their head turns to the speaker; the speaker faces and looks at the middle.
When the turn passes, the body and the look go over to the next speaker over 0.9 s, read from the plan's time.
`Moment::heeds` is the point looked at. The driver blends it with the player's eyes as the player comes near,
by the same degrees the look at the player came on by, so the head does not snap from one to the other.

## What was measured

The people's files with BC7 maps and without, all eleven villagers on nine bodies:

| | Before | After |
| --- | --- | --- |
| A body's file, plain | 5.00 to 5.38 MB | 5.58 to 5.97 MB |
| A body's file, BC7 | 4.42 to 4.58 MB | 5.00 to 5.16 MB |
| The people's directories, both copies | 227.9 MB | 238.4 MB |

The fifteen clips add 0.58 MB to every body's file, 10.5 MB over both copies.
Nothing else of a person changed. What they add in memory once read we did not measure.
In the repository the takes went from 42 files and 9.4 MB to 72 and 13.5 MB.

The four standard shots, median and 95th percentile, three runs each, at 1280 by 800 on this machine's RTX 4090:

| Shot | Before | After |
| --- | --- | --- |
| `spawn` | 14.13 to 14.29 ms, 16.22 to 16.66 | 14.05 to 14.39 ms, 16.07 to 16.21 |
| `green` | 14.97 to 15.23, 16.94 to 17.31 | 14.84 to 15.12, 17.01 to 17.36 |
| `cottage-inside` | 16.06 to 16.26, 18.71 to 19.25 | 15.89 to 15.97, 18.06 to 18.60 |
| `far-view` | 8.11 to 8.43, 8.97 to 9.67 | 8.16 to 8.36, 9.17 to 9.56 |

The two agree within what runs differ by.

Tests: a take anchored at its feet stands its hips behind them, a sidecar without an anchor reads as the hips,
and a hand is lowest where the body is lowest, in `ashlar-people-anim`;
a clip played once in a scene plays through once on the clock and what comes after fades in over its end, in `ashlar-people-scene`;
a stay opens and closes with its clips from the plan's time, held while turning, faded either side, with the tool held between the lowest frames,
and a stay too short has neither, in `ashlar-people-life-bevy`;
a listener turns half way to the speaker and looks at them, and over a change of speaker nobody turns more than 0.05 rad in a frame
or moves their look 0.1 m, in `ashlar-people-life`.

Films, all in `target/people/takes/`:
the elder sitting down on the green at 08:38 on the first day and getting up at 10:39, `sit-down-after.png`, `sit-down-crop.png` and `get-up-crop.png`;
the stallkeeper picking up her broom at 08:18 and putting it down at 09:30, `tool-up-after.png`, `tool-up-crop.png` and `tool-down-crop.png`;
the same two from the build before this record, `sit-down-before-crop.png` and `tool-up-before-crop.png`, where she stands in the bench and fades into sitting as she turns, and the broom comes into the keeper's hands as she walks up;
the scene's raised hand, point and bow as the game plays them, `film-hello.png`, `film-carter.png` and `film-bow.png`;
the elder's shake of the head that was dropped, `shake-crop.png`;
and the scene's contact sheet before and after, `scene-before/sheet.png` and `scene-after/sheet.png`.
The sitter walks up to the front of the bench, turns, sits down onto its seat and sits; she gets up and walks off from the front of it.
Her robe passes through the bench's edge for a third of a second as she stands.
(ADR 0031 looked at the spot and the window: neither fixes it, since her hips sit as high as the seat.)

## What it costs

- **Every clip costs every body.** 0.58 MB a body for fifteen, as ADR 0023 said a clip would. A game that wants gestures for a few people still cooks them into everybody on those bodies.
- **The sit spots moved.** A sitter's spot is where their feet are, half a metre further from the bench, so every walk to a bench is another length and the day's timings move. The stills still repeat; where people stand at an hour differs.
- **A stay with a bracket is a little longer to stand in.** A villager stands in the first frame of sitting down while they turn, up to 1.4 s.
- **A gesture's length is the take's.** `point` is 3.95 s. A line said while pointing shorter than that fades the arm down early.
- **The scene is 6 s longer.**
- **Breaking:** `Moment` has `turn_in`, `turn_out` and `heeds`, `LifeSettings` has `brackets`, and `Retarget` and `Take` have `anchor`. A struct literal must give them.

## Alternatives

- **Pin the ends of a gesture to `idle`'s pose with ARDY's full-body constraints.** The plain prompts already started and ended within 0.06 m of it, so we did not need them.
- **Trigger a gesture on an event**, the start of a stay or a cue. A still could not repeat and a jump of the clock would miss it. Reading it from the plan's time costs nothing more.
- **Move the person by the take's travel while sitting down**, root motion. The plan would have to know each take's travel. Placing the three sitting clips by the feet keeps the person still.
- **Cut sitting down from the `sit` take's own start.** It was made sitting from its first frame.
- **Keep the hips anchor and move the spot by the take's offset in the driver.** The fade from the walk would be drawn at one place and the clip at another.
- **Leave a tool where it was put down.** It would lie nearer the hand next time, but where a tool lies would depend on what was played before, and a still would not repeat.

## What is still short

- **No shake of the head**, and listening with the hands down nods slowly.
- **A tool still jumps,** in the frame the hand is lowest, from where it lies to the hand. It needs to be laid where the hand comes down, which is the content step's to do. (Done 2026-11-27, ADR 0031.)
- **Starts and stops of a walk** are still blends. ADR 0029 notes the takes hold them; we did not get to them. (Done 2026-11-27, ADR 0031.)
- **A company of three** turning to its speaker was tested and not filmed: no three were in company on the green in the first three days of the plan.
- **A scene's still can show the day watchman sunk to his knees** at the post, in two of three runs at 32.1 s and once in a film's first frames, rising at `STEP_RATE` to the ground.
  The game built before this record, with the same scene and files, does it too, in one of four runs. We did not find what puts him low for the first frames.
- **The day watchman's close-up loses him** for a frame in some stills, the camera on the river where his face was: at 36.2 s after, and at 28.1 s before.
- **`give` and `take` look alike**, and no scene uses them yet, nor `beckon`.
- **The hands are paddles.** A raised palm and a beckoning hand are the arm's motion only.
