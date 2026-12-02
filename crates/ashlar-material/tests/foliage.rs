//! Foliage cards against published leaf optics.
//!
//! Bevy splits a leaf's albedo by `diffuse_transmission`: `1 - dt` of it is
//! reflected and `dt` transmitted. A card is held to a target reflectance
//! through that split, so authoring the albedo as the reflectance alone (which
//! the renderer would then dim by `1 - dt`) fails here.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#![allow(clippy::cast_precision_loss, reason = "texel counts at a 256 bake")]
use ashlar_material::{
    ParamValue,
    bake::{BakeRequest, rasterise},
    foliage,
};
use std::{collections::BTreeMap, num::NonZeroUsize};

/// Mean linear colour of the opaque texels of one foliage definition, times
/// its tint, and the share of the card that is opaque.
fn card_mean(key: &str) -> ([f32; 3], f32) {
    let graphs = foliage::graphs();
    let definitions = foliage::materials();
    let definition = &definitions.materials[key];
    let graph = graphs.get(definition.surface.graph().unwrap()).unwrap();
    let params: BTreeMap<String, ParamValue> = definition.surface.params().unwrap().clone();
    let (planes, _) = rasterise(&BakeRequest {
        graph,
        library: &graphs,
        params: &params,
        resolution: 256,
        mips: false,
        threads: NonZeroUsize::new(3),
    })
    .unwrap();
    let opacity = planes.opacity.as_deref().unwrap();
    let mut sum = [0.0_f64; 3];
    let mut count = 0.0_f64;
    for (colour, alpha) in planes.base_color.iter().zip(opacity) {
        if *alpha > 0.5 {
            for (s, c) in sum.iter_mut().zip(colour) {
                *s += f64::from(*c);
            }
            count += 1.0;
        }
    }
    let tint = definition.base_color;
    #[expect(clippy::cast_possible_truncation, reason = "a mean of f32 values")]
    let mean = std::array::from_fn(|i| (sum[i] / count) as f32 * tint[i]);
    #[expect(clippy::cast_possible_truncation, reason = "a share of texels")]
    let cover = (count / opacity.len() as f64) as f32;
    (mean, cover)
}

/// Each card's reflectance, `albedo * (1 - dt)`, between four fifths and
/// five quarters of its target per channel, with its transmitted share. The
/// targets and the ranges they are read from are in the doc comment of
/// `foliage::materials`.
#[test]
fn leaves_reflect_and_transmit_what_published_foliage_does() {
    let definitions = foliage::materials();
    for (key, reflectance, transmission) in [
        ("foliage:broadleaf-sprig", [0.09, 0.150, 0.038], 0.40),
        ("foliage:shrub-sprig", [0.08, 0.148, 0.031], 0.38),
        ("foliage:birch-sprig", [0.10, 0.17, 0.04], 0.45),
        ("foliage:olive-sprig", [0.09, 0.12, 0.075], 0.30),
        ("foliage:autumn-gold", [0.31, 0.18, 0.015], 0.45),
        ("foliage:autumn-amber", [0.22, 0.05, 0.012], 0.42),
        ("foliage:pine-bough", [0.052, 0.105, 0.036], 0.25),
        ("foliage:snowy-pine-bough", [0.24, 0.27, 0.275], 0.24),
        ("foliage:cypress-bough", [0.036, 0.072, 0.03], 0.20),
        ("foliage:fern-frond", [0.085, 0.16, 0.035], 0.45),
        ("foliage:reed-blades", [0.095, 0.15, 0.038], 0.40),
    ] {
        let definition = &definitions.materials[key];
        assert!(
            (definition.diffuse_transmission - transmission).abs() < 1e-6,
            "{key} transmits {} rather than {transmission}",
            definition.diffuse_transmission
        );
        assert!(
            definition.subsurface.is_none(),
            "{key} carries a wrap scatter the renderer does not draw on a leaf"
        );
        let smart = definition.smart.unwrap();
        assert!(
            smart.cavity_grime == 0.0 && smart.edge_wear == 0.0 && smart.moss == 0.0,
            "{key} wears masonry weathering"
        );
        let (albedo, _) = card_mean(key);
        let reflected = albedo.map(|c| c * (1.0 - definition.diffuse_transmission));
        println!("{key} reflects {reflected:?}");
        for channel in 0..3 {
            let ratio = reflected[channel] / reflectance[channel];
            assert!(
                (0.8..=1.25).contains(&ratio),
                "{key} reflects {reflected:?} against a target of {reflectance:?}"
            );
        }
    }
}

/// The spruce bough reads as needles: narrow sprays, so it covers well under
/// half its card, but enough that a crown of them is not a skeleton.
#[test]
fn a_pine_bough_is_narrow_needle_sprays() {
    let (_, cover) = card_mean("foliage:pine-bough");
    println!("pine bough covers {cover}");
    assert!((0.25..0.5).contains(&cover), "pine bough covers {cover}");
}

/// A grass blade's strip is dark at the ground and light at the tip, and
/// opaque: the blade is geometry.
#[test]
fn a_grass_blade_is_dark_at_the_root_and_opaque() {
    let graphs = foliage::grass_graphs();
    let definitions = foliage::grass_materials();
    for key in ["foliage:grass-blade", "foliage:dry-grass-blade"] {
        let definition = &definitions.materials[key];
        assert!(
            !definition.double_sided,
            "{key} would turn a back face's normal over"
        );
        assert_eq!(definition.alpha, ashlar_surface::Alpha::Opaque, "{key}");
        let graph = graphs.get(definition.surface.graph().unwrap()).unwrap();
        let params: BTreeMap<String, ParamValue> = definition.surface.params().unwrap().clone();
        let (planes, _) = rasterise(&BakeRequest {
            graph,
            library: &graphs,
            params: &params,
            resolution: 256,
            mips: false,
            threads: NonZeroUsize::new(3),
        })
        .unwrap();
        assert!(planes.opacity.is_none(), "{key} bakes an opacity plane");
        // The mean of the sixteen rows at either end of `v`.
        let rows = |from: usize| -> [f32; 3] {
            let texels = &planes.base_color[from * 256..(from + 16) * 256];
            std::array::from_fn(|c| texels.iter().map(|t| t[c]).sum::<f32>() / texels.len() as f32)
        };
        let (first, last) = (rows(0), rows(240));
        let (root, tip) = if first[1] < last[1] {
            (first, last)
        } else {
            (last, first)
        };
        println!("{key}: root {root:?}, tip {tip:?}");
        assert!(tip[1] > root[1] * 3.0, "{key}: {root:?} to {tip:?}");
        assert!(root[1] > root[0] && root[1] > root[2], "{key}: {root:?}");
        // The meadow's tip is green; the dry one's has gone to straw.
        assert!(tip[1] > tip[2] * 2.0, "{key}: {tip:?}");
        assert_eq!(
            tip[1] > tip[0],
            key == "foliage:grass-blade",
            "{key}: {tip:?}"
        );
    }
}
