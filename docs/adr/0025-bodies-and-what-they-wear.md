# ADR 0025: A person is a body and what they wear

Status: accepted, 2026-11-26. What a body holds, where the face and the hair are, and the watch as twins, are amended by ADR 0026.
The versions of the three files, and the far mesh under "What is still short", are amended by ADR 0027.
Amended 2026-11-27 by ADR 0029: a person spawned is not drawn until their driver has posed them,
and a garment put on is drawn in its own colours in its first frame.

## Context

Since ADR 0022 a person reached the game as one `.person` file:
a skeleton, a body whose skin under the clothes had been cut away, the clothes, the maps and the clips, baked together.
Two people could share nothing; eleven villagers were eleven sets of meshes and maps on the GPU.
Nobody could change clothes, because the clothes were part of the person
and the skin under them was not there.

The owner wants the kind of game where some people share a body and clothing changes in play,
an open world with equipment.
Later steps will want cheap crowds, a merged mesh for a far person, levels of detail,
and a cutscene that asks for the same person cooked for a close-up.

## Decision

A person is cooked as three kinds of file.
A `.body` is everything of a person that is not worn.
A `.garment` is what one slot of a wardrobe puts on one body.
A `.person` is a recipe: which body, and which garments, by file name.
A game loads the recipe and the library loads the rest; what the person wears is a component, `Outfit`, which can change at any time.

### The files

All three keep the layout of the old file: four bytes of magic, a little-endian version,
and a Zstandard frame of the `postcard` encoding of one struct, which `from_bytes` checks before it returns.
They live in `ashlar_people::cooked`.

| File | Magic | Version | Struct | Holds |
| --- | --- | --- | --- | --- |
| `.body` | `APBD` | 1 | `CookedBody` | bones, inverse bind poses, sockets, the skin in pieces, face, eyes, hair, morph names, clips |
| `.garment` | `APGM` | 1 | `CookedGarment` | slot, the body it fits, the regions it covers, how it clips hair, its parts |
| `.person` | `APRS` | 4 | `PersonRecipe` | the body's file and the garments' files, relative to the recipe |

Since ADR 0026 a `.body` is version 2 and holds neither the head nor the hair,
a `.head` holds them, and a `.person` is version 5 and names a head as well.
Since ADR 0027 a `.body` is version 3 and a `.garment` version 2, each with its pieces for further off.

The `.person` kept its name and magic, because it is still what a game asks for to get a person.
Its version went from 3 to 4, and a file of the old kind is refused by its number.
We kept one way of doing things: there is no monolithic file beside the recipe,
because a second way would need its own loader, spawn and tests to save one indirection.

A body and a garment share `CookedDrawn`: parts, meshes, materials and maps.
Each part carries a `Shown`: `Always`, `Uncovered(regions)` for a piece of skin, or `Hair(clip)` for one cut of the hair.

A garment carries `fits`, a hash of the skeleton and bind pose it was cut for, which `CookedBody::fit` computes.
The library puts on nobody a garment whose `fits` is not their body's, and warns once.

A recipe names files beside it, and nothing in it says how closely they were cooked.
A garment's file is named for the body, the slot and a hash of the wardrobe it was cut in, never of its bytes,
so a cook for a close-up writes the same names into another directory and the same recipe serves it.

### Sharing is the asset server's

`BodyLoader` and `GarmentLoader` add each mesh, map and material of a file as a labelled asset of that file.
Everybody who loads `road-guard.body` holds the same handles, and the GPU holds the body once.
A garment worn by two people is one `.garment`, loaded once.
A headless test in `ashlar-people-bevy`, `tests/outfits.rs`, loads two people on one body from files on disk
and counts the assets: four meshes of the body and one a garment, not eight and two.

The clips are converted once a body, in the loader.
Each person's `PersonClips` is still a copy of them, because `PersonClips` holds a `ClipSet` by value and ADR 0024's drivers read it so.

### Dressing in play

`PersonFile` gives the entity its recipe's `PersonBody` and `Outfit`.
When the body and every garment of the outfit have loaded, the person is spawned whole, so nobody is seen bare for a frame.
`DressPlugin` holds the systems, and `AshlarPeoplePlugin` adds it.

After that, `Outfit` is the game's.
A change is put on when every garment in it has loaded; until then the person wears the old outfit and carries `Dressing`.
The garments taken off are despawned and the new ones spawned in the same frame;
the garments in both outfits are the same handles and are not touched.
Nothing else of the person is: the skeleton, `PersonAnimation`, its clip and time, and `PersonDrive` are as they were.
The test holds that in no frame of a change is the old coat gone before the new cloak is on,
and that the bones and the clip's time come through.

### The skin under the clothes

