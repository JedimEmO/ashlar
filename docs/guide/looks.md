# A look of your own

ashlar's default look is realistic PBR.
This chapter is for a game that wants its buildings, worlds and people in another style:
painted, toon, flat, or one of your own.
The cooked content stays the same; one set of files is drawn in any style.

There are two levers, and they are orthogonal.
The first is what the camera does to the frame: the tonemapper, the grade, and passes that paint over the lit picture.
The second is what material a surface wears.
We start with the camera, because it is the shorter path and it asks nothing of your shaders.

![The same hamlet view twice: the soft look on the left, photographic, and the paint look on the right, laid on in oil-paint strokes](../images/look-compare.jpg)

## The looks the template ships

The template game carries four looks in `examples/integration-game/src/look.rs`: `plain`, `soft`, `heavy` and `paint`.
Start in one by name, and step through them with `F4` while the game runs:

```sh
cargo run --release -p integration-content        # cook the settlement, once
cargo run --release -p integration-game -- --look paint
```

A `Look` is plain data the template owns.
It holds the camera's tonemapper and colour grade, the bloom by day and by night,
the film's grain and vignette, the lens, how the room lights shine, and the paint.

```rust
pub struct Look {
    pub name: &'static str,
    pub tonemapping: Tonemapping,
    pub grade: ColorGrading,
    pub bloom: [Option<Bloom>; 2],
    pub film: AshlarFilm,
    // ... haze, the sky's gain, the ambient, the indoor bounce, the lamps, the air ...
    pub lens: LensLook,
    pub paint: PaintLook,
}
```

Notice that nothing in it names a material.
Every look draws the same world, and what a surface looks like is content.
`soft` is the default, and `paint` is `soft`'s light and colour with the oil paint on and no depth of field.

`Look` is not a library type.
Copy `look.rs` into your game and write a fifth look next to the four;
[ADR 0014](../adr/0014-a-look-you-can-step-through.md) and [ADR 0018](../adr/0018-a-lens.md) have the reasoning behind the fields.

## The painted frame

`ashlar_bevy::paint` has three full-screen passes.
Each is a component on the camera, and a camera without them draws as it always did.

- `AshlarOilPaint` flattens the frame into strokes of one colour that keep their edges. It is Kuwahara's filter.
- `AshlarOutline` draws a sketchy, tinted line where the picture steps.
- `AshlarTiltShift` keeps a band of the frame sharp and blurs the rest, as a miniature looks when photographed close.

`AshlarPlugin` adds the plugin that draws them, so there is nothing to register.
The smallest painted camera is this:

```rust
use ashlar_bevy::paint::{AshlarOilPaint, AshlarOutline};
use bevy::prelude::*;

let camera = (
    Camera3d::default(),
    AshlarOilPaint::ANISOTROPIC.with_radius(6),
    AshlarOutline::SUBTLE,
);
```

The oil paint comes in two kinds, `AshlarPaintMode`.
`Classic` is one pass of eight boxes round the pixel, and a diagonal edge can come out stepped.
`Anisotropic` is four passes, and its strokes follow the edges and curves of the image.
`AshlarOilPaint::DEFAULT` is the classic filter at radius 4, `ANISOTROPIC` is the same settings on the other filter,
and `BROAD` is a radius of 8 with harder strokes.

The template's `paint` look is built from them:

```rust
oil: Some(
    AshlarOilPaint {
        sharpness: 300.0,
        ..AshlarOilPaint::BROAD
    }
    .with_mode(AshlarPaintMode::Anisotropic)
    .with_face(0.5),
),
outline: Some(AshlarOutline {
    threshold: 0.4,
    depth: 1.0,
    depth_step: 0.05,
    normal: 0.0,
    ..AshlarOutline::SUBTLE.with_intensity(0.35)
}),
tilt_shift: None,
```

![A wide view of the hamlet in the paint look: a cottage with two smoking chimneys and trees, in oil-paint strokes](../images/hamlet-paint.jpg)

### Where the filters come from

The three filters are ported from the `bevy_camera_filters` crate of my `cozy-trains` project.
They keep that crate's maths and the meaning of its parameters.

The lesson from getting there is worth more than the port.
The first painted look was a material that banded the light and flattened each surface,
and it looked like two styles in one frame.
The filter needs a rich, lit frame to paint from.
So the look that works keeps the real lighting and a detailed scene, and paints in the camera.

