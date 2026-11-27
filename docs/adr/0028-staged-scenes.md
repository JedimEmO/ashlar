# ADR 0028: Staged scenes

Status: accepted, 2026-11-26.
Amended 2026-11-27: the teeth drop with the jaw, the chin no longer creases, the eyes read in any light,
the mouth opens further and reads dark inside, a head for close-ups has a colour map of its own, and the robe's neckline is whole.
Amended 2026-11-27 by ADR 0029: the feet of a scene's people are held to the ground like everybody's.
Amended 2026-11-27 by ADR 0030: the takes for scenes are made, bar a shake of the head, and the watch at the bridge is acted with them.
Amended 2026-11-27 by ADR 0031: a stage says whether its ground is at a height, level or not known yet, and a scene shows nobody on ground it does not know.

## Context

Since ADR 0024 anything can drive a person by writing their `PersonDrive`,
and take them over from their everyday driver with a claim.
Nothing had: the planned day was the only driver in the game, and the storm still went through the plan.

The owner wants cutscenes, close-ups and authored sequences with several people in them.
There are two kinds.
A *staged* scene is people going to marks, turning, playing the takes they have, saying lines, waiting on each other,
and a camera cutting between framed shots; then everybody goes back to what they were doing.
A *choreographed* scene is two people shaking hands, a hand on a shoulder, lips moving to a recorded voice,
a sword drawn from a hip: motion that has to be authored for the moment, or placed exactly between two people.

This record is the first kind, built so the second can be added without breaking it.

Two things stood in the way of a close-up.
At street detail the face keeps only the two shapes that blink, and nobody had looked at an open mouth.
And a person's head was read once, at spawn, so a head cooked for close-ups had nowhere to go.

## Decision

A scene is a script, planned ahead from where its people stand when it starts and read back at any time.
It is one more driver: it claims its people, writes their drives while it holds them, and lets them go where it leaves them.
Its people can be drawn, for the length of it, with heads cooked for close-ups.

### A script

`ashlar-people-scene` has no Bevy. A `Script` is roles, marks on the ground,
a track of beats for each role and a track of shots for the camera, written in RON:

```ron
(
    roles: [(name: "day"), (name: "night", enter: Some("road"))],
    marks: {
        "post": (at: (113.6, 65.7), facing: Some(0.0)),
        "relief": (at: (112.4, 64.7)),
        "road": (at: (99.0, 63.9)),
    },
    tracks: {
        "day": [
            Wait(Reached("night", "here")),
            Face(Role("night")),
            Look(Some(Role("night"))),
            Say(line: "Quiet on the road today.", for: 3.0),
        ],
        "night": [Walk(to: "relief"), Point("here"), Face(Role("day")), Look(Some(Role("day")))],
    },
    camera: [
        (frame: TwoShot(a: "night", b: "day"), fov: 34.0, lasts: Reached("night", "here")),
        (frame: OverShoulder(of: "night", onto: "day"), fov: 32.0, lasts: For(3.0)),
    ],
)
```

Nothing in it says when anything happens.
The night watchman walks at his own walk's speed, the day watchman waits until he is there,
and the first shot lasts until he arrives.

The beats are these, and no more:

| Beat | Does |
| --- | --- |
| `Walk(to, way, gait)` | Walks to a mark in the role's own walk, or another clip that travels; straight, or by the way the game finds; turns to the mark's facing on arriving |
| `Place(at)` | Puts the role at a mark at once: a cut |
| `Face(target)` | Turns where they stand to a mark or a role |
| `Play(clip, for)` | A clip for so many seconds, or once through |
| `Say(line, for, clip)` | The talking clip, a mouth that moves, and a cue with the line |
| `Stand(clip)` | The clip they wait and turn in from then on |
| `Wait(For / At / Reached)` | Stands for so long, until the scene's clock reads a time, or until a role reaches a point |
| `Look(target)` | Turns the head to a mark, a role or the camera, or back to the front |
| `Expression(face)` | Puts on a face, or takes it off |
| `Point(name)`, `Cue(name)` | Names a moment for others to wait on; sends the game a cue |
| `Show`, `Hide` | Shows or hides the role |

