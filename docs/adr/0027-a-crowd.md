# ADR 0027: A crowd

Status: accepted, 2026-11-26. The cook for close-ups is amended by ADR 0028, and the eyes by ADR 0028 on 2026-11-27.
Amended 2026-11-27 by ADR 0029: one just come into view, or spawned, is posed the frame they are drawn, whatever their level.

## Context

A person at street detail is 85,000 to 130,000 triangles in 19 to 24 skinned draws.
Eleven of them were affordable on this machine.
The owner wants towns, markets and a street of dozens,
and before this record a hundred people in the hamlet's main view took the frame from 20 ms to 28.5 ms.

Nothing got cheaper with distance.
The game took shadows away past 45 m, and the cook drew a few small parts only near,
but a person at 40 m was still some twenty skins, each with its own copy of the skeleton's joints,
posed every frame with a face that blinked.
Every resident was spawned and held on the GPU wherever they were.

Two old faults were in the way.
The night watchman's eyes read white near,
and the content step left a `.body` behind when its owner moved to another body.

## Decision

A person costs what their size on screen deserves.
Past street detail they are one mesh in one material, posed less often and with no face;
out of the camera's view and not near, they are not posed at all;
and a game can have many more people in its world than are spawned,
with the library asking for each one's files only while they are within range.

### Levels of detail

A person is drawn at one of three levels, by how many pixels high they stand on the screen
of the camera people are seen from, `PeopleView`.
The sizes are `PeopleLevels`, and the defaults are for a person 1.7 m tall:

| Level | Drawn as | Posed | Ends below |
| --- | --- | --- | --- |
| `Street` | every part as cooked, the face's shapes, blinks and the look | every frame | 110 px |
| `Mid` | one merged mesh, and the hair's cards over it | every second frame, no face | 45 px |
| `Far` | one smaller merged mesh | every fourth frame, no face | |

Past 24 px a person casts no shadow.
At the game's 800 pixels and 65°, the levels end at 9.7 m and 23.7 m and shadows at 44.5 m;
at 1600 pixels each is twice as far.
`LevelDistances` holds the metres for the camera this frame, and `LevelsPlugin` gives every part of a person the
`VisibilityRange` of its levels.
One level gives way to the next over a band of 12 % either side of its end, in which Bevy dithers the two.
A person's `PersonLevel` changes only once they are past that band, so one standing at its edge does not flip back and forth.

The shadow cut is the library's now. The far level is two entities on one mesh,
one casting a shadow to 24 px and one past it that casts none, so nothing is inserted or removed as people move.
The game's `far_shadows` is gone.

The levels are a ladder: a cook for close-ups is the rung above street detail.
`PeopleDetail::distant` says whether a cook writes the pieces for further off; `STREET` does and `PORTRAIT` does not.
A person with no pieces is drawn at street detail at every distance.

### The pieces further off

The mesh further off cannot be cooked whole, because what is drawn changes with what a person wears.
So each file holds pieces, `CookedDistant`, one mesh a level each:
the body's skin below the neck a region at a time, the head's skin the same, the face's parts,
each cut of the hair, and each garment.
When a person is spawned or their `Outfit` changes, the pieces what they wear shows are merged,
by the same rules as the parts near: a piece of skin is left out where a garment covers its region,
and the hair is the cut the outfit asks for.

A piece is made in the cook from the parts it stands for.
Their vertices are welded where they meet, so a seam of the maps is no edge,
and `meshopt`'s simplifier cuts them down within 4 mm at the mid level and 14 mm at the far one.
Every vertex kept is one the part had, so it keeps its four joints and their weights.
A part that hung from a bone is put in the bind pose and skinned to that bone.
The vertices along the borders between regions do not move, so the pieces meet without a crack
whichever of them are drawn, and a hem does not draw back from what it covers.
Clothes stand off the body by half the error their level allows, because cut down a surface moves that far either way.

A vertex is coloured with what its maps show around it, the map read at the mip whose texels are
1.2 cm across at the mid level and 4 cm at the far one.
Half of what its occlusion map takes from the light is taken from the colour, since the merged mesh has none.
The hair's shell, which is lighter than the cards over it, is taken to their mean colour.
The skin of the body is drawn in the person's colouring, as near.

