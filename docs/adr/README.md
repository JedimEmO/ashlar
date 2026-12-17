# Decisions

These are the architecture decision records: one page per decision that shaped ashlar,
with the problem it answered, what we chose and what it costs.
They are written when the decision is made and amended, with a date, when it moves,
so a record says what was true then and what changed since.

If you are reading the manual front to back, you do not need these to use the crates.
They are what to read when something looks surprising and you want to know why.

| Record | What it decides |
| --- | --- |
| [0001](0001-recipe-domain-and-backends.md) | A building is plain Rust data, and the kernel that meshes it is a separate crate |
| [0002](0002-attachment-and-derived-collision.md) | Parts attach by sockets, and collision is derived from the same geometry |
| [0003](0003-procedural-materials.md) | A material is a graph that bakes to textures or compiles to a shader |
| [0004](0004-strand-layers.md) | Grass, fur and moss are strands scattered from the material's own fields |
| [0005](0005-merged-geometry-and-damage.md) | Merged buildings, interiors and face provenance; its damage half was removed in 2026-11 |
| [0006](0006-baked-buildings-and-lod.md) | Buildings bake to files with levels of detail, like materials do |
| [0007](0007-props-cutouts-and-impostors.md) | Props, cut-out and translucent materials, vertex data and impostors; props now ship as cooked `.ashlar` files |
| [0008](0008-joints-sway-and-fracture.md) | Parts declare joints a game drives, swings sway in the vertex shader, and elements break into shards cut offline |
| [0009](0009-a-streamed-slice-and-its-walker.md) | The template streams a settlement with a far ring and a reveal on terrain, a walker lives in the game, and CI counts what a chunk spawn costs |
| [0010](0010-parametric-buildings-are-generators-over-the-recipe.md) | Parametric buildings are generators over the recipe: polygon footprints, skeleton roofs, a facade grammar and a room solver emit ordinary buildings |
| [0011](0011-sculpted-solids-and-surface-grown-ivy.md) | A signed distance field is recipe data meshed by the kernel's level set, and ivy is grown over a meshed building and ships as a prop |
| [0012](0012-a-play-layer-that-names-things-by-cooked-ids.md) | The template's play layer jumps, looks and uses things by the ids the cooked file already carries, and can be deleted whole |
| [0013](0013-glazing-and-houses-you-can-enter.md) | A window is a premultiplied blended pane that shows what is behind it, a plan hangs leaves and dress, a placer furnishes rooms by rule, and the slice's houses are generated, lit and enterable |
| [0014](0014-a-look-you-can-step-through.md) | A look is template data stepped by `F4`, the slice has no fill light, `ashlar-bevy` gains an indoor bounce and a film pass, and room lights come from cooked ids and stay in their rooms by rules |
| [0015](0015-the-browser-is-webgpu.md) | The browser builds are WebGPU and draw the desktop frame, every pipeline fits a browser floor of 24 sampled and 8 storage textures per stage, and the page refuses a browser below it, on limits or on a feature, before the module runs |
| [0016](0016-air.md) | Haze is Bevy's volumetric pass kept to one box round the camera, particles are our own compute pass with no readback, a fixed-step clock makes stills repeat, and the slice's first shadow cascade ends at 6 m |
| [0017](0017-things.md) | A thing is a prop with a family, a stable id and a place: cloth and cushions are solved once when the content step cooks, loose things are references to shared cooked files, and the game decides per placement whether a thing is merged or its own entity |
| [0018](0018-a-lens.md) | Every look of the slice draws through Bevy's temporal resolve with true motion vectors, cooked pieces cast with both faces, the sun's soft shadow is a patch of Bevy's shaders measured in metres, depth of field follows the crosshair, the film runs after the tonemapper, and metering is built and not used |
| [0019](0019-populate.md) | Floors, walls and what stands in containers are dressed by rule after the furnisher, a household chooses the clutter, fences and yards are structures laid over the graded ground, a loose file is baked under an exposure, and gates, lids, a crank and a lantern's lit twin are the joints and files the play layer already reads |
| [0020](0020-a-station.md) | The template's second place is a space station of four hand-written sections joined by bulkheads that are kit parts, under a sky of stars and a planet that takes no texture and no time, lit only by fixtures the game reads from ids, with an airlock, a breaker and a card lock as the play layer's devices; amended with an arboretum whose garden is a world of its own set down in the dome |
| [0021](0021-bevy-0-20.md) | Ashlar is on Bevy 0.20: every shader that imports or branches is WESL, the patches of Bevy's shadow and fog shaders are anchored on its new text, a camera asks for the frame behind a pane, and the cooked formats do not change |
| [0022](0022-people.md) | People are part of ashlar: nine `ashlar-people` crates, motion from a text-to-motion model retargeted onto each person's rig, a person from a seed and a role, and eight of them cooked to files the template game loads |
| [0023](0023-what-people-do-all-day.md) | A person's day is planned ahead from a routine and read back at any moment: `ashlar-people-life`, a village the content step writes, and work, company, doors and a diary in the template game |
| [0024](0024-people-are-driven.md) | A person is driven through one component any driver writes, claims say which driver has them, finding the way is `ashlar-people-nav`, a resident can be taken out of their plan and given back, and the planned day's Bevy side is `ashlar-people-life-bevy` |
| [0025](0025-bodies-and-what-they-wear.md) | A person is cooked as a `.body`, a `.garment` a slot cut for it and a `.person` recipe naming them; people on one body share it on the GPU, an `Outfit` changes in play, the skin is in pieces hidden under what covers them, and the watch put on a cloak in a storm |
| [0026](0026-a-head-of-ones-own.md) | A person on a shared body has a `.head` of their own: the head and the neck put on the body and giving way to it down the neck, the face's shapes, the eyes, teeth and hair, and a colouring their whole skin is drawn in over the body's maps |
| [0027](0027-a-crowd.md) | A person costs what their size on screen deserves: a mid and a far level each one mesh merged from pieces the cook writes for every body, head and garment, posing less often and not at all out of view, the shadow cut by size, and people spawned only while near |
| [0028](0028-staged-scenes.md) | A staged scene is a script of roles, marks, beats and shots, planned ahead from where its people stand and read back at any time: `ashlar-people-scene`, played on people by claims and given back by `ashlar-people-scene-bevy`, with heads cooked for close-ups and the watch changing at the bridge in the template |
| [0029](0029-feet-on-the-ground.md) | A foot that is down is held where it was put down by IK, nobody is drawn in a pose not theirs in their first frames, a villager fades out of the clip they were last in, and the game films a shot frame by frame to find what moves wrong |
| [0030](0030-gestures-and-the-ends-of-a-stay.md) | Fifteen gestures and ends of a stay from ARDY, a stay that opens and closes with a clip played once read from the plan's time, sitting placed by the feet, and a company that turns to its speaker |
| [0031](0031-the-ends-of-a-walk.md) | A walk sets out and stops in clips the plan times, a tool lies where the hands come down and goes into them by degrees, sitting follows sitting down, and a scene shows nobody on ground it does not know |
| [0032](0032-a-crew.md) | The station has a crew of eight in uniforms cut by the wardrobe's patterns, on a day planned from its floorplans, with takes and hand tools for its work |
| [0033](0033-an-outside.md) | The station is round pressure modules made from its plans, with equipment with volume, floodlights on its shaded flanks, a far glow for its viewports and named shots from a camera outside |
| [0034](0034-unified-metahuman-foundation.md) | The people crates stand on the rest of ashlar: a cook with no Bevy that bakes fabrics as material graphs, packs made from Blender's glTF, characters that are not people cooked whole, roles and activities as a game's data, ways derived from cooked buildings, and what the rewrite named and nothing called taken out |
| [0035](0035-a-games-own-material.md) | A game draws cooked pieces and people in a material of its own: a provider asked once per binding and per cooked material, one erased handle for both, a vertex layout any Bevy material reads, and a game outside the workspace that proves it |
| [0036](0036-a-metropolis.md) | The template's third place is a district of the dark city by night: a building a block streamed a chunk a node, lobby doors on sliders, lights hung on what glows, sixteen people with days derived from the blocks as built, and a crowd |
| [0037](0037-a-landscape.md) | Plants are scatter drawn as instances from cooked points, with ids a game can query, hide and fell; water is a material of its own with a cooked flow field, falls, lakes and waves; one gust moves plants and water; each is a library, an opt-in runtime feature and stock content; a far tier of merged chunks is decided and not built, and there is no virtualized geometry |
| [0038](0038-a-character-of-your-own-is-declared.md) | A character a game brings is a base many people are declared on: its pack names parts, which are cooked as garments and worn by a recipe, dyes, which take a material's average colour to the one asked, and sliders that reshape the body about its bones, sixteen of them generated from the skeleton's roles; one role casts on any pack, and the pack says what of it follows the person |