A shot is a `Frame` with a field of view, how long it lasts and a `Move`:
`Fixed` from a mark looking at something, `CloseUp` on a role's face from an angle,
`TwoShot` of two people side on, `OverShoulder` of one onto another,
and a `Push`, a `Pan` or a `Rise` eased over the shot.
A frame is worked out each moment from where people are, so a two-shot follows a man walking up.
A shot framed on a role nobody plays frames as the shot before it did.

A role can be optional, and can have an entrance:
somebody further than `within` metres from where their track first goes, or indoors, is put there when the scene starts and walks in.
That is how a resident at home across the village comes to the bridge.

`Beat`, `Frame`, `Move` and `Expression` are `#[non_exhaustive]`, and every field a script can leave out has a default,
so a beat added later breaks neither a script nor a crate that reads one.
`Script::from_ron` reads a value that may be left out without `Some`.

We left out: a path drawn in the script, two beats on one track at once,
a turn to face the camera, cuts by frame number, camera rolls and focus pulls, crowds of extras, and branching.
A three-person scene needed none of them.

### Planned ahead

`Staged::plan(script, cast, lost, stage)` works the whole scene out at once,
as `ashlar-people-life` works out a day.
Each role starts from how their everyday driver last left them: their place, facing, clip, how far into it and their look.
The tracks are played in the order of their clocks, the furthest behind first.
A wait is resolved when the point it waits for is reached;
a turn to face somebody is planned once their track has got as far, or once it is known they are standing still until then.
Tracks that wait for each other are refused when the scene is planned, not found stuck while it plays.

`Staged::moment(t, stage, aspect)` reads it back: every role's feet, facing, clip, the clip they are leaving,
look and face's weights, and the camera.
It is a function of the script, the cast as they stood, the game's ground and ways, and the roles lost, and nothing else.
So a still at twelve seconds is the same each time,
and skipping to the end puts everybody where the script leaves them.

Nobody pops.
A role starts exactly where they stood, and leaves the clip they were in over a fade.
One who was walking turns as they walk on; one standing turns before setting off.
Turns take what the planned day's take, 0.4 s and up to 1.4 s for a turn right about, eased.
A look moves its point from ahead of the person to what they look at over half a second,
and a face comes on over 0.4 s.
Corners are rounded as the planned day's walks round them.

### Played on people

`ashlar-people-scene-bevy` plays a `ScenePlay`, an entity with the script's handle, who plays which role,
heads for close-ups by role, a claim's name, `"scene"`, and its priority, 100.
It waits for the script and for everybody cast to be spawned, putting those with an entrance at it so presence spawns them there,
and gives up on a role after ten seconds: an optional one is left out, any other fails the scene.

Then it claims everybody, plans, and each frame in `DrivePeople::Write` writes their `PersonDrive` and their `PersonFace` from the moment.
`pause`, `resume`, `skip`, `stop` and `hold_at` work its clock; a still is `hold_at`.
At the end, or when skipped or stopped, it releases them where it left them,
and their everyday driver has them again from there.
What happens comes as `SceneEvent`s: started, each cue, a line said, a point reached, a cut, a role lost, skipped, stopped, ended, failed.
`Staged::said(t)` is the line being said at a time, for subtitles that are right in a still too.

The game's ground and ways come through `SceneStage`, a trait the game implements on a resource of its own,
as the planned day's `Footing` is.
The scene knows no navigation: a walk the script says is found asks `SceneStage::path`.

A person something stronger claims during a scene is lost to it.
We chose this over pausing the scene or stopping it for anybody:
a role the script says is optional is let go for good, and the scene is planned again with that role ending there,
so whoever waited on them goes on from then, and nothing before it moves;
a role that is not optional stops the scene, and everybody is let go where they stand.
A scene that loses the man it is about has nothing left to show, and one that loses a bystander should not stop for it.
The role does not come back: when the stronger claim lets go, the everyday driver has them.

### The camera

The scene does not own the game's camera. `SceneView` is where the scene wants a camera this frame.
`SceneCamera` on a camera has the scene put it there, after the game's own systems have moved it, and put back its field of view after.
The template's camera is also its `PeopleView`, so the levels of detail are worked out for the shot.
At 0.9 to 1.05 m a close-up is well inside street detail; a person who is close-up is not merged.

A shot aims at a person's eyes, which the Bevy side takes from the head's bone when the scene starts:
1.71 m up for the watchmen and 1.46 m for the elder, where one height for everybody framed the elder's chin.

### Faces and close-ups

