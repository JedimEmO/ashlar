# ADR 0026: A head of one's own

Status: accepted, 2026-11-26. The versions of the files, the stale file and the night watchman's eyes are amended by ADR 0027.
The open mouth, the cook for a close-up and the change of head are amended by ADR 0028.
On 2026-11-27 ADR 0028 amends the teeth, the crease under the chin, the night watchman's eyes and stubble, and the head's own maps.

## Context

Since ADR 0025 people on one body share its meshes, maps and materials,
and the body included the face, the eyes and the hair.
Two people on one body were twins: the night watchman had the day watchman's face and hair,
and nothing in the files could give him his own.

The owner wants the kind of game where many people share a body's build
and each named one is recognisably their own person, by face, hair and colouring.
Later steps will want cheap crowds and close-ups on faces in cutscenes,
so whatever gives a face its own shape must hold up near the camera and through an expression,
and must leave a recipe free of the detail it was cooked at.

ADR 0025 named the costly way: split the identity shapes into the head's and the body's,
hold the neck's edge, fit the skeleton from the body alone and make maps that agree at the neck.
Before taking it we measured the cheaper ways.

## Decision

A person is a body, a head and what they wear.
The `.head` is everything that makes them themselves on a body others have:
the skin of the head and the neck with the face's shapes, the eyes, the lashes, the brows,
the teeth, the tongue, the beard, the hair cut for each headgear, and their colouring.
The `.body` keeps the skeleton, the skin below the neck and the clips, and is shared as before.
A recipe names a body, a head and the garments.

### The files

| File | Magic | Version | Struct | Holds |
| --- | --- | --- | --- | --- |
| `.body` | `APBD` | 2 | `CookedBody` | bones, inverse bind poses, sockets, the skin below the neck in pieces, its maps and material, clips |
| `.head` | `APHD` | 1 | `CookedHead` | the body it fits, the face's shape names, the skin of the head and the neck, the face's parts and the hair |
| `.garment` | `APGM` | 1 | `CookedGarment` | unchanged |
| `.person` | `APRS` | 5 | `PersonRecipe` | the body's, the head's and the garments' files |

A body of version 1, which held its head, and a recipe of version 4, which named none, are refused by their numbers.
Since ADR 0027 a `.body` is version 3, a `.head` version 2 and a `.garment` version 2, each with its pieces for further off; the `.person` is unchanged.
A head carries `fits`, the fit of the body it was cut for, as a garment does,
and is put on nobody else; the person is spawned without it and the game is warned.
On the Bevy side the head is a `HeadAsset`, read by `HeadLoader`,
and a person's `PersonHead` says which they have; a `PersonFile` gives them their recipe's.
Like the body, it is read once, at spawn.

### Another person's head on a body

