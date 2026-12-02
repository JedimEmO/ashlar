# Merge far chunks before chasing Nanite

Modern AAA engines handle scale with four separate ideas,
and only one of them is the famous one.
Nanite-class virtualized geometry draws pixel-sized triangles through a compute rasteriser with 64-bit atomics,
which the browser's WebGPU does not have, so its runtime is out of reach for ashlar and its cook-time half solves a problem ashlar does not measure.
The other three ideas fit: streamed cells with prebuilt merged proxies (HLOD), instanced and density-driven vegetation with impostors at distance, and water built from a cheap periodic wave model plus baked local data.
ashlar's own numbers say it is entity- and draw-bound, at about 0.5 ms per thousand entities and one draw per batch in a browser,
so the first push should be **merged far chunks with a baked atlas**, which every source in the notes describes as a cook step with no GPU requirement.
The second should be an **instanced scatter and ground-cover path** that stops spending one entity per plant,
and the third a **water pass** built on flow maps, depth absorption and a wave description shared by the CPU and the shader.
Correcting the floor from GL to WebGPU changes several conclusions: compute-generated grass, compute culling, a compute FFT ocean and Bevy's depth prepass and screen-space reflections all become possible in the browser.
It does not change the ranking, because none of those reduce entities or draws as directly as merging does.
Much of the Unreal 5.1 to 5.9 detail rests on recalled or search-snippet evidence, and no source measured any of this on WebGPU, so every fit judgement below is inference until the web probe says otherwise.

## The floor is WebGPU, and the evidence comes in three grades

Two of the research notes were briefed against GL.
That premise was wrong.
The repository's ADR 0015 makes the browser WebGPU with no GL fallback:
Bevy 0.20.1 on wgpu 30, 24 sampled and 8 storage textures per stage, compute shaders in use for particles,
and a handheld tier on WebGPU's guaranteed limits (`docs/adr/0015-the-browser-is-webgpu.md`, `crates/ashlar-bevy/src/browser.rs`).
The same ADR lists what the web backend lacks: GPU occlusion culling, multi-draw-indirect-count, bindless textures and threads,
and the roadmap adds that in a browser a batch is a draw call (`ROADMAP.md`).
A cooked surface already samples 19 of the 24 textures (`ROADMAP.md`).

We judge every technique against that floor.
Where a note reasoned from GL, the conclusion is re-derived here and marked *(inference)*.

The researchers graded their own claims, and the grades are carried through.
*(first-hand)* means the researcher read the source in the session.
*(recalled)* means the link is the right primary source but the content came from memory.
*(snippet)* means a search summary or a secondary write-up of a talk.
Statements about ashlar cite repository paths in place of URLs, from a read-only survey of the tree at commit `240f302`.

## Nanite's build half is portable, its runtime half is not

Nanite is a cook-time graph of clusters of about 128 triangles.
Groups of clusters are simplified together with their outer border locked,
so any cut through the graph is free of cracks,
and a GPU compute pass picks the cut by projected error of about one pixel *(recalled)* ([Karis et al. 2021 slides](https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf)).
The runtime then culls clusters twice against a hierarchical depth buffer,
rasterises small triangles in a compute shader with a 64-bit atomic max into a visibility buffer,
and shades materials afterwards *(recalled)* ([Karis et al. 2021 slides](https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf)).
The specific numbers, 128 triangles and the 32-pixel software raster threshold among them, were not re-read and need checking before anyone quotes them.

