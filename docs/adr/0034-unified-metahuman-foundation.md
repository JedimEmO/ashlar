# ADR 0034: People on the rest of ashlar

Status: accepted, 2026-11-29.

## Context

The people crates (ADRs 0022 to 0032) grew beside ashlar and not on it.

- The cook, `ashlar-people-bake`, linked Bevy and the runtime crate to write files, and had its own mip chain and texture encoder.
- `ashlar-people-skin` made cloth, leather and metal with code of its own, where `ashlar-material` has graphs for exactly that.
- A `.bodypack` was MakeHuman's `hm08` and nothing else: one UV a vertex, binds with no rotation, 24 fixed regions.
  A character drawn in Blender, or one that is not a human, could not be packed.
- `ashlar-people-cast` and `ashlar-people-life` held the hamlet's and the station's roles, departments and activities as enums in the library.
  A third game would have had to edit the library to add a blacksmith.
- Each people shader spread its parameters over several uniform bindings.
- The ways people walk were written by hand for every place, though a cooked building already has rooms, portals and collision proxies.

Backwards compatibility is not a goal. Nothing is released, and every cooked person is cooked again.

## Decision

The thirteen people crates stand on ashlar's own crates, and what a game decides is data the game owns.
This record says only what a real path uses: the template's two places, the packer, the studio, or a test that goes through the files a game loads.

### Which half a crate is in

- Ten crates link no Bevy and no solid kernel: `ashlar-people`, `-anim`, `-skin`, `-wardrobe`, `-cast`, `-gltf`, `-bake`, `-nav`, `-life` and `-scene`.
  `ashlar-people` uses `bevy_mikktspace` for tangents, which is plain Rust.
- `ashlar-people-bevy` with default features links none of `-bake`, `-skin`, `-wardrobe`, `-cast`, `-nav` and `-life`, and no `ashlar-material`.
  It stays model-free: it plays what it is told, and navigation and daily life are crates a game may leave out.
  Its `preview` feature adds the skin and wardrobe crates for the studio.
- A game with buildings and no people links no people crate.

`crates/ashlar-bevy/tests/boundary.rs` holds all three with `cargo tree`.

### Packs

`.bodypack` version 3 holds what a pack is, where version 2 assumed it:
regions and sliders the pack declares, UVs per face corner, bind rotations, a role for each bone, twist drivers,
named sockets, its own materials and maps, and a height policy.
The canonical pack is made as version 3 by `pack-anny`, with 280 morphs and 46 sliders it declares.
A version 2 file is still read and upgraded; that reader goes next.

`ashlar-people-packer pack-gltf` packs a rigged glTF from Blender, with an optional `.bodypack.ron` manifest.

- Bones are bound where the file's inverse bind matrices put them, so a Z-up export or an armature scaled by a hundredth comes out in metres with Y up.
  An uneven or mirrored bind scale is refused.
- Every set of influences is read and cut to the four largest.
- Shape keys on every mesh are kept; one a slider names is baked, the rest stay live.
- Materials come through with their factors and maps.
- A skeleton with a pelvis, a head, two arms and two legs gets the humanoid regions from its skin weights. Any other gets a region a material.
- The character keeps the size it was drawn at unless the manifest asks for a person's height.

### Characters that are not people

A pack that is not one of the library's humans is cooked whole:
no generated face, hair or garments, no skin cut into pieces for clothes to hide, and its own materials.
`cook_head` and `cook_garments` refuse it with an error that says so.
The wardrobe fits its patterns to the library's people, so garments are for them alone.

At runtime such a character gets what its skeleton supports.
With two arms and two legs it has a `Rig`, and so foot lock, reach and gaze; without, it plays its clips and its shapes and no more.
Every socket the pack declares is spawned by name, `socket_named`, and a tool can ride one.

`ashlar-people-packer cook-character` cooks one with its clips, and `people-studio --body x.body` shows it.
Two generated characters hold this in `tools/ashlar-people-packer/tests/gltf_characters.rs`:
a quadruped with a tail, two materials, six influences and a cubic-spline walk, and a Mixamo-named biped 1.1 m tall cooked at 1.75 m.
Each goes through the pack, the cook, the file and a headless Bevy app, and its skin lands within a millimetre of where the source glTF's own skinning puts it.

### Species

A humanoid that is not human is made in the same editor as a person.
`ashlar_people::Species` is data a game brings: the range each control may take, a skin pigment, eye and hair colours, whether beards grow, and parts such as tusks.
A species stays on the canonical body's topology and skeleton, so sliders, the generated face, hair, garments and clips all work on it.
The library ships only `Species::human()`, which changes nothing; a test holds a human to the digests taken before species existed.
The template's elf and orc are in `examples/integration-content/species.ron`, and the studio's Kind tab picks one.

They are a first cut. The orc reads as a green man with tusks: the shapes MakeHuman's targets reach are human ones.

### Clips from other tools

`ashlar-people-anim` reads BVH and glTF clips beside ARDY's takes.
A clip made for the skeleton it is cooked with plays on it by name, `onto_skeleton`; any other is retargeted onto the body's rig.
`PeopleWorkshop::cook_body_with_clips` is the caller, and `cook-character --clip` reaches it.
The template's villagers and crew still move only by ARDY's takes.

### The cook

`ashlar-people-bake` links no Bevy.
Cloth, leather, metal and trim are `ashlar-material` graphs, which `ashlar-people-skin::MaterialSynthCatalog` bakes; skin, eyes and hair are still the skin crate's own.
One recipe, `ashlar-people-bake::recipe`, says how a person is drawn, and the cook and the studio's live preview both read it.
The cook keeps to the threads it is given.

