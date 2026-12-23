# People

A world of buildings needs somebody to live in it.
ashlar makes people the way it makes houses: from a description, in a content step, into files a game loads.
This page is for a game developer who wants characters in a Bevy 0.20 game,
and it goes from one person in an editor to a street of them with days of their own.

![Two villagers working the vegetable beds by a timber house](../images/people-street.jpg)

Thirteen crates do the work, all named `ashlar-people*`.
[Architecture](architecture.md) lists them with the half each belongs to.
You will not need all of them; each section here names the one it uses.

## What a person is

Every person is the same canonical body, moved.
The body is a mesh with a skeleton and a few hundred blend shapes, packed into one file, a `.bodypack`.
A person is a set of values over it: height, weight, age, the width of a jaw, the colour of an eye.
On top of the body come a face, hair, garments cut to fit that body, and clips of motion retargeted onto its skeleton.

The pack is built, not committed.
`ashlar-people-packer pack-anny` compiles it from a clone of `naver/anny`, which is Apache-2.0,
and the MakeHuman data in it, which is CC0:

```sh
cargo run --release -p ashlar-people-packer -- \
    pack-anny --anny-dir path/to/anny --out assets/people/canonical.bodypack
```

Without the pack, the template's content step cooks no people and says so,
and the game runs with an empty street.

The motion is committed, under `assets/people/motion`.
Each clip is a take from a text-to-motion model, an `.npz` with a small `.json` beside it,
and the cook retargets it onto each body, because every skeleton is fitted to its own person.

## Making one in the studio

`examples/people-studio` is the editor.
Run it and move sliders until the person is who you want:

```sh
cargo run --release -p people-studio
```

