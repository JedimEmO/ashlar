//! Block-compressed KTX2 files: read back with the parser Bevy uses.
#![cfg(feature = "bc")]

use ashlar_material::{
    bake::{Encoded, PlaneFormat},
    ktx2::{self, BlockFormat, Supercompression},
};

/// A smooth gradient with a little structure, so a block has something to fit.
fn gradient(size: usize, srgb: bool) -> Encoded {
    let mut mips = Vec::new();
    let mut dim = size;
    loop {
        let mut level = Vec::with_capacity(dim * dim * 4);
        for y in 0..dim {
            for x in 0..dim {
                let (u, v) = (x * 255 / dim.max(1), y * 255 / dim.max(1));
                let mid = usize::midpoint(u, v);
                level.extend_from_slice(&[
                    u8::try_from(u).unwrap_or(255),
                    u8::try_from(v).unwrap_or(255),
                    u8::try_from(mid).unwrap_or(255),
                    255,
                ]);
            }
        }
        mips.push(level);
        if dim == 1 {
            break;
        }
        dim /= 2;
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
        for texel in level.as_chunks_mut::<4>().0 {
            *texel = [128, 128, 255, 255];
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

#[test]
fn an_array_holds_every_layer_in_every_level() {
    let layers = [gradient(32, true), gradient(32, true), gradient(32, true)];
    let file = ktx2::write_block_array(&layers, 32, BlockFormat::Bc7Srgb, Supercompression::None)
        .expect("a BC7 array");
    let reader = ::ktx2::Reader::new(file.as_slice()).expect("parsed");
    let header = reader.header();
    assert_eq!((header.layer_count, header.face_count), (3, 1));
    assert_eq!(header.level_count, 6);
    assert_eq!(header.format, Some(::ktx2::Format::BC7_SRGB_BLOCK));
    for (level, found) in reader.levels().enumerate() {
        let side = (32_usize >> level).max(1);
        assert_eq!(
            found.data.len(),
            3 * side.div_ceil(4) * side.div_ceil(4) * 16
        );
    }
    // Layer 1 of level 0 is the block run a one-layer file of the same map
    // holds.
    let single = ktx2::write_block(&layers[1], 32, BlockFormat::Bc7Srgb, Supercompression::None)
        .expect("a BC7 file");
    let single = ::ktx2::Reader::new(single.as_slice()).expect("parsed");
    let whole = single.levels().next().expect("level 0").data;
    let array = reader.levels().next().expect("level 0").data;
    assert_eq!(&array[whole.len()..2 * whole.len()], whole);
}

#[test]
fn an_array_needs_layers_that_agree() {
    let none: [Encoded; 0] = [];
    assert!(matches!(
        ktx2::write_block_array(&none, 8, BlockFormat::Bc7Srgb, Supercompression::None),
        Err(ktx2::Ktx2Error::Layers(_))
    ));
    let mut short = gradient(8, true);
    short.mips.pop();
    let layers = [gradient(8, true), short];
    assert!(matches!(
        ktx2::write_block_array(&layers, 8, BlockFormat::Bc7Srgb, Supercompression::None),
        Err(ktx2::Ktx2Error::Layers(_))
    ));
}

#[test]
#[cfg(feature = "zstd")]
fn read_levels_undoes_zstd() {
    let encoded = gradient(16, false);
    let plain = ktx2::write(&encoded, 16).expect("a file");
    let packed = ktx2::write_with(&encoded, 16, Supercompression::Zstd).expect("a file");
    let read = ktx2::read_levels(&packed).expect("read");
    assert_eq!(read.levels, encoded.mips);
    assert_eq!(read.levels, ktx2::read_levels(&plain).expect("read").levels);
}
