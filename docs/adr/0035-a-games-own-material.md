# ADR 0035: A game's own material

Status: accepted, 2026-11-29.

## Context

ashlar draws one look, realistic PBR, and a game could not change it.

- A cooked piece was drawn by ashlar's surface shader and nothing else.
  Its mesh has a compact 32-byte vertex whose normal and tangent only that shader decodes,
  so even a material swapped in after spawn drew with no normal.
- A person was drawn by five material types, and the step from a cooked material to a Bevy one was private.

A game that wants a painted, a toon or a flat look had to fork the shaders.
ashlar is meant for games of any style, so the draw end has to be open.

## Decision

A game gives ashlar a provider, and the provider answers with a Bevy `Material` of the game's own.
The same pattern serves buildings and people.
No library crate knows any style by name.

### Buildings

- `ashlar_bevy::AshlarPieceMaterials` holds a `PieceMaterials` provider.
  It is asked once for each library and `Binding`, where ashlar would have made its own material, and the answer is cached.
  Every piece and every shard of that binding wears it.
  `None` keeps ashlar's material for the binding.
- The `PieceMaterialRequest` gives the definition, its constants (`base_color`, `roughness`, `alpha_mode` and the rest) and its maps.
  A map is loaded only when the provider asks for it.
- `needs_ashlar_shader()` is true where the look is computed by ashlar's shader:
  glazing, stained glass, water, terrain splat and interior mapping.
  A provider returns `None` for those.
- `AshlarPlugin::vertex` chooses the vertex layout for the whole app.
  `CookedVertex::Standard` uploads Bevy's own `NORMAL` and `TANGENT`, so any material with the default vertex stage draws a cooked piece.
  `CookedVertex::Compact` is the default and is byte for byte what it was.
- A piece records its `binding`. The building's root carries `AshlarBounds`, and `AshlarReady` once every material it wears has loaded with its maps.
  `AshlarBounds` gives its `corners()`, and its `world_center()` and `in_world()` under a transform, so a game frames a building without the maths.
- `AshlarPlugin::far_levels` says what a building is past its last mesh level.
  `FarLevels::Impostor` is the default and is what it was.
  `FarLevels::LastMeshLevel` draws the last mesh level in the impostor's place, in the game's material.
  An impostor is a quad drawn by ashlar's own shader, so a painted game would otherwise see its far houses turn photographic.

### People

- `ashlar_people_bevy::AshlarPersonMaterials` holds a `PersonMaterials` provider.
  It is asked once for each material of a `.body`, `.head` or `.garment` file when the file loads,
  so an outfit change or a head swap asks nothing new.
- It is asked again for the variants of a body's skin: a person's colouring, and a close-up head's own map.
- `distant()` gives the one material everybody past street detail is drawn in.
  `AshlarPersonMaterials::with_distant` sets it beside a closure, and its `DistantMaterialRequest` names the vertex attributes a far body has, `DISTANT_ATTRIBUTES`.
- A request for a head's material says which feature it is through `feature()`, a `HeadFeature`: skin, eyes, lashes, brows, hair and the rest.
  The names the cook gives those parts are constants in `ashlar_people::cooked::part_names`, and the cook, the packer and the game path read the same ones.
- A person's root carries `PersonReady` once every material they wear has loaded with its maps.
- The module re-exports every cooked type a provider names, so a game depends on `ashlar-people-bevy` alone.

### A painted frame

A material is half of a look. The other half is what the camera does to the frame.

- `ashlar_bevy::paint` has three passes a camera turns on with a component: `AshlarOilPaint`, `AshlarOutline` and `AshlarTiltShift`.
  They are ported from the `bevy_camera_filters` crate of the `cozy-trains` project, and keep its maths and the meaning of its parameters.
- The oil paint is Kuwahara's filter, classic or anisotropic. The anisotropic one is four passes, and its strokes follow the image.
- The passes run after the tonemapper and before FXAA, SMAA, sharpening and `AshlarFilm`.
- `AshlarOilPaint::with_near` narrows the strokes toward the camera, down to a share of their radius and no further.
  It is off by default.