`PersonFace` on a person's root is new in `ashlar-people-bevy`: weights of the face's shapes by name,
added to the preset's and held to 1. An expression is a few of them held still:
`Smile`, `Grin`, `Stern`, `Worried`, `Surprised`, `Sad`, or shapes by name.
`ExpressionPreset` pulses its weights, which was right for a viewer and is wrong in a scene.

A line moves the mouth.
It is not lip sync: syllables of 0.14 to 0.30 s are drawn from the line's text,
each an open, rounded, wide or closed shape of the jaw and the lips, with a pause now and then and an ease in and out.
(Amended 2026-11-27: an open syllable is `jawOpen` 0.35 where it was 0.2, since the teeth now drop with the jaw.)
The same line moves the same way each time.

`CloseUp` on a spawned person draws them with another head, cut for their body, once it has loaded;
taking it off gives them their own again and drops the other.
Nothing else of the person is touched: the skeleton, the pose, the clothes and the merged meshes are as they were.
A scene puts it on everybody it has a head for while it plays.

`PeopleDetail::CLOSE_UP` is `PORTRAIT` with the skin's maps no larger than the street's, since a head's skin is drawn with the body's maps,
and `PeopleWorkshop::keeping_shapes` keeps only the face's shapes named.
(Amended 2026-11-27: a head cooked at it keeps its own colour map, `PeopleDetail::head_maps`; see below.)
The template's content step cooks the two watchmen and the elder at it into `people/close/`, beside the street files,
keeping the 26 shapes a scene moves, `face::FACE_SHAPES`, of the 52.

### In the template

`examples/integration-content/scenes/watch.scene.ron` is the watch changing at the bridge at dusk.
The day watchman stands at his post; the night watchman walks up the road;
the elder comes down the bank to look on.
The day watchman hands over, the night watchman answers, the elder frets about a lamp,
the day watchman laughs at that, waves and walks off, and the night watchman takes the post.
It is eight shots in 43 s: a wide from the bridge as he walks up, a two-shot as they meet,
an over-the-shoulder each way, close-ups of the elder worried and the day watchman smiling,
a wide of the wave and the walk-off, and a close-up of the night watchman, stern, watching him go.
The content step copies it into the game's assets, checked.

`G` plays it, `Enter` skips it, and it plays once a day as the clock passes 17:36 when nothing is taking stills.
The lines are shown at the foot of the screen.
The player stands still while it has the camera, and the three walk back into their day after it.
`--scene watch --scene-at SECONDS` holds it at a time for `--screenshot` or `--time`,
`--no-close-ups` plays it with everybody's own head, and `--scene-after SECONDS` waits before it plays.

Everybody waits with their hands on their hips: the `idle` take looks round over the left shoulder, up to 108°, and `listen` scratches the head.
(Amended 2026-11-27 by ADR 0030: everybody waits in `stand`, which shifts its weight and does not look round.)
We found that because a close-up showed the back of the night watchman's head.

The planned day leaves the clip it was handed a person in over a fade, where it cut to its own.
That is a change in `ashlar-people-life-bevy`, and a test holds it.

## What was checked

Headless tests in `ashlar-people-scene`, over a three-person scene at a bridge:
waits hold a role until another reaches their point; a moment is the same however and in whatever order it is asked for;
the scene starts exactly where people stand, and at 60 Hz nobody moves faster than their walk or turns more than 4 rad/s;
at its end, and a minute after, everybody is where the script leaves them;
somebody far off or indoors starts at their entrance; a missing optional role is left out and nobody waits for them, and a missing role that is not optional is refused;
a role lost partway ends there and the others are where they were up to it;
tracks that wait for each other are refused; somebody can turn to face one who is waiting for them;
a look comes on without a jump, a line moves the mouth and nothing else does, and a face is held.

In `ashlar-people-scene-bevy`, with a driver written in the test as the everyday driver:
a scene takes three people, holds their claims, plays through, and gives them back where it leaves them, and the driver walks one on from there;
nobody jumps or spins at the start, during or at the end; the lines come as cues in order;
the camera goes where the shots are and back after; skipped, everybody is where the script leaves them and no line is said;
a still held at nine seconds is the same after 5 frames and after 40;
a stronger claim on an optional role loses her for good and the scene ends as planned without her line;
one on a role the scene needs stops it and lets everybody go where they stood;
and a scene plays without an optional role nobody was cast in.