The old cook cut the skin under the clothes out of the body.
A body worn under different clothes cannot be cut at cook time, so we had three ways:
draw the whole skin under everything and accept the overdraw and the skin poking through cloth;
cut the skin into pieces by region and hide the pieces that are covered;
or keep one mesh and an index range a region, which Bevy cannot draw a part of.

We cut the skin into six pieces.
The body proper is the head, the neck, the chest, the upper back, the forearms and the hands, and carries the face's shapes.
The other five are what a slot of the wardrobe hides together: the waist, the hips and thighs, the shins, the feet and the upper arms.
A piece is hidden while the garments worn cover every region in it.
Each vertex keeps the normal and tangent it had in the whole skin, so no seam shows where two pieces meet.
Since ADR 0026 the head and the neck are a seventh piece, which goes to the person's `.head` with the face's shapes.
(Amended 2026-11-27: the shoulders are a piece apart from the upper arms, since a wide neck shows them while the sleeves cover the arms; see ADR 0028.)

A garment's `covers` is its slot's share of what the wardrobe hid before:
`WardrobeSpec::covered_by` splits `combined_occlusion_mask` by slot, and the trousers worn into shafted boots hide the shins they are cut to meet.
Worn as cooked, the clothes hide exactly the skin the old cook cut away.
The ten stills of ADR 0024 are the same to within a few pixels,
and each of the four people whose body we did not change draws the triangles they drew before.

Drawing the whole skin under everything would have drawn 8,600 more triangles under a guard's clothes,
and skin wherever a fold dips close to it. We took no stills of that, because the pieces cost nothing we could measure.
A dress hides nothing, so a woman in one draws six pieces of skin where she drew one mesh: five more draws.

### Garments are cut in company

The wardrobe fits a slot over the ones inside it: the coat over the trousers, the belt on the coat,
armour outside the clearance of everything under it, and the folds of a coat lie flat under whatever is over them.
`PeopleWorkshop::cook_garments` keeps that.
It fits the whole wardrobe on the body, as the old cook did, and reads it back a slot at a time.
`EquippedCharacter` now says which slot made each piece, and what each slot covers and how it clips hair.

So a garment fits best in the company it was cut in.
A plate is cut at the clearance of the coat under it, and over a thicker coat it can be passed through.
We did not cook plates at the largest clearance:
it would leave every plate standing off the thin coats most people wear, and the slice has no plates on anybody.
A test holds what a cloak changes: put over the gambeson, the cloak changes the coat, whose folds lie flat under it, and nothing else.
So the watch's storm recipe is their clothes as cut under a cloak, with the cloak;
the coat is swapped with the cloak, and the trousers, boots and belt, the same in both, stay on.

### Hair under headgear

A garment says how it clips the hair, as the wardrobe's builders did.
The body is cooked with its hair uncut and once more for each way the garments cooked for that body clip it,
which the content step works out with `PeopleWorkshop::hair_clip_mode`.
The outfit draws the cut its garments ask for, or the nearest that clips more, or no hair.
A farmer whose straw hat comes off has their hair back.
Since ADR 0026 the hair, and its cuts, are in the head, cut for what that person wears.

### Clips are the body's

Each walk is retargeted to the legs it walks on, so the clips are in the `.body`.
A body has the takes of everybody on it: the watch's body has the day watchman's stroll and the night watchman's walk.

### In the slice

The watch are brothers.
The night watchman has the day watchman's body, face and hair included, and clothes of his own, a darker gambeson than his brother's red one.
The content step cooks ten bodies for eleven people.
Since ADR 0026 each watchman has a head of his own on the body, and the farmhand has the woodcutter's body.

Those who stand the watch have a second recipe, `road-guard@storm.person` and `night-guard@storm.person`.
The watch's cloak is one dark green wool, cut once for their body over the day watchman's coat, and is one file the two of them share.
When the storm is two fifths in the game sets each watchman's `Outfit` to his storm recipe's garments,
and when it has fallen to 0.15 back to his own. The loading screen waits for the watch to be dressed for the weather.

## What was checked

Release game and content step built with `bc`, at 1280 by 800; one run before and one after, which a second run after matched.
The scripts are `target/people/outfits/stills.sh` and `new-views.sh`.
Numbers are the mean and the largest difference of a channel, of 255.

| Still | Before and after |
| --- | --- |
| The ten of ADR 0024 | at most 0.0010 and 10; eight have no pixel more than 8 apart, and two have one and three |
| The day watchman at the west road, noon | 0.0000, 1 |
| The same, from his left | 0.0000, 0 |
| The same in a storm | 0.40, 142: the cloak |
| The night watchman at the west road, 05:36 | 0.15, 118: his brother's face and hair |
| The same in a storm | 0.36, 89: the face and the cloak |

