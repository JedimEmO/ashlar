# ashlar-content

The content step for [ashlar](https://github.com/JedimEmO/ashlar):
bake a game's buildings and materials into the files it ships.

A game at play links the default-feature `ashlar-bevy` and loads files.
Something has to write those files, and that is the only place the geometry
kernel and the material graph engine are needed.
This crate is that something: a library for a small binary in your game's
repository, run when content changes, never shipped.

```rust,no_run
use ashlar::LodPolicy;
use ashlar_content::Content;
use ashlar_material::stdlib;

# fn village() -> ashlar::Building { unimplemented!() }
let shipped = Content::new("../my-game/assets").ship(
    &stdlib::graphs(),
    &stdlib::materials(),
    "materials",
    &[("buildings/village.ashlar".to_owned(), village())],
    &LodPolicy::ladder(),
)?;
println!("{} material sets", shipped.materials.sets.len());
# Ok::<(), ashlar_content::ContentError>(())
```

What it writes, under the root you give it:

- `materials/<namespace>/<name>/*.ktx2` and `set.strands`: each material's maps
  with their mip chains, zstd-supercompressed, and its strand set if it grows one;
- `materials/library.materials.ron`: the library naming those files, which
  `ashlar_bevy::prelude::AshlarPlugin` loads;
- `materials/graphs.ron`: the graphs the maps came from, for tools and reviewers;
- `buildings/<name>.ashlar`: each building at every level of detail,
  with its collision proxies, portals and rooms.
- a prop your generator made, cooked to a `.ashlar` at the path you give
  `write_prop`, which `AshlarBuilding` spawns like a building;
  and `albedo.ktx2` and `normal-depth.ktx2` beside it: its nearest level
  baked into an impostor atlas (`write_impostor`), which the prop's last
  level names.
- `write_world` cooks a generated world under a directory of your choosing:
  `chunks/terrain_<x>_<z>.ashlar`, `props/<archetype>.ashlar`,
  `structures/<key>.ashlar` and `manifest.world.ron`.

`ship` resolves per-instance material overrides first, through `flatten_overrides`,
because a file cannot take a graph parameter at runtime.
Each distinct override becomes a material of its own, keyed by a hash of its parameters,
so a hundred buildings wearing the same colour cost one bake.

Every write goes through a temporary file and a rename,
so a game reading the directory while the step runs never sees half a file.
`review_pngs(true)` also writes level 0 of every map as a PNG beside its KTX2,
for looking at a material flat or comparing it with a reference;
the library still names the KTX2 files.

## Time and size

A content step is rerun whenever anything changes, and most of what it writes did not.
`cache(Some(dir))` keeps every bake and cook keyed by its inputs,
so a rerun replays files and redoes only what changed.
The key holds inputs and not code.
A cache that outlives a change to the crates that cook needs clearing by hand,
so give each build of your content step a directory of its own.

`jobs(n)` runs that many material sets or buildings at once, two by default,
and never more than the `threads` budget.
Material sets share that budget between them; each building cooks on one thread.
A cook of a large scene holds hundreds of megabytes, which is why the default is small.
The files are the same bytes whatever the count.

`write_materials_as` bakes each set once and writes it in several copies:
a raw one for any GPU, a block-compressed one (the `bc` feature) for desktop GPUs that sample BC,
and an ASTC one (the `astc` feature) for phones, which sample ASTC and not BC.
Each compressed copy is a quarter of the raw one's memory on the GPU.
A game picks among them with `ashlar_bevy`'s `MapCopy::best`.
Within a copy, two sets whose maps in one slot come out the same bytes share one file;
an override that changes only a colour bakes its parent's normal map again,
and the library names the parent's.
`collision_files(false)` leaves out the `.collision` files, for a client with no physics.

## Cost

This crate links `ashlar-manifold`, so it needs `cmake`, a C++ compiler and Git,
and its first build clones and compiles upstream Manifold.
The `astc` feature compiles ARM's astcenc as well, three times over for SSE2, SSE4.1 and AVX2,
with the C++ compiler the `cc` crate finds (`CXX`, or `c++` on the `PATH`).
That is the reason it is a separate step and not something the game does at startup.

The whole path, from dependencies to a game drawing levels of detail, is in
[the integration guide](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/integration.md),
and `examples/integration-content` in the repository is a template to copy.

## Licence

MIT or Apache-2.0, at your option.