In the template's tests, with the library's drive, the planned day and the scene and nothing of the game's:
three residents a minute into their day are taken into a scene, walked, turned and talked,
and given back eleven seconds later; nobody jumps or spins through any of it;
on the first frame after, each is in the clip the scene left them in or fading out of it;
and each walks back into their day and is from then on exactly where their plan has them, at 49 to 72 s after the scene.

In `ashlar-people-bevy`: a close-up head is put on and taken off with nothing else of the person changed, and let go;
one cut for another body is not put on; a face laid over the preset moves the shapes it names and no others.

Stills of every shot, at a third and two thirds through each, and the cut back to play,
at 1280 by 800 from the release game, are the contact sheet `target/people/scenes/final/sheet.png`.
We looked at each.
The heads are in frame, and at the height of each person's eyes;
in the over-the-shoulders each man looks at the other; everybody stands on the ground;
nobody walks through anybody since the day watchman steps off behind the post before the night watchman takes it;
the clothes, hair and heads are whole.
The smiles, the elder's worried brow and the night watchman's stern one read in the close-ups.

With no scene playing the game draws what it drew.
We took the seventeen standard stills of ADRs 0024 to 0027 with this build and with the commit before it, built from the same tree.
Fifteen match to the pixel or within 8 pixels and a summed change of 34.
`walkers` differed by 232 pixels in one of two runs of this build and not in the other.
`watch-back-storm` differs by 55,077 pixels, each by at most 10 levels, between this build and the last, and as much between two runs of the last: the rain.
In one run of the seventeen the `watch` still stopped on a command for an entity that had been despawned;
three runs more of it with this build and two with the last did not, and we did not find which command it was.

What the stills showed that we did not fix:

- **The teeth do not drop with the jaw.** The teeth and the tongue are skinned to the head and have no shapes. With `jawOpen` the lips part over both rows of teeth, which fill the opening as one grey band. The mouth opens a fifth of the way at most for that reason. (Fixed 2026-11-27, see below.)
- **The skin under the chin folds.** As `jawOpen` grows, edges under the jaw shrink to under a third of their length and the skin creases in a jagged line, which shows from 1 m. The shape is the body pack's own. (Fixed 2026-11-27: the crease was the normals, see below.)
- **The eyes read as dark slits** in the low sun, with the street head and the close-up one alike. (Fixed 2026-11-27, see below.)
- **The face is as soft as the body's maps.** A head's skin is drawn with the body's 1024 maps over the whole body, so a close-up is not sharper in the skin than street detail. The eyes, lashes, brows and hair are. (Amended 2026-11-27: maps of the head's own at 2048 did not make it look sharper, see below.)
- **The talking take gestures**, and its hands come into a close-up at a metre. (Amended 2026-11-27 by ADR 0030: a line in a close-up is said in `talk-quiet`, whose hands stay at the waist.)

Headless, the frame a scene starts in takes 6.4 to 7.4 s, with the close-up heads and without:
a headless capture compiles each pipeline in the frame that first needs it,
and the scene brings two people in from far off and points the camera somewhere new.
A window compiles them without stopping the frame; we did not measure that, nor a scene played from a key.

### The teeth, the chin, the eyes and the head's map

This part was added on 2026-11-27.
The teeth did not drop because the cook dropped what moved them.
The body pack's `jawOpen` moves the lower row of the teeth, 68 of their 136 vertices, and the whole tongue,
and leaves the upper row with the skull; `jawForward`, `jawLeft`, `jawRight` and `tongueOut` move them too.
The bake carried none of it onto the teeth.
We take the pack's shapes onto the teeth and the tongue, scaled as the skin's are,
rather than carrying them over from the skin nearest them: the tips of the lower teeth are nearest the upper lip, which stays.
A shape that moves a part by less than half a millimetre is left off it, which drops the pack's `mouthFunnel` from the front teeth.
A close-up keeps the kept shapes that move them, which of the 26 is `jawOpen`.
The pose gives every part with shapes the weight of the skin's shape of the same name, through `AshlarPerson::shaped_parts`.
A `.head` is version 3.