### The order of the passes

The passes run after Bevy's tonemapper, so they read the display-referred frame.
Bloom, depth of field and the temporal resolve all run before it, so the paint is laid over a frame that already glows.

1. The oil paint.
2. The outline, so the line is drawn over the paint and is not smeared by it.
3. Tilt shift, which softens paint and line alike.

Bevy's FXAA, SMAA and sharpening follow, and `AshlarFilm` comes last, so its grain sits on the paint.

### What needs the prepasses

Three things read Bevy's `DepthPrepass` and `NormalPrepass`, and need one sample a pixel:

- `AshlarOutline` draws a line where the depth or the normal steps, not only where the luminance does.
  A silhouette of one colour against another of the same is then drawn.
- `AshlarOilPaint::with_near` narrows the strokes toward the camera.
- `AshlarOilPaint::with_face` narrows them on faces.

The last two are for the anisotropic filter.
Put the prepasses on the camera and turn MSAA off:

```rust
commands.entity(camera).insert((
    DepthPrepass,
    NormalPrepass,
    Msaa::Off,
    AshlarOilPaint::ANISOTROPIC
        .with_radius(6)
        .with_near(4.0, 0.65),
    AshlarOutline {
        threshold: 0.3,
        normal_step: 0.3,
        ..AshlarOutline::DEFAULT.with_intensity(0.55)
    },
));
```

Without the prepasses nothing fails.
The outline reads the luminance alone, and the paint keeps one radius everywhere.

### Faces

A radius that suits a wall is too broad for a face at talking distance; the eyes lose their pupils.
There are two ways to narrow it.

`with_near(near, near_scale)` narrows the radius within `near` metres of the camera, down to `near_scale` of itself.
It narrows the world as well as faces, so the look fades a little up close.

`with_face(face_scale)` narrows it on faces alone, and the world keeps the whole brush at every distance.
The template's `paint` look uses this one, at half the radius.

![A close view of a person in the paint look: the skin and clothes are painted in strokes, and the brows and the eyes keep their shape](../images/paint-face.jpg)

### How a surface marks itself

This may seem a bit magical: how does a full-screen pass know which pixels are a face?
A surface says so in the alpha of Bevy's normal prepass.
That texture is `Rgb10a2Unorm`, so its alpha holds four values, and nothing in Bevy reads it.

| alpha | meaning |
|---|---|
| 1 | An ordinary surface. Bevy's own prepass writes it, and so do ashlar's materials. |
| 2/3, `FACE_MARK` | A face. `AshlarOilPaint::face_scale` narrows the paint on it. |
| 1/3 and 0 | Free for a game's own use. ashlar's sky and space domes write 0. |

`ashlar-people-bevy` marks a person's skin and eyes with `ashlar_bevy::paint::FACE_MARK`.
All of the skin is marked, the hands as well as the face.
The teeth, the brows, the lashes and the hair are not.

A material of your own marks itself by writing the value from a `prepass_fragment_shader`, beside the normal.
Only a value within a sixth of 2/3 is read as a face,
so a game that writes 0 or 1/3 for a purpose of its own is never taken for one.

### What it costs

Every tap is a texture read at full resolution.
These are the counts the module's documentation gives; they are counted from the shaders, not timed.

| pass | taps a pixel |
|---|---|
| Classic oil paint | about 200 at radius 4, about 650 at radius 8 |
| Anisotropic oil paint | about 120 at radius 4, about 360 at radius 8, and three `Rgba16Float` textures at the frame's size |
| Outline | 9, and 10 more with the prepasses |
| Tilt shift | up to 97 in the blurred part, 1 in the band |

A radius of 8 at 1280 by 800 is a heavy pass on a desktop GPU and too much for a phone.
It is a desktop look.

## A material of your own on buildings

The camera can only repaint what the surface shader drew.
For a toon ramp, a flat colour or brush strokes that stick to a wall, the surface itself has to change.

A cooked piece is drawn by ashlar's surface shader by default.
To draw it in something else, give ashlar a provider.
It is asked once for each material library and `Binding`, where ashlar would have made its own material,
and it answers with any Bevy `Material`.
The answer is cached, and every piece and shard of that binding wears it.

