# Props

A game draws more than buildings.
Trees, rocks, crates and debris are not recipes of solids,
and we would not want them to be: a tree is grown by code that knows about branches, not about booleans.
So ashlar does not generate props.
Your generator makes the meshes, and ashlar gives them the pipeline a building already has:
a cooked `.ashlar` file with levels of detail and colliders, the same loader, and the same spawner with distance bands.
`ashlar-organic` and `ashlar-terrain` are generators of this kind; [Worlds](worlds.md) covers them.
ADR 0007 has the reasoning; this page is how you use it.

## A prop, in code

A `Prop` lives in `ashlar::prop`, in the plain `ashlar` crate.
It has an id, its levels of detail, its colliders and a bounding box, all in its own frame: metres, Y up.

```rust
use ashlar::prop::{Prop, PropCollider, PropLevel, PropPiece};
use ashlar::{FaceSource, TriangleMesh, VertexData, glam::DVec3};

let mut trunk = TriangleMesh::default();
// ... push_triangle for every face your generator makes ...
trunk.attributes.insert("pivot".into(), VertexData::F32x3(pivots));

let tree = Prop::new(
    "forest:oak",
    vec![
        PropLevel {
            until: Some(40.0),
            pieces: vec![
                PropPiece { mesh: trunk, material: "forest:bark".into() },
                PropPiece { mesh: crown, material: "forest:leaves".into() },
            ],
            ..PropLevel::default()
        },
        PropLevel {
            until: Some(150.0),
            cast_shadows: false,
            pieces: vec![PropPiece { mesh: coarse, material: "forest:oak-far".into() }],
            impostor: None,
        },
    ],
    vec![PropCollider::Capsule { a: DVec3::ZERO, b: DVec3::Y * 4.0, radius: 0.4 }],
);
```

A `PropLevel` is what a `BakedLevel` is for a building: an `until` distance, then the next level.
It also says whether it casts shadows, because a far level's shadow is smaller than a shadow-map texel and still costs a pass.
A `PropPiece` names its material by key in a material library, the same library your buildings wear.
It is a key and not a slot, since a prop has no instances whose palettes could rebind it.

The last level may carry an `ImpostorRef` instead of pieces: a baked atlas of views of the prop, drawn as one quad.
It names two KTX2 files, `albedo` and `normal_depth`, and carries the `ImpostorLayout` they were baked with.
The next section's content step bakes one from the prop itself,
and [Impostors](impostors.md) says what the pictures are and how they are drawn.

Colliders are a `Box`, a `Sphere`, a `Capsule`, an upright `Cylinder` or a `ConvexHull`,
the shapes every physics engine has natively, and a trunk, a post and a rock are made of them.
Two more are for ground that no hull fits: a `TriMesh` for a cliff, and a `HeightField` for a terrain chunk.

`Prop::new` fits `bounds` around every level and every collider.
`Prop::check` says what is wrong by path, `levels[1].pieces[0].mesh.colors` for example,
and both `write` and `read` run it.

## Vertex data

A tree's wind needs a pivot per vertex, and a stylised shader wants ambient occlusion or a height gradient.
So a `TriangleMesh` carries `colors`, linear RGBA per vertex, and `attributes`,
named streams of `VertexData`: `F32`, `F32x2`, `F32x3`, `F32x4` or `U32`, one value per position.

Every mesh operation keeps them with their vertex.
`weld` compares them exactly, so two corners with different pivots stay two vertices however close they stand.
`unweld` and `project_uvs` copy them to every corner, and `append` joins two meshes whose layouts agree.
`push_triangle` does not know about them, so a generator that pushes triangles extends its streams itself;
`is_consistent` and `check` catch it when it did not.

Buildings never have vertex data.
The kernel makes new vertices at every boolean, and there is no honest rule for what those would carry.
A building file refuses a mesh with colours or attributes,
which also keeps every building file readable by an `ashlar` from before vertex data existed.

A cooked file packs three named streams into its 32-byte vertex, where the surface shader reads them:
`ashlar:ao_sky` (two floats, short-range occlusion and sky visibility),
`ashlar:curvature` and `ashlar:wind_weight`.
A fourth, `ashlar:splat`, is a terrain's four layer weights and adds four bytes to the vertex.
The file stores the rest of a mesh's colours and attributes, and a game can read them from `BakedBuildingAsset::cooked()`,
but the loader does not upload them.