The build side is plain CPU code.
meshoptimizer 1.0 ships it as stable API plus a single header, `clusterlod.h`, that builds a Nanite-like hierarchy *(first-hand)* ([meshoptimizer releases](https://github.com/zeux/meshoptimizer/releases)).
The crack-free property lives in the data, so it survives any runtime, a CPU one included *(inference)*.

The runtime side is where the feature requirements sit.
Bevy's own meshlet renderer is still experimental in 0.20.1,
"works only on the Vulkan and Metal backends" and needs `TEXTURE_INT64_ATOMIC` *(first-hand)* ([bevy_pbr 0.20.1 meshlet module](https://docs.rs/bevy_pbr/latest/src/bevy_pbr/meshlet/mod.rs.html)).
It is opaque-only, has no streaming, and carries "much greater base overhead" than the standard renderer.
The one public attempt on a web API, Scthe's WebGPU demo, packs 16-bit depth and a normal into 32 bits because WebGPU has no 64-bit atomics,
has no visibility buffer, and its author calls the 16-bit depth "not a great idea" *(first-hand)* ([Scthe/nanite-webgpu](https://github.com/Scthe/nanite-webgpu)).

So what changes when we move the floor from GL to WebGPU?
Less than one would hope.
Compute cut selection, compute cluster culling against last frame's depth pyramid, and a single indirect draw of the survivors all become possible, as Scthe's demo shows *(inference from that demo; no frame times are published)*.
The software rasteriser and the visibility buffer, the two parts that make pixel-sized triangles affordable, stay out.
Without them the sensible error threshold is several pixels, and the gain over good discrete levels shrinks *(inference, unmeasured)*.
Bevy's meshlet path stays excluded on WebGPU exactly as it was on GL; that conclusion does not change.

Epic's own trajectory is the stronger argument.
Nanite's documented weak cases have been stable for five years:
overdraw from stacked geometry, masked materials whose rejected pixels "cost nearly as much as drawn pixels", and thin disjoint geometry that simplifies badly *(snippet)* ([Epic, working with Nanite-enabled content](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content)).
Under cluster simplification leaves "become single triangles, then disappear" *(first-hand)* ([zeux, Billions of triangles redux](https://zeux.io/2026/09/30/billions-of-triangles-redux/)).
Epic's answer in 5.7 was a different representation for foliage, and on platforms without Nanite it merges an assembly's parts and simplifies them into an ordinary fallback mesh *(first-hand)* ([Epic, Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage)).
The same meshoptimizer author advises treating clustered LOD as one technique among several, not a universal replacement *(first-hand, paraphrased)* ([zeux](https://zeux.io/2026/09/30/billions-of-triangles-redux/)).

Outside Unreal the picture is thinner than the hype suggests.
Ubisoft's Anvil shipped a virtualized geometry system called Micropolygon in Assassin's Creed Shadows,
but Ubisoft's article gives no pipeline detail *(first-hand)* ([Ubisoft, Inside Anvil](https://news.ubisoft.com/en-us/article/6u0kflsdY20YlnZks7rUeG/inside-anvil-the-technology-powering-assassins-creed-shadows)).
Northlight culls meshes and meshlets with mesh shaders and says nothing about a continuous LOD graph *(first-hand and snippet)* ([Remedy](https://www.remedygames.com/article/how-northlight-makes-alan-wake-2-shine)).
Unity's mobile virtual-mesh sample still needs Vulkan, compute and indirect draws, and calls itself "not production-ready" *(first-hand)* ([com.unity.virtualmesh](https://github.com/Unity-Technologies/com.unity.virtualmesh)).

ashlar sits on the other side of this argument by design.
A coarser level is "the recipe, simplified", not a decimated mesh (`docs/adr/0006-baked-buildings-and-lod.md`).
Its largest streamed place draws under 5 million triangles at level 0 while a browser frame held 5,036 draws (`tools/web-probe/budgets.ron`, `docs/adr/0036-a-metropolis.md`).
Triangles are not what binds.

## Epic's foliage answer is instanced parts, bone wind and voxels

Nanite Foliage is three cooperating pieces, all documented first-hand from Epic's page.
Assemblies build a tree from up to 65k instanced parts and apply part transforms during cluster culling;
Epic's example tree fell **from 3.5 GB to about 29 MB** on disk.
Skinning moves bones in place of vertex offsets, so bounds stay exact, and about 100,000 bones update in roughly 0.1 ms on the GPU.
Voxels replace clusters that simplify badly with 4x4x4 bricks, so a far canopy keeps its volume ([Epic, Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage)).
The page still labels the feature Experimental a year and one major release after 5.7, and the researchers found no shipped game using it.

None of it runs without Nanite's rasteriser.
Two of its three ideas transfer anyway *(inference)*.
The assembly idea is plain instancing of parts, and it cuts download size and cook time the way it cut Epic's asset size.
The skinning idea is hierarchical wind from a small skeleton, which Northlight did before Epic at about 300,000 bones a frame *(snippet)* ([csarko.sh research summary](https://csarko.sh/research/grass-and-trail-realism)).
The voxel idea has no equivalent on this floor; an octahedral impostor is the nearest substitute.

That substitute is still what everyone else ships.
"In Fortnite Battle Royale, we use Upper Hemisphere Imposters for all of our trees when Nanite is disabled", at 12x12 frames in a 2048 texture ([Epic, Impostor Baker](https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine)).
A browser project met a million-tree target with instanced quads sampling such an atlas, with one camera uniform of CPU work per frame ([Cinevva](https://app.cinevva.com/blog/2026-05-04-open-world-browser-part-19-imposters)).
ashlar already has hemi-octahedral impostors with depth parallax, but only as the last level of a prop,
and in the template only the oak and the birch carry one (`docs/adr/0007-props-cutouts-and-impostors.md`, `examples/integration-content/src/lib.rs`).

### Grass keeps density by widening the survivors

Two families of grass exist.
Ghost of Tsushima generates each blade on the GPU ([GDC Vault](https://gdcvault.com/play/1027033/Advanced-Graphics-Summit-Procedural-Grass));
the details that follow come from secondary summaries and reimplementations, not the slides.
Blades are Bezier curves built per tile in compute and drawn with one indirect draw,
tiles double in size with distance at a constant blade count,
and Voronoi clumps set height, facing and lean *(snippet)* ([csarko.sh](https://csarko.sh/research/grass-and-trail-realism), [Cain Rademan, Unity Grass](https://cainrademan.github.io/Unity-Grass/)).
Horizon Zero Dawn instead instances pre-built clumps of 20 to 36 triangles *(snippet)* ([csarko.sh](https://csarko.sh/research/grass-and-trail-realism)).
Both follow one rule, which AMD's mesh-shader grass states exactly:
drop blades with distance and widen each survivor by the ratio, so apparent density holds *(snippet)* ([csarko.sh, citing AMD GPUOpen](https://csarko.sh/research/grass-and-trail-realism)).

ashlar's strand layers already obey that rule.
A level of detail is a cut on the strand rank, survivors are widened by `1/sqrt(keep)`, and past the last cut a tuft becomes crossed cards (`docs/adr/0004-strand-layers.md`).
What they lack is a tie to terrain.
Strands are addressed by a material's UV repeat on a mesh and placed on the calling thread,
and no shipped scene grows them on the ground (`crates/ashlar-bevy/src/strands.rs`, `tools/web-probe/README.md`).

The foliage note concluded that Tsushima's generator does not port, because it reasoned from GL.
On WebGPU that conclusion changes.
Compute generation into a buffer followed by one indirect draw needs compute and a single indirect draw, both of which the floor has *(inference; the handheld tier's cost is unmeasured)*.
Per-instance compute culling with compaction becomes possible for the same reason.
Mesh-shader grass stays out, since Bevy 0.20 says mesh shaders "are not supported on web platforms" *(first-hand)* ([Bevy 0.20](https://bevy.org/news/bevy-0-20/)).
The vertex-shader form, where each blade derives its record from an instance index and a tile origin, remains the handheld-safe baseline *(inference)*.

The one measured browser scene in the notes says where the cost is.
About a million triangles of clutter cost under 1 ms of vertex work, while 4 to 6 million alpha-tested PBR fragments dominated the frame ([csarko.sh](https://csarko.sh/research/grass-and-trail-realism)).
That scene was GL and it is a single data point, but fill rate from masked cards is the cost to watch, not blade count.

### Placement is a pure function of density maps

The reference design for placement is Guerrilla's, read first-hand from the slide transcript.
Artists author a density map per asset as a graph over streamed 2D world maps.
The GPU turns density into points with an ordered dither pattern scaled to the asset's footprint, about 6 m for trees and 1 m for undergrowth.
Layers share one threshold range, so a sample point selects only one layer and plants never overlap ([Guerrilla, GDC 2017](https://www.slideshare.net/guerrillagames/gpubased-procedural-placement-in-horizon-zero-dawn)).
The system is deterministic and locally stable, with over 500 asset types and 100,000 objects in a scene.

The discretisation needs no GPU *(inference)*.
A fixed pattern with a threshold per point, tested against a density value, is a pure function of tile id, pattern index and density.
Raising density adds points without moving the existing ones, which also gives a free density level of detail.

ashlar's scatter is far from this.
A 64 m chunk holds at most about 42 scattered props, each its own root entity with its own visibility-range children (`examples/integration-content/src/settlement.rs`, `docs/guide/worlds.md`).
There is no density map and no custom instance buffer; instancing is Bevy binning entities that share a mesh and a material (`crates/ashlar-bevy/tests/instancing.rs`).
The terrain already answers the questions a density function needs: `sample_splat_weights`, slope and `water_height` at any point (`crates/ashlar-terrain/src/lib.rs`).

## Shipped worlds stream cells and keep merged proxies resident

The dominant model is a grid of cells streamed by distance,
with prebuilt proxy geometry that stays loaded for the cells that are not.
Unreal's World Partition is that system; its documentation example uses 256 m cells with a 768 m loading range *(first-hand)* ([Epic, World Partition](https://dev.epicgames.com/documentation/en-us/unreal-engine/world-partition-in-unreal-engine)).
Its proxy layers come in three kinds:
instancing of each asset's lowest level, a merged mesh, and a merged then simplified mesh,
each layer with its own cell size and range and an optional parent layer *(snippet)* ([Epic, World Partition HLOD](https://dev.epicgames.com/documentation/unreal-engine/world-partition---hierarchical-level-of-detail-in-unreal-engine)).
Insomniac had to automate its distant-city levels for Spider-Man 2 with mesh-analysis tools, because the manual pipeline no longer scaled *(first-hand, abstract only)* ([GDC Vault](https://gdcvault.com/play/1034403/Applied-Mesh-Analysis-Automating-Distant)).

ashlar has the instancing tier and stops there.
"A far chunk is a respawn of the files a near chunk reads, with the near levels left out, and not a merged mesh" (`ROADMAP.md`).
A far metropolis chunk is still up to 1,310 pieces (`docs/adr/0036-a-metropolis.md`).
On a backend where a batch is a draw and every instance is an entity to extract, merging beats instancing for static chunks *(inference)*.

The pieces for the merged tier exist.
`LodPolicy::cell` joins a level's triangles per cell, binding and side without the kernel,
and `LodCell::Whole` already "makes a whole city a few tens of entities" (`docs/adr/0006-baked-buildings-and-lod.md`).
The cost is recorded too: 429 pieces where collating leaves 9,997, for 16.9 MB of cooked file against 4.7 MB.
What is missing is a file per chunk that crosses structures and takes in terrain and props, with one atlas so the merged mesh is one binding.

A procedural library has an advantage here that Insomniac had to recover by analysis.
It knows each building's footprint, height and facade rhythm, so it can emit distant massing from the recipe *(inference)*.
ashlar's `StandIn` elements already do this per building.

### Terrain is a quadtree over a heightmap, with the far field baked

Shipped heightfield terrain is a streamed quadtree of patches with vertex morphing or skirts at the seams.
The best-documented case that scales down is Call of Duty's, read first-hand.
Leaf patches are regular grids, branch nodes go through a mesh simplifier that stores two floats per vertex,
vertices geomorph to their parent with distance, and the same technology runs from low-end mobile to high-end PC ([Etienne, Advances 2023](https://advances.realtimerendering.com/s2023/Etienne%28ATVI%29-Large%20Scale%20Terrain%20Rendering%20with%20notes%20%28Advances%202023%29.pdf)).
CDLOD draws every node with one grid mesh and morphs in the vertex shader *(recalled)* ([fstrugar/CDLOD](https://github.com/fstrugar/CDLOD)).
Far Cry 5 walks the quadtree in compute and draws all patches with one indirect draw, but its detail is recalled, not verified ([GDC Vault](https://gdcvault.com/play/1025480/Terrain-Rendering-in-Far-Cry)).

On WebGPU, CDLOD with every node as an instance of one grid is one batch and so one draw,
and the Far Cry structure becomes feasible without multi-draw *(inference)*.
Hardware tessellation, Nanite displacement and the 2024 concurrent binary tree, which needs 64-bit indices and doubles, stay out *(inference)*.

For materials the industry composites terrain into a virtual texture cache.
The transferable part is smaller and cheaper.
Call of Duty bakes the **top 6 mip levels offline**, so far terrain needs no layers or decals streamed at all, and uses those pages as the texture source for proxy levels *(first-hand)* ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne%28ATVI%29-Large%20Scale%20Terrain%20Rendering%20with%20notes%20%28Advances%202023%29.pdf)).
Unreal does the same with "Streaming Low Mips" *(first-hand)* ([Epic, Runtime Virtual Texturing](https://dev.epicgames.com/documentation/en-us/unreal-engine/runtime-virtual-texturing-in-unreal-engine)).
Call of Duty also replaced per-layer weight maps with a one-byte index map and a tint map, for up to 256 layers at bounded cost.

ashlar's terrain is small chunks of 65 x 65 vertices with three decimated levels that keep a full-resolution border,
and a four-layer splat stored per vertex (`crates/ashlar-terrain/README.md`).
The largest streamed terrain is 320 m by 192 m with a 300 m far ring (`examples/integration-content/src/settlement.rs`).
At that extent a clipmap or CDLOD scheme replaces working code for no measured gain.
A runtime virtual texture solves a problem ashlar does not have at 512-texel tiling maps, and hardware sparse textures are "not supported by wgpu nor WebGPU" *(first-hand)* ([bevyengine/bevy #25986](https://github.com/bevyengine/bevy/issues/25986)).

Hitch control is the last lesson.
Unreal uploads 8 virtual-texture pages a frame by default; Call of Duty composites 4 pages a frame on low-end mobile and up to 20 on PC *(first-hand)* ([Epic RVT](https://dev.epicgames.com/documentation/en-us/unreal-engine/runtime-virtual-texturing-in-unreal-engine), [Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne%28ATVI%29-Large%20Scale%20Terrain%20Rendering%20with%20notes%20%28Advances%202023%29.pdf)).
ashlar streams one chunk a frame but has no per-frame piece budget in `spawn_buildings`, which the roadmap names as an open lever (`ROADMAP.md`).
Bevy 0.20 itself has no terrain, no HLOD and no streaming, and a targeted search found no crate that fills the HLOD niche *(first-hand release notes; the crate search was shallow)* ([Bevy 0.20](https://bevy.org/news/bevy-0-20/)).

## Shipped water is a periodic wave model plus baked local data

Nobody in the sources runs a 3D fluid solver for gameplay water.
Open ocean is a Tessendorf FFT split into a few small bands.
Atlas uses four, recombined in the shader, at **0.5 ms on 2019 desktop GPUs**, and notes the result depends only on absolute time and spectrum parameters *(first-hand)* ([Atlas, GDC 2019](https://gpuopen.com/gdc-presentations/2019/gdc-2019-agtd6-interactive-water-simulation-in-atlas.pdf)).
Naughty Dog skipped the FFT for a handful of small tileable displacement grids at sizes that are not multiples of each other *(first-hand)* ([Rendering Rapids in Uncharted 4](https://advances.realtimerendering.com/s2016/Rendering%20rapids%20in%20Uncharted%204.pptx)).
Rivers, shore breaks and waterfalls are baked or authored:
Horizon Forbidden West plays one animated breaking-wave cross-section for every breaking wave in the game *(first-hand)* ([Malan, SIGGRAPH 2022](https://advances.realtimerendering.com/s2022/SIGGRAPH2022-Advances-Water-Malan.pdf)).

Rivers still rest on Valve's flow map.
Two layers of a normal map are advected along a flow vector, offset half a phase to hide the restart,
with a noise offset per pixel to hide pulsing; the cost is 2 extra fetches and 21 instructions *(first-hand)* ([Vlachos, SIGGRAPH 2010](https://www.advances.realtimerendering.com/s2010/Vlachos-Waterflow(SIGGRAPH%202010%20Advanced%20RealTime%20Rendering%20Course).pdf)).
Uncharted 4 extended the same blend to displacement and put the river's sloped rest surface in a height map.
Every shipped flow map in the sources came from Houdini plus hand-drawn curves.
A generator that owns both the spline and the heightfield can derive one from the tangent, slope and width *(inference; no source does it this way)*.

Shading is an artist's approximation everywhere.
Sea of Thieves blends a deep colour and a subsurface colour by view angle, sun direction and a wave-peak mask *(first-hand)* ([Rare, SIGGRAPH 2018](https://history.siggraph.org/wp-content/uploads/2022/09/2018-Talks-Ang_The-Technical-Art-of-Sea-of-Thieves.pdf)).
Foam comes from the Jacobian of the displacement, accumulated in a feedback buffer.
The choice of reflection is forced by geometry.
Far Cry 5 dropped planar reflections for screen-space ones because planar forces a single water height and cannot do sloped rapids *(first-hand)* ([Far Cry 5, Advances 2018](https://www.advances.realtimerendering.com/s2018/The%20Challenges%20of%20Rendering%20an%20Open%20World%20in%20Far%20Cry%205%20(With%20Notes).pdf)).
Buoyancy evaluates the same deterministic wave function on the CPU, with a few fixed-point iterations to undo horizontal displacement ([Atlas](https://gpuopen.com/gdc-presentations/2019/gdc-2019-agtd6-interactive-water-simulation-in-atlas.pdf)).

On the corrected floor no shipped design is ruled out by a missing feature.
Bevy 0.20.1's source gates its depth restrictions on GL only,
so the depth prepass, screen-space reflections and the transmission depth test are compiled in on WebGPU *(first-hand source read; not run in a browser)* ([Bevy repository](https://github.com/bevyengine/bevy)).
Screen-space reflections need a depth and a deferred prepass, which ashlar does not otherwise run.
What remains is budget: texture bindings, draws, and the handheld tier *(inference)*.
Unreal's own water is not a stable reference, since both its Water plugin and the newer shallow-water rivers were still Experimental in 5.8 *(snippet, third-party)* ([Algosyntax](https://store.algosyntax.com/blog/water-in-unreal-engine-5-options)).

ashlar's water today is a ribbon mesh per carved river,
which the roadmap calls "an alpha-blended tint over the bed", with normal-perturbation waves, flow scroll, foam and depth extinction (`ROADMAP.md`, `crates/ashlar-surface/src/material.rs`).
It reads the prepass depth and carries a depth fraction per vertex.
There are no lakes, no flow map, no reflections and no swimming, and the water level steps on the inside of a bend.

## What ashlar should adopt, adapt or skip

The order below follows the measured bound.
Entities and draws come first, then density of vegetation, then water, and the triangle-rate techniques last.
All fit judgements are inference against the WebGPU floor; none was measured.

| Priority | Area | Adopt | Adapt | Skip or defer |
|---|---|---|---|---|
| 1 | World streaming and HLOD | A merged far file per chunk: structures, terrain and props in one mesh with one baked atlas. An always-loaded outer tier from `LodCell::Whole`. A per-frame spawn and upload budget. | Unreal's layer model as two tiers with their own ranges. Rebuild keyed on a hash of inputs in place of image comparison. An emissive channel in the atlas for night skylines. | Runtime occlusion culling in compute until merging has been measured. |
| 2 | Foliage and scatter | An instanced draw path for scattered plants with per-tile CPU culling. Horizon-style thresholded placement from terrain fields, on the CPU. Impostors for every tree and large shrub. | Strand layers bound to terrain tiles with tile-doubling density. Assemblies as instanced twig and leaf parts. Bone wind as hierarchical weights in the existing vertex stage. Compute blade generation as a full-tier option. | Nanite voxels and assemblies as built. Mesh-shader grass. Skinned props. A growth simulator. |
| 3 | Water | Two-phase flow maps cooked from the river spline. Lakes as bodies. One wave description in Rust that feeds the shader and `water_height`. | Uncharted's tileable displacement grids or a Gerstner sum as the wave model. Shoreline wetness driven through `AshlarWetness` from baked height above water. Screen-space reflections as an optional full-tier feature. | A runtime FFT ocean until a place has a sea. Planar reflections. Hardware tessellation. Interactive fluid simulation. |
| 4 | Terrain | A baked far-terrain tile per chunk, as part of item 1. | An index map and tint map if four layers stop being enough. CDLOD with one instanced grid if views reach kilometres. | Runtime virtual texturing. Concurrent binary trees. Voxel terrain. Tessellation. |
| 5 | Virtualized geometry | Nothing at runtime. | meshoptimizer simplification for outdoor things that have no cheaper recipe, as rocks already use. | Bevy meshlets. A cluster graph in the cook. Software raster and visibility buffer. |

### Merged far chunks come first

This is the lever the roadmap already names, and it is the only AAA technique that attacks the measured bound directly.
A far chunk of up to 1,310 pieces becomes one or a few entities and draws.
The work is a second content step with its own cooked files and its own seams, as ADR 0009 says.
The new parts are a cross-structure merge per chunk, an atlas baked from the material graphs at low resolution,
and a rule for where the merged file hands over to the near chunk under `VisibilityRange` crossfade.
The terrain's share is the baked far tile, which is the Call of Duty and Unreal practice.

There is a cost to state plainly.
Merging loses instancing, and ADR 0006 already measured 3.5 times the cooked bytes for a five-times piece cut.
The site is at 816 MB of a 1 GB limit (`CHANGELOG.md`), so the atlas resolution and the tier ranges need a budget row before the first file is cooked.
The roadmap also conditions the work on a measured spike.
The metropolis numbers, 5,036 draws in a browser frame and 16 to 17 ms natively in `metropolis-large` with "most of it per-entity visibility work", read as that spike, but the far ring's own share of a frame has not been isolated.
Measure that first with `world-frames`.

### Scatter needs an instance path before it needs density

Raising the caps on today's scatter would hit the per-entity cost first.
The missing piece is a draw path where one tile of one plant is one entity with an instance buffer, which ashlar does not have.
With that in place, placement moves from capped jittered cells to a thresholded pattern over density from splat weights, slope and distance to water.
Ground cover follows by binding strand sets to terrain tiles; the rank-prefix cut and the widening rule are already correct.

Compute generation and compute culling are now possible on the full tier.
Treat them as accelerations of the same data model, to be built only if the probe shows the CPU-culled instanced path is the bottleneck.
ADR 0007 rules out skinned props, and nothing here argues for reversing it:
the hierarchical weights that a bone palette gives can ride in the existing 6-bit wind weight and the vertex stage.
How `tree.rs` assigns that weight along branches was not read, so check it before designing the change.
Whether cut-out leaf geometry beats alpha cards rests on one GL scene; test it on one tree before committing the generator.

### Water starts with rivers and a shared wave struct

The river is what exists, so start there.
A flow map cooked from the spline, read with the two-phase blend, costs one more texture, and the surface is at 19 of 24.
That argues for moving water out of the 2,860-line surface shader into a material of its own, which frees its bindings *(inference; the shader's water function was not read in full)*.
Lakes need a body type and a wave model.
A Gerstner sum or a few tileable grids, defined once in Rust, give the shader its uniforms and give a swimming walker an exact height with no readback.
A compute FFT in three or four bands is within the full tier's limits and can replace the wave model later without changing the meshes, the flow maps or the queries.
Whether `rgba16float` is usable as a storage texture on the floor was not verified and decides that design.

### Terrain and virtualized geometry wait

Terrain's far tile ships with the merged chunks.
Everything else in terrain waits for a place that is larger than a few hundred metres.
The perimeter floor on level-2 triangles, a consequence of full-resolution borders, is the property a CDLOD scheme would remove when that day comes.

Virtualized geometry is a skip, with one thing worth remembering.
The cook output of a cluster graph is independent of the runtime, so the decision can be deferred at no cost.
Whether the `meshopt` crate ashlar pins at 0.6.2 exposes the 1.x cluster functions was not checked.

## What the notes could not establish

The Unreal timeline is the weakest evidence in the set.
Epic's release-notes pages returned only tables of contents, so the 5.1 to 5.5 feature list is recalled,
5.6 Nanite changes were not found, and 5.7 and 5.8 lean on search snippets and Tom Looman's digests.
Epic's documentation is labelled 5.9 while no 5.9 release notes were found and Epic called 5.8 the last planned major UE5 release; the researchers could not reconcile the two.
Epic's water documentation was unreadable throughout, so every Unreal water claim is third-party.

Several engines have no primary source at all.
For Decima, Frostbite, Snowdrop and REDengine no talk describing virtualized geometry was found, and absence of a source is not evidence the engines lack it.
Anvil's Micropolygon slides were not online.
Far Cry 5's terrain detail, the Karis slide numbers and the CDLOD and clipmap descriptions are recalled.
Tsushima's grass detail comes from secondary summaries, and no primary source exists for Breath of the Wild's grass.
Assassin's Creed, Avatar, The Last of Us Part II and God of War have no water material that the researchers could read.

Nothing was measured on the floor.
No source gives draw ceilings, compute pass cost or upload cost for WebGPU in a browser or on handheld GPUs.
Three WebGPU facts are recalled and each decides a design:
whether a render result can be copied into a block-compressed texture, which storage formats are guaranteed, and that 32-bit atomics exist in WGSL.
On ashlar's side, no terrain-only, forest or water frame time is recorded anywhere in the docs.

## Conclusion

The research was framed around Nanite, and its most useful finding is that Nanite is the least relevant part.
The engines that draw the largest worlds spend their effort on what stays resident when a cell unloads,
on turning density into instances without an entity each,
and on baking whatever is expensive to compute far away.
All three are cook steps first, and ashlar is a cook step with a renderer attached.

Moving the floor to WebGPU widened what is possible more than it changed what is wise.
Compute grass, compute culling and an FFT ocean are now open,
but each is a second tier of GPU code to keep alive on the handheld limits,
and none of them lowers the entity count that the measurements blame.
The order that follows is plain: merge the far field, give scatter an instance path, rebuild water around data the generator already owns,
and let the web probe decide which compute passes earn their place afterwards.
