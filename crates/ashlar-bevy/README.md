# ashlar-bevy

The Bevy adapter for [`ashlar`](https://crates.io/crates/ashlar) buildings.
It uploads evaluated triangles as indexed `Mesh`es with metre UVs and generated
tangents, turns a material library into `StandardMaterial`s with correct colour
spaces and repeat sampling, and preflights every texture a library names before
a window exists.

## Layering

```
ashlar                 the recipe domain. No Bevy, no IO, no kernel.
  <- ashlar-manifold   evaluates recipes into triangles, over the native Manifold kernel.
  <- ashlar-bevy       <- you are here. bevy_asset, bevy_mesh, bevy_render, bevy_pbr, bevy_image.

ashlar-strands         strand sets read off disk. Under the `strands` game feature.
  <- ashlar-bevy

ashlar-material        material graphs. Only under a tool feature; see below.
  <- ashlar-bevy
```

`ashlar-bevy` re-exports `ashlar`, so a game needs no second dependency to
name a `Room`, a `Portal` or a `Building`.

An arrow never points the other way. Positions narrow from `f64` to `f32` here
and nowhere below.

## The game path: baked files and `AshlarPlugin`

A production game ships baked content and links no kernel and no graph
engine. A content step (your own small binary over `ashlar-content`, or
`just content` in this workspace) writes:

- `buildings/<name>.ashlar`: a building at every level of detail, with its
  collision proxies, portals and rooms (`ashlar::BakedBuilding`, ADR 0006);
- `materials/library.materials.ron` and the KTX2 maps it names.

With default features, this crate loads both as assets and spawns the building:

```rust,no_run
use ashlar_bevy::prelude::{AshlarBuilding, AshlarPlugin};
use bevy::prelude::*;

fn setup(mut commands: Commands, server: Res<AssetServer>) {
    commands.spawn((
        AshlarBuilding {
            building: server.load("buildings/outpost.ashlar"),
            materials: server.load("materials/library.materials.ron"),
        },
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
}

App::new()
    .add_plugins((DefaultPlugins, AshlarPlugin::default()))
    .add_systems(Startup, setup)
    .run();
```

What the plugin does, and what a game reads back:

| | |
| --- | --- |
| Loading | `.ashlar` is a `BakedBuildingAsset`, whether the content step wrote a building or a prop (`Content::write_prop`); a cooked file's meshes are labelled sub-assets. `.materials.ron` is a `MaterialLibraryAsset`. With `AshlarPlugin::preflight` on, every map and strand set a library names is opened through the asset reader as it loads, so a missing or miscoloured file is a load error naming the key; it is off by default so a shipped game does not read every map twice. |
| Spawning | When both have loaded, every level's pieces become children of the `AshlarBuilding` entity with `Mesh3d`, `MeshMaterial3d`, a `Transform` and an `AshlarPiece` (level, label, storey, side). The entity gets `AshlarSpawned` and a `AshlarBuildingSpawned` message is sent; a failure puts `AshlarFailed(reason)` on it instead and panics nothing. |
| Levels of detail | Each piece carries Bevy's `VisibilityRange`: level *n* draws from level *n − 1*'s `until` to its own, crossfading over `AshlarPlugin::crossfade` (a tenth) of the boundary distance. A last level with `until: None` draws to any distance. A merged group, or a cell of a concatenated level (`LodPolicy::cell`), is drawn about the centre of its bounds at the first level it appears in, so its band is measured to it; a concatenated level is one entity per batch per cell, and its meshes are shared with nothing. A piece that hands over to a piece drawn about another point, such as its cell, stays drawn until that one is sure to be, so nothing goes undrawn across the boundary. The crossfade is the same in a browser; `Bands::Abrupt` cuts each level at the middle of its margin for a game that wants that instead. |
| Sharing | Meshes are cached per building asset and contents, materials per library asset and `Binding` (`AshlarCache`), so every instance of a part, at every level that draws it unchanged and in every building spawned from one file, is one mesh and one material. |
| Physics | `AshlarColliders` on the root entity, in its frame: `parts`, one `AshlarCollider { instance, element, vertices }` per static collision proxy, the points a physics crate builds a convex hull from; and `root`, a prop's or terrain chunk's own `PropCollider`s (capsules, hulls, triangle meshes, height fields). Both are shared by every root spawned from one asset. A jointed element's proxy is on its joint entity instead, as `AshlarJointColliders`. |
| Joints | One entity per placement and part joint under the root, with an `AshlarJoint` (`"<instance>/<joint>"`) and the joint's pieces as its children; the root's `AshlarJoints` lists them. `open`, `close`, `toggle` and `set_target` drive a hinge or slider, a rotor spins, and a swing is swayed by the surface shader alone. A shut hinge or slider shuts the portals it names (`AshlarShutPortals`), and `AshlarJoint::physics()` is the plain data a game builds an Avian or Rapier joint from, with `driven = false`. |
| Breaking | `AshlarBreak { building, element: "<instance>/<element>" }` swaps a fracturable element's pieces for the shards the content step cut, in one update and with no new mesh or material; each shard is an `AshlarShard` with its convex hull and volume, and `AshlarBroken` lists them. |
| Rooms and portals | `AshlarSpaces { rooms, portals }` on the building entity, in the building's frame. `PortalCullingPlugin`, which the plugin adds, hides the pieces of rooms no camera can see through a portal; it writes `InheritedVisibility`, never `Visibility`. Put `NoPortalCulling` on a camera whose view opens a building up, such as a storey cut. |
| Worlds | `AshlarWorld` streams the chunks of a cooked world around a `WorldStreamOrigin`. A chunk starts `Visibility::Hidden` and is shown, with `AshlarChunkReady`, once its terrain has spawned. `AshlarWorld::with_far_ring(WorldFarRing::new(metres))` also draws chunks past the load distance, spawning only the pieces drawn that far (`AshlarSpawnBeyond` on their roots). |
| Reload | A modified building or library asset is re-spawned in place. |

The plugin draws `Plain` and `Files` surfaces, which is what the
content step writes. A library that names a material graph (`Graph`,
`Shader`) fails the building with a message naming the feature that would bake
it. `examples/baked.rs` is the whole path with a camera: `cargo run --example
baked -p ashlar-bevy -- <name>` once the content step has written the files.

One convention to know when writing a library by hand: a `Files` normal map
is read in the bake's convention (green flipped) exactly when its definition
records `baked_from`. The content step always records it; a library over maps
from another tool leaves it `None`. See `create_material`.

## Bevy version

One Bevy release at a time. This is the **Bevy 0.20** adapter.

| `ashlar-bevy` | Bevy |
| --- | --- |
| 0.1 | 0.20 |

## Features

**Every feature here is off by default**, so a game linking this crate with no
features gets meshes, PBR materials over texture files, the preflight that
opens them and `drawables`, and no `ashlar-material` anywhere in its tree.

The features are of two kinds and the difference is the layering: a **tool**
feature pulls the graph engine and a **game** feature does not. A game consumes
baked files; a tool is what wrote them.

| feature | kind | implies | what it adds | who turns it on |
| --- | --- | --- | --- | --- |
| `strands` | **game** | — | `strands`, `cards`, `wind`: grow geometry from a baked strand set, with the rank-cut levels of detail, the card impostors past them and the wind that moves both. Pulls `ashlar-strands` and nothing else | a game with grass, moss, fur or carpet in it |
| `scatter` | **game** | — | `scatter`: `ScatterPlugin` draws a streamed world's cooked `.scatter` files as instances with no entity a plant, and `ScatterIndex` answers which plants are near a point or along a ray. Pulls no crate, and `AshlarPlugin` does not add the plugin | a game with grass, an understory or a forest |
| `water` | **game** | — | `water`: `WaterPlugin` draws every water piece in a material of its own, with the `.ashwater` flow fields of a streamed world, `WaterRings` and `water_at`. Pulls no crate; without the plugin the surface shader draws water | a game with a river, a lake or a fall |
| `runtime-bake` | tool | — | `runtime_bake`: bake a `Surface::Graph` into `Image` assets when the material is created, the `BakeCache` that shares them, and `read_library_with_graphs`, the preflight that lowers every graph a library names | a preview, a content step, a test |
| `gpu-bake` | tool | `runtime-bake` | `gpu`: the same bake as compute dispatches on the render device, and `Baker::Gpu` | anything with a device and an author waiting on it |
| `shader` | tool | `runtime-bake` | `shader`: partition a `Surface::Shader`, bake its static half and draw the rest as a generated fragment; `ProceduralMaterialPlugin` | a preview whose parameter panel moves a wall between frames |
| `strand-scatter` | tool | `strands`, `runtime-bake` | `strands::scatter_sets` and `StrandKey`: scatter a set out of a graph instead of reading one off disk | the content step that *writes* a baked set, and the preview |

What a game gives up by saying nothing is what it could not have used at play
anyway. A runtime bake is hundreds of milliseconds of CPU in front of a frame; a
compiled surface is that plus a pipeline. Both are right for a preview, a
content step and a test, and wrong for a game that is being played.

`strands` grows grass from a baked set: `ashlar_strands::file`, one file per
definition holding every layer it grows, which a definition names from
`StrandSettings::baked_set` and the content step writes.
`cargo tree -e normal --features strands` has no `ashlar-material` in it, and a
test holds that.

Scattering a set is the other half and is still a tool's job, behind
`strand-scatter`. The seam between the two is `StrandSets`: `read_library` builds one
from a file, `scatter_sets` builds one from a graph, and `create_strands` takes
one and cannot tell which. What the preview draws off a graph is what a game
draws off disk.

A `Graph` or `Shader` definition still **loads** in a default build — a
library may name graphs long after a game stopped baking them — and is refused
where the material would be created, by an error naming the feature.

## Impostors

The `impostor` module is game half and needs no feature: `ImpostorMaterial`
draws an atlas `ashlar-impostor` baked, as one camera-facing quad per instance
lit by Bevy's own lighting. Load the two KTX2 files with `load_impostor_images`,
make the material with `impostor_material` and the mesh with `impostor_quad`,
and add `ImpostorPlugin`.
[The impostors chapter](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/impostors.md)
walks both halves.

## Anti-tiling

A material definition that sets `anti_tiling` is drawn as an
`AntiTilingMaterial` rather than a `StandardMaterial`: the same maps read
through a random lattice so their repeat does not show, under a slow
world-space variation. `AshlarPlugin` adds `AntiTilingPlugin` and routes such
definitions itself; a caller of `drawables` passes an
`Assets<AntiTilingMaterial>` in its `UploadContext` and puts a piece's
`MaterialHandle` on its entity with `MaterialHandle::insert`. A definition
without it is a plain `StandardMaterial` exactly as before. An anti-tiled
material is in `Assets<AntiTilingMaterial>`, not `Assets<StandardMaterial>`;
its standard half is its `base`. `cargo run --release --example anti_tiling -p
ashlar-bevy` compares the two.

The lattice reads each map three times and once more for its mean, and parallax
marches the height map up to a dozen times. A phone does not have that fill
rate. Insert `SurfaceQuality::HANDHELD` (it is in the prelude) before the plugin
is built, and both are compiled out of every surface and terrain pipeline in the
app, so a wall is three reads. The setting is per app, not per camera, and
changing it later recompiles every surface pipeline once.

## Light indoors and film

The surface shader shuts the sky out of a room, and Bevy's ambient light and
screen-space occlusion with it. `AshlarInteriorLight` is a resource that puts a
bounce back where the sky is shut out: `bounce`, a linear colour, is added to
every cooked surface in proportion to how shut off it is. Its `window_glow` and
`mapped_room_light` scale the far panes' glow and the light of their virtual
rooms by the hour. The default changes nothing, so a game that never inserts it
draws as before. An interior piece of a room that the root's `AshlarSpaces`
holds also measures its gradient and rising damp from that room's floor.

`AshlarFilm` on a camera adds film grain, a vignette and a colour fringe in one
pass, after the tonemapper; `AshlarFilm::OFF` does nothing. `AshlarPlugin` adds
the pass.
`AshlarAtmosphere::key_illuminance` and `environment_illuminance` give the sun
and the sky's light that `AtmospherePlugin` would, for a game that sets
`fixed_illuminance` or `fixed_ibl_intensity` from them times a factor of its own.
[ADR 0014](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0014-a-look-you-can-step-through.md)
has the design and what it costs.

## Haze, particles and the clock

`AshlarHaze` on an `Hdr` camera draws Bevy's volumetric fog in one box round
it, so the sun's beams show through windows and under trees and a shadowed
lamp's cone shows in a room. Only lights that cast shadows scatter, so no lamp
glows through a wall. The ambient term and the jitter are off, and Bevy's
whole-box attenuation is divided back out, so `light` 1 is the physical amount.

An `AshlarEmitter` is an entity that makes particles from an `AshlarEffect`,
plain data a game keeps as its own presets: fire, sparks, smoke, dust. They are
simulated in one compute pass with nothing read back, and drawn lit by the sun
and the lamps and faded into what stands behind them, on `Hdr` cameras.
`AshlarParticleBudget` sizes the pool, `FULL` on a desktop and `HANDHELD` on a
phone, and `AshlarParticleWind` is the wind they drift in.

`AshlarClock` steps both, and the film's grain, in fixed steps of 1/60 s, and
`AshlarClock::settle` makes a still draw the same particles on every run.
`AshlarPlugin` adds all three, and a game with no haze and no emitter pays
for none of them. [ADR 0016](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0016-air.md)
has the design and what it costs.

## A sky in space

`AshlarSpace` says what a place in space holds: a sun, a share of cells with a star, a galactic band and, optionally, an `AshlarPlanet` with oceans, land, ice, clouds,
the lights of its night side and the rim of its atmosphere.
`space_dome_bundle` spawns the dome that draws it with `AshlarSpaceSkyMaterial`, and `space_environment_light` gives the camera the light that sky makes.
The shader reads no texture and has no time term, so stars do not twinkle and a still draws the same on every run.
`AshlarPlugin` adds `AshlarSpacePlugin`, which writes the resource into every dome when it changes, and a scene that spawns no dome is unchanged.
[ADR 0020](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0020-a-station.md) has the design.

## The lens and soft shadows

`AshlarLens` on a camera is written by a look and turned into Bevy's own
components: `TemporalAntiAliasing` with the temporal shadow filter, Gaussian
`DepthOfField` sized by `AshlarDepthOfField` as a share of the frame and focused
by the `AshlarFocus` the game writes. What it changes on the camera it puts
back when it goes. On a
temporal camera every cooked piece, strand and the sky write true motion
vectors, particles are drawn after the resolve, and the haze's dither moves
with the frame.

`AshlarSoftShadow` on the sun or a shadowed spot gives it a penumbra that widens
with the distance from its caster, the same across the sun's cascades. It is a
patch of Bevy's shadow shaders that takes no sampler, not Bevy's experimental
PCSS feature, and an unknown Bevy shader leaves the shadows as they were. Put it
on only while the camera's lens is temporal; without the resolve its taps are
noise. [ADR 0018](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0018-a-lens.md)
has the design and what it costs.

## Without the plugin

A game that meshes at runtime, or that wants its own spawn logic,
uses the functions under the plugin.
`cargo run --example building -p ashlar-bevy` is that path with no features on:
a recipe authored in code, meshed, dressed in two exported KTX2 sets and
spawned. Run `just materials` first, because the maps are not committed.
`cargo run --example lawn -p ashlar-bevy --features strands` does the same for a
baked strand set, drawn as grass, and `cargo run --release --example impostor
-p ashlar-bevy` bakes a tree grown in code into an impostor and draws the two
side by side. All three take `--screenshot <path>` and capture one frame. The spawn is this:

```rust
use ashlar::{MaterialLibrary, MeshedBuilding};
use bevy::prelude::*;

/// Whatever the mesher produced, kept out of the render layer until now.
#[derive(Resource)]
struct Shell {
    meshed: MeshedBuilding,
    library: MaterialLibrary,
}

fn spawn(
    mut commands: Commands,
    shell: Res<Shell>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut anti_tiled: ResMut<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>,
) -> Result {
    let mut cx = ashlar_bevy::UploadContext {
        server: &server,
        meshes: &mut meshes,
        materials: &mut materials,
        anti_tiled: Some(&mut anti_tiled),
    };
    for drawable in ashlar_bevy::drawables(&shell.meshed, &shell.library, &mut cx)? {
        let mut piece = commands.spawn((Mesh3d(drawable.mesh), drawable.transform));
        // A `StandardMaterial`, or an anti-tiled one where a definition asks.
        drawable.material.insert(&mut piece);
    }
    Ok(())
}
```

`drawables` is the join done once: each distinct mesh uploaded, each distinct
material created, materials keyed by the whole `Binding` so two instances with
different parameter values get two materials. `read_library` and `check_library` are the
startup preflight over a library in a file or in memory: every map opened,
every key checked against the building, and a missing or miscoloured map is an
error naming the key rather than a black wall.

The tool features — the runtime bake, the GPU baker, compiled `Shader`
surfaces and the strand scatter — and how the two bake backends are held to
one answer are described in
[the adapter in depth](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/bevy-adapter.md).

This crate carries no solid kernel: it consumes meshes, whoever evaluated
them. It does need a C++ compiler, through `ashlar`'s `meshopt`.

## Testing

Each integration test declares the half of the crate it holds, so
`cargo test -p ashlar-bevy` with no features runs the game half and skips
what cannot exist: `tests/meshes.rs` has no `required-features` because mesh
upload is the game path, `tests/materials.rs` needs `runtime-bake`,
`tests/shaders.rs` needs `shader`, and `tests/conformance.rs` needs `gpu-bake`
and `shader`. `just ci` runs the workspace, where the preview turns all four on.

Everything here runs headless on `MinimalPlugins`, except the tests that need a
device, which are `#[ignore]`d. `tests/conformance.rs` compares the GPU bake
with the CPU bake and runs under `just conformance`. `tests/draw.rs` draws fixed
studios and asserts on pixels; `just draw` runs it, and `tests/air.rs`, whose
GPU cases read the particle pool back against its CPU mirror and draw haze and
particles in a small room.
`tests/webgpu_limits.rs` builds every pipeline the plugin makes on wgpu's noop
device held to the browser floor, `browser::BROWSER_LIMITS`, and writes each of
ashlar's shader stages as the WGSL a browser receives; `just webgpu` runs it with
and without `strands`, and needs no GPU.

## Documentation

- [Using ashlar in a game](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/integration.md):
  the content step, the plugin, levels of detail and troubleshooting.
- [docs/guide/recipes.md](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/recipes.md):
  the material contract, the UV modes and the texture rules.
- [The adapter in depth](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/bevy-adapter.md).

## Licence

MIT or Apache-2.0, at your option.
