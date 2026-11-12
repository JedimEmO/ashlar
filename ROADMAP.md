# Ashlar Roadmap

This document captures the current architectural baseline of the `ashlar`
workspace and the staged roadmap for upcoming sprints. Read it alongside
[`README.md`](README.md), [`docs/guide/architecture.md`](docs/guide/architecture.md),
and the agent references in [`.agents/skills/`](.agents/skills).

---

## 1. Architectural Baseline & Non-Negotiable Invariants

Every future stage must preserve four workspace invariants:

1. **Strict content / game split (`11` crates).**
   - `ashlar`, `ashlar-surface`, `ashlar-organic`, `ashlar-terrain`, and
     `ashlar-world` are pure-Rust data and generator crates: **zero Bevy**,
     **zero file IO**, and **zero native C++ solid kernel**.
   - `ashlar-material` has **zero Bevy** and **zero image-codec IO** beyond its
     own KTX2 container writer.
   - `ashlar-manifold` (native Manifold CSG), `ashlar-impostor`, and
     `ashlar-content` belong exclusively to the offline **content step** and
     authoring tools.
   - `ashlar-bevy` with **default features (`--no-default-features`)** is the
     shipping game path: it pulls **neither** `ashlar-manifold` **nor**
     `ashlar-material` (`crates/ashlar-bevy/tests/draw.rs` asserts this in
     `cargo tree`). Editor and live-bake features always stay behind explicit
     tool features (`runtime-bake`, `gpu-bake`, `shader`, `strand-scatter`) or
     inside `tools/`.
2. **Unified 32-byte GPU vertex contract.**
   - Every cooked building, prop, rock, tree, and non-splatted mesh uploads into
     one shared `MeshAllocator` layout (`POSITION` `Float32x3` + `UV_0`
     `Float32x2` + `ATTRIBUTE_ASHLAR_FRAME` `Snorm16x4` +
     `ATTRIBUTE_ASHLAR_SURFACE` `Unorm8x4` = 32 B; terrain chunks add
     `ATTRIBUTE_ASHLAR_SPLAT` `Unorm8x4`) so Bevy batches across assets via
     `multi_draw_indexed_indirect`.
3. **WebGPU & WebGL2 binding budgets.**
   - `AntiTilingExtension` (`AshlarSurfaceMaterial`) must stay within WebGPU's
     16 sampled-texture-per-stage bind-group baseline (`Group 2` currently uses
     14) and keep non-terrain fragment shaders under WebGL2's 16 active combined
     sampler units (`ASHLAR_TERRAIN_SPLAT` compiles out the 4 `2d_array` splat
     textures on non-splat meshes).
4. **Determinism & validation.**
   - Domain recipes validate with path-addressed errors before any backend runs.
   - Procedural generators (`ashlar-organic`, `ashlar-terrain`, `ashlar-world`,
     `ashlar-material`) are bit-deterministic for a given seed and spec.

---

## 2. What Is Built Today

### Core Geometry & Editor Provenance (`ashlar` + `ashlar-manifold`)
- **CSG & curved solid primitives**: `cuboid`, `chamfered_cuboid`, `cylinder`,
  `extrude`, `revolve`, `hull`, `Shape::Sweep` (`Profile2D` along `Spine3D` with
  Bishop twist-minimising frames, `UvMode::Sweep`, and `CapBevel` chamfers /
  fillets), `Shape::Loft` (multi-station skinning along +Y or a 3D spine),
  `Shape::Intersection` (exact boolean solid intersection, e.g. Gothic groin
  vaults), `Shape::Deform` (`Taper`, `Twist`, `Bend`, `NoiseDisplace` with
  automatic chordal edge subdivision so deformed CSG meshes stay closed
  2-manifolds), `Geometry::chain_along`, and `UvTransform`.
- **Sub-frame interactive provenance**: `Part::content_hash()` +
  `ashlar_manifold::CachedMesher` re-evaluate only modified parts;
  `MeshedBuilding::pick_ray` and `resolve_face` trace any building-space ray to
  the exact `(instance, part, element, cutter_index, material_slot, is_cut)`
  triangle provenance.

### Procedural Materials & Multi-Lobe PBR (`ashlar-surface` + `ashlar-material` + `ashlar-bevy`)
- **53-surface `stdlib`**: architectural masonry/concrete/timber/metals,
  reference reproductions (`brick`, `soi-cobblestone`, `grass`, `moss-carpet`),
  natural environment surfaces (`basalt`, `red-sandstone`, `bedrock`, `snow`,
  `tree-bark`, `birch-bark`), and hero asset surfaces (`varnished-oak`,
  `brushed-steel`, `forged-iron`, `glazed-ceramic`, `stained-glass`,
  `woven-banner`, `roof-scales`).