The pieces are not uploaded. Only the merged mesh is, in `DistantMaterial`, one standard material for everybody,
double sided for thin cloth seen from inside.
Merged meshes are kept by what they were made from while anybody draws them,
so two people in one body, head and outfit draw one mesh a level.
A merged mesh is 5,200 to 7,800 triangles at the mid level and 3,100 to 4,600 at the far one, for the eleven residents.

### Cheaper posing

`AnimatePeople` posed 199 people in 0.72 ms a frame with everybody at street detail.
With the levels it takes 0.24 ms: a person further off is posed every second or fourth frame,
staggered by entity so the work spreads, and without the look, the blinks or the face's shapes.
A person the camera does not see, by a sphere round them against its frustum, is not posed at all unless they are at street detail,
whose shadows are nearest; one whose driver says they are not seen never was.

The posing was never most of the cost.
What a person far off saves is mostly the skins: twenty parts, each extracting the skeleton's joints every frame their person moves,
are one.

### Presence by distance

`PersonNear` on a person's root, in place of a `PersonFile`, has them spawned only while they are near.
Their driver writes their `PersonDrive` all along, spawned or not.
`PresencePlugin` asks for their recipe once they are seen and within `PresenceSettings::within` of the camera, 80 m by default,
and takes them away once they are past `beyond`, 90 m, or have not been seen for `unseen_for` seconds.
It asks for two a frame at most and spawns two at most, so a crowd coming into range does not come in one frame.
Taken away, a person holds nothing: their bones and parts are despawned and every handle is dropped,
so nothing of theirs stays on the GPU that somebody nearer does not hold.
What they wore is kept by its garments' paths, and they come back in it.

The library knows no plan. `ashlar-people-life-bevy` writes where an unspawned villager is from `Life::moment`,
which way they face and whether they are seen, and nothing else.
The template game spawns its residents within 90 m and takes them away past 100 m, where the ground under them is no longer known,
and a resident indoors for 30 s is taken away too.
`--near METRES` moves that, to watch people come and go.

### A crowd to measure

`--crowd N` stands N more people in the hamlet, the residents' recipes again in turn,
half walking to and fro on the road and half standing on the green.
A driver of their own in the game writes their drives against `PersonDrive` alone.
`--model NAME@X,Z,FACING[,rest]` stands one more where it is told,
`--levels street|mid|far` draws everybody at one level, and `--time` counts the people's meshes, casters and triangles.
Without the flags the hamlet is as it was.

### The night watchman's eyes