![The studio with its Kind tab open, a species picker above the pack's sliders](../images/people-studio.jpg)

The panel on the right has seven tabs: Kind, Body, Figure, Face, Look, Gear and Scene.
Kind picks a species and shows the sliders the pack declares.
Left-drag orbits, the wheel zooms, `R` makes a random person and `E` writes `out/character.glb`.

The studio also renders a still with no window, which is how you look at a change from a script.
`--capture` names the PNG, and the look is set by the flags beside it:

```sh
cargo run --release -p people-studio -- \
    --species orc --outfit gambeson --expression bigsmile \
    --camera portrait --capture orc.png --hide-ui
```

- `--species KEY` makes the person one of the species table's.
- `--species-table FILE` reads another table, RON or JSON.
  The default is the template's, `examples/integration-content/species.ron`.
- `--outfit NAME` dresses them in a preset by its panel label, or `bare` for no clothes.
- `--expression NAME` holds a face, by its name ignoring case.
- `--cast SEED:ROLE` makes the person a role table would, and `--cast-table FILE` names the table.
- `--hide-ui` leaves the panel out of the still.

`--species`, `--outfit` and `--expression` are read by a capture.
In a window, use the panel.

## Making one in code

The studio edits a `CharacterSpec`, in the plain `ashlar-people` crate.
You can write one yourself:

```rust
use ashlar_people::CharacterSpec;

let mut spec = CharacterSpec::random(3);
spec.set_control("phenotype.height_m", 1.9);
spec.set_control("face.jaw_width", 0.4);
spec.set_control("ears.pointed", 1.0);
```

`CharacterSpec::random` draws a whole person from a seed, and the same seed gives the same person.
`set_control` takes two kinds of name.
`phenotype.*`, `body.*`, `face.*` and `appearance.*` are the library's own, listed in `LIBRARY_CONTROLS`.
Any other name is a slider the pack declares, such as `ears.pointed`;
`ashlar-people-packer inspect --list` prints them.

A spec is serde data, so a game can keep its named characters as files.

## Species

A fantasy game wants elves and orcs, and a library that only knew humans would make you fork it.
So a species is data a game brings: `ashlar_people::Species`.

![A human, an elf and an orc from the studio, side by side](../images/people-species.jpg)

A species says where each control rests and how far it may go,
and it can give a skin pigment, ranges for eye and hair colour, whether beards grow, and parts such as tusks.
The template's elf, cut down:

```ron
(
    key: "elf",
    label: "Elf",
    controls: {
        "phenotype.height_m": (neutral: 1.84, min: 1.66, max: 2.02),
        "face.cheekbones": (neutral: 0.6, min: 0.1, max: 1.1),
        "ears.pointed": (neutral: 1.2, min: 0.7, max: 1.5),
    },
    beards: false,
)
```

A game keeps its species in a `SpeciesTable`, and `adopt` makes a person one of them:

```rust
use ashlar_people::{CharacterSpec, SpeciesTable};

let table: SpeciesTable = ron::from_str(include_str!("../species.ron"))?;
let mut spec = CharacterSpec::random(3);
table.get("orc").expect("an orc").adopt(&mut spec);
```

Notice that `adopt` keeps the person.
Each control moves by as far as the species' neutral is from the standard human's, and is then held inside the range,
so a tall human becomes a tall orc.

A species stays on the canonical body's topology and skeleton.
That is the point of it: sliders, the generated face, hair, garments and clips all work on every species.

The library ships only `Species::human()`, which changes nothing.
The template's elf and orc are in `examples/integration-content/species.ron`, and they are a first cut.
The shapes the canonical body reaches are human ones, so the orc reads as a green man with tusks.

## The cook and the game

A `CharacterSpec` is a description, and a game should not have to evaluate it.
Making a person needs blend shapes, a skin synthesiser, a tailor and material graphs,
and none of that belongs in a shipped binary.
So people are cooked in the content step, as buildings are.

| File | What it holds |
| --- | --- |
| `.bodypack` | The canonical body, version 3: regions, sliders, bone roles, sockets and materials. Read by the cook only. |
| `.body` | One body, bare, with its skeleton, its skin cut in pieces by region, and its clips. |
| `.head` | A head and neck for one body: face, hair and colouring. |
| `.garment` | One garment in one slot, cut for one body. |
| `.person` | A recipe that names a body, a head and the garments worn. |
| `.map` | One map, named by its content, that the files beside it draw with. |

`ashlar-people-bake` is the cook.
It links no Bevy, so it runs on a machine with no GPU.
A `PeopleWorkshop` is made once over the pack at a `PeopleDetail`, and cooks each part:

```rust
use ashlar_people::{cooked::PersonRecipe, decode_body_pack};
use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};

let pack = decode_body_pack(&std::fs::read("assets/people/canonical.bodypack")?)?;
let workshop = PeopleWorkshop::new(pack, PeopleDetail::STREET);

let body = workshop.cook_body(&person.spec, &takes)?;
let head = workshop.cook_head(&person.spec, &person.spec, person.hair, &hair_clips)?;
let garments = workshop.cook_garments(&person.spec, &person.wardrobe)?;

std::fs::write(dir.join("road-guard.body"), body.to_bytes()?)?;
std::fs::write(dir.join("road-guard.head"), head.to_bytes()?)?;
let recipe = PersonRecipe {
    body: "road-guard.body".into(),
    head: Some("road-guard.head".into()),
    garments: garment_files,
};
```

`cook_head` takes two specs because a head is cut for a body, and the two need not be the same person.
The template's night watchman has the day watchman's body, with a head and clothes of his own, so the pair is one `.body` file.
`examples/integration-content/src/people.rs` is the whole of it, with a key beside each file so an unchanged person is not cooked twice.

`PeopleDetail::STREET` is for people met a few metres off.
`PeopleDetail::CLOSE_UP` cooks a head with finer maps and more of the face's shapes,
for the few people a scene puts in front of the camera.

The game links `ashlar-people-bevy` and none of the above.
It is a model-free runtime: it loads the files, draws them and plays what it is told.
It has no idea of a day, a village or a task, and those are crates a game may leave out.

## A person in your game

Add the plugin, and put a `PersonFile` on an entity:

```rust
use ashlar_people_bevy::{AshlarPeoplePlugin, PersonFile};

app.add_plugins(AshlarPeoplePlugin);

fn spawn(mut commands: Commands, server: Res<AssetServer>) {
    commands.spawn(PersonFile(server.load("people/road-guard.person")));
}
```

When the recipe and what it names have loaded, the person is spawned under the entity:
a skeleton, skinned parts and materials.
The root then carries `PersonSpawned`, and `PersonReady` once every material has its maps.
`PersonFailed` says a file did not load.

What they wear is the `Outfit` on the root, a list of garment handles, and it can change at any time.
The template puts a cloak on the watch in a storm by writing another recipe's garments into it.

A person does nothing until something drives them.
We call that something a driver, and it writes one component each frame, `PersonDrive`:

```rust
use ashlar_people_bevy::{Motion, PersonDrive};

drive.at = Vec3::new(at.x, height, at.y);
drive.facing = facing;
drive.seen = true;
drive.motion = Motion::Travel { clip: "walk".into(), metres: walked };
```

`Motion::Travel` plays a walk by the metres walked, so the feet hold the ground at any pace.
`Motion::Play` plays a clip on the clock, and `Motion::Rest` stands and breathes.
Write your driver in the `DrivePeople::Write` set.
When two drivers want one person, `Claims` says whose turn it is.

Feet stand level with the root until the game says where the ground is.
Implement `PeopleGround` on a resource of yours and add `PeopleGroundPlugin::<YourGround>::default()`,
and a foot over a step is lifted onto it.

## Bodies of any size

No human size is compiled in.
Each spawned person carries a `PersonBuild`, measured from their own skeleton:
`height`, `eyes`, `half_width`, `middle`, `reach` and `foot_ground`.
The head turn, the levels of detail, foot placement and crowd steering all read it,
so a dwarf and an ogre are each treated as what they are.
Insert your own `PersonBuild` before the spawn to overrule the measure.

Indoors, the ways people walk are derived for a `Walker`, in `ashlar-people-nav`:

```rust
use ashlar_people_nav::{RoomNavBuilder, Walker};

let ogre = Walker::sized(2.1, 0.32);
let nav = RoomNavBuilder::from_cooked(&building).walker(ogre).build()?;
```

`RoomNavBuilder` reads a cooked building's rooms, portals, storeys and collision proxies and returns a `BuildingNav`.
A doorway is a way only for whoever fits through it:
a door 1.4 m high lets a dwarf through and stops `Walker::PERSON` at the lintel.

## Casting a population

A place needs more people than anyone will write by hand.
`ashlar-people-cast` makes a person from a seed and a role:

```rust
use ashlar_people_cast::RoleTable;

let table: RoleTable = hamlet_role_table();
let person = table.cast(5, "farmer").expect("the table has farmers");
// person.spec, person.hair, person.wardrobe, person.gait
```

A `RoleTable` is data the game writes.
Each `RoleProfile` gives a role its ranges of age and build, its hair, its outfits and its dyes,
and the library knows no role by name.
The hamlet's six roles and the station's seven are in `examples/integration-content/src/cast_tables.rs`.

A person is drawn from their seed and the hash of their role's key,
so adding a role to the table changes nobody already cast.

What a role wears is a `WardrobeSpec` from `ashlar-people-wardrobe`.
The cast starts from an `OutfitPreset` and dyes it from the role's palette,
and `cook_garments` cuts it for the body.

## What people do all day

A cast and cooked villager still only stands there.
`ashlar-people-life` plans a day for each of them, ahead of time, from three things the game writes.

The planner is optional, and the hamlet's schedule is a demo of it.
The activities, routines and places in the template are example data in its content crate,
and a game writes tables for its own world.
A game with its own AI skips these two crates:
a person is driven through `PersonDrive`, which any system of yours can write.

An `ActivityTable` says what each activity reads as and the clips it is played in:

```rust
use ashlar_people_life::{ActivityDef, ActivityTable, Routine, Task, Where};

let mut table = ActivityTable::core();
table.define("eat", ActivityDef::new("at a meal").unseen());
table.define("hoe", ActivityDef::new("hoeing").clips(&["hoe", "hands-on-hips"]));
```

A `Routine` is what a resident's days are made of:

```rust
Routine {
    wake: 5.25,
    bed: 21.0,
    tasks: vec![
        Task::new("hoe", Where::Work, [5.5, 11.5], [90.0, 180.0]).weight(5.0),
        Task::new("eat", Where::Home, [11.5, 13.0], [40.0, 70.0]).must(),
    ],
}
```

A `Task` is open between two hours and done for between two lengths of minutes.
Nothing here says when anything happens.
The plan picks among the tasks open at each moment, by weight, and walks the resident between them.

A `Village` holds the places, the ways between them, the residents and the table.
`Life::new` checks it, and refuses one that names an activity its table lacks.
The content step writes the village as a file beside the people,
and `integration-content diary` prints a day from it, which is the quick way to read a routine you changed.

In the game, `ashlar-people-life-bevy` is the driver.
The template's setup, cut down:

```rust
app.add_plugins((
    AshlarPeoplePlugin,
    PeopleGroundPlugin::<Collisions>::default(),
    LifePlugin::<Collisions>::new(LifeSettings::default()),
    OpenDoorsPlugin::default(),
    CarryToolsPlugin::default(),
));
```

`Collisions` is the game's own resource, and it implements `Footing` so a plan knows how high the ground is.
The game loads the village's file, puts the `Life` made of it in `VillageLife`,
keeps `LifeClock` at its hour and puts a `Villager` on each resident's root.
From then on each person is where their plan has them, in the clip of what they are doing.
Doors open for whoever passes, and the tool of a job is taken up and put down.

## Crowds

A village has more residents than a camera sees.
Put a `PersonNear` on a root in place of a `PersonFile`,
and the person is spawned only while near the camera and seen, and holds nothing while away.
`PresenceSettings` sets the distances and how many come in a frame.

Past street detail a person is one merged mesh, posed less often,
and everybody on one body shares its meshes, maps and clips.
The template measures the cost with `integration-game --crowd N`,
whose driver in `examples/integration-game/src/crowd.rs` is a short example of writing `PersonDrive` by hand.

## Staged scenes

Some moments are written: two watchmen meet at the bridge at dusk and one hands over.
`ashlar-people-scene` plans such a scene from a script, a RON file of roles, marks, beats and camera shots.
`ashlar-people-scene-bevy` plays it on spawned people:

```rust
use ashlar_people_scene_bevy::ScenePlay;

commands.spawn(
    ScenePlay::new(server.load("scenes/watch.scene.ron"))
        .cast("day", day)
        .cast("night", night),
);
```

`ScenePlugin::<S>` loads and plays scenes, where `S` is the game's `SceneStage`: its ground and its ways.
The scene claims its cast, and their everyday driver stands back.
At its end it lets them go, and a villager walks back into their day from where the script left them.
The template's two scripts are in `examples/integration-content/scenes`.

## A crew

The template's second place is a space station, and it is there to show that none of this is medieval.
Its crew of eight are cast from a second `RoleTable`, dressed in work suits, and given a second `ActivityTable`.
Their ways are not written by hand: `RoomNavBuilder` derives them from the station's cooked sections.
`examples/integration-content/src/station/village.rs` is where to read how.

## Bringing a rigged character of your own

A game's dragon or robot is not the canonical body.
`ashlar-people-packer pack-gltf` packs a rigged glTF, from Blender or anywhere else, into a `.bodypack` of its own:

```sh
cargo run --release -p ashlar-people-packer -- \
    pack-gltf --glb fox.glb --out out/fox.bodypack
cargo run --release -p ashlar-people-packer -- \
    cook-character --pack out/fox.bodypack --clip fox.glb --loop walk --out out/fox.body
cargo run --release -p people-studio -- --body out/fox.body --body-clip walk
```

The skeleton, the skin weights, the shape keys and the materials come through as the file has them.
A Z-up export or an armature scaled by a hundredth comes out in metres with Y up.
An optional manifest, passed with `--manifest`, declares sliders, sockets, which materials are skin or hair,
what hangs loose, what the character wears and the colours it can be given.

No step of the cook asks where a pack came from. Each asks for what it needs, a `PackAbility`:
a head is cooked apart from a body that says where its neck leaves it,
and the wardrobe cuts for a body that has the measures its patterns are made to.
A character with a trunk and limbs has the measures, so it wears the wardrobe's garments.
Its face is its own, in its own materials, so nothing is generated on it: no face, and no grown hair.
Its head is part of its body unless its manifest says where the two part, and then it is cooked as a head of its own.
With no parts declared it is cooked whole, and a game spawns it with a `PersonBody` on the entity and no recipe.

A character with a trunk and limbs gets the library's seventeen sockets:
a grip in each hand, the forearms, the back, the hips, the belt, the head, the neck, the shoulders and the chest.
They are placed from the roles of its bones and the regions of its skin, under the names the library's own body has them,
so gear made for one hangs on the other.
A grip is in the palm, its forward across the palm to the front and its up across the arm as the arm rests.
A node named `socket_...` in the file, or a socket in the manifest, takes the place of the generated one of that name,
and `build_sockets: false` leaves them all out.
`inspect X.body --list` says where each socket rests.

One such character is not a cast.
The sections below make a file into a base that many people are declared on:
[what it wears](#what-it-wears), [its colours](#its-colours) and [its build](#its-build),
and then how one is [declared](#declaring-a-person-on-it) or [cast by the dozen](#casting-people-on-it).

At runtime it gets what its skeleton supports.
With two arms and two legs it has a rig, and so foot lock, reach and gaze.
Without, it plays its clips and its shapes and no more.
Eyes with no bones are turned by the face's own shapes, `eyeLookInLeft` and the seven like it, where the body has them.

Clips come from glTF animations or `.bvh` files.
One made for the skeleton plays on it bone for bone, and any other is retargeted.
A glTF animation brings the weights of the shape keys it moves, so a take that blinks and smiles plays so.

### Hair made as cards

A character often brings its hair as cards: strips of mesh with locks baked into an alpha map.
Drawn as an ordinary cut-out they read as ribbons, each cut hard and lit by its own flat normal.

Name the material in the manifest's `hair_materials`, and its cards are drawn with the people's hair shader:

```ron
hair_materials: ["Hair cards"],
```

The cards are cut softly about the material's own alpha cutoff,
coloured by its base colour as a pigment, and lit as one mass of hair round the head.
A material is skin or hair and not both; the packer refuses a name that is in both lists.

Cards bring no scalp of their own.
Where they part, the skin under them shows as bright as a forehead, and the parting reads as a white line.
So the cook puts the body's skin in the hair's shade wherever cards lie within 12 mm over it, from the crown down to the jaw:
deeply under a head of hair, lightly along a hairline, and hardly at all under one stray lock.
The shade is in the skin's vertex colours, so it costs nothing to draw.

### What hangs loose

A character of your own has no cloth and no strands, so its hair and its skirt move only as its bones do.
`sways` in the manifest names what hangs loose, and the runtime swings it behind the bone it hangs from.
Here is a head of hair and a soft belly:

```ron
sways: [
    (
        name: "hair",
        materials: ["Hair cards"],
        bone: "head",
        loose: Hanging(top: 0.05, drop: 0.30),
        rate: 1.6, damping: 0.5, reach: 0.05,
    ),
    (
        name: "belly",
        materials: ["Skin", "Shirt"],
        bone: "spine_02",
        loose: Round(middles: [(0.0, -0.05, 0.14)], radius: 0.10),
        rate: 3.0, damping: 0.35, reach: 0.01,
    ),
],
```

Notice that a sway names materials and not meshes.
Every surface drawn in them moves by where it lies, so the shirt follows the skin under it.

`Hanging` is for hair, a hem or the skirts of a coat.
It is held `top` metres above the bone and higher, and loosest `drop` metres below that.
`Round` is for soft flesh: loosest at each of its `middles`, measured from the bone as it rests,
and held `radius` from the nearest of them.
`rate` is how many times a second it swings when let go, `damping` is 1 for no swinging past,
and `reach` is the furthest its loosest point is moved, in metres.

A sway is one weight on a spring, and all it names moves together.
It gives a few centimetres of lag at a start, a stop and a turn.
It is not cloth; a skirt does not fold over a knee.

What hangs swings level, out from the upright line through its bone and round it, and is never pushed in toward it.
The side a swing would press into the body stays where the skin put it, and the other side flies out.

`ashlar-people-packer inspect out/fox.body` lists a cooked body's sways and how many parts each moves.
A person spawned from such a body has a `Sways` component on its root.

### What it wears

A character comes out of its editor with its hair, its dress and its boots on.
Cooked whole, it wears them for good:
a game cannot take the boots off, and two people of one body are dressed alike.

`parts` in the manifest names what is put on and taken off.
Here is a guard with two heads of hair, a coat and boots:

```ron
parts: [
    (name: "long-hair", slot: "hair", meshes: ["Hair"]),
    (name: "cropped-hair", slot: "hair", from: Some("guard-cropped.glb"), meshes: ["Hair"]),
    (name: "coat", slot: "torso", layer: 1, meshes: ["Coat"]),
    (name: "boots", slot: "feet", layer: 1, materials: ["Leather", "Sole"], covers: ["feet"]),
],
```

A part names its meshes by their glTF mesh or node, or its materials, and what no part names is the body.
Two parts in one slot are two choices, and a person wears one of them.
`layer` is what it is worn over: 0 lies on the skin.

`covers` names the skin the part hides, so a foot is not drawn inside its boot and does not poke through it in a stride.
It needs a character with a trunk and limbs, whose skin the packer puts in the humanoid regions by its bones.
The cook then cuts the skin where some part covers it:
the waist, the hips with the thighs, the shins, the feet, the shoulders and the upper arms are each a piece,
and a piece is drawn until everything worn covers all of it.
A part that covers one shin and not the other hides neither.
The head, the chest, the forearms and the hands are never cut off.

A second head of hair or another outfit is usually a second export of the same character.
`from` names that file, beside the manifest, and the part's meshes there.
They are bound to the character's skeleton by the names of its bones,
and a mesh skinned to a bone the character lacks is refused.

`cook-character` then writes more than a body:

```sh
cargo run --release -p ashlar-people-packer -- \
    cook-character --pack out/guard.bodypack --clip guard.glb --loop idle \
    --wear cropped-hair --wear coat --wear boots --out out/guard.body
```

Beside `guard.body` it writes a `.garment` for every part, `guard.coat.garment` and the rest,
and `guard.person`, the recipe that names the body and what is worn.
With no `--wear` the recipe wears the first part declared for each slot.
A game spawns the recipe with a `PersonFile`, and changes clothes through the `Outfit` on the root,
as it does for the library's people.
A part keeps the shapes of the face that move it and the sways that swing it.

A body is cooked under the hair it wears, since the skin under cards is shaded by them.
Hair put on at runtime lies on skin shaded for the first, which differs a little along the parting.
Cook a body for each head of hair where that shows.

### The wardrobe on it

The parts a character brings are the clothes its maker gave it.
The wardrobe's garments are cut to a body's measures instead, so one coat fits every build of every base.

A pattern asks for the bones it measures between by the part each plays, the pelvis, the last bone of the spine, a forearm,
and not by a name. A pack has the measures, `PackAbility::Measures`, when its skin is in the humanoid regions
and its bones have those roles: a pelvis, three bones of spine, a neck, a head, and both arms and legs down to the hands and feet.
`pack-gltf` gives a rig with a trunk and limbs both.

`cook-character` takes a garment for a slot with `--garb`:

```sh
cargo run --release -p ashlar-people-packer -- \
    cook-character --pack out/guard.bodypack --clip guard.glb --loop idle --detail street \
    --wear cropped-hair --garb torso=Gambeson --garb legs=TailoredTrousers --garb footwear=LeatherBoots \
    --out out/guard.body
```

The slots are `torso`, `legs`, `belt`, `footwear`, `cloak`, `armor` and `hands`, and a style is named as `WardrobeSpec` names it.
Each becomes a `.garment` beside the body, `guard.torso.garment` and the rest, and the recipe wears them with the parts.
In code it is `cook_garments` with a `WardrobeSpec`; `WardrobeSpec::nothing()` is the one to build up from, a garment at a time.

Any garment may be put on such a body, so its skin is cut in all six pieces whether a part of its own covers them or not.
A garment hides the pieces it covers, as it does on the library's people.

A skirt is simulated cloth at the `portrait` detail, and `cook_garments` refuses simulated cloth.
Cook what wears a tunic, a coat or a dress at a detail whose `cloth` is off, such as `street`, where the skirt follows the bones.

### A head of its own

Cooked whole, a character's head is in its body's file, and two people of one build are two whole bodies.
The library's people are a body and a head, so a face is a file of its own and a body is shared.
A character with a trunk and limbs is cooked the same way when its manifest says so:

```ron
head_swap: Some(()),
```

Its head is then the skin of its scalp, its face, its ears and its neck,
and every mesh no part is made of that only the bones of the neck and the head move: the eyes, the teeth, the lashes.
`cook-character` writes it as `guard.head` beside the body, and the recipe names it.
The body's file holds the rest, and no piece of it carries the face's shapes: they are the head's.
In code the head is `cook_head_wearing`, with the parts worn, since hair shades the scalp under it.

Somebody else's head goes on the same body with `--head-spec`, a second `CharacterSpec`:

```sh
cargo run --release -p ashlar-people-packer -- \
    cook-character --pack out/guard.bodypack --spec stout.ron --head-spec ada.ron --out out/ada.body
```

The head has the shape Ada's sliders give it, at the body's height, and gives way to the body's own down the neck,
so the two meet without a seam. `held_m` and `free_m` in `head_swap` set where along the neck that happens.
The parts are cut under her head and in her dyes, so her hair and her collar fit.
Dye the skin alike in both specs: the cook does not match the neck's colour for you.

A game spawns the recipe as before. A body cooked this way and spawned alone, with a `PersonBody`, has no head.

### Its face and its hair

A brought face can't be reshaped until we know where its features are.
Measure it once in the neutral pose, and the manifest does the rest.

| Field | What it gives |
| :--- | :--- |
| `face_frame` | Sliders for the midface, temples, eyes, brows, nose and lips. Brows, lashes and expressions follow. |
| `complexion: Measured` | Age and complexion, baked into the skin's own maps, with sliders for weathering, scars, stubble and cosmetics. |
| `irises` | The iris on the eye's map, so the character's eye colour is baked into it. |
| `figure_frame` | Contours for the torso and the legs. The joints stay where they are, so every clip still fits. |

`complexion: Measured` needs a face with UVs of its own: no mirrored halves, no tiling.
Two halves on the same pixels would share every scar.

Hair can be grown instead of imported. Give a part a `groom` with the measured scalp and a style:
`Knot`, `Plait`, `Bob`, `Crop`, `Crown`, `Coils` or `Waves`.
It is a part like any other, so it can be dyed and taken off.
To give several characters the same cuts, keep them in a file of their own and pass it to `pack-gltf --grooms`.

### Its colours

Two people of one body in the same brown hair and the same red dress are one person twice.
`dyes` in the manifest names the colours a declaration sets, each a name and the materials it dyes together:

```ron
dyes: {
    "hair": ["Hair cards"],
    "skin": ["Skin"],
    "coat": ["Wool", "Lining"],
    "trim": ["Braid"],
},
```

A person is given a colour for a dye, or for one material by its own name:

```sh
cook-character --pack out/guard.bodypack --dye hair=#6e2a12 --dye coat=#1d4a38 --out out/red.body
```

The colour is what the surfaces are to be *on average*, not a tint laid over them.
The cook measures what each material is on average as it was made, through its colour map and over the faces drawn in it,
and takes it from there to the colour asked for.
Every texel keeps its lightness against the rest, so the weave of a cloth and the strands of hair stay as they were painted.
The materials of one dye each come to the tint asked for, and stay as light against each other as they were made.

Notice that a gold braid in the same dye as its coat turns the coat's colour.
Give it a dye of its own, as `trim` above, and it stays gold until it is dyed too.

`#rrggbb` is a colour as a screen shows it; three numbers, `0.16,0.02,0.01`, are linear.
A lit surface in a bright scene reads lighter than its colour, as the material it replaces did.
`ashlar-people-packer inspect out/guard.bodypack` lists every material with the colour it was made in,
which is the colour to start from.
A name that is no dye and no material is refused, with the names the pack has.

### Its build

A character from a file has the shapes its maker gave it, and those are seldom a longer leg or a broader shoulder.
Its skeleton is what every such character has, so a body is reshaped there.

`pack-gltf` gives a skeleton whose roles it knows these sliders, each from -1 to 1 and at rest at 0:

| Slider | What it changes |
| --- | --- |
| `build.size` | The whole body, larger or smaller in the same proportions. |
| `build.legs`, `build.arms`, `build.torso`, `build.neck` | Lengths. |
| `build.shoulders`, `build.hips` | The widths of the frame. |
| `build.chest`, `build.waist` | The trunk about its upper and its lower spine. |
| `build.head`, `build.hands`, `build.feet` | Sizes. |
| `build.head_length`, `build.head_width` | The shape of the head, and of the face with it. |
| `build.weight` | Girth all over, most about the trunk and the thighs. |
| `build.muscle` | Girth about the limbs, the chest and the neck. |

```sh
cook-character --pack out/guard.bodypack --slider build.legs=0.6 --slider build.weight=-0.5 --out out/lean.body
```

A slider grows pieces of the body about their bones.
A piece is a bone and what hangs from it that is no piece of its own: a finger grows with its hand.
The piece is scaled where the body rests, and what hangs from it is carried,
so a longer thigh puts the knee lower and leaves the calf the length it was.
Every vertex follows the bones it is skinned to, so skin, hair, clothes and boots are reshaped together,
and the skeleton comes out with the new lengths.
Clips play on it at its own size: longer legs take longer strides.

This may seem a poor stand-in for sculpted shapes, and for a face it is.
A slider changes proportions and girth; it does not make a jaw or a nose.
Where the file has shape keys for those, declare a slider over them in the manifest's `sliders`, and they are baked at the cook.

A file with no such keys still has the shapes its face moves in, and a share of one can be held where the face rests.
`sculpt_overrides` in a spec does that: `{"cheekPuff": 0.4, "jawForward": -0.2}` is a fuller face with a smaller chin.
With a longer or a wider head it is enough that two people of one model are not taken for twins.
Keep the shares small. A brow held far down is a mood, and no longer a face.

A slider of your own grows whatever bones you name, a tail or a pair of ears:

```ron
sliders: [
    (name: "tail", min: -1.0, max: 1.0,
     rule: Reshape(bones: [(bone: "tail_01", length: 0.3, width: 0.1, depth: 0.1)])),
],
```

`length` is along the bone, `width` across it toward the character's side and `depth` across it the other way,
each a share added for a unit of the slider.
A bone a slider names is a piece of its own, and the bones under it grow with it.
`build_sliders: false` in the manifest leaves the generated ones out,
and a slider declared under one of their names is kept in its place.

### Declaring a person on it

The flags above write one person at a time.
A person is also a file, a `CharacterSpec` in RON with only what differs from the default:

```ron
(
    sliders: {"build.legs": 0.6, "build.shoulders": -0.4},
    dyes: {"hair": (0.156, 0.023, 0.006), "coat": (0.012, 0.069, 0.040)},
)
```

`cook-character --spec red.ron` cooks it, and `--height`, `--slider` and `--dye` then change what it says.
In a content step the same spec goes to `PeopleWorkshop::cook_body_wearing` and `cook_parts`,
which is what the command calls.

### Casting people on it

A spec is one person, and a village wants forty.
`ashlar-people-cast` draws people from a seed and a role, as [Casting a population](#casting-a-population) says.
A role is a `RoleProfile` whatever it is cast on, and `cast_on` casts it on a pack:

```rust
let table: RoleTable = ron::from_str(&text)?;
let ada = table.cast_on(1, "guard", &pack)?;
```

Ada is the person the role gives from that seed on any pack: as tall, as old, as heavy, of the same colouring.
How much of that shows is up to the pack, and [The person it follows](#the-person-it-follows) below says how a pack declares it.
What a pack cannot do is left out.
No hair is grown on a character with a face of its own, so `ada.hair` is `Bald` and her hair is a part she wears.
The wardrobe is cut for a character with a trunk and limbs, and for no other.

A role also draws what the pack declares by name: its sliders, shapes, dyes and slots.

```ron
(roles: {
    "guard": (
        id: "guard",
        age_range: (25.0, 50.0),
        outfit: (presets: [Gambeson], primary_palette: [(0.012, 0.069, 0.040), (0.018, 0.037, 0.112)]),
        sliders: {
            "build.size": (range: (-0.8, 0.8), centred: true),
            "build.head_width": (range: (-0.9, 0.9), centred: true),
        },
        shapes: [
            (shapes: ["cheekPuff"], range: (-0.4, 0.4), centred: true),
            (shapes: ["browDownLeft", "browDownRight"], range: (0.0, 0.3)),
        ],
        dyes: {
            "scarf": Of(colours: [(0.30, 0.02, 0.02), (0.02, 0.05, 0.30)], blend: 0.4),
            "cuffs": As("scarf"),
        },
        wears: {
            "hair": (parts: ["long-hair", "cropped-hair"]),
            "neck": (parts: ["scarf"], bare: 0.2),
            "feet": (bare: 1.0),
        },
    ),
})
```

A field the role leaves out is as `RoleProfile::default()` has it, so a role says only what sets its people apart.
A slider is drawn from its range, toward the middle when it is `centred`.
A draw of `shapes` holds every shape it names at one share where the face rests, so a pair of brows moves together.
A dye is one of its colours, linear, and `blend` lets a draw lie part of the way to another of them.
`As("scarf")` gives a dye the colour drawn for another.
A slot wears one of its parts, or nothing with the chance `bare`.
A slot the role does not name wears the first part the pack declares for it,
so `"feet": (bare: 1.0)` takes the character's own boots off for the wardrobe's.

`cook-cast` cooks a person for each name, role and seed:

```sh
cargo run --release -p ashlar-people-packer -- \
    cook-cast --pack out/guard.bodypack --roles guards.ron --clip guard.glb --loop idle \
    --person ada=guard:1 --person bea=guard:2 --out out/watch
```

It writes `ada.body`, a `.garment` for each part she wears and each garment of her wardrobe, and `ada.person`.
It prints who she is and what was drawn for her.

A cast drawn from a role changes when the role does.
Add `--record cast.json` to save every choice, and cook the same people later with `--recipe cast.json`.

Every draw by a pack's name is fixed by the seed, the role's key and that name.
So adding a slider, a shape, a dye or a slot to a role changes nothing else of anybody already cast.
A role that names something the pack lacks is refused before anyone is cooked, with what the pack has in its place.

### The person it follows

A role describes a person: a weight, an age, a colour of hair.
A character of your own has sliders and dyes with names of its own, and nothing ties the one to the other.
So the pack says what follows what, in `traits`:

```ron
traits: [
    Dye(follows: Hair, dye: "hair"),
    Dye(follows: Hair, dye: "brows"),
    Dye(follows: Skin, dye: "skin"),
    Slider(follows: Age, slider: "face.aged", from: (40.0, 80.0), to: (0.0, 1.0)),
],
```

A dye takes the person's colour: `Skin`, `Hair` or `Eyes`.
A slider is moved by a measure: `Height`, `Weight`, `Muscle`, `Age`, `Sex`, `ShoulderWidth` or `HipWidth`.
Where the measure is `from.0` the slider is moved by `to.0`, where it is `from.1` by `to.1`,
in proportion between them and no further past them.
Several traits of one slider add up.

The character as you made it is the person a spec describes when it says nothing.
So a trait moves a slider only as far as a person differs from that one,
and a dye is left alone for a person whose colour is the default's.
A character cooked from an empty spec is the character you exported.

The build sliders follow without a word in the manifest:
`build.weight` the weight, `build.muscle` the muscle, `build.shoulders` and `build.hips` the two breadths.
Declare a trait for one of those sliders and yours is used in its place.

A spec that names a slider or a dye itself is taken as named, and no trait moves it.

### What a cast weighs

Ten people of one base draw with the same normal map, and each `.body` would hold a copy of it.
So `cook-character` and `cook-cast` take every map of 64 KiB or more out of the files they write.
Each becomes a `.map` beside them, named by its content, and the body or garment names it.

Two files that draw with the same map name the same file.
It is on disk once, and the game loads it once and draws everybody with the one image.
A dye is baked into the colour map, so two people dyed alike share that too, and a colour drawn for one person is a map of her own.

In a content step it is one call before a file is written.
`share_maps` gives back each map with its name, and `to_map_bytes` is the file:

```rust
for (name, map) in body.drawn.share_maps(64 * 1024) {
    std::fs::write(directory.join(name), map.to_map_bytes()?)?;
}
```

Compress the maps first if the game ships them block compressed; a map in a file of its own is left as it is.
The `.map` files must lie in the directory of the files that name them.

At `--detail street` each file also holds what it is at a distance: fewer triangles, coloured at their vertices.
Every part has such a piece but those drawn in a blended material, which are lashes and brows of single hairs.
A piece of skin that a part covers is a piece far off too, so a bare foot stays and a booted one is hidden.
Hair of cards is cut down with the rest, in the one colour its cards come to from afar.
What a mesh is called decides none of this.

## A person in a material of your own

ashlar draws people in a realistic look, with shaders for skin, hair, eyes and cloth.
A game of another style gives ashlar a provider, `AshlarPersonMaterials`,
and every part of every person is drawn in the game's own Bevy material.
[A look of your own](looks.md) is the page for it.

## What is not there yet

- Nobody is cast as a species. `RoleTable::cast` makes humans; a game calls `Species::adopt` on the spec it gets back.
- A head of one species on a body of another takes the head's skin for the whole body.
- A village routes all its residents on one navigator.
  A dwarf and an ogre in one village cannot each walk ways derived for them.
- The species are a first cut, and only as far from human as the canonical body's shapes reach.
- Garments are for a body with a trunk and limbs. A coat for a quadruped is a second wardrobe.
- A character's hair in a person's colour is the average of its cards in that colour. Fair hair reads lighter on cards than the library's grown hair does.
- Nothing follows a person's sex or age unless the manifest declares it: the build sliders have no shape for either.
- `cook-cast` cooks a body for every person. A cast that shares a body among those of one build is not built.
- What swings on a head cooked apart, and is no part, does not swing: a head's file carries no sways.
- On a character of your own the wardrobe is tried on two bodies: a generated one in the tests, and one real export by eye,
  in a tunic over bare legs and in a gambeson, trousers, boots, a belt and gloves. The cloaks, the armour and the other styles are not.
  A skirt that follows the bones rides up over the thighs of somebody sitting, since nothing drapes it.
- A generated socket is placed by rule, not by eye. The hips are the widest points of the pelvis and may not mirror each other;
  declare the ones a game hangs things from where they must be exact.
- A map is shared when its texels are the same. A skin colour drawn for one person is a map of her own,
  because a dye is baked into the map. Dyeing in the shader would share it, and is not built.
- The packer writes maps uncompressed. A content step can call `block_compressed` before it shares them.
- The meshes of a part are cooked for each person, although only a reshaped build changes them.
- A dye changes a material's base colour. The iris of an eye is part of a map with the white round it, and takes no dye of its own.
- A real export from Blender has not been through `pack-gltf`; the two test characters are generated.
  A file whose default pose is not its bind pose is untested,
  and so are translation tracks on bones other than the one that moves the body, and `KHR_texture_transform`.
- A ladder, a lift, or a stair whose collision proxy is a box gives no way between floors.
- The template's people move only by the takes under `assets/people/motion`.
  Clips from other tools are cooked by `cook_body_with_clips`, and only the packer's tests use it.
- Under a motion-vector prepass, a skinned and morphed person needs nine vertex storage buffers,
  and a browser guarantees eight. The browser build asks the adapter for its real limits.
- The studio's preview does not ask a game's material provider.
- Every map of a person's file is loaded, even when a game's material uses none of them.
