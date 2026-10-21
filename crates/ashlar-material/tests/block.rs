//! Block-compressed KTX2 files: read back with the parser Bevy uses.
#![cfg(feature = "bc")]

use ashlar_material::{
    bake::{Encoded, PlaneFormat},
    ktx2::{self, BlockFormat, Supercompression},
};

/// A smooth gradient with a little structure, so a block has something to fit.
fn gradient(size: usize, srgb: bool) -> Encoded {
    let mut mips = Vec::new();
    let mut side = size;
    loop {
        let mut level = Vec::with_capacity(side * side * 4);
        for y in 0..side {
            for x in 0..side {
                let (u, v) = (x * 255 / side.max(1), y * 255 / side.max(1));
                level.extend_from_slice(&[u as u8, v as u8, ((u + v) / 2) as u8, 255]);
            }
        }
        mips.push(level);
        if side == 1 {
            break;
        }
        side /= 2;
    }
    Encoded {
        format: if srgb {
            PlaneFormat::Rgba8Srgb
        } else {
            PlaneFormat::Rgba8Unorm
        },
        mips,
    }
}

#[test]
fn bc7_levels_are_whole_blocks_down_to_one_texel() {
    let encoded = gradient(64, true);
    let file = ktx2::write_block(&encoded, 64, BlockFormat::Bc7Srgb, Supercompression::None)
        .expect("a BC7 file");
    let info = ktx2::inspect(&file).expect("consistent");
    assert_eq!((info.width, info.height, info.levels), (64, 64, 7));
    let reader = ::ktx2::Reader::new(file.as_slice()).expect("parsed");
    assert_eq!(reader.header().format, Some(::ktx2::Format::BC7_SRGB_BLOCK));
    // The file stores the smallest level first.
    let sizes: Vec<usize> = reader.levels().map(|level| level.data.len()).collect();
    let expected: Vec<usize> = (0..7)
        .map(|level| {
            let side = (64_usize >> level).max(1);
            side.div_ceil(4) * side.div_ceil(4) * 16
        })
        .collect();
    assert_eq!(sizes, expected);
}

#[test]
fn bc5_keeps_a_flat_normal_flat() {
    let mut encoded = gradient(16, false);
    for level in &mut encoded.mips {
        for texel in level.chunks_exact_mut(4) {
            texel.copy_from_slice(&[128, 128, 255, 255]);
        }
    }
    let file = ktx2::write_block(&encoded, 16, BlockFormat::Bc5Unorm, Supercompression::None)
        .expect("a BC5 file");
    let reader = ::ktx2::Reader::new(file.as_slice()).expect("parsed");
    assert_eq!(
        reader.header().format,
        Some(::ktx2::Format::BC5_UNORM_BLOCK)
    );
    // A uniform block is one endpoint pair repeated: the red endpoints are 128.
    let first = reader.levels().last().expect("level 0").data;
    assert_eq!((first[0], first[1]), (128, 128));
}

#[test]
fn the_wrong_source_format_is_refused() {
    let encoded = gradient(8, false);
    let error = ktx2::write_block(&encoded, 8, BlockFormat::Bc7Srgb, Supercompression::None)
        .expect_err("linear into an sRGB format");
    assert!(matches!(error, ktx2::Ktx2Error::Source { .. }));
}

#[test]
#[cfg(feature = "zstd")]
fn supercompressed_blocks_inspect_cleanly() {
    let encoded = gradient(32, false);
    let file = ktx2::write_block(&encoded, 32, BlockFormat::Bc7Unorm, Supercompression::Zstd)
        .expect("a BC7 file");
    let info = ktx2::inspect(&file).expect("consistent");
    assert_eq!(info.supercompression, 2);
    assert_eq!(info.vk_format, BlockFormat::Bc7Unorm.vk_format());
}
