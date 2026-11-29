# ashlar

Buildings, worlds, materials and people for Rust games, all made in code.

We describe a building as ordinary Rust data, a material as a graph and a person as a set of sliders.
A content step cooks them into files,
and a Bevy game loads those files with levels of detail, collision, rooms, weather and a population that lives a day.
There is no model file and no painted texture anywhere in the repository.

**[Live demo](https://jedimemo.github.io/ashlar/demo/)** ·
**[Manual](https://jedimemo.github.io/ashlar/book/)** ·
**[API docs](https://jedimemo.github.io/ashlar/api/ashlar/)** ·
**[Roadmap](ROADMAP.md)**

![A hamlet in the painted look: cottages, a green and trees, drawn in oil-paint strokes](docs/images/hamlet-paint.jpg)

The same hamlet, the same files, two looks: the default on the left and `paint` on the right.

![One view of the hamlet in the default look and in the painted look](docs/images/look-compare.jpg)

## What a game gets

| | |
| --- | --- |
| ![Two villagers working the vegetable beds by a timber house](docs/images/people-street.jpg) | ![A human, an elf and an orc made in the same editor](docs/images/people-species.jpg) |
| **A population.** People are cast from a seed and a role, dressed by pattern, and follow a planned day: they work, eat, sit, talk and go home. | **Species.** An elf or an orc is data on the same body as a human, so every slider, face, garment and clip works on it. |
| ![A dark metropolis by night](docs/images/metropolis-night.jpg) | ![A kitchen with a laid table, a hearth and a hanging lamp](docs/images/kitchen.jpg) |
| **Any setting.** A seeded city, a medieval keep, a timber cottage, a sci-fi colony. The kits are examples to copy, not a style you inherit. | **Insides.** Rooms, storeys and portals are part of a building, with furniture, light through glazing and doors that open for whoever passes. |
| ![A wet street and a back alley by night](docs/images/street-night.jpg) | ![A cottage with smoking chimneys in a storm](docs/images/storm.jpg) |
| **Materials.** Fifty-three surfaces as graphs, baked to KTX2, with weathering, wetness and anti-tiling in one shader. | **Weather and time.** A sky, sun and moon, clouds, rain, wind in the trees and smoke, air you can see a beam of light in. |
| ![A space station of round modules and a truss above the Earth](docs/images/station-outside.jpg) | ![The station's crew in the mess](docs/images/station.jpg) |
| **Not only houses.** The station is pressure modules made from its floorplans, with the same rooms, portals and levels of detail. | **A crew.** Eight people in uniforms cut by the same patterns, on a day planned from the station's plan. |

And for all of it:

- **Levels of detail, collision and rooms** come out of the same recipe as the mesh. Nobody authors them.
- **Streamed worlds.** Terrain chunks with rivers, roads and graded building pads, loaded and unloaded around the player.
- **A look of your own.** A game steps through looks, paints the frame in the camera,
  or draws every building and person in a Bevy `Material` it wrote. [A look of your own](docs/guide/looks.md) shows how.
- **The browser.** The demo above is the same code on WebGPU.

## Start from a game that runs

The template is two crates to copy: a content step and a game.
Cook once, then walk a hamlet with people living their day, or a space station with a crew of eight.

People need a body pack, which is built and not committed.
Without it the template cooks the places and no people. [People](docs/guide/people.md) has the one command that builds it.

```sh
cargo run --release -p integration-content                     # cook the hamlet
cargo run --release -p integration-game                        # and walk it
cargo run --release -p integration-game -- --look paint        # the same hamlet, painted
cargo run --release -p integration-content -- --place station  # cook the station
cargo run --release -p integration-game -- --place station     # and board it
```

`F4` steps through the looks while the game runs.

The character editor makes a person, or an orc, and shows them in what they wear:

```sh
cargo run --release -p people-studio
```

![The character editor with an orc and the species sliders](docs/images/people-studio.jpg)

The preview is the authoring tool for buildings and materials:

```sh
just preview --scene hero-gallery                                      # Gothic vault, stained glass, clinker boat, forged arms
just preview --scene river-kingdom                                     # a 2x2-chunk world: keep, cottage, bridges, river
just preview --scene ivy-keep                                          # the keep with two gargoyles and ivy grown over it
just preview --scene metropolis --night --focus 30,2,10 --zoom 0.03    # a street, by night
just preview --scene sheet-brick                                       # one material, twelve ways
```

You need Rust 1.97 or newer and [`just`](https://github.com/casey/just).
Every build needs a C++ compiler, for `meshopt`.
Anything that meshes also needs `cmake` and Git, because the first build compiles the Manifold kernel,
and on Linux, Bevy's usual `libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev pkg-config`.

## A building is a value

```rust
use ashlar::{Building, Element, Geometry, Instance, Part, Pose};

let bay = Part::builder("example:bay")
    .element(Element::new(
        "shell",
        Geometry::cuboid([4.0, 3.0, 0.3])
            .subtract(Geometry::cuboid([1.2, 2.2, 0.5]).placed(Pose::at([1.4, 0.0, -0.1]))),
        "wall",
    ))
    .build()?;

let wall = Building::builder("example:wall")
    .part(bay)
    .material("wall", "library:brick")
    .instance(Instance::new("first", "example:bay"))
    .instance(Instance::new("second", "example:bay").placed(Pose::at([4.0, 0.0, 0.0])))
    .build()?;
```

The element names a slot, the building binds it to `library:brick` from the default library,
and the cutter runs through the wall, so each bay has a door-sized opening.
Because it is data, a loop places a hundred storeys and a seed lays out a city.
There is no macro language and no architectural style built in.

[Getting started](docs/guide/getting-started.md) takes it from here to the screen.

## Two halves

The *content step* is a small binary in your game's repository that runs when content changes.
It meshes every building at every level of detail, generates rocks, trees and terrain,
bakes every material, and cooks every body, head and garment.
It is the only place the geometry kernel and the graph engine are linked.

The *game* adds `AshlarPlugin` and spawns an `AshlarBuilding`, or an `AshlarWorld` over a cooked `WorldManifest`.
It links neither the kernel nor the graph engine, so it spends no frame time baking.
It still needs a C++ compiler, because `ashlar` uses `meshopt`.

Nothing is on crates.io yet, so a game depends on the repository through git:

```toml
[dependencies]
ashlar-bevy = { git = "https://github.com/JedimEmO/ashlar" }        # the game
ashlar-people-bevy = { git = "https://github.com/JedimEmO/ashlar" } # the game, with people
ashlar-content = { git = "https://github.com/JedimEmO/ashlar" }     # the content step
```

`ashlar-bevy` tracks one Bevy release at a time, and today that is 0.20.
[Shipping to a game](docs/guide/integration.md) walks the whole path, and [People](docs/guide/people.md) the path for characters.

## The crates

Twenty-six crates, and a game links only the ones marked *game* or *both*.

### Buildings, worlds and materials

| Crate | What it is | Half |
| --- | --- | --- |
| [`ashlar`](crates/ashlar/README.md) | The domain: parts, curves, sweeps, lofts, signed distance fields, instances, slots, sockets, rooms, roofs, facade grammars, a lot solver, levels of detail, `WorldManifest` and the `.ashlar` file | both |
| [`ashlar-surface`](crates/ashlar-surface/README.md) | The material vocabulary both halves share | both |
| [`ashlar-strands`](crates/ashlar-strands/README.md) | Grass, fur and moss from a baked strand set | game |
| [`ashlar-bevy`](crates/ashlar-bevy/README.md) | The Bevy adapter: `AshlarPlugin`, the surface shader, atmosphere, weather, world streaming, looks and the painted frame | game |
| [`ashlar-manifold`](crates/ashlar-manifold/README.md) | The mesher, over the native [Manifold](https://github.com/elalish/manifold) kernel | content |
| [`ashlar-material`](crates/ashlar-material/README.md) | Material graphs, the default library of 53 surfaces, the bake and the KTX2 export | content |
| [`ashlar-organic`](crates/ashlar-organic/README.md) | Rocks, cliffs, trees, shrubs, deadwood, and ivy grown over a meshed building | content |
| [`ashlar-cloth`](crates/ashlar-cloth/README.md) | Cloth draped at cook time, and cushions | content |
| [`ashlar-things`](crates/ashlar-things/README.md) | Books, chests, beds and cups: families of things, and rules that furnish a room and dress a yard | content |
| [`ashlar-terrain`](crates/ashlar-terrain/README.md) | Terrain chunks with building pads, rivers, roads and splat weights | content |
| [`ashlar-world`](crates/ashlar-world/README.md) | Multi-chunk worlds, stitching and biome scatter | content |
| [`ashlar-content`](crates/ashlar-content/README.md) | The content step as a library | content |
| [`ashlar-impostor`](crates/ashlar-impostor/README.md) | Bakes a prop into an impostor atlas, drawn far away as one quad | content |

### People

| Crate | What it is | Half |
| --- | --- | --- |
| [`ashlar-people`](crates/ashlar-people/README.md) | The domain: the body pack, species, the evaluation that makes one person, and the cooked files | both |
| [`ashlar-people-anim`](crates/ashlar-people-anim/README.md) | Motion: clips, retargeting, foot lock, reach, gaze and blending | both |
| [`ashlar-people-skin`](crates/ashlar-people-skin/README.md) | Skin, eyes, hair and beard, synthesised; cloth, leather and metal from material graphs | content |
| [`ashlar-people-wardrobe`](crates/ashlar-people-wardrobe/README.md) | Garments cut by pattern and fitted to a body: clothes, shoes, hats, cloaks, armour | content |
| [`ashlar-people-cast`](crates/ashlar-people-cast/README.md) | A person from a seed and a role in a table the game writes | content |
| [`ashlar-people-gltf`](crates/ashlar-people-gltf/README.md) | Writes a person as a glTF file | content |
| [`ashlar-people-bake`](crates/ashlar-people-bake/README.md) | The cook: bodies, heads, garments and their maps to files, with no Bevy | content |
| [`ashlar-people-bevy`](crates/ashlar-people-bevy/README.md) | The runtime: loads cooked people, draws them, plays what a driver tells it, keeps feet on the ground | game |
| [`ashlar-people-nav`](crates/ashlar-people-nav/README.md) | Ways through a cooked building, and steering that keeps walkers off each other | both |
| [`ashlar-people-life`](crates/ashlar-people-life/README.md) | A day planned ahead: routines, places, spots and tools | both |
| [`ashlar-people-life-bevy`](crates/ashlar-people-life-bevy/README.md) | Drives people through their planned days | game |
| [`ashlar-people-scene`](crates/ashlar-people-scene/README.md) | Staged scenes: scripts of beats and shots | both |
| [`ashlar-people-scene-bevy`](crates/ashlar-people-scene-bevy/README.md) | Plays a scene on people and moves the camera | game |

## Finding your way around

| Where | What |
| --- | --- |
| `crates/` | The twenty-six crates, each with a README |
| `examples/integration-content`, `examples/integration-game` | The template a game copies: a hamlet and a station, cooked and walked |
| `examples/people-studio` | The character editor |
| `examples/showcase` | The kits and worlds: hero gallery, keep, cottage, river kingdom, corporate, dark city, sci-fi frontier |
| `examples/web` | The browser demo |
| `consumers/painterly` | A game outside the workspace that draws ashlar's content in a material of its own |
| `tools/ashlar-preview` | The authoring tool for buildings and materials |
| `docs/` | The manual: guides, the [decisions](docs/adr/README.md) behind the design, and material references |
| `ROADMAP.md` | The invariants, what is built and what is draft, the known gaps, and what is planned next |
| `.agents/skills` | Compact references for geometry and materials, written for AI agents and readable by people |

`just --list` shows every command, and `just ci` runs what continuous integration runs.
Inside this workspace, `.cargo/config.toml` enables `+sse4.1,+fma` on x86-64,
which takes about 14% off a bake and changes no baked byte.
For older CPUs and Anaconda compiler environments, see the
[build prerequisites](docs/guide/getting-started.md#what-you-need).
`just ci` also needs [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny)
(`cargo install cargo-deny --locked`).

## Where it stands

Nothing is released, and the API still moves between commits.
The [roadmap](ROADMAP.md) says what is solid and what is a first cut.
The people in particular are young: faces are plain up close, and the elf and the orc are a first pass.

## Licence

MIT or Apache-2.0, at your option.