Rotations are stored once, as `ashlar_people::cooked::PackedQuat`, 48 bits.
A cooked file's counts are checked before anything is allocated.

### Shaders

Each of the six people shaders has one uniform block, at `@binding(100)`.
`crates/ashlar-people-bevy/tests/webgpu_limits.rs` builds all six against the browser's and the handheld's limits.
Skin keeps the three lighting passes it had, so it scatters under every kind of light.

People take the rooms' bounce from `ashlar_bevy::AshlarInteriorLight`, by the share a game sets in `PeopleInteriorLightShare`:
the station sets 1, the settlement 0, because its people are out of doors.

### Roles, activities and routines

`ashlar-people-cast::RoleTable` and `ashlar-people-life::ActivityTable` are data.
The hamlet's and the station's tables live in `examples/integration-content`, and a village that names an activity its table lacks is refused.
A person is drawn from their seed and the hash of their role's key, where it was the role's place in an enum.

### Ways

`ashlar-people-nav::BuildingNav` derives the ways of a cooked building from what the file holds:

- storeys from the merge groups;
- doorways as the portals the collision proxies leave passable at four heights of a body, with doors stood open;
- ways inside a room that clear the proxies, round a corner where a straight line does not;
- flights from proxies whose tops rise, since no recipe declares a stair as data;
- narrow places where there is no room for a lane.

The station's ways come from it. Its spots, the rooms nobody enters and how far right the crew keep are still the game's to say.
The hamlet keeps its street graph; nobody there goes indoors.

Routes are A\* over the ways. Walkers keep off each other and off the ways' walls by ORCA, `avoid_velocity`, looked up through a grid.

### Reach and feet

- A hand reaches for the tool of its work with two-bone arm IK: `PersonReach`, set by `ashlar-people-life-bevy`.
- Feet stand on the ground a game supplies: `PeopleGround` and `PeopleGroundPlugin`. The template answers it from its collision world.
- A change of pose is carried by `InertialBlend`.

### The size of a body

No human size is compiled in.

- `ashlar_people_bevy::PersonBuild` holds a person's height, eyes, half width, middle, reach and foot ground, measured from their own skeleton at spawn. A game may insert its own. The head turn, the levels of detail, foot placement and crowd steering read it.
- `ashlar_people_nav::Walker` is who a building's ways are derived for: half width, the heights a body must clear, and the step it climbs. The default is a person, and gives the ways it gave before.

### What was taken out

The rewrite this record began as named more than anything called.
These are gone, each because no real path used it:

- `CookCache`, external `.ktx2` maps and the cook's `astc` feature;
- the shared `.motion` bank. Measured on the template, clips are 7.5% and 6.7% of the people's bytes and every body has a skeleton of its own, 9 of 9 and 5 of 5, so a bank shared nothing. People on one body already share their clips in memory;
- `PoseStack`, `BoneMask` and `HandReach`;
- `Choice` and `Interact` beats, occlusion tests, walk-and-talk and the audio viseme hook in scenes;
- `WorldStage`, `raycast_occlusion` and explicit `StairLink`s in the nav crate;
- `OutfitSpec`.

## What it costs

- Everybody is cast afresh. The same seed gives another body, face, hair and dyes than before, so the hamlet and the crew are other people. The ranges and rules of each role are as they were.
- Every cooked person is cooked again: `COOK_REVISION` 8, `BODY_VERSION` 7, `PERSON_VERSION` 8.
- The station's village cooks its four sections to derive the ways: a few seconds in release, about 110 s in each debug test binary that builds it.
- Fabric relief from the material graphs is matched to the old look by a slope per bake size, `BUILTIN_SLOPES`. It is measured, not derived.
- The reactor technician's midnight meal moved a quarter of an hour, to 02:00. The bridge was empty from 01:54 to 02:06 before; the old ways' detour round the chart table hid it from the test.

## What is still short

- Under a motion-vector prepass a skinned and morphed person needs 9 vertex storage buffers, and the browser's floor is 8. The test for it is ignored. It was so before this change, and the browser build asks the adapter for its real limits.
- Nobody has watched the new motion. Tool pickups, feet on slopes and two of the crew passing in a corridor want a film each.
- A village routes all its residents on one navigator, so a dwarf and an ogre in one village cannot yet each walk ways derived for them.
- Nobody is cast as a species yet, and a head of one species on a body of another takes the head's skin for the whole body.
- In the baker's house the living room's door opens against the table, so the derived ways do not reach that room. It is the furnisher's to fix.
- A real export from Blender has not been through `pack-gltf`; the two test characters are generated. A file whose default pose is not its bind pose is untested.
- Not played: translation tracks on bones other than the one that moves the body, and `KHR_texture_transform`.
- A ladder, a lift, or a stair whose proxy is a box gives no flight.

## Alternatives

- **Go back to the crates as they were.** They worked, and were tested harder. But the cook linking Bevy, the enums in the library and the second fabric synthesiser were the reasons for the change, and each would have had to be done anyway.
- **Keep everything the rewrite added.** Much of it had no caller, and code nothing calls is not tested by use. What a game asks for later can be written against that game.
- **Garments for any character.** The patterns are fitted to a human's landmarks. A coat for a quadruped is a second wardrobe, not a flag.

## Consequences

- A game brings its own roles, activities and routines without touching a library crate.
- A character drawn in Blender, human or not, gets from a `.glb` to a game through the packer and the cook.
- A content step that cooks people needs no GPU and no window.
- A place built from cooked buildings gets its ways from them; only what the geometry cannot say is written by hand.