- **Hero & organic graph nodes**: `Splatter` (depth-tested overlapping scales /
  shingles / leaves), `CellUv` / `CellTilt` / `CellEdge`, `WoodGrain`,
  `AnisotropicStreak`, and `HammeredMetal`, plus horizontal `trim_sheet` and
  botanical `foliage` atlas generators.
- **Unified `AshlarSurfaceMaterial` (`anti_tiling.wgsl`)**: stochastic lattice
  anti-tiling, close-up steep POM, `ClearcoatProfile` (IOR 1.5 GGX coat),
  `AnisotropyProfile` (tangent-aligned stretched GGX), `SheenProfile` (Charlie
  cloth lobe), `StainedGlassProfile` (thin-walled Beer-Lambert transmission),
  `SubsurfaceProfile`, `SmartProfile` (edge wear, cavity grime, outdoor moss,
  rising damp), `InteriorMapping`, `WaterProfile`, 4-layer height-blended
  triplanar `TerrainSplat`, Dual-AO (`local_ao` + `sky_visibility`), dynamic
  rain/wetness/puddles, and physical Hosek-Wilkie sky + aerial perspective.

### Natural Props, Terrain, Worlds & Web Demo
- **`ashlar-organic`**, **`ashlar-terrain`**, and **`ashlar-world`**: seeded
  rocks/cliffs/trees, pad-graded terrain chunks with carved rivers and roads,
  seamless cross-chunk stitching, `WorldManifest` cooking
  (`Content::write_world`), and camera-distance chunk streaming
  (`AshlarWorldPlugin`).
- **`examples/showcase` & `examples/web`**: 12 cooked `.ashlar.gz` browser/native
  demo scenes (including `hero-gallery`, `stone-keep`, `timber-cottage`,
  `stone-bridge`, `metropolis`) plus live single-threaded WASM material re-bake,
  and full multi-chunk `river-kingdom` world in `tools/ashlar-preview`.

---

## 3. Staged Roadmap for Upcoming Sprints

### Stage 1 — Interactive Viewport Editor ("Ashlar Studio")

**Goal:** Turn `tools/ashlar-preview` (or a sibling `tools/ashlar-studio` crate)
into a direct-manipulation 3D authoring studio backed by `BuildingRecipe` RON
files, using the provenance and incremental meshing hooks already in `ashlar`
and `ashlar-manifold`.

- **Viewport picking & selection highlight:**
  - Wire cursor rays into `MeshedBuilding::pick_ray` + `resolve_face` to select
    an `Instance`, `Part`, `Element`, cutter opening, or `Socket`, with outline
    or tint feedback in the viewport.
- **3D manipulation gizmos & socket snapping:**
  - Translate / rotate gizmos on `Instance` poses, live drag-and-snap onto
    compatible `Socket` frames (`attach` / `attach_aligned`), and interactive
    handles for `Profile2D` dimensions, `Spine3D` control points, cutter bounds,
    and `Deformer` parameters.
- **Live material slot & parameter inspector:**
  - Click any face to inspect its resolved `(slot, Binding)` and rebind
    `library:*` materials or tweak per-instance `Binding` overrides live through
    `BakeCache` + `CachedMesher`.
- **Undo/redo & lossless `.ron` round-trip:**
  - Command stack over `BuildingRecipe` edits with `Ctrl+Z` / `Ctrl+Y`,
    validation error callouts mapped from `ValidationError` paths, and clean
    save/reload of `.recipe.ron` + `.materials.ron`.
- **Acceptance criteria:**
  - Editing a single part or moving an instance in a multi-part building
    re-meshes only dirty parts via `CachedMesher` (`< 16 ms` for typical kit
    parts), round-trips cleanly through `BuildingRecipe` RON, and adds zero
    dependencies to `ashlar-bevy` default features.

---

### Stage 2 — Articulated Assemblies, Physics Joints & Destructible Assets

**Goal:** Support interactive moving parts (doors, chests, drawbridges, levers,
waterwheels, windmills, swaying chains/lanterns) and deterministic fracture
states without linking a CSG kernel in the shipping game.

- **Declarative `JointSpec` in `ashlar`:**
  - Attach `JointSpec` (`Hinge { axis, limits_rad }`, `Slider { axis, range_m }`,
    `Rotor { axis, rad_per_sec }`, `Swing { max_angle_rad }`) to an `Instance`
    or `Socket` attachment.
  - Preserve articulated sub-trees as distinct child sub-entities in
    `CookedBuilding` (`CookedJoint` / sub-root hierarchy) with their own local
    pivots and `ElementCollider`s rather than flattening them into static merge
    groups.