```rust
use ashlar_bevy::prelude::*;
use bevy::prelude::*;

fn provider(request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle> {
    // Glass, water, terrain and the like are left to ashlar.
    if request.needs_ashlar_shader() {
        return None;
    }
    // A flat, unlit look from the definition's constants and its colour
    // map alone: no other map is loaded.
    Some(request.add(StandardMaterial {
        base_color: request.base_color(),
        base_color_texture: request.base_color_map(),
        uv_transform: request.uv_transform(),
        alpha_mode: request.alpha_mode(),
        double_sided: request.double_sided(),
        cull_mode: request.cull_mode(),
        unlit: true,
        ..default()
    }))
}

App::new()
    .add_plugins((
        DefaultPlugins,
        AshlarPlugin {
            vertex: CookedVertex::Standard { color: Some(VertexColor::Occlusion) },
            ..default()
        },
    ))
    .insert_resource(AshlarPieceMaterials::from_fn(provider))
    .run();
```

There are two parts to this, and both are needed.

### The provider

`AshlarPieceMaterials` is a resource that holds a `PieceMaterials` provider.
`AshlarPieceMaterials::from_fn` wraps a closure or a function, and `AshlarPieceMaterials::new` wraps a type that implements the trait.
Insert it before the first building spawns.
Answers are cached, so replacing the resource later changes no binding already asked for.

The `PieceMaterialRequest` gives the `definition`, its `binding`, and the definition's constants:
`base_color()`, `roughness()`, `metallic()`, `emissive()`, `alpha_mode()`, `double_sided()`, `cull_mode()` and `uv_transform()`.
None of them touches an asset.

A map is loaded only when the provider asks for it:
`base_color_map()`, `normal_map()`, `orm_map()`, `height_map()` and `emissive_map()`.
A provider that draws a flat colour loads no texture at all.
`standard()` is the shortcut the other way; it returns the `StandardMaterial` ashlar starts from, and loads every map the definition names.

`request.add(material)` puts the material in its store and wraps the handle.
Returning `None` keeps ashlar's own material for the binding.

`needs_ashlar_shader()` is true where the surface is what ashlar's shader computes:
glazing, stained glass, water, terrain splat and interior mapping.
A material made from the maps would draw something else there, an opaque sheet for a pane or a flat plane for water,
so a provider returns `None` for those, or draws them its own way on purpose.

### The vertex layout

A cooked mesh has a compact 32-byte vertex whose normal and tangent only ashlar's shader decodes.
`AshlarPlugin::vertex` chooses the layout for the whole app.

`CookedVertex::Compact` is the default.
`CookedVertex::Standard` uploads `POSITION`, `NORMAL`, `UV_0` and `TANGENT` as Bevy names them,
so any material with Bevy's default vertex stage draws a cooked piece.
Its `color` field says what goes in `COLOR`:
`VertexColor::Occlusion` for the baked local occlusion, `VertexColor::Surface` for ashlar's whole surface word, or `None`.

The standard layout is 52 bytes a vertex against 32, and 68 with a colour.
ashlar's own material still draws these meshes, for the bindings you left to it, but without its baked occlusion and without sway.

### Far buildings

Past its last mesh level a building is an impostor: a quad drawn by ashlar's own shader from pictures baked in ashlar's look.
In a painted game the far houses would turn photographic.

```rust
AshlarPlugin {
    vertex: CookedVertex::Standard { color: None },
    far_levels: FarLevels::LastMeshLevel,
    ..default()
}
```

`FarLevels::LastMeshLevel` draws the last mesh level in the impostor's place, in your material.
The cost is triangles far away: every such building draws its coarsest mesh level out to the horizon, one draw per piece.
Pay for it with shorter level distances, a far cull of your own, or a smaller far ring.

### Knowing when it is ready

A building's root carries `AshlarBounds` once it is spawned,
and `AshlarReady` once every material its pieces wear has loaded with its maps, yours included.

```rust
fn frame_the_shot(
    building: Query<(&AshlarBounds, &GlobalTransform), (With<AshlarBuilding>, With<AshlarReady>)>,
) {
    for (bounds, transform) in &building {
        let centre = bounds.world_center(transform);
        let aabb = bounds.in_world(transform);
        // ... aim a camera, or drop a loading screen ...
    }
}
```

