//! A cooked body's or garment's maps, block compressed.
//!
//! A map as baked is four bytes a texel. BC7 is one, on disk and on the GPU, and every
//! desktop adapter samples it. The cook writes the plain files first and this makes the
//! second copy from them, so the two differ in their maps and in nothing else.

use ashlar_people::cooked::{CookedDrawn, CookedImage, MapEncoding};
use ctt_intel_texture_compressor::{RgbaSurface, bc7};

/// `drawn` with every map it can hold as BC7 held so.
///
/// A map whose first level is not a multiple of four on both sides stays as it was: an
/// adapter refuses a block-compressed texture of such a size.
#[must_use]
pub fn block_compressed(drawn: &CookedDrawn) -> CookedDrawn {
    let mut out = drawn.clone();
    for image in &mut out.images {
        if let Some(compressed) = bc7_of(image) {
            *image = compressed;
        }
    }
    out
}

fn bc7_of(image: &CookedImage) -> Option<CookedImage> {
    if image.encoding != MapEncoding::Rgba8
        || !image.width.is_multiple_of(4)
        || !image.height.is_multiple_of(4)
        || image.data.len() != image.expected_bytes()
    {
        return None;
    }
    // The encoder spends its modes on alpha only when told there is some.
    let alpha = image.data.as_chunks::<4>().0.iter().any(|t| t[3] != 255);
    let settings = if alpha {
        bc7::alpha_basic_settings()
    } else {
        bc7::opaque_basic_settings()
    };
    let mut data = Vec::with_capacity(image.data.len() / 4);
    let mut rest = image.data.as_slice();
    for level in 0..image.mip_levels.max(1) {
        let (width, height) = image.level_size(level);
        let (texels, after) = rest.split_at(MapEncoding::Rgba8.level_bytes(width, height));
        rest = after;
        let (padded_width, padded_height) = (width.next_multiple_of(4), height.next_multiple_of(4));
        let padded = pad(texels, width, height, padded_width, padded_height);
        let surface = RgbaSurface::new(&padded, padded_width, padded_height, padded_width * 4);
        data.extend_from_slice(&bc7::compress_blocks(&settings, &surface));
    }
    Some(CookedImage {
        encoding: MapEncoding::Bc7,
        data,
        ..image.clone()
    })
}

/// A level grown to whole blocks by repeating its last row and column, so a block that
/// overhangs the level reads texels that belong to it.
fn pad(texels: &[u8], width: u32, height: u32, padded_width: u32, padded_height: u32) -> Vec<u8> {
    if (width, height) == (padded_width, padded_height) {
        return texels.to_vec();
    }
    let (width, height) = (width as usize, height as usize);
    let mut out = Vec::with_capacity(padded_width as usize * padded_height as usize * 4);
    for y in 0..padded_height as usize {
        let row = &texels[y.min(height - 1) * width * 4..][..width * 4];
        out.extend_from_slice(row);
        for _ in width..padded_width as usize {
            out.extend_from_slice(&row[(width - 1) * 4..]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(width: u32, height: u32, levels: u32, texel: [u8; 4]) -> CookedImage {
        let mut image = CookedImage {
            width,
            height,
            srgb: true,
            mip_levels: levels,
            encoding: MapEncoding::Rgba8,
            data: Vec::new(),
            repeat_u: true,
            repeat_v: false,
            filtered: true,
            anisotropy: 4,
        };
        image.data = texel.repeat(image.expected_bytes() / 4);
        image
    }

    #[test]
    fn a_map_with_all_its_levels_comes_out_a_quarter_the_size_or_a_block_a_level() {
        let plain = map(16, 8, 5, [200, 120, 40, 255]);
        let compressed = bc7_of(&plain).expect("a multiple of four compresses");
        assert_eq!(compressed.encoding, MapEncoding::Bc7);
        // 16x8, 8x4, 4x2, 2x1, 1x1: eight blocks, two, and one each for the last three.
        assert_eq!(compressed.data.len(), (8 + 2 + 1 + 1 + 1) * 16);
        assert_eq!(compressed.data.len(), compressed.expected_bytes());
        assert_eq!(
            (
                compressed.repeat_u,
                compressed.repeat_v,
                compressed.anisotropy
            ),
            (true, false, 4)
        );
    }

    #[test]
    fn a_map_no_adapter_would_take_compressed_stays_plain() {
        assert_eq!(bc7_of(&map(6, 6, 1, [0, 0, 0, 255])), None);
    }

    #[test]
    fn a_short_level_is_padded_with_its_own_edge() {
        let texels = [[1, 1, 1, 1], [2, 2, 2, 2]].concat();
        let padded = pad(&texels, 2, 1, 4, 4);
        assert_eq!(padded.len(), 64);
        for row in padded.chunks(16) {
            assert_eq!(row, [[1; 4], [2; 4], [2; 4], [2; 4]].concat());
        }
    }
}
