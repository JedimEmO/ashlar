# ashlar-impostor

Bakes a prop into a hemi-octahedral impostor: a square grid of pictures of it,
each taken from a different direction, for drawing it far away as one quad. No
Bevy, no IO, no GPU.

A game rarely names this crate. It is a content-step crate, like
`ashlar-material`: a step that writes a game's assets bakes each prop's nearest
level into an atlas here and writes the two KTX2 files and the layout beside
it. The game draws them with `ashlar-bevy`'s featureless `impostor` module,
which links neither this crate nor the graph engine.
[ADR 0007](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0007-props-cutouts-and-impostors.md)
has the decision.

## Layering

```
ashlar                 the layout both halves agree on: ashlar::impostor.
  <- ashlar-material   the encoded-map type, the sRGB curve and the KTX2 writer.
  <- ashlar-impostor   <- you are here. The rasteriser, the mip chain, the files.

ashlar
  <- ashlar-bevy       draws an atlas: ImpostorMaterial, impostor_quad. No baker.
```

## What a bake is

```rust
use ashlar::{TriangleMesh, glam::DVec3};
use ashlar_impostor::{ImpostorPiece, ImpostorRequest, PieceMaterial, bake};

let square = TriangleMesh {
    positions: vec![
        DVec3::new(-1.0, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 2.0, 0.0),
        DVec3::new(-1.0, 2.0, 0.0),
    ],
    normals: vec![DVec3::Z; 4],
    uvs: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
    indices: vec![0, 1, 2, 0, 2, 3],
    ..TriangleMesh::default()
};
let leaf = PieceMaterial {
    double_sided: true,
    ..PieceMaterial::solid([0.1, 0.5, 0.1, 1.0])
};
let atlas = bake(&ImpostorRequest {
    pieces: &[ImpostorPiece { mesh: &square, material: &leaf }],
    frames: 12,
    frame_px: 128,
    hemispherical: true,
    threads: None,
})
.expect("a prop with triangles");
let maps = atlas.mips();
```

Each piece is a `TriangleMesh` and a `PieceMaterial`: a base colour map with
alpha, an optional tangent-space normal map in `ashlar-material`'s convention
(green along `+V`, down the image), the metres one repeat covers, a colour
multiplier, an alpha cutoff, whether the piece has two sides and, if it has,
whether a back face's normal is turned round or kept (`BackNormal`, because
Bevy lights a double-sided mesh either way depending on its tangents).
`PieceMaterial::from_texture_set` takes level 0 of a baked `TextureSet`.

The bake finds the bounding sphere, and for each of `frames * frames` cells
takes an orthographic picture of the sphere from the direction at the cell's
centre (`ashlar::impostor` documents the mapping). Every triangle is rasterised
at sixteen samples a texel with a depth buffer and the piece's cut-out; each
visible sample is shaded once, and the samples of a texel are box filtered, so
alpha is coverage and an edge is anti-aliased.

## What comes out

| Map | Format | Holds |
| --- | --- | --- |
| `albedo` | RGBA8 sRGB | Colour, straight alpha. Colour spreads four texels past every silhouette and the rest of each frame carries its mean colour, so filtering never pulls black. |
| `normal_depth` | RGBA8 linear | The shading normal in the prop's own frame in `RGB`, normal maps applied. Depth in `A`: `0` at the sphere's near side, `0.5` at its centre, `1` at its far side. |

`ImpostorAtlas::mips` builds both chains down to four texels a frame, averaging
colour and normals weighted by alpha and scaling each frame's alpha per level
until it covers what level 0 covered at the 0.5 cutoff, so a cut-out does not
thin with distance. `ImpostorAtlas::ktx2` writes both as KTX2 through
`ashlar-material`'s writer; the `zstd` feature adds supercompression.

## Determinism and cost

Frames are handed to threads from a counter, and each is computed from the same
inputs whichever thread takes it, so the bytes do not depend on the thread
count; a test bakes on one thread and on seven and compares. A prop of fifteen
thousand triangles, twelve by twelve frames of 256 texels, bakes in about a
second across 32 threads and about twelve on one.

## Licence

MIT OR Apache-2.0, as the rest of the workspace.