`AshlarReady` waits for the maps loaded through the request's methods.
It does not wait for one you load through `request.server` yourself.
It also says nothing of the render world; a pipeline still compiles on the first frames that draw a new material.

Every entity drawn in a game's material carries `AshlarCustomSurface`, so a system of yours can query exactly those.

## A material of your own on people

People follow the same pattern, in `ashlar_people_bevy::materials`.
A person is drawn in five material types by default, for skin, hair, eyes, cloth and the plain parts.
An `AshlarPersonMaterials` provider is asked for each material a cooked `.body`, `.head` or `.garment` file holds, when the file loads.
An outfit change or a head swap asks nothing new.

```rust
use ashlar_people_bevy::materials::{AshlarPersonMaterials, MaterialKind};
use bevy::prelude::*;

let materials = AshlarPersonMaterials::from_fn(|request| {
    // Eyes keep the people's own wet shader.
    if matches!(request.cooked.kind, MaterialKind::Eye { .. }) {
        return None;
    }
    let mut standard = request.standard_material();
    standard.perceptual_roughness = 1.0;
    Some(request.add(standard))
});
App::new()
    .insert_resource(materials)
    .add_plugins(ashlar_people_bevy::AshlarPeoplePlugin);
```

Observe the order.
This resource is read once, when the people's plugin is built, so insert it *before* adding the plugin.
Inserted later it is not used, and the game is warned.
The buildings' resource is read each time a building spawns, and is more forgiving.

A `PersonMaterialRequest` says what it is asking about:

- `cooked` is the cooked material. `cooked.kind` is a `MaterialKind`, which says which of the people's shaders would draw it.
- `of` is a `MaterialOf`: `Body`, `Head`, or `Garment { slot }`.
- `feature()` says which feature of a head the material is drawn on, as a `HeadFeature`: `Skin`, `Eyes`, `Lashes`, `Brows`, `Hair`, `Mouth` and the rest.
- `variant` is a `SkinVariant`. The provider is asked again for a body's skin in each person's colouring, and for a close-up head's own map.
- `maps` holds the material's maps, loaded.
- `standard_material()` is the `StandardMaterial` the people's own shader extends, with its maps: what your material can start from.

The module re-exports every cooked type a provider names, so a game depends on `ashlar-people-bevy` alone.

### People far away

Everybody past street detail is one merged mesh drawn in one material.
It has positions, normals, vertex colours, joints and weights, listed in `DISTANT_ATTRIBUTES`.
It has no UVs and no tangents, so the colour of each piece is in `COLOR`.
A closure provider sets that material with `with_distant`:

```rust
use ashlar_people_bevy::materials::AshlarPersonMaterials;

let materials = AshlarPersonMaterials::from_fn(|request| {
    let standard = request.standard_material();
    Some(request.add(standard))
})
.with_distant(|request| {
    // The people's own far material, a little rougher.
    let mut standard = request.standard_material();
    standard.perceptual_roughness = 0.95;
    Some(request.add(standard))
});
```

A person's root carries `PersonReady` once everything they draw, in the people's materials or yours, is in its store.

## What a material of your own gives up

ashlar's material does more than shade a surface, and none of it reaches yours.

On a piece you give up the wind, wetness and room light uniforms, a swinging joint's sway,
weathering, anti-tiling, parallax, and the baked occlusion of the compact vertex.
The resources `AshlarWind`, `AshlarWetness` and `AshlarInteriorLight` are public, so a shader of yours can read them.
A facade with window lights, drawn in your material, shows its emissive map in every window, all of them lit.

On a person you give up the room bounce, and the soft hashed edge of hair unless your shader does it.

Then there are three Bevy facts that bite.

### Call `visibility_range_dither`

Levels of detail cross over a band in which both are drawn and dithered.
A fragment stage of your own calls Bevy's `visibility_range_dither`, as Bevy's own does:

```wgsl
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
```

Without it both levels draw in full across the band.
The other way out is no crossfade: `Bands::Abrupt` on `AshlarPlugin::bands` for buildings, and a `LevelDistances::margin` of zero for people.

### A cut-out material needs its own prepass shader