- **Runtime joint & motion drivers in `ashlar-bevy`:**
  - Spawn `AshlarJoint` components on articulated child entities so downstream
    games can either drive angles directly (open/close door, turn waterwheel) or
    bridge 1-to-1 into Avian / Rapier revolute & prismatic joints.
  - Extend vertex wind animation (`ATTRIBUTE_ASHLAR_SURFACE` wind weight) with a
    pendulum/banner mode anchored at socket/pivot height so hanging tavern
    signs, chains, lanterns, and woven banners sway in `WeatherState` wind
    without CPU bone updates.
- **Offline Voronoi / cell-clipped CSG destruction states:**
  - Author a content-step fracture generator (in `ashlar-manifold` /
    `ashlar-content`) that clips an intact `Part` or `MergedGroup` against
    seeded 3D Voronoi cells via `Shape::Intersection`, tagging interior fracture
    planes with `cut_material` (splintered wood, rubble core, broken stone) and
    emitting cooked intact + fractured piece sets with convex-hull colliders.
- **Acceptance criteria:**
  - Showcase scene with an opening keep portcullis/door, spinning waterwheel or
    windmill, wind-swaying banners/lanterns, and a pre-fractured destructible
    crate/wall swapping cleanly from intact to physics-ready shards with zero
    runtime CSG.

---

### Stage 3 — Parametric Architecture & Interior Layout Solver

**Goal:** Scale from hand-assembled bay loops to constraint-driven buildings on
arbitrary lot polygons with automatically partitioned interiors.

- **Polygon footprints & straight-skeleton roofs (`ashlar`):**
  - Generalize `floorplan` beyond axis-aligned rectangles to arbitrary simple
    polygons (chamfered street corners, L/T/U wings, wedges) and compute clean
    hip, gable, mansard, and courtyard rooflines from the polygon's straight
    skeleton.
- **Bay-rhythm facade grammars:**
  - Declarative horizontal (`corner | bay* | entrance | bay* | corner`) and
    vertical (`plinth -> piano_nobile -> body* -> cornice`) rules that stretch
    or snap bay modules to arbitrary wall edge lengths without gaps or seams.
- **Room-connectivity & stairwell solver:**
  - Given a footprint, storey count, and room program graph (e.g.
    `entry -> hall -> {kitchen, study, stair} -> upper_landing`), partition
    floors into `Room` volumes, place interior walls with matched `portal`
    doorways, cut stairwell openings, and route stairs automatically.
- **Rule-based interior furnishing scatter:**
  - Declarative wall-aligned, corner, room-centre, and surface-top mount rules
    with clearance boxes so rooms populate deterministically without blocking
    portal paths.
- **Acceptance criteria:**
  - Every generated building validates with zero `coplanar_overlaps` and clean
    portal connectivity from exterior entrance to every room across storeys.

---

### Stage 4 — Surface-Growing Organics & Sculpted SDF Solids (`ashlar-organic` 2.0)

**Goal:** Bridge the boundary between crisp B-rep architecture and organic
growth or sculpted stonework.

- **Surface-crawling ivy, roots, moss cushions & barnacles:**
  - Seeded growth solver over any `TriangleMesh` / `MeshedBuilding` BVH that
    climbs walls, wraps columns, avoids openings (`portal`s), branches toward
    high `sky_visibility`, and outputs a cooked `Prop` with woody stems, leaf
    cards, wind weights, and host-occluded Dual-AO.
- **Smooth-union SDF / metaball solid meshing:**
  - Pure-Rust (or `ashlar-manifold` content-side) isosurface mesher with
    smooth-min/max blending and 3D noise displacement that converts into closed
    `Manifold` solids so sculpted statues, gargoyles, sea caves, and gnarled
    roots can participate in exact CSG booleans and LOD ladders.
- **Acceptance criteria:**
  - Watertight manifold output for sculpted solids; ivy/root props conform
    without z-fighting to arbitrary showcase masonry kits.

---

### Stage 5 — Flagship Vertical Slice (`examples/integration-game`) & CI Budgets

**Goal:** Prove the entire stack in a playable, self-contained game template and
lock down performance budgets in CI.

- **Playable `integration-game` vertical slice:**
  - Upgrade `examples/integration-content` + `examples/integration-game` into a
    streamed multi-chunk settlement (`WorldManifest`) featuring a grounded
    walk/run controller over cooked building + `HeightField` colliders, portal
    interior culling (`AshlarPortalCullingPlugin`), interactive jointed doors,
    live day/night & rainstorm transitions, and distant octahedral impostors.
- **Automated performance & size regression gates:**
  - Headless benchmark harness checking cooked `.ashlar` byte sizes, unique
    triangle counts per LOD band, KTX2 VRAM footprint, and chunk-spawn frame
    spikes.

---

## 4. Developer Checklist Before Ending Any Sprint

Run the full verification gate sequentially (`--test-threads=1` avoids GPU and
heavy C++/bake contention):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
just configs
just doc
cargo deny check
cargo check --target wasm32-unknown-unknown -p ashlar-web
cargo test --workspace -- --test-threads=1
```