- A surface marks itself for the paint in the alpha of the normal prepass: 1 is ordinary, `FACE_MARK` is a face, and the rest is a game's.
  People's skin and eyes write the mark through a prepass of their own, and `AshlarOilPaint::with_face` gives marked pixels a share of the radius.
  The template's `paint` look uses that and no narrowing by distance, so a wall is painted the same at one metre as at sixteen.
- The template's `paint` look is the lit hamlet with these passes on: `integration-game --look paint`.
  The world and its materials are the same as in the other looks.

The first painted look was a material that banded the light and flattened each surface, and it looked like two styles in one frame.
The filter needs a rich, lit frame to paint from, so the look that works keeps the lighting and paints in the camera.

### One handle

`ashlar_bevy::CustomMaterial` carries a handle of any material type and knows how to put it on an entity.
The crates that spawn pieces and parts need no generic parameter for it.
Every entity drawn in a game's material carries `AshlarCustomSurface`.

### The proof

`consumers/painterly` is a game outside the workspace, with its own lockfile.
It draws a cooked cottage and a traveller in a material of its own, near and far, through the public API only, and checks that every piece and part it meant to paint wears that material.
`just consumer` runs it. It needs a GPU and the template's cooked assets.

It was written before the API was finished, on purpose.
What it found awkward was fixed in the library, and it was then written again without its workarounds.

## What a game's material gives up

- On a piece: wind, wetness and room light uniforms, sway, weathering, anti-tiling, parallax and baked occlusion from the compact vertex.
  The resources (`AshlarWind`, `AshlarWetness`, `AshlarInteriorLight`) are public for a game's shader to read.
- On a person: the room bounce, and the soft hashed edge of hair unless the game's shader does it.
- A game's fragment stage calls Bevy's `visibility_range_dither`, or the game draws levels with no crossfade.
- A person's material keeps the default vertex stage and declares no storage buffer.
  A skinned and morphed mesh already uses as many as a browser allows.
- A cut-out material that is not an extension of `StandardMaterial` supplies its own prepass fragment shader.
  Bevy's default prepass and shadow pass do not discard for it.

## What it costs

- `CookedVertex::Standard` is 52 bytes a vertex against 32, and 68 with a colour.
  In that mode ashlar's own material draws without its baked occlusion and sway.
- `MaterialHandle` has a third variant and is non-exhaustive. `AshlarPiece` has a new field.
  `ashlar_people::cooked::MaterialKind` is non-exhaustive.
- The buildings' provider is read when a building spawns, the people's when their plugin is built.
  Both are inserted before the plugins are added.

## What is still short

- Strands, cards and the hand upload path (`drawables`) are not asked.
- An impostor is not asked either. A provider for it needs a public shader contract for the atlas, its frames and its depth, which is not small.
  `FarLevels::LastMeshLevel` is the way round it until then, and it costs the triangles of the last mesh level on every far building.
- The face mark covers all skin, hands included, and not brows, lashes, teeth or hair.
  Pupils are a pixel or two at talking distance and are still lost.
- A star is one bright pixel and is filtered away at night.
- A radius of 8 at 1280 by 800 is about 360 texture reads a pixel. It is a desktop look.
- A game cannot yet order a pass of its own against the film and the paint by a public system set.
- The studio's preview does not ask the provider.
- Every map of a person's file is loaded even when the game's material uses none.
- A WESL module that decodes the compact vertex, so a game's shader keeps 32-byte vertices, occlusion and sway. The unpacked layout came first because it asks nothing of a game's shader.
- A style a game sets once for materials, geometry and people. This record opens the draw end; it does not add a style.

## Alternatives

- **A generic `AshlarPlugin<M>`.** The type would thread through the handle, the spawn templates, the cache and the shards, and one type cannot say "mine for walls, ashlar's for glass".
- **An event for each piece.** ashlar would build and load the material it then throws away, and a trigger for each of thousands of pieces defeats the shared spawn template.
- **A swap after spawn, and nothing more.** The same waste, and a frame in the wrong material. It is possible now, since a piece records its binding, but it is not the way.
- **Shading models built in** (a toon ramp, an unlit mode in ashlar's shader). They are worth having later for games that want no shader of their own. They cannot come first: a library that ships three looks is still closed to the fourth.

## Consequences

- A game of another style uses ashlar's buildings and people without a fork.
- The consumer outside the workspace is how a public API is judged from here on: written against the API, with its friction list fed back.