Bevy's default prepass and shadow pass have no fragment stage for a material that does not supply one.
A plain `Material` with `AlphaMode::Mask` then casts a whole hair card as a shadow, and writes its whole quad to the depth prepass.
Either extend `StandardMaterial` with an `ExtendedMaterial`, whose prepass discards by the base colour's alpha,
or supply a `prepass_fragment_shader` that discards as your fragment stage does.
Otherwise return `None` for `MaterialKind::Hair`.

### A person's material adds no storage buffer

It also keeps the default vertex stage.
A skinned and morphed mesh already uses as many storage buffers in the vertex stage as a browser allows.
Bevy's vertex stage skins the mesh, applies its shapes and writes its motion vectors;
a material that replaces it must do all three.

[ADR 0035](../adr/0035-a-games-own-material.md) is the full record.

## The worked example

`consumers/painterly` is a small game that sits outside the workspace, with its own `[workspace]` and lockfile.
It draws one cooked cottage and one cooked traveller from the template's assets in a material of its own,
through the public API only, and saves a still without opening a window.
It needs a GPU and the template's cooked assets.

```sh
just consumer painterly            # target/consumers/stills/painterly.png
just consumer painterly --plain    # the same shot in ashlar's own look
just consumer painterly --far      # the person 50 m off, at the far level
just consumer painterly --check    # also check what every piece and part wears
just consumer-clean                # remove target/consumers
```

Its look is `PainterlyMaterial`, one Bevy material with a fragment stage only,
so the same material draws building pieces and skinned, morphed people.
This is the building provider it registers, shortened:

```rust
fn piece_material(request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle> {
    // Window glass, and a facade's glass with rooms behind it, are painted as
    // flat dark panes; water, stained glass and terrain are left to ashlar.
    let definition = request.definition;
    if definition.glazing.is_some() || definition.interior_mapping.is_some() {
        return Some(request.add(
            PainterlyMaterial::new(
                Vec4::new(0.012, 0.018, 0.028, 1.0),
                None,
                bevy::math::Affine2::IDENTITY,
                AlphaMode::Opaque,
                request.double_sided(),
                Brush::BUILDING,
            )
            .glass(),
        ));
    }
    if request.needs_ashlar_shader() {
        return None;
    }
    Some(request.add(PainterlyMaterial::new(
        request.base_color().to_linear().to_f32_array().into(),
        request.base_color_map(),
        request.uv_transform(),
        request.alpha_mode(),
        request.double_sided(),
        Brush::BUILDING,
    )))
}
```

Notice that it asks for the base colour map and nothing else, so no normal or packed map is loaded for the cottage.
It also answers for glazing before it checks `needs_ashlar_shader()`;
the flag is advice about what the maps cannot describe, and a provider that knows what it wants there may still answer.

Both providers go in before the plugins that read them, and `AshlarPlugin::vertex` is `CookedVertex::Standard` with `VertexColor::Occlusion`.

`PainterlyPeople` is a struct that implements `PersonMaterials`.
It starts from `request.standard_material()`, picks a brush by `request.cooked.kind`, and gives the far bodies a material too.
Its prepass shader in `src/painterly_prepass.wesl` is the cut-out prepass described above, and is worth reading before you write yours.

The camera then wears `AshlarOilPaint` and `AshlarOutline`, with the prepasses, as in the block under [What needs the prepasses](#what-needs-the-prepasses).

One caution about copying its look.
`PainterlyMaterial` bands the diffuse light, softly.
The consumer is a test of the API, and it shows that a game's shader can do what it likes.
For a painted look, the template's `paint` look is the one to start from: ashlar's own lit materials, painted in the camera.

## What is not there yet

- Strands, cards and the hand upload path are not asked; they keep their own materials.
- An impostor is not asked either. `FarLevels::LastMeshLevel` is the way round it, at the cost of the far triangles.
- The face mark is the only mask the oil paint reads. A star is one bright pixel, and the filter takes it away at night.
- A game cannot order a pass of its own against the film and the paint by a public system set.
- The studio's preview does not ask the people's provider.
- Every map of a person's file is loaded, even when the game's material uses none.
- There is no shader module that decodes the compact vertex, so a game's shader pays for the 52-byte layout and goes without occlusion and sway.
- There is no style a game sets once for materials, geometry and people. The draw end is open; ashlar ships no second style of its own.
