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

### People

- `ashlar_people_bevy::AshlarPersonMaterials` holds a `PersonMaterials` provider.
  It is asked once for each material of a `.body`, `.head` or `.garment` file when the file loads,
  so an outfit change or a head swap asks nothing new.
- It is asked again for the variants of a body's skin: a person's colouring, and a close-up head's own map.
- `distant()` gives the one material everybody past street detail is drawn in.
- The module re-exports every cooked type a provider names, so a game depends on `ashlar-people-bevy` alone.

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

- Impostor far levels, strands, cards and the hand upload path (`drawables`) are not asked. A far building is still a PBR quad.
- People have no `AshlarReady` of their own.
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