`generate_character_with_head(pack, body, head, hidden)` bakes the body with the other person's head on it.
The head and the neck, `BodyRegionMask::HEAD_AND_NECK`, take the shape the head's spec gives them at the body's height,
and are set where the body's head is.
Down the neck that shape gives way to the body's.
Measured over the skin from where the neck meets the shoulders,
the edge, the first ring of vertices and the next 1.5 cm are the body's,
and from 7 cm up the shape is wholly the head's.
The teeth, the tongue and the eyes move with the skin nearest them.
(Amended 2026-11-27: the lower teeth and the tongue carry the pack's jaw shapes too, and drop with `jawOpen`; see ADR 0028.)

Everything the body is fitted to stays the body's: the skeleton, the sockets, the colliders and the skin below the neck.
So the head fits the body's `fit`, and a garment cut for the body fits a person with any head.
The normals and tangents along the edge are taken from the body as it is,
so they do not hang on how MikkTSpace weighs the faces round a vertex.
A test in `ashlar-people-bake` holds that every vertex of a head that meets the body
has the body's normal and tangent there.

The face's shapes live on the head.
With the neck in the head no shape of the 52 moves a vertex below it by more than 0.1 mm;
`jawOpen` moves the edge itself by 0.4 mm, and the cook sets every shape to zero there,
so nothing opens between the head and the body in any expression.

`PeopleWorkshop::cook_body(spec, takes)` cooks the body without its head,
and `cook_head(body, head, hair, clips)` cooks a head for it.
With `head` the same as `body`, the head is the body's own and its vertices are the ones the body had before.

### The skin and its colouring

The head's skin is drawn with the body's maps.
Its material in the file names none; its base colour and skin values are the person's colouring,
and the person's whole skin is drawn in it, the body's pieces as well as the head's.
The base colour is the head's skin albedo over the body's, a channel at a time, which the maps are multiplied by;
the skin's melanin is the head's.
A person in their body's own colouring is drawn with the body's material,
and two people of one colouring on one body share one made for it.

Eye and hair colour are the head's own maps, since the head holds the eyes and the hair.

### Hair is the head's

Hair is cut for the scalp it sits on, and the scalp is the head's:
the face's sliders alone move the watch's scalps 12 mm apart.
So the hair is in the head, uncut and once for each way what the person wears clips it,
which the content step works out from that person's own clothes.

### In the slice

The night watchman has his own face, hair, eyes and skin again, on the day watchman's body.
The farmhand has the woodcutter's body and a head of his own, to show that a shared body is not the watch's alone.
Their builds are close: at four metres the farmhand on the woodcutter's body looks as he did on his own.
The content step cooks nine bodies and eleven heads for eleven people.

## What was checked

Release game and content step built with `bc`, at 1280 by 800, against stills of the commit before this one,
taken with the scripts of ADR 0025 into `target/people/faces`.
Numbers are the mean and the largest difference of a channel, of 255, and the pixels more than 8 apart.

| Still | Before and after |
| --- | --- |
| `green`, `road`, `lamp`, `storm`, `road-storm`, `walkers`, `traveller`, `walk-storm` | 0.0000, 0 |
| `watch` | 0.0002, 4 |
| `field` | 0.053, 119, 1,483 pixels: the woodcutter a step later on the path |
| The day watchman at the west road, noon | 0.0004, 38, 18 pixels in one 8 by 8 spot: a figure far off, a step later |
| The same in a storm, from behind in a storm, and from his left in and out of one | at most 0.0001 and 7 |
| The night watchman at the west road, 05:36 | 0.030, 109, 740 pixels, all on his head: his own |
| The same in a storm | 0.026, 54, 718 pixels, all on his head |

The woodcutter and the far figure are a step later because the farmhand's stroll is retargeted to the woodcutter's legs,
and so their meetings on the path move.
Everybody else is drawn to the pixel as before.

We took close views at 2560 by 1600 from 1.5 m: each watchman from the front and at three quarters,
the day watchman at noon and the night watchman at 06:54, walking home in the morning sun, since he sleeps by day.
They are plainly two men: swept brown hair and a round young face,
cropped grey-fair hair and a longer, older face with a broader nose.
We found no seam at the neck, no eye or lash off the face, and no hair floating or sunk.
A still of the night watchman with his eyes closed, taken with a hook in the game that was not kept,
shows the lids closing over his eyes and the lashes with them.
The crease under his chin in that pose is there on his own body too.

Against a still of him cooked on a body of his own, from the same place, the face and the hair are his.
His stubble is not: it is painted in the skin's maps, which are the day watchman's.
His eyes read white in the low sun on his own body as on the shared one.
ADR 0027 found why: the sky mirrored in the eye washed the iris out, his brother's as much as his own head-on, and the reflection is held lower.
(Amended 2026-11-27: the eye's wet coat was seen edge on, which is what mirrored the sky so strongly and then left the eyes dark; it lies on the eyeball now, see ADR 0028.)

| | Before | After |
| --- | --- | --- |
| People's files, plain | 105,765,362 bytes | 102.3 MB |
| With BC7 maps | 87,832,153 bytes | 84.5 MB |
| Files | 10 bodies, 43 garments, 13 recipes | 9 bodies, 11 heads, 43 garments, 13 recipes |
| The day watchman, drawn | 18 parts, 99,748 triangles | 19, 99,748 |
| The night watchman, drawn | 18, 99,748, his brother's head | 19, 84,944, his own; 84,952 on a body of his own before ADR 0025 |
| The woodcutter, in a hat | 23, 129,348 | 24, 129,348 |
| The clerk in her dress | 19, 76,380 | 20, 76,380 |
| The farmhand, on the woodcutter's body | | 20, 85,704 |

What one more person on a body already loaded costs, the night watchman:

| | Before | After |
| --- | --- | --- |
| On disk, plain | 2.64 MB, his garments | 5.07 MB: his garments and a head of 2.42 MB |
| On disk, BC7 | 2.10 MB | 3.81 MB: a head of 1.71 MB |
| On the GPU, his head | none | 2.74 MB of meshes, 1.09 MB of maps with BC7, 4.37 MB without |

A body of his own would have cost 4.33 MB more on disk with BC7, and on the GPU 1.04 MB of meshes and 4.19 MB of maps.
The GPU numbers are `person_stats`'s estimate, as Bevy uploads the meshes and the maps, not a measure of the adapter.

Frame time, `--time` over 300 frames, median, three runs of each build:

| Shot | Before | After |
| --- | --- | --- |
| `spawn` | 18.56 to 18.71 ms | 18.81 to 19.10 |
| `green` | 17.57 to 17.90 | 17.92 to 18.26 |
| `cottage-inside` | 17.86 to 18.51 | 18.28 to 18.68 |
| `far-view` | 9.45 to 10.20 | 9.89 to 10.01 |

The frame is about 0.3 ms slower where people are in view, a little more than three runs of one build differ by.
Each person draws one part more, their head apart from the skin below the neck,
and the two people in a colouring not their body's have a skin material of their own.

## What it costs

- **Breaking.** A `.body` of version 1 and a `.person` of version 4 are refused; run the content step again. `cook_body` takes no hair and no clips. `CookedBody::morph_names` is `CookedHead::morph_names`. `PersonAsset` has a `head`. `AshlarPerson::body_entity` is the head's skin, or the root for a person with no head.
- **One more draw a person.** The head and the skin below the neck are two parts where the body proper was one, on everybody.
- **A head is per person.** On the GPU it is most of what a person on a shared body costs: of the night watchman's 2.74 MB of head meshes, 0.90 MB is his skin and its two shapes and the rest his hair, eyes and teeth.
- **The skin's maps are the body's.** Stubble, freckles, the painted brows and the lips' colour are baked into them, so a person on another's body has the owner's. The night watchman lost his stubble.
- **Colouring is a tint.** A skin a good deal darker or fairer than the body's maps is the maps multiplied, which keeps their pattern; the ratio is taken from the albedo the bake starts from, not measured on the maps.
- **No batching across colourings.** Skin in two colourings is two materials, and the two do not draw together.
- **A hat fits the body's head.** A garment is cut on the body, head included, and another head's scalp can be 12 mm from it. No hat in the slice sits on another's head, so we have not seen it.
- **The neck's root is the body's.** A person with a much longer or thicker neck than the body's keeps their own only above the collar.

## What is still short

- **An open mouth.** At street detail the face keeps only the two blink shapes, so no still shows teeth against another head's lips. The cook sets every shape to zero at the edge, and the shapes are the body's own, scaled to its height. (ADR 0028 looked: the teeth do not drop with the jaw, and the skin under the chin folds. Amended 2026-11-27: the teeth drop, and the fold was the shapes' normals, turned over the skin cut along its seams.)
- **A cook for a close-up.** The head would carry all 52 shapes; at 48 bytes a vertex a shape, the 4,739 vertices of a head's skin come to 11.8 MB a head on the GPU, by arithmetic and not measured. (ADR 0028 cooks one: by the same estimate the 50 shapes more are 11.4 MB, and it keeps 26.)
- **Stubble on a shared body.** It would need the skin's maps per person, or stubble as geometry. (Amended 2026-11-27: a head for close-ups has its own colour map, so the night watchman has his stubble in a close-up; at street detail he still has his brother's skin.)
- **A change of head.** `PersonHead` is read once, at spawn. (Since ADR 0028 `CloseUp` draws a person with another head while it is on them.)
- **A stale file.** The content step leaves a body nobody has any more where it was; only garments are swept. (Since ADR 0027 it sweeps every file of the people's it wrote and no recipe names.)

## Alternatives

- **The face as morph targets on the shared skin.** One target a face, 48 bytes a vertex, is 0.23 MB for the head and the neck, where a head's skin is 0.90 MB. But the body's file would hold a target for every face cut for it and be cooked again for each new one, everybody on the body would fetch a weight for every face at every vertex, and the eyes, lashes, brows, teeth, beard and hair are fitted to the face and would be a person's own anyway. We took the head and its 0.67 MB more a person on the GPU.
- **Identity shapes split into the head's and the body's, and the skeleton fitted from the body's alone.** The skeleton is already the body's, and the neck's blend is done in the cook, so the shapes need no split and the pack no new authoring.
- **Hair as a file of its own.** It must be cut for the scalp under it, which differs by up to 12 mm between two faces, so it would be one file per head; it would pay only for people who share a face and not a cut of hair.
- **Maps of the head's own.** The skin of the head and the neck spans the atlas from 0.02 to 0.99 each way, so a head's own maps are a whole set: 16.8 MB a person plain, 4.2 MB with BC7, and a seam where they meet the body's below the neck. (Amended 2026-11-27: a head for close-ups keeps its colour map alone, 1.40 MB on the GPU with BC7, and we saw no seam at the collar of the elder's low neckline.)
- **The head without the neck.** `jawOpen` moves the neck by up to 1.8 mm and the edge between face and neck by 6 mm, so the neck would carry the face's shapes as well and two parts would be driven. With the neck in the head the edge is at the collar, and the shapes do not reach it.
