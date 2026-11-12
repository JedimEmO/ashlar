# ashlar-organic

Deterministic procedural generators for natural environment props in the
[`ashlar`](https://github.com/JedimEmO/ashlar) ecosystem, with no Bevy, IO or
native solid-kernel dependency.

- **Rocks, boulders, talus & stratified cliffs** (`rock`): icosahedral
  subdivision with 3D Voronoi fracture planes, tilted sedimentary strata ledges,
  multi-octave FBM and ridged detail, grounded bases, topological curvature,
  crevice ambient occlusion, LOD ladders, and convex-hull or trimesh colliders.
- **Broadleaf trees, conifers & shrubs** (`tree`): recursive tapered trunk and
  branch sweeps paired with volumetric crossed foliage cards, spherical-crown
  outward normals, inner-to-outer canopy ambient occlusion, branch-order wind
  weights, LOD ladders, and trunk capsule or cylinder colliders.

Every generator emits a validated `ashlar::prop::Prop` ready for cooking via
`ashlar-content` and unified 32-byte GPU rendering in `ashlar-bevy`.

## Layering

```text
ashlar                 the domain: recipes, meshes, props, cooked files.
  <- ashlar-organic    <- you are here. Pure-Rust rocks, cliffs and foliage.
  <- ashlar-content    cooks props, buildings and worlds to .ashlar files.
  <- ashlar-bevy       loads and draws cooked files in Bevy.
```

## Example

```rust
use ashlar_organic::{RockPreset, RockSpec, generate_rock};

let boulder = generate_rock(&RockSpec::from_preset(RockPreset::GraniteBoulder, 42))?;
assert!(!boulder.levels.is_empty());
# Ok::<(), ashlar::prop::PropError>(())
```

## Licence

MIT or Apache-2.0, at your option.