The crease under the chin was not the shape.
A shape's normals were worked out over the skin after it is cut along its UV seams, so a vertex on the jaw's and the neck's seams
had the faces of one side only. Its normal turned by up to the whole way round under any shape at all, a blink as much as `jawOpen`,
and drew a jagged line wherever a seam runs. They are worked out over the skin as one surface.
The shape still shortens the edges under the jaw. At an open syllable's 0.35 the shortest is 0.51 of its length on the night watchman,
0.59 on the elder and 0.73 on the day watchman, and no face of the head turns by more than 60°.
The night watchman's are short at rest, his chin's shape blended into his brother's neck; no fold shows, and his collar hides most of it.
Taking the shape through the local stretch of each body, a deformation transfer, made it worse, so we left the shape as it is.

The eyes were dark because the wet coat over them was seen edge on.
The eye's clearcoat took the material's coat normal, which over the eyeball turns away from the camera,
so the coat mirrored the sky at nearly its whole strength and let almost no light through to the iris and the white.
We take it to be why ADR 0027 found the sky's reflection washing the iris out at 0.3.
The coat lies on the eyeball's own normal. The reflection stays at 0.08; with the coat right, 0.08 and 0.3 look alike outdoors.
We tried two things first and dropped them: taking the eye's shadow from outside the lids, and leaving screen-space occlusion off the eye.
Neither changed a still by more than a level or two.

A head for close-ups keeps its own colour map, at 1024, over the body's normal and roughness maps.
The night watchman has his stubble back in a close-up on his brother's body. The skin is no sharper:
at 2048 we could not see a difference in the close-ups, since the bake paints little that 1024 does not hold.
The face's islands span the whole atlas, so a head's own map is a whole one.

Checked: in `ashlar-people`, on the pack, the lower row and the tongue drop and the upper row stays,
the lower row by a median of about what the skin nearest it moves; every vertex cut off a seam turns its normal as its twin does,
and a blink turns no normal below the eyes. In `ashlar-people-bevy`, the teeth driven are the head's and, after a change of heads, the close-up's;
a head with its own map is drawn in it, at its own colour, over the body's other maps, and the skin below the neck is as it was.
In `ashlar-people-bake`, a head cooked with `head_maps` keeps its colour map and no other.

Stills, all in `target/people/mouths/`: the elder's line and the day watchman's at every 0.1 s before and after,
`before-elder-sheet.png`, `after-elder-sheet.png`, `before-day-sheet.png` and `after-day-sheet.png`;
the three close-ups and the two-shot at 8, 12 and 17.6 and in a storm, `eyes-before-sheet.png` and `eyes-after-sheet.png`.
In the after stills the lips part over the dark of the mouth and the tongue, the chin is smooth,
and the irises and whites show in all four lights, near and at five metres, with no glow.
The seventeen standard stills differ from the last set only at the watchmen's eyes, by at most 64 levels over 28 pixels.

What they showed that we fixed after: the open mouth was a light blue-grey band, and the elder's neckline showed black and grey blocks.
The stills of that are `final-elder-sheet.png` and `final-day-sheet.png`, with `mouth-before-after-elder.png`, `mouth-before-after-day.png` and `neckline-before-after.png`.

The band was the teeth. Drawn in flat colours, every pixel of it was a tooth and the dark part the tongue;
there was no gap onto the inside of the head or the sky.
The teeth were lit as if in the open, by a dusk sky with nothing in the mouth to keep it out,
so their grey-white enamel read as the sky's lilac. Taking their mirror image away or tinting them changed little,
since nearly all their light was the sky's diffuse light.
They are shaded now at each vertex by how far into the mouth it is and which way it faces: all of the light at the front of the incisors,
falling off over 1.2 cm to a twentieth, and warming towards light come in off the mouth's walls.
The front gets half the light outside, where all of the teeth got three tenths, and the enamel is ivory.
It costs a colour a vertex, 362 vertices a head, and no geometry.
The open mouth is now the darkest thing on the face, at dusk and at noon, with a thin lilac-grey line where the lower teeth meet the lip.
The upper incisors end 1.4 mm above where the lips meet, so they stay behind the upper lip, which `jawOpen` does not move.
That is the pack's own, and we left it.

