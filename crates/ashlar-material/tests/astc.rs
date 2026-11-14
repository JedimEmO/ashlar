//! ASTC KTX2 files: read back with the parser Bevy uses, decoded with
//! astcenc's own decoder, and the same bytes under any thread budget.
#![cfg(feature = "astc")]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fixtures and error sums over a few thousand texels"
)]

use std::num::NonZeroUsize;

use ashlar_material::{
    bake::{Encoded, PlaneFormat},
    export::TextureEncoding,
    ktx2::{self, BlockFormat, Supercompression},
};
use ctt_astcenc::{
    Context, Flags, Preset, Profile, Swizzle,
    bindings::{astcenc_image, astcenc_type_ASTCENC_TYPE_U8},
    config_init,
};

/// A full chain over `size` of smooth colour with a little structure, so a
/// block has something to fit.
fn gradient(size: usize, format: PlaneFormat) -> Encoded {
    let mut mips = Vec::new();
    let mut dim = size;
    loop {
        let mut level = Vec::with_capacity(dim * dim * 4);
        for y in 0..dim {
            for x in 0..dim {
                let (u, v) = (x * 255 / dim, y * 255 / dim);
                level.extend_from_slice(&[
                    u8::try_from(u).unwrap_or(255),
                    u8::try_from(v).unwrap_or(255),
                    u8::try_from(usize::midpoint(u, v)).unwrap_or(255),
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
    Encoded { format, mips }
}

/// A normal map's level: unit vectors leaning across the map, stored as
/// the bake stores them.
fn normals(size: usize) -> Encoded {
    let mut level = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 / size as f32 - 0.5) * 0.8;
            let ny = (y as f32 / size as f32 - 0.5) * 0.6;
            let nz = (1.0 - nx * nx - ny * ny).sqrt();
            let byte = |v: f32| ((v * 0.5 + 0.5) * 255.0).round() as u8;
            level.extend_from_slice(&[byte(nx), byte(ny), byte(nz), 255]);
        }
    }
    Encoded {
        format: PlaneFormat::Rgba8Unorm,
        mips: vec![level],
    }
}

/// Pseudo-random texels, so every block is its own fit and a band written
/// twice or into the wrong rows cannot hide.
fn noise(size: usize, seed: u32) -> Encoded {
    let mut state = seed | 1;
    let level = (0..size * size * 4)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_le_bytes()[3]
        })
        .collect();
    Encoded {
        format: PlaneFormat::Rgba8Unorm,
        mips: vec![level],
    }
}

/// Level 0 of a file decoded to RGBA8 by astcenc.
fn decode(file: &[u8], profile: Profile) -> Vec<u8> {
    let levels = ktx2::read_levels(file).expect("readable");
    let size = levels.info.width;
    let config = config_init(profile, 4, 4, 1, Preset::Medium, Flags::DECOMPRESS_ONLY)
        .expect("a decoder configuration");
    let mut context = Context::new(&config).expect("a decoder");
    let mut texels = vec![0_u8; size as usize * size as usize * 4];
    let mut plane = texels.as_mut_ptr().cast::<std::ffi::c_void>();
    let mut image = astcenc_image {
        dim_x: size,
        dim_y: size,
        dim_z: 1,
        data_type: astcenc_type_ASTCENC_TYPE_U8,
        data: std::ptr::from_mut(&mut plane),
    };
    context
        .decompress(&levels.levels[0], &mut image, Swizzle::IDENTITY)
        .expect("decoded");
    texels
}

/// The largest difference of any of `channels` between two RGBA8 levels.
fn worst(a: &[u8], b: &[u8], channels: &[usize]) -> u8 {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .flat_map(|(x, y)| channels.iter().map(|&c| x[c].abs_diff(y[c])))
        .max()
        .unwrap_or(0)
}

/// Peak signal to noise over every byte, in decibels.
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let sum: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum();
    let mse = sum / a.len() as f64;
    10.0 * (255.0 * 255.0 / mse.max(1e-9)).log10()
}