Uploading a `TriangleMesh` yourself with `ashlar_bevy::mesh`, as a tool does, is the other way round.
It puts colours up as `Mesh::ATTRIBUTE_COLOR`, which the standard material multiplies into its base colour,
and each named stream as `ashlar_bevy::attribute(name, format)`, whose id is a hash of the name.
Your shader specialisation calls the same function with the same word,
so neither side keeps a table of attribute numbers.

## The file

The content step writes a prop the way it writes a building:

```rust
let written = content.write_prop("props/oak.ashlar", &tree)?;
println!("{:?} triangles by level", written.triangles);
```

That is `Prop::write_cooked`: the cooked building file, version 4, with the prop's levels as its levels,
its colliders as the file's root colliders, and its meshes quantised and coded with `meshopt` as a building's are.
A game loads it exactly as it loads a building.
A server reads its colliders with `CookedBuilding::read` and nothing but `ashlar`: no Bevy and no kernel.

`Prop::write` and `Prop::read` are a second, uncooked file, with the meshes at full precision and a readable RON manifest.
It is for tools and tests that want a prop back as it was; the game path does not read it.

The nearest level can be baked into the impostor the last level draws:

```rust
use ashlar_content::ImpostorSettings;

let written = content.write_impostor(
    "props/oak",               // albedo.ktx2 and normal-depth.ktx2 go here
    &tree,
    &graphs,
    &definitions,              // the library as authored, graphs and all
    ImpostorSettings::default(), // 12 x 12 frames of 128 texels, upper hemisphere
)?;
tree.levels.last_mut().expect("a level").until = Some(150.0);
tree.levels.push(PropLevel {
    cast_shadows: false,
    impostor: Some(written.impostor),
    ..PropLevel::default()
});
content.write_prop("props/oak.ashlar", &tree)?;
```

Each piece's material is looked up in `definitions`.
A `Surface::Graph` is baked in memory and its maps are what the rasteriser samples;
a `Surface::Plain` is its colour.
The colour multiplier, repeat, offset, cut-out and sides come from the definition,
so the pictures are of what the game draws.
Hand it the library as authored, not the one `write_materials` returned:
a `Surface::Files` definition is refused, because the step writes those files and does not read them back,
and a `Surface::Shader` is refused because a live shader has no one picture to take.
The impostor is cached like a building, by the nearest level, the definitions and graphs it wears and the grid.

Props themselves are not cached by `Content::cache`.
That may seem like an oversight, but there is nothing to cache:
writing a prop is serialising it, and the cache key would be those same bytes.
`write_file` already leaves an unchanged file alone.

## In the game

A cooked prop is spawned like a building, with `AshlarBuilding`:

```rust
commands.spawn((
    AshlarBuilding {
        building: server.load("props/oak.ashlar"),
        materials: server.load("materials/library.materials.ron"),
    },
    Transform::from_xyz(12.0, 0.0, -3.0),
));
```

Once both files have loaded, the plugin spawns one child per piece per level,
with an `AshlarPiece`, its level's `VisibilityRange` band, and `NotShadowCaster` on a level that casts none.
The bands and the crossfade are exactly a building's: a crossfade by default, in a browser as natively, and `Bands::Abrupt` when a game asks for it.
A piece a coarser level did not change is one entity whose band runs on through that level.
The root gets `AshlarSpawned` and an `AshlarBuildingSpawned` message, or `AshlarFailed` with the reason,
and its colliders arrive on it as `AshlarColliders::root`.
A changed file respawns it.

An impostor level is one more child: `impostor_quad` wearing an `ImpostorMaterial` over the level's two atlas files,
marked `AshlarImpostor`, in the level's band and with `NotShadowCaster`.
The quad and the material are made once per file and shared by every copy.
`AshlarPlugin` adds the `ImpostorPlugin` that draws them; adding it yourself as well is harmless.