The blocks at the neckline were two faults. The robe's wide neck shows the tops of the shoulders,
and the shoulders' skin, cut with the upper arms into one piece, was hidden under the sleeves,
so the inside of the robe showed there in the steps of the skin's regions.
The shoulders are a skin piece of their own, and a jacket with a bound neck covers the upper arms and not the shoulders.
Showing the shoulders under every jacket instead put the day watchman's shoulder through his gambeson, so a collar still covers them.
And the robe's binding and wrap facing were fitted to the same shell as the robe, lay in one surface with it and fought for each pixel;
trim stands 2.5 mm off the skin's normal after it is fitted, and 177 of the binding's vertices within half a millimetre of the robe became none.
A person whose shoulders show draws one piece of skin more: the clerk in her dress draws 21 parts where she drew 20, and the same 76,380 triangles.
The seventeen standard stills differ at the plackets and collars of the jackets by up to 56 levels, and on the green the elder's neckline is whole.

| | As cooked on 2026-11-26 | With the teeth's shapes | And the head's own map |
| --- | --- | --- | --- |
| A close-up head on disk, BC7 | 3.96 to 4.26 MB | 3.94 to 4.24 MB | 4.64 to 4.98 MB |
| The night watchman's, meshes and maps on the GPU, BC7 | 8.20 and 5.42 MB | 8.22 and 5.42 MB | 8.22 and 6.82 MB |
| Loaded, BC7, warm, three runs a head | | 31 to 34 ms, 53 the first | 37 to 43 ms, 55 the first |
| The two-shot at 12 s, three close-up heads, median of 300 frames | | 9.44 to 9.54 ms | 9.32 to 9.88 ms |

The first column is the files as they were. A load is `HeadLoader` in an app with no renderer,
timed from the request to the asset loaded, which leaves out the upload; it is not the measure the table above took.
The frame times are three runs each in one session; the same view with the street heads took 9.01 to 9.29 ms,
so the three close-up heads cost about 0.3 to 0.6 ms. The teeth's shapes add 0.02 MB on the GPU, and the head's map 1.40 MB.
At 2048 the map took the night watchman's to 5.89 MB on disk and 11.01 MB of maps.

## What it costs

The heads cooked for close-ups, three of them:

| | Street head | Close-up, 52 shapes | Close-up, 26 shapes |
| --- | --- | --- | --- |
| On disk, plain | 2.46 to 2.78 MB | 6.44 to 6.73 MB | 6.00 to 6.30 MB |
| On disk, BC7 | 1.74 to 2.11 MB | 4.39 to 4.70 MB | 3.96 to 4.26 MB |
| The night watchman's, meshes on the GPU | 2.74 MB | 14.12 MB | 8.20 MB |
| Its maps on the GPU, plain and BC7 | 4.37 and 1.09 MB | 21.67 and 5.42 MB | 21.67 and 5.42 MB |
| Loaded, BC7, from this machine's disk | 18 ms | | 47 to 83 ms |

The GPU numbers are `person_stats`'s estimate, 48 bytes a vertex a shape, as ADR 0026 estimated:
the 50 shapes more came to 11.4 MB, against its 11.8.
Keeping 26 halves that. The maps are most of the rest: the eyes and the hair's cards at 1024 and the rest at 512, where the street's are 256 and 512.
A load time is one run of `HeadLoader` in an app with no renderer, so it leaves out the upload.
Each head takes 3.7 to 3.9 s to cook.

Frame times, `--time` over 300 frames held still, at 1280 by 800 on this machine's RTX 4090, three runs each, each run's median:

| Shot | The scene | The scene, street heads | No scene, the walker at the shot's place and heading |
| --- | --- | --- | --- |
| The two-shot at 12 s, three people within 10 m | 10.25 to 10.46 ms | 9.59 to 9.81 | 9.79 to 10.07 |
| The elder's close-up at 26 s | 13.87 to 14.06 | 13.70 to 13.97 | 15.75 to 15.95 |

The heads for close-ups cost about 0.6 ms with three of them in view and 0.1 ms with one.
They have the same 36,500 triangles a head as the street's; what they add is the 26 shapes, the larger maps,
and shadows from their small parts, since `PORTRAIT` keeps those: 26 parts cast in the two-shot where 18 did.
The run with no scene is not the same view: the walker's eye is lower than the shot's, and the people are where their day has them,
so it says the scene costs about what the view does, and not more closely than that.

