# 0034. Unified Metahuman Foundation

Date: 2026-11-28

## Status

Accepted

## Context

The first vertical slices of `ashlar-people*` proved procedural bodies, wardrobes, retargeted motion, daily life, and staged scenes, but evolved beside `ashlar` core rather than unified with it:

- `ashlar-people-bake` depended on `bevy`, `ctt`, and `ashlar-people-bevy` to cook assets offline, breaking the pure-Rust content/game boundary and duplicating mipmap generation, KTX2/BC7 encoding, and incremental caching already built in `ashlar-material` and `ashlar-content`.
- `ashlar-people-skin` duplicated procedural fabric/leather/metal synthesis instead of baking `ashlar-material` graphs.
- `.bodypack` v2 hardcoded MakeHuman `hm08` topology, single-UV vertices, identity bind rotations, and fixed humanoid `BodyRegion` bits, blocking arbitrary Blender/glTF stylized or non-humanoid packs.
- `ashlar-people-cast` and `ashlar-people-life` hardcoded medieval hamlet and sci-fi station enums (`Role`, `Department`, `Activity`, `routines.rs`) inside library crates.
- `ashlar-people-bevy` shaders spread parameters across multiple uniform bindings (risking browser UBO limits), duplicated indoor bounce lighting instead of reading `ashlar_bevy::prelude::AshlarInteriorLight`, and lacked WebGPU limit validation.
- `ashlar-people-nav` used $O(N^3)$ Floyd-Warshall on 2D graphs with no auto-derivation from `ashlar::Room` + portals and no local crowd avoidance; `ashlar-people-scene` duplicated path walking and lacked smooth shot blends.

## Decision

We unify the thirteen `ashlar-people*` crates directly onto `ashlar` core while enforcing strict architectural boundaries:

1. **Strict content/game & zero-Bevy boundaries (`crates/ashlar-people/tests/boundary.rs`):**
   - All ten pure/offline people crates (`ashlar-people`, `ashlar-people-anim`, `ashlar-people-skin`, `ashlar-people-wardrobe`, `ashlar-people-cast`, `ashlar-people-gltf`, `ashlar-people-bake`, `ashlar-people-nav`, `ashlar-people-life`, `ashlar-people-scene`) link **zero Bevy** (excluding pure-Rust `bevy_mikktspace`) and **zero Manifold**.
   - `ashlar-people-bevy` (default features) links zero content crates (`ashlar-people-bake`, `ashlar-people-skin`, `ashlar-people-wardrobe`, `ashlar-people-cast`, `ashlar-material`, `ashlar-manifold`). Live interactive look-dev tools opt in via `ashlar-people-bevy/preview`.
   - Building-only games linking `ashlar-bevy` pay zero people dependency tax.
2. **Pack-agnostic `.bodypack` v3 & Blender/glTF compiler:**
   - `.bodypack` v3 adds open-schema `RegionDef`, `SliderDef`, split-seam face-varying UVs (`uv_pool` + `face_uvs`), arbitrary non-identity bind rotations, semantic `BoneRole`s, `HeroRig` twist/jaw/eye bones, and `HeightPolicy`, while auto-upgrading legacy v2 packs cleanly.
   - `ashlar-people-packer pack-gltf` compiles any rigged Blender/glTF 2.0 character + optional `.bodypack.ron` manifest into `.bodypack` v3.
3. **Unified material, texture, lighting & cooked ABI:**
   - `ashlar-people-skin::MaterialSynthCatalog` delegates fabric, leather, and metal baking to `ashlar-material` graphs.
   - `ashlar-people-bake` is 100% Bevy-free, using `ashlar-material`'s mip chain, KTX2/Zstd/BC7/ASTC writers, `CookCache`, shared `.motion` banks (48-bit quantized quaternions), and external content-addressed `.ktx2` map deduplication.
   - `ashlar-people-bevy` packs every WESL shader's parameters into a single `@binding(100)` UBO, validates all six shaders against `BROWSER_LIMITS` and `HANDHELD_LIMITS` on a noop wgpu device (`just webgpu`), and consumes `ashlar_bevy::prelude::AshlarInteriorLight` directly.
4. **Genre-agnostic data-driven casting, 3D navigation, life & next-gen scenes:**
   - `ashlar-people-cast` (`RoleTable`) and `ashlar-people-life` (`ActivityId`, `ActivityTable`, `DayIndex`, `DetourStack`) are 100% open-schema and RON/JSON-serializable; medieval hamlet and sci-fi station tables live in `examples/integration-content`.
   - `ashlar-people-nav` provides sparse A\*, wall-segment LOS protection, 2D ORCA local crowd avoidance, `WorldStage`, and `BuildingNav::from_cooked_building` auto-derived from `ashlar::Room` and portals.
   - `ashlar-people-anim` adds BVH & glTF clip importers, layered `PoseStack`/`BoneMask`/`InertialBlend`, terrain-aware foot IK, 2-bone arm IK, twist bones, and eye gaze + eyelid follow.
   - `ashlar-people-scene` reuses `ashlar-people-nav::Walk`, adds 3D elevation, smooth shot blends, and deterministic `DrivePeople::{Claim, Write, Apply}` handoff.

## Consequences

- Any game can drop in realistic human packs, stylized Blender `.glb` characters, or non-humanoid species without forking engine crates.
- Games shipping people compile no cooker, no material graph engine, and no solid kernel, and pass the exact same WebGPU browser-floor validation as `ashlar-bevy`.
- Offline cooks can run on headless CI machines with no GPU or Bevy windowing dependencies and share texture/motion caches across entire crowds.
- A person is now drawn from their seed and the hash of their role's key, where it was the role's place in an enum, so everybody in the hamlet and on the station is cast afresh: the same seed gives a different body, face, hair and dyes than before, and every cooked person and its cache is cooked again. The ranges, palettes and rules of each role are as they were, and the two thresholds the village and the crew held apart, how dark skin has to be for the darkest hair only and how grey hair goes, are each role table's own again.
