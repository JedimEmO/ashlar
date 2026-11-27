# ADR 0031: The ends of a walk, a tool in the hand, and the ground a scene stands on

Status: accepted, 2026-11-27.

## Context

ADRs 0029 and 0030 left four things wrong that a film shows and a still does not.

- **A walk started and stopped at full pace.** The stand faded into the walk over 0.45 s with the body going at the walk's pace from the first frame,
  and out of it with the stride held still. ADR 0029 noted that the takes hold real starts and stops, and left them unused.
- **A tool jumped from where it lay into the hand.** Since ADR 0030 a worker bends for the tool, and it goes to the hand in the frame the hand is lowest.
  But the content step laid each tool by hand, somewhere near the work, and the hand came down 0.6 to 3.3 m from it.
  Filmed on the first day, the smallholder's rake went 3.1 m in a frame into his hands, out of the farmhand's, who was hoeing with it.
- **A sitter's hips slid along the bench.** `sit-down`, `sit` and `get-up` were each placed by the feet of their own first frame,
  and the three takes do not sit their hips the same distance behind their feet.
  On the elder the hips went 7.6 cm back as the sit came in, and 6.3 cm forward as getting up did.
- **An actor entering a scene was drawn at a height nobody set.** `SceneStage::ground` answered `None` both for ground that is level and for ground the game has not loaded yet.
  So a scene put somebody at their entrance at the height their drive last had, which for the day watchman was nought, 3.3 m under the bridge's deck.
  ADR 0029 stopped that from easing him up for seconds; the frame or two at nought stayed.

We do not animate by hand. Every clip below is a take from ARDY, or a window of one.

## Decision

### The ends of a walk are clips of the walk's own take

A clip played once can travel. `"travels": true` in a sidecar takes the clip's path along the ground out of its poses,
straight ahead and smoothed over a third of a second either way, and keeps it beside them as `Clip::travel`.
The body is moved along that path, so the feet and the ground agree however the pace rises and falls.
A loop does the same with its steady speed; this is the one-shot form of it.

Each walk has a clip that sets out from a stand and one that comes to a stand, `<walk>-start` and `<walk>-stop`.
Four are windows of the walk's own take, and a sidecar's `"from"` names the take:
`walk-start` ends where `walk`'s loop begins, `walk-elegant-start` likewise, and `walk-elegant-stop` and `stroll-stop` begin where their loops end.
The two the takes do not hold, `walk-stop` and `stroll-start`, are new takes from ARDY.
Each is the best of 32 samples of two prompts by how near its pose comes to the loop's first, by how near its other end comes to `idle`'s, and by its pace.
`walk-stop` meets the loop within 0.049 m and stands within 0.038 m of `idle`; `stroll-start` meets within 0.026 m and starts within 0.040.

The plan times them, not the driver.
The content step writes each resident's clips into the village as `Resident::setting_out` and `stopping`: how long each lasts and how far it goes, read from the cooked body,
and `stride`, how far one loop of their walk takes them.
`Life::moment` reads a walk that sets out from a stand and ends at one as three parts, `Gait::SettingOut`, `Striding` and `Stopping`, by `along`:
the start as far as its clip goes, the stop likewise, and the loop between walked as much faster as makes up the time the two take.
So the walker arrives when the plan says, and a moment is still a function of the village, the resident and the time.
The loop between is scaled to end on a whole number of loops where the stop begins, so the stop comes in where the loop is at its first pose.
It is walked at most a quarter faster than the walker's pace; a walk too short for that leaves out the stop, then the start, then both.
A hurried walk has neither.

The driver plays `<walk>-start` and `<walk>-stop` from the seconds the plan gives, fades the loop in over the start's last frame,
the stop in over the loop where it was, and the stay in over the stop's last frame.

### A tool lies where the hands come down

Picking a tool up is `put-down` played backwards, and putting it down is `put-down` played forwards. `Played` says which way a bracket's clip runs.
So the hands come down to the same place both times, both of them, on the ground in front of the feet.
The take of picking up reached down with the right hand beside the right foot and the left hand still 30 cm up, and put-down's both-hands pose suits a broom, a rake and an axe better.