The eye's shader holds the mirror image of what is round the eye at three tenths of its strength.
That was tuned in the studio, against its light panels.
Outdoors the sky is the mirror image, and an eye in the shade of its socket gets little light of its own,
so the reflection washed the iris out to a pale disc.
We checked it three ways on both watchmen, head-on at noon: with the eye drawn in its map's colour alone, the irises are where they should be;
with the reflection off they are dark; at three tenths they are white.
The day watchman looked right in the earlier close views only because he turned his head down to the camera,
and his eyes mirrored the ground.
The reflection is held at 0.08 now, and both men's irises read at noon and in the low sun.
(Amended 2026-11-27: the eye's wet coat was seen edge on and mirrored the sky at nearly its whole strength; with the coat on the eyeball 0.08 and 0.3 look alike outdoors, and at 0.08 the eyes had gone dark at dusk. See ADR 0028.)

### Stale files

The content step removes every body, head, garment and recipe it wrote that no recipe names any more, with their keys.
The keys of the people's files see the levels' settings, so a change to them cooks everybody again.

## What was checked

Release game and content step built with `bc`, at 1280 by 800.
Frame times are `--time` over 300 frames, the median of three runs, each run's own median;
the range of the three is beside it.
"View" stands at 12, 58 looking north-east over the green and down the road at 10:00; "green" is the tour's still of the green.
People are those spawned, meshes those visible to some view, the camera's or a shadow's, and triangles theirs.

| People | Shot | Before | After | Meshes before, after | Triangles before, after |
| --- | --- | --- | --- | --- | --- |
| 11 | view | 20.19 ms (19.75 to 20.39) | 16.66 (16.36 to 17.02) | 118, 12 | 606,660, 72,265 |
| 50 | view | 25.06 (24.92 to 25.21) | 18.02 (17.77 to 18.43) | 569, 74 | 2,912,946, 462,939 |
| 100 | view | 28.46 (27.98 to 28.75) | 19.97 (19.93 to 20.23) | 1,124, 155 | 5,804,822, 1,003,498 |
| 200 | view | 36.27 (35.88 to 38.18) | 24.02 (24.00 to 24.12) | 2,333, 352 | 12,151,992, 2,923,827 |
| 11 | green | 16.69 (16.64 to 16.98) | 16.12 (15.26 to 16.21) | 47, 5 | 245,504, 20,800 |
| 50 | green | 24.77 (24.21 to 24.85) | 18.63 (18.33 to 18.69) | 400, 88 | 2,150,878, 860,911 |
| 100 | green | 28.99 (28.73 to 29.40) | 22.01 (21.56 to 22.35) | 770, 234 | 4,308,454, 2,009,330 |
| 200 | green | 36.27 (36.16 to 37.21) | 26.88 (26.77 to 29.02) | 1,370, 329 | 7,407,936, 2,687,889 |

Before, every person was spawned; after, those beyond 90 m or indoors are not.
The crowd's driver also changed between the two: before, a walker went by Bevy's clock at their own walk's speed,
and after by the particles' clock at 1.3 m/s, so the two runs do not show the same moment, and the walkers before may have stood still while timed.
The counts of people, meshes and triangles are the honest comparison; the frame times are close to one.
In the view 199 of 200 are spawned, and on the green 195; of the hamlet's eleven, 10 and 6.
The 95th percentile frame fell with the median: from 40.3 to 45.2 ms to 27.4 to 27.6 in the view with 200.
One run of fifty before and one of a hundred after each had a single frame over a second.
A headless capture compiles a pipeline in the frame that first needs it, and nothing else in those runs was slow.

With everybody forced to street detail, `--levels street`, 200 people in the view take 37.4 ms, as before.
So the gain is the levels and not the presence.

In these runs a person coming in raised no frame far above the rest.
With 200 in the view and `--near 25`, five people came in during each of three timed runs;
the worst frame was 26.9 to 29.7 ms against a 95th percentile of 25.1 to 25.8,
and with nobody coming or going, `--near 1000`, the worst was 29.3 to 31.2.
With `--near 10`, fourteen spawned and one came in a run, and the worst frame was 2.7 ms over the 95th percentile.
These are people whose files somebody nearer already holds, or whose files are on this machine's disk;
nothing timed a recipe fetched over a network.

On disk the pieces cost 3 %:

| | Before | After |
| --- | --- | --- |
| People's files, plain | 102,287,652 bytes | 105,399,858 |
| With BC7 maps | 84,479,348 | 87,317,248 |
| Files | 9 bodies, 11 heads, 43 garments, 13 recipes, and two stale bodies | the same, and no stale body |

The standard stills of ADRs 0024 to 0026 were taken again, against those of ADR 0026.
Means and largest differences of a channel, of 255, and the pixels more than 8 apart:

| Still | Before and after |
| --- | --- |
| `road`, `watch`, `road-storm` | 0.0000, at most 1, none |
| `traveller` | 0.0000, 13, one pixel |
| `green` | 0.034, 75, 2,205: the four at the stall, about 20 m off, at the mid level |
| `field` | 0.021, 90, 942: the smallholder and the farmhand at the mid and far levels |
| `lamp`, `storm`, `walkers`, `walk-storm` | 0.008 to 0.021, at most 51, 99 to 599: people past 10 m |
| The watch at the west road, seven views | at most 0.0036, 53 and 36 pixels: their eyes |

Where a level changed what is drawn, the difference is the merged mesh in place of the parts,
and a pose up to three frames old, since a person further off is posed every second or fourth frame.
With every level forced to street detail, `green` and `walkers` matched the stills of ADR 0026 to the pixel before the eyes changed.
Near people differ only in their eyes.

We looked at a guard, a woman in a dress, a farmer in a straw hat, a traveller in a hat and the night watchman
at each level, at 3, 6, 9.7, 16, 24 and 35 m, enlarged.
At 3 m, closer than either is drawn, the mid level loses the quilting of a gambeson and the far level is a cap of hair;
at the distances they are drawn at, the levels read alike.
In the first cut the far level showed the skin of the dress's wearer through its front at 3 m;
clothes stand off by half their error now, and it does not.
The far hair's shell was lighter than the cards before it was taken to their colour.
We found no hole, no lost head or hand and no gap where pieces meet.
A belt's band, a buckle and a lace were lost past street detail in the first cut; they are pieces now.

A still of a hundred from the view, before and after, shows the crowd at other moments for the reason above.
In the one after we found no hole, no lost head and no colour that stands out between near people and far.

Headless tests in `ashlar-people-bevy`: the level a person is at changes only past the band and jumps where they are;
two people in one body, head and outfit share their merged mesh, and a third with another head does not;
a change of clothes changes the far level, the hair's cut and the skin under trousers taken off included;
and a person spawned only near is not asked for at 200 m or at 85 m, comes in at 10 m, stays at 85,
goes at 120 holding no mesh of theirs, and comes back in the hat put on them in play.
A crowd of six comes in two a frame at most, and one not seen goes.
In `ashlar-people-bake`, a sheet is cut down and keeps its vertices' weights, two regions keep the vertices they share,
a seam is welded and a back face is not, and a map is read in linear light and blurred by its mips.

`AnimatePeople` was timed by hand with 199 people, in a build that was not kept.

## What it costs

- **Breaking.** A `.body`, `.head` and `.garment` of the old versions are refused; run the content step again. `PeopleDetail` has a field more. A game's own `VisibilityRange` on a person's parts is replaced.
- **3 % more on disk,** and the pieces of everybody loaded in memory beside their parts. By arithmetic a person's merged meshes take about 0.4 MB on the GPU at the mid level and 0.3 MB at the far one, once for each body, head and outfit that somebody in range wears; nothing measured the adapter.
- **A flatter look past 10 m.** The merged mesh has no normal maps and one material: the quilting of a gambeson, the sheen of cloth and the skin's softness go. The hair past 24 m is its shell, a cap with no cards.
- **A stale pose far off.** A person at the mid level is a frame behind, at the far level up to three, while they walk on at the frame's place. Their feet slide by a few centimetres, which nobody sees at 30 m.
- **A frozen shadow out of view.** A person beyond street detail and out of the camera's view is not posed, and their shadow, if it falls into view, does not move its legs.
- **A crowd walks at 1.3 m/s.** The template's crowd driver places walkers by one pace, so feet slide a little on legs whose walk is faster or slower. The residents walk at their own.
- **Coming back takes a load.** A person whose files nobody else holds is fetched again when they come near, and is not drawn until they arrive. How long that takes was not measured.
- **The eyes are darker** in every near view, and the studio's look of them is not checked.

## What is still short

- **A billboard past the far level.** The far mesh is 3,100 to 4,600 triangles, more than a person 20 pixels high needs; the borders the pieces keep still hold most of them. An impostor was not tried.
- **Fewer influences.** Each vertex keeps four joints.
- **The browser.** It is WebGPU and draws the desktop frame (ADR 0015), so the levels and the dithered fade are the same there. They were not timed in a browser, nor on the web demo's handheld tier.
- **A mesh codec.** The pieces and the parts are written plain.
- **Cards far off.** The hair's cards end where the mid level does.
- **A cook for close-ups.** `PORTRAIT` writes no pieces, and nothing cooks it yet. (Since ADR 0028 the template cooks three heads at `PeopleDetail::CLOSE_UP`, which writes none either.)
- **The skin's region under a low neckline.** A garment that covers a region drops all of its skin past street detail; one cut low would show the inside of the body, and we did not find one in the slice.

## Alternatives

- **Visibility ranges by fixed metres.** One number for every screen. A phone and a 4K monitor would draw the same person at the same cost.
- **Our own level switch, abrupt.** It would give hysteresis on drawing too, but a pop at every edge. Bevy's dithered band costs nothing to keep.
- **A merged mesh cooked per recipe.** One file a person, but a rebuild or a second file for every change of clothes, and a recipe tied to the detail it was cooked at.
- **A texture atlas merged at spawn.** Patterns would survive further off, but the cloth maps repeat and a grid of their copies would need its own sampling. Vertex colours cost no maps at all.
- **Decimating each part on its own, unwelded.** A seam of the maps would be a border to the simplifier, which keeps borders; welding costs nothing at run time.
- **Spawning parts per level as the level changes.** Fewer entities far off, but a frame of spawning whenever somebody crosses a band.