A forest is a different matter.
Tens of thousands of roots with a child per piece per level is the wrong shape,
so a game drawing that many reads the meshes and materials from the loaded `BakedBuildingAsset` and manages its own instances.
`level_range(&levels, level, crossfade)` is the band the plugin would have given each level,
so a forest's own entities switch at the same distances.
`AshlarBuilding` is for the rest.

`cargo run --example prop -p ashlar-bevy` builds a small prop in code, cooks it and loads it back.

## Grown over a building

Most props stand on open ground, and one generator makes a prop that depends on a building.
`ashlar_organic::ivy` grows ivy over the exterior of a meshed building, keeps it out of the doors and windows,
and cooks it into a prop in the building's own frame.
[ADR 0011](../adr/0011-sculpted-solids-and-surface-grown-ivy.md) says why it is a generator over a mesh and not a recipe node.

Mesh the building first, then read it into a host and grow:

```rust
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};

# fn ivy(meshed: &ashlar::MeshedBuilding) -> Result<ashlar::prop::Prop, ashlar::ValidationError> {
let host = IvyHost::from_meshed(meshed);
let spec = IvySpec::climbing("env:ivy", 7, vec![[0.3, 0.05, -0.1], [1.2, 0.05, -0.1]]);
grow_ivy(&spec, &host)
# }
```

`IvyHost::from_meshed` takes every exterior piece whose material is not glass, posed into building space,
and a keep-out box round every portal and every room.
A portal's box reaches 15 cm past the opening in its plane and 60 cm either way through the wall,
and a room's is its own box, its bounding box when it has an outline.
Ivy never enters a keep-out, so it grows round a window and not across it.
`host.keep_out().len()` is exactly the portals plus the rooms.
The roots are points in building space.
Each moves onto the nearest face within 1 m, and a root that has none, or that stands inside a solid, is skipped;
a spec none of whose roots reaches the host is refused at `roots`, with "no root lies within 1 m of the host and outside it".
`IvyHost::new(triangles, keep_out)` builds a host from outward-wound triangles that are not a building.

`IvySpec::climbing(id, seed, roots)` gives the defaults, and every field is checked by path:
`reach` and `max_height` in metres, `max_stem_metres` over every root and branch together,
`branching` per metre of stem, `leaf_density` and `leaf_size`, the two material keys and `lod_distances`.
The stem material defaults to `library:tree-bark` and the leaf material to `foliage:broadleaf-sprig`,
and a game binds both as it binds any prop's materials.
The same spec and host give the same prop on one machine.

The prop has three levels and no collider.
Level 0 has every stem and every node, with 3 to 5 sides.
Level 1 keeps every second node, level 2 the main stems at every fourth node and 3 sides,
with the leaf cards coarser at each, and the last level casts no shadow.
A coarse level keeps every node where the surface turns, so a host with many turns keeps more of them.
Stems stand 6 mm off the surface, in an inner corner off both faces, and a leaf card that would come within 2 cm of the host is dropped.
Occlusion is ray traced against the host and the stems, so leaves under a sill are darker than leaves in the open.

Place the ivy at the identity in the building it was grown on, since its frame is the building's:

```rust
let placed = [(ivy, ashlar::Pose::default(), 1.0)];
```

and hand it to `MeshedBuilding::with_props`, `BakedBuilding::with_props` or `Content::write_building_with_props`, as any prop.
Grow the ivy before appending props to the meshed building, because props already appended are host,
and an ivy grown over a building that already wears one climbs over it.
A building that changes needs its ivy grown again.
When the cooked building is baked with the ivy appended, the building's occlusion sees the leaf cards as opaque,
so the wall behind a patch of leaves is darker than the wall alone.
We have not measured how much.

The walker steps, finds the surface again by ray and turns corners by ray; it is not a model of a plant.
It climbs and wraps, and it does not hang or trail.
`showcase::ivy::keep_ivy` is the worked case, and `just preview --scene ivy-keep` draws it on the keep with its two gargoyles.

## Tables

A prop can carry named tables of numbers in `Prop::tables`, for data a game's
shader reads once per prop rather than once per vertex: a tree's wind pivots,
say, indexed by a small per-vertex attribute. ashlar checks that the values are
finite and stores them in the file's manifest; what they mean is the game's.