A tool belongs to one spot of its place now, `Tool::spot`, and only whoever works at that spot takes it up.
The content step lays it there: flat, its handle along the line from where the left grip comes down to the right, the head past the right,
the point it is held at under the right grip, and on the slope of the ground under its handle rather than sunk at its lowest corner.
Where the grips come down is `PUT_DOWN_GRIPS`, the mean over the nine cooked bodies, measured with the `stay_ends` example.
Each body's own grips come down within 5 cm of it along the ground.
`Tool::grip` and `both_hands` say where a tool is held, in the village, where the game kept its own table.

What is left between where the tool lies and where a hand closes on it is taken up over `GRASP`, 0.15 s, from the frame the hand is lowest:
`Villager::grasp` says how far, read from the plan's time, and `on_the_way` moves the tool that far from where it lay towards the hands.
Putting it down runs the other way and ends with the tool where it lay, so where a tool lies never depends on what was played before it.

`Life::takes_tool` says who has it. Of those at one work at a place, whoever began first takes the tool and keeps it to the end of their stay;
one who began while it was in somebody's hands goes without for the whole of theirs, and neither bends for it nor puts it down.
It is read from every resident's plan, like company.

### Sitting follows sitting down

A sidecar's `"follows"` places a take so its first frame's hips stand where the take it follows leaves them, by `following`.
`sit` follows `sit-down`, and `get-up` follows `sit`.
The hips no longer move as one comes in over the other; the feet do instead, 8 cm, and at street detail the lock holds them where they were put down.
The bench's spot comes 0.10 m nearer the bench, `SEAT_REACH` 0.40, so the hips sit where they sat.

### The ground a scene stands on

`Stage::ground` and `SceneStage::ground` answer `Ground`: `At(height)`, `Level`, or `Unknown`.
A scene shows nobody on ground the stage does not know. One waiting to come on at an entrance there is put there unseen,
so a game that spawns people only near spawns them once the ground has come in.
The template's stage answers `Unknown` where no field has loaded.

## What was measured

**Entrances**, the watch held at 32.1 s, every frame of the loading written with `--film-before`, twelve runs each:
before, in one run of twelve the day and night watchmen were driven seen at height 0 in two frames and drawn there in one;
after, in no frame of any run. The strips are `target/people/ends/enter/before-4-frames-4to7.png` and the films beside it.

**The hand and the tool**, on the first day, the distance from the right grip to the point the tool is held at in the frame the tool leaves where it lay,
and in the frame it comes back:

| Tool and place | Before, up | Before, down | After, up | After, down |
| --- | --- | --- | --- | --- |
| The stall's broom | 146.7 cm | 175.1 cm | 14.5 cm | 14.5 cm |
| The baker's broom | 103.7 | 142.7 | 5.4 | 5.4 |
| The clerk's broom | 97.7 | 140.4 | 2.6 | 2.6 |
| The weaver's broom | 124.7 | 131.0 | 5.0 | 5.0 |
| The woodcutter's hammer | 77.8 | 60.0 | 4.4 | 4.4 |
| The field's rake | 334.6 (farmhand) and 305.6 (smallholder) | | 3.7 (smallholder) | |

Before, the tool went that far in one frame. After, it goes over nine frames, 0.6 to 3.0 cm a frame.
The stall stands on a steep slope: the keeper's feet are 0.1 m above the ground under her hands, and the hands come down as if it were level.
The rake down was not filmed after: the smallholder keeps it past the film's end.
Strips: `target/people/ends/tool/rake-up-before.png`, `rake-up-after.png`, `broom-up-before.png`, `broom-up-after.png`, `stall-up-after.png`.

**The hips at the bench**, on the cooked bodies (`stay_ends`) and in the game (the hips over the ground across each fade):

| | Before | After |
| --- | --- | --- |
| Into the sit, elder's body | 7.6 cm | 0.0 cm |
| Into the sit, largest of nine bodies | 9.3 cm | 0.0 cm |
| Into getting up, elder's body | 6.3 cm | 0.1 cm |
| Into the sit, filmed | 7.7 cm | 0.0 cm |
| Into getting up, filmed, with the take's own motion | 7.2 cm | 0.8 cm |

**The slide**, from ADR 0029's probe on the nine cooked bodies, the most one foot slid in one spell down, free and held, in centimetres:

| Walk | Setting out, a blend | Setting out, its clip | Stopping, a blend | Stopping, its clip |
| --- | --- | --- | --- | --- |
| `walk` | 34.4 / 0.6 | 28.0 / 1.1 | 43.2 / 1.0 | 31.0 / 1.0 |
| `stroll` | 36.3 / 0.6 | 29.2 / 0.7 | 47.9 / 0.9 | 28.2 / 0.9 |
| `walk-elegant` | 72.1 / 0.9 | 21.8 / 0.7 | 46.4 / 0.6 | 30.3 / 0.7 |

The clips on their own paths, with no fade either side, slide 5.7 to 12.2 cm free, as the loops do at their pace; most of what is left is the fades from and into the stand.
Held, the feet stay within 1.1 cm, as before. The other cases of the probe did not change.
In the game, filmed on the first day, three walks set out and three came to a stand, one of each in each walk.
The held feet slid about as much as before: 4.7 to 30.2 cm in all over each film, against 5.5 to 26.5,
and 1.3 to 7.0 cm at most in one spell, against 1.1 to 9.7.
Strips: `target/people/ends/walk/*-compare.png`, the blend above and the clip below.

The clips of setting out last 1.4 to 3.1 s and go 0.5 to 2.4 m; of stopping, 1.2 to 3.5 s and 0.2 to 2.8 m.
A walker loses 1.7 to 2.2 s to the two against walking the same ground at pace, so a walk shorter than 7 to 12 m, by the walker, goes without one or both.

**Bytes.** A body's file is 5.68 to 6.06 MB where it was 5.58 to 5.97, and 5.06 to 5.26 MB with BC7 maps where it was 5.00 to 5.16:
two more clips each, and the path of each. The takes in the repository grew by two, 0.6 MB.

**Stills.** `road`, `watch-day`, `walk-storm` and `watch-night-storm`, ten runs each of the build after, as ADR 0029's "Since" took them:
every run of each drew the same pixels as every other, and none failed the repeat check.

**Frame times**, median and 95th percentile, three runs each, the build before these changes on its own content and the build after on its,
run one after the other in turn on this machine's RTX 4090:

| Shot | Before | After |
| --- | --- | --- |
| `spawn` | 14.00 to 14.41 ms, 16.18 to 16.43 | 14.97 to 15.30 ms, 17.21 to 17.60 |
| `green` | 14.86 to 15.18, 16.83 to 16.97 | 15.76 to 15.94, 17.90 to 18.21 |
| `cottage-inside` | 16.09 to 16.42, 18.50 to 18.80 | 16.24 to 16.54, 18.81 to 19.03 |
| `far-view` | 7.97 to 8.19, 8.99 to 9.05 | 8.74 to 8.82, 9.78 to 10.31 |

The after build is up to a millisecond slower in this sequence. We did not find what in it costs that.
The GPU's time is the same within 0.15 ms, so it is on the CPU, and the people's code is under a tenth of a percent of a profile of either.
`far-view`, which has nobody in it, timed alone came out the same for both builds and for each build on the other's content, 7.3 to 7.6 ms.
And a build that differs from the after build only by a filter in the colliders' setup, which runs as a building loads, was 0.5 to 1.2 ms slower than it at `green` and `cottage-inside`.
So a rebuild moves these shots by as much as the difference, and we cannot say the difference is the change.

## What it costs

- **Breaking.** `Ground` replaces `Option<f32>` in both stages. `Bracket`'s ends are `Played`. `Tool` has `spot`, `grip` and `both_hands`; `Resident` has `stride`, `setting_out` and `stopping`; `Moment` has `gait`; `Retarget` has `shift` and `travels`; `Take` has `follows`, `from` and `travels`. `CarryToolsPlugin::grip` is an `Option`. A cooked body is version 4, so every body is cooked again.
- **A walk is longer to start and to stop.** A walker barely moves for the first half second of `walk-start` and `walk-elegant-start`, and the loop between is walked up to a quarter faster to make up for both ends.
- **A tool lies in front of one spot.** At the field three spots hoe and the rake lies at one, the one most worked at; whoever hoes at another goes without, as a second worker did already.
- **A tool's place is a mean.** The grips of the nine bodies come down within 5 cm of `PUT_DOWN_GRIPS` on level ground; a slope adds to it, 14.5 cm at the stall. `GRASP` hides it, and a tool can be seen to drift into the hand on a slope.
- **The tools' grips moved into the village file**, where the game had a table of its own. A game with other tools says so in the village or overrides with `CarryToolsPlugin::grip`.
- **The feet move as a sitter settles**, 8 cm. The lock holds them at street detail; further off they slide over the fade.
- **A scene played where the game knows no ground does not show its people there.** In the template that is past the streamed chunks, 100 m from the player; a required role waits for its ground as for anybody not spawned, and the scene fails after `ScenePlay::WAIT`.
- **`Life::takes_tool` reads every resident's plan** for everybody at a tool's work, each frame, as company already does.