#[test]
fn an_astc_file_is_what_bevy_reads_as_astc_4x4() {
    let colour = gradient(64, PlaneFormat::Rgba8Srgb);
    let file = ktx2::write_block(
        &colour,
        64,
        BlockFormat::Astc4x4Srgb,
        Supercompression::None,
    )
    .expect("an ASTC file");
    let info = ktx2::inspect(&file).expect("consistent");
    assert_eq!((info.width, info.height, info.levels), (64, 64, 7));
    let reader = ::ktx2::Reader::new(file.as_slice()).expect("parsed");
    assert_eq!(
        reader.header().format,
        Some(::ktx2::Format::ASTC_4x4_SRGB_BLOCK)
    );
    let sizes: Vec<usize> = reader.levels().map(|level| level.data.len()).collect();
    let expected: Vec<usize> = (0..7)
        .map(|level| {
            let side = (64_usize >> level).max(1);
            side.div_ceil(4) * side.div_ceil(4) * 16
        })
        .collect();
    assert_eq!(sizes, expected);
    // The descriptor's colour model is ASTC and its block 4x4, which is how a
    // loader that reads the descriptor rather than the format sees it.
    let basic = reader.basic_dfd().expect("a basic descriptor");
    assert_eq!(basic.color_model, Some(::ktx2::ColorModel::ASTC));
    assert_eq!(basic.texel_block_dimensions.map(u8::from), [4, 4, 1, 1]);
    assert_eq!(
        basic.transfer_function,
        Some(::ktx2::TransferFunction::SRGB)
    );

    let data = ktx2::write_block(
        &gradient(16, PlaneFormat::Rgba8Unorm),
        16,
        BlockFormat::Astc4x4Unorm,
        Supercompression::None,
    )
    .expect("an ASTC file");
    let reader = ::ktx2::Reader::new(data.as_slice()).expect("parsed");
    assert_eq!(
        reader.header().format,
        Some(::ktx2::Format::ASTC_4x4_UNORM_BLOCK)
    );
}

#[test]
fn colour_and_data_decode_close_to_the_map() {
    let colour = gradient(64, PlaneFormat::Rgba8Srgb);
    let file = ktx2::write_block(
        &colour,
        64,
        BlockFormat::Astc4x4Srgb,
        Supercompression::None,
    )
    .expect("an ASTC file");
    let decoded = decode(&file, Profile::LdrSrgb);
    let (w, p) = (
        worst(&colour.mips[0], &decoded, &[0, 1, 2, 3]),
        psnr(&colour.mips[0], &decoded),
    );
    assert!(w <= 8 && p > 40.0, "colour: worst {w}, {p:.1} dB");

    let data = gradient(64, PlaneFormat::Rgba8Unorm);
    let file = ktx2::write_block(&data, 64, BlockFormat::Astc4x4Unorm, Supercompression::None)
        .expect("an ASTC file");
    let decoded = decode(&file, Profile::Ldr);
    let (w, p) = (
        worst(&data.mips[0], &decoded, &[0, 1, 2, 3]),
        psnr(&data.mips[0], &decoded),
    );
    assert!(w <= 8 && p > 40.0, "data: worst {w}, {p:.1} dB");
}

/// The normal layout the shader reads: x in red, green and blue, y in alpha.
#[test]
fn a_normal_map_decodes_with_x_in_red_and_y_in_alpha() {
    let map = normals(64);
    let file = ktx2::write_block(&map, 64, BlockFormat::Astc4x4Normal, Supercompression::None)
        .expect("an ASTC file");
    assert_eq!(
        ktx2::inspect(&file).expect("consistent").vk_format,
        BlockFormat::Astc4x4Unorm.vk_format()
    );
    let decoded = decode(&file, Profile::Ldr);
    let moved: Vec<u8> = decoded
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|texel| [texel[0], texel[3], 0, 0])
        .collect();
    assert!(worst(&map.mips[0], &moved, &[0, 1]) <= 4);
}

#[test]
fn an_astc_file_is_the_same_bytes_under_any_thread_budget() {
    for format in [BlockFormat::Astc4x4Unorm, BlockFormat::Astc4x4Normal] {
        let map = noise(128, 7);
        let write = |threads: Option<usize>| {
            ktx2::write_block_with_threads(
                &map,
                128,
                format,
                Supercompression::None,
                threads.and_then(NonZeroUsize::new),
            )
            .expect("an ASTC file")
        };
        let one = write(Some(1));
        assert_eq!(write(Some(3)), one, "{format:?}");
        assert_eq!(write(None), one, "{format:?}");
        assert_eq!(write(Some(1)), one, "{format:?} written twice");
    }
    let layers = [noise(64, 3), noise(64, 4)];
    let array = |threads: Option<usize>| {
        ktx2::write_block_array_with_threads(
            &layers,
            64,
            BlockFormat::Astc4x4Unorm,
            Supercompression::None,
            threads.and_then(NonZeroUsize::new),
        )
        .expect("an ASTC array")
    };
    assert_eq!(array(Some(2)), array(Some(1)));
}

#[test]
fn the_astc_encoding_names_a_format_for_every_eight_bit_map() {
    let encoding = TextureEncoding::Astc;
    assert_eq!(
        encoding.block_format("base"),
        Some(BlockFormat::Astc4x4Srgb)
    );
    assert_eq!(
        encoding.block_format("normal"),
        Some(BlockFormat::Astc4x4Normal)
    );
    assert_eq!(
        encoding.block_format("orm"),
        Some(BlockFormat::Astc4x4Unorm)
    );
    assert_eq!(encoding.block_format("emissive"), None);
    assert!(!encoding.keeps_height());
}
