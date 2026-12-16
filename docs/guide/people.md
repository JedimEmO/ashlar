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
and what hangs loose.

Such a character is cooked whole.
It gets no generated face, hair or garments, since the wardrobe's patterns are fitted to the library's people,
and `cook_head` and `cook_garments` refuse it with an error that says so.
A game spawns it with a `PersonBody` on the entity and no recipe.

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
- Garments are for the library's people alone. A coat for a quadruped is a second wardrobe.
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