The three pixels of the night watch still that differ are on the bridge's cobbles, in a shadow.
We looked at the storm stills for a coat through the cloak, from the front, the back and the side, and found none.

Each person was spawned with their recipe's outfit and then dressed for the storm,
so the storm stills show the change of clothes in the running game. A still stops the clock, so none shows a storm coming or going;
the headless test does both directions.

| | Before | After |
| --- | --- | --- |
| People's files, plain | 105,825,894 bytes | 105,765,362 |
| With BC7 maps | 87.1 MB | 87,832,153 bytes |
| Files | 11 | 10 bodies, 43 garments, 13 recipes |
| The day watchman, drawn | 18 parts, 99,748 triangles | 18, 99,748 |
| The night watchman, drawn | 18, 84,952 | 18, 99,748, his brother's body |
| The clerk in her dress | 14, 76,380 | 19, 76,380 |
| The woodcutter, in a hat | 22, 129,348 | 23, 129,348 |

The watch's body holds 69,436 triangles and draws 60,824 under their clothes.
The woodcutter's holds 132,720, because his hair is there twice, uncut and under his hat.

Frame time, `--time` over 300 frames, median; one run before and three after:

| Shot | Before | After |
| --- | --- | --- |
| `spawn` | 19.05 ms | 18.34 to 19.04 |
| `green` | 17.88 | 17.62 to 17.91 |
| `cottage-inside` | 18.86 | 18.20 to 18.73 |
| `far-view` | 9.94 | 9.59 to 9.71 |

The frame did not get slower; three runs of one build differ by as much as before and after do.

## What it costs

- **Breaking.** `CookedPerson`, `COOKED_MAGIC`, `COOKED_VERSION`, `COOKED_EXTENSION`, `PeopleWorkshop::cook`, `spawn_cooked` and the old `.person` file are gone. A content step cooks a body with `cook_body` and clothes with `cook_garments`, and writes a recipe.
- **More draws for bare skin.** Up to five more a person, where clothes leave skin showing; none for one dressed to the neck.
- **Hair twice for a hat.** A body whose clothes clip hair holds a cut for each way, in memory and on disk.
- **A garment fits its company.** Worn with clothes it was not cut with, it may sit off, and a plate can be passed through. A cloak lies on a coat whose folds were not flattened for it unless the coat is swapped too.
- **Nothing is saved on disk.** A body holds the whole skin, and a hat-wearer's hair twice. That is mesh, which BC7 does not shrink, and the body the watch share saves mostly maps. Plain the files come to what eleven people did; with BC7, 0.8 % more. What sharing saves is on the GPU, a body a pair of twins, and it grows with the crowd.
- **Clips are copied a person.** `PersonClips` holds them by value.
- **The key does not see code.** As before, a change to how people are made needs the `people` directory's keys deleted.

## What is still short

- **A face of one's own on a shared body.** The face is identity shapes of the same mesh that the body's shapes move, the skeleton is fitted to both, and the skin's maps are baked for the whole. A head of its own needs the identity shapes split into the head's and the body's, the neck's edge held still by both, the skeleton fitted from the body's alone, and maps that agree at the neck. Until then a shared body is a pair of twins, as the watch are. ADR 0026 gives a person a head of their own on the body, a cheaper way than this one.
- **No hood.** The wardrobe has no hood or coif, so `TuckedUnderHood` has never been cut; such a garment would show no hair at all, not a tucked one.
- **No plates in the slice.** The cut-in-company rule has not been seen on armour in the game.
- **A change of body.** `PersonBody` is read once, at spawn.
- **The far mesh and levels of detail.** A body in pieces is the start of it: the pieces of a far person could be merged with what they wear. ADR 0027 does that, with the skin a region at a time.
- **A cook for a close-up.** The names allow it; nothing writes one. (Since ADR 0028 the template cooks heads alone for close-ups, into `people/close/`, and a scene puts them on with `CloseUp`; the recipe is not cooked again.)

## Alternatives

- **Keep the monolithic file beside the parts.** Two ways to load one person, each with its own tests, for one fewer file to fetch.
- **The whole skin under the clothes.** No extra draws, but skin through folds and cuffs, and the triangles under a coat drawn and covered.
- **A culled mesh made at run time for each outfit, cached by body and outfit.** One draw, but a copy of the body's vertices and face shapes on the GPU for each outfit worn, and a mesh built when clothes change.
- **A garment cooked alone on the body.** One file a garment for any company, but a belt that does not sit on the coat, folds that cross the cloak, and plates at a guessed clearance.
- **Garments named by a hash of their bytes.** Two identical garments would be one file without being told, but the name would change with the detail, and a recipe would serve one detail only.