## Alternatives

- **Ease the body's pace at the ends of a walk** with the loop playing by distance. ADR 0029 measured it: held feet slid no less, and the body still walks the stand's legs.
- **Time the ends in the driver** by reading the plan's moment at another time. It needs no change to the village, but `Life::moment` would then not say where the walker is drawn, and every other reader of it would be off by up to a metre and a half.
- **Lay each tool where the hand comes down for the body that takes it**, by moving it when nobody looks. Where a tool lies would depend on who took it last, and a still would not repeat.
- **Move the worker to the tool** for picking it up: a short walk to where the tool lies, and back. It changes every plan with a tool in it, and needs a take of stepping.
- **Keep `pick-up` for picking up.** Its hands come down beside the right foot, 0.35 m from where `put-down`'s do, so the tool lies for one and jumps for the other.
- **Anchor sitting by the hips.** The walk into the sit ends standing on the spot, and the hips of the first frame of sitting down are over the feet, so the anchor of sitting down has to be the feet; following is what lets the others agree with it.
- **Hide an actor whose ground is not known in the driver, not the scene.** `apply_drives` cannot tell a made-up height from a real one; only the stage knows.

## What is still short

- **The robe passes through the bench's edge** as the elder gets up, for about 0.5 s. Neither the spot nor a window fixes it: her hips sit 0.46 m up and the seat's top is 0.42 to 0.44, so wherever her hips are over the seat, her seat is in it, and at its edge the robe goes through it as she rises. The take's sitter is taller than she is. Strips: `target/people/ends/sit/get-up-before-back.png` and `gu-after-back.png`.
- **A tool still drifts on a slope**, 14.5 cm at the stall over nine frames, because the arms do not reach for it.
- **The jog has no start or stop.** Its take holds both, a stop from 1.65 s and a start from 4.4 s; a hurried walk has no ends in the plan yet.
- **Turning on the spot is still two quick steps**, before setting out.
- **The ends of a walk do not show at mid detail** any better than the walk does: a walker there is posed every second frame.
- **The frame times** are up to a millisecond slower in the four shots run in a row, and we could not say whether that is the change or the build.
- **`traveller` still draws two ways**, as ADR 0029's "Since" left it: three or four pixels where a hip of the far house's roof meets its ridge differ, by up to 12 levels, in 5 runs of 12 and 2 of 12 taken plainly, 3 of 24 with every frame logged, and 12 of 24 with the haze and particles off. With `--log`, the runs that drew otherwise had every person in the same place, pose and clip from frame 23 on, and the films' first frames all drew alike. So it is not the people, the smoke or the haze. A tie in depth between two surfaces at the ridge, settled by the order the pieces are drawn in, which follows the order they loaded in, fits what we saw; we did not show it.

## Consequences

- `ashlar_people_scene::Ground`, re-exported from `ashlar-people-scene-bevy`.
- `ashlar_people_anim::following`, `Clip::travel`, `Clip::with_travel`, `Clip::travelled` and `clip::travelled`.
- `ashlar_people_life::{Gait, Gather, along}`, `Life::takes_tool`.
- `ashlar_people_life_bevy::{Played, GRASP, on_the_way}`, `Villager::grasp`.
- The template's content step lays tools with `streets::laid` and `PUT_DOWN_GRIPS`, gives each tool a spot and a grip, writes each resident's walk ends, and cooks six clips of setting out and stopping.
- The template game films with `--film-before`, logs a still with `--log`, and logs hips, grips and tools.