- **Two more crates.** A game with scenes links `ashlar-people-scene` and `ashlar-people-scene-bevy`; `cargo tree` of either names neither the planned day nor navigation.
- **A scene does not know the game's walls.** A straight walk goes through what is in the way; a found one asks the game.
- **The scene holds its plan.** Something that moves a person during it, other than a stronger claim, is overwritten the next frame.
- **Ten seconds' wait.** A scene with somebody not spawned in ten seconds plays without them, or fails.
- **Additions to `ashlar-people-bevy`**: `PersonFace`, read by the pose; `CloseUp`, with `swap_heads` in `DressPlugin`'s chain. Nothing changes for a person with neither.
- **Breaking in the template's content step**: `CookedPeople` is no longer `Eq`.

## What is still short

- **Teeth and tongue on the jaw.** They need a `jawOpen` shape of their own, carried over from the skin nearest them in the cook, and the pose to drive the shapes of every part, not only the skin's. (Done 2026-11-27, from the pack's own shapes.)
- **Lip sync.** A line's mouth is drawn from its text. Visemes from a recorded voice would replace `face::mouth` and nothing else.
- **A head's own skin maps for close-ups**, 4.2 MB a person with BC7 by ADR 0026's arithmetic, for a face sharper than the body's maps. (Amended 2026-11-27: the colour map alone is 1.40 MB, and 4.2 MB is three maps at the body's 1024, no sharper than the body's. A sharper face needs a skin bake with finer detail first.)
- **Teeth that read as teeth.** A mouth's inside lit as a share of the light outside reads blue under a dusk sky. Teeth need light that has come in off the mouth, and more than 68 vertices a row. (Amended 2026-11-27: the mouth is shaded by depth and reads dark; the teeth are still 68 vertices a row.)
- **Takes for scenes.** None of these exist, and we did not make them: a handshake, a nod, a shake of the head, pointing, a shrug, beckoning, bowing, a hand raised to stop somebody, giving and taking a thing, sitting down and getting up as two takes, standing still with no look round, listening with the hands down, and talking with small gestures for close-ups. (Amended 2026-11-27 by ADR 0030: all but the handshake and the shake of the head are made, the listening nods slowly, and the watch at the bridge plays a raised hand, a point, two nods, a bow and a shrug.)
- **The last shot is held until the last track ends.** The template's holds the night watchman's close-up 3 s longer than written while the day watchman finishes his walk off.

## Choreographed scenes

None of these is built. Each says what it needs and where it goes in.

- **Clips not in a person's body**: a take imported for one scene, or bound to it. A clip source beside `PersonClips`, which the pose already reads by name, and a field of `ScenePlay` that binds takes to roles. The script names clips by name already, so it does not change.
- **Two-person takes**, a handshake or an embrace, placed exactly and started together. A beat `Together(clip, with, at)` that plans both tracks from one mark and one clock; the planner already resolves two tracks at one time. The takes have to be generated for two.
- **Hand and finger poses.** The skeleton has no fingers. They need bones in the body pack and a pose layer over the clip, like the look.
- **Lip sync from audio.** A viseme track per line in place of `face::mouth`. (The teeth are on the jaw since 2026-11-27.)
- **Props in hands from a beat.** `CarryToolsPlugin` already puts a loose thing on a socket. A beat `Hold(thing, socket)` would write what to carry, the way the plan's activity does.
- **Cloth for hero shots.** `PeopleDetail::cloth` simulates skirts and cloaks in the bake's spawn; a cooked garment cannot. It needs the cloth's particles in the `.garment` and a system that runs them while a `CloseUp` is on.
- **IK targets**: a hand on a shoulder, feet on steps. `ashlar-people-anim` solves two-bone legs already. `PersonDrive` would carry an optional list of targets, a bone and a point, which the pose solves after the clip. That is the one field the drive would need; we did not add it.

## Alternatives

- **Beats on a timeline of seconds.** Simpler to plan, but every walk's length would be written in by hand and wrong for the next person's stride. Waits for points read back the same way and need no numbers.
- **Plan each frame from the last.** No replanning on a loss, but a still at a time would be the end of a run of frames, and a skip would have to play them all.
- **Stop the scene when anybody is lost.** One rule, but a bystander taken by a storm would end the watch changing.
- **Own the camera.** A scene camera entity of its own is easier to reason about, but the levels of detail, the lens and the look are the game's camera's. A component on the game's camera and a resource for a game that drives its own leave them be.
- **Close-ups as a level by distance.** A close-up head for anybody within a metre would hold faces nobody frames. A component a scene puts on is held only while a scene wants it.
- **Keep all 52 shapes.** 5.9 MB more on the GPU a head for shapes no expression or line moves.
