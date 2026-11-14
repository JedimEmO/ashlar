//! The ASTC half of the block writer: ARM's `astcenc`, through `ctt-astcenc`.
//!
//! Every map is written in 4x4 blocks, eight bits a texel like BC7. Not a
//! larger footprint: wgpu refuses a compressed texture whose size is not a
//! multiple of its block, and a bake is a power of two, so 4x4 and 8x8 are the
//! only ASTC blocks a baked map can use. 8x8 is a quarter of the bytes and
//! measured 10 to 12 dB worse on the web demo's maps (a cobblestone colour map
//! at 26 dB, a hedge normal map at 18), where 4x4 averages within half a
//! decibel of BC7 and BC5 on the same maps.
//!
//! The normal map goes in astcenc's two-channel layout, x in red, green and
//! blue and y in alpha, which it encodes as luminance and alpha and compares
//! by angle. Kept as red and green with blue at zero, it measured 2.5 dB worse,
//! and some texels came back with a blue above zero, which a reader that
//! rebuilds z where blue is zero would have read as a normal into the surface.
//!
//! The `medium` preset: `thorough` took three to four times as long for 0.5
//! to 1.4 dB.
//!
//! A block's encoding depends on its sixteen texels alone, so a level is cut
//! into bands of block rows, one per thread, each band encoded by its own
//! single-threaded context, and the bytes are those of one call over the
//! whole level. The contexts are made once per file and reused for every level.
//!
//! What the encoder writes depends on the instruction set it runs on:
//! `ctt-astcenc` builds astcenc for SSE2, SSE4.1 and AVX2 and picks one when
//! it starts, without astcenc's invariance mode, so a file is the same bytes
//! from run to run and thread count to thread count on one machine, and may
//! differ, as a valid encoding of the same map, on a CPU without AVX2.

use std::num::NonZeroUsize;

use ctt_astcenc::{
    Context, Flags, Preset, Profile, Swizzle,
    bindings::{astcenc_image, astcenc_type_ASTCENC_TYPE_U8},
    config_init,
};

use super::{BlockFormat, Ktx2Error};
use crate::planes::{run_jobs, spans, take};

/// Bytes of one ASTC block, whatever its footprint.
const BLOCK_BYTES: usize = 16;

/// Encodes the levels of one file: the format's configuration and one context
/// per band, grown as a level needs more.
pub(super) struct Encoder {
    config: ctt_astcenc::bindings::astcenc_config,
    swizzle: Swizzle,
    contexts: Vec<Context>,
}

impl Encoder {
    /// The encoder for an ASTC `format`.
    pub(super) fn new(format: BlockFormat) -> Result<Self, Ktx2Error> {
        let (profile, flags, swizzle) = match format {
            BlockFormat::Astc4x4Srgb => (Profile::LdrSrgb, Flags::empty(), Swizzle::IDENTITY),
            BlockFormat::Astc4x4Normal => (Profile::Ldr, Flags::MAP_NORMAL, Swizzle::RRRG),
            _ => (Profile::Ldr, Flags::empty(), Swizzle::IDENTITY),
        };
        let config = config_init(profile, 4, 4, 1, Preset::Medium, flags).map_err(refused)?;
        Ok(Self {
            config,
            swizzle,
            contexts: Vec::new(),
        })
    }

    /// One level's blocks. `texels` is RGBA8, `size` squared, and `size` a
    /// multiple of four: the caller pads a smaller level.
    pub(super) fn level(
        &mut self,
        texels: &mut [u8],
        size: u32,
        threads: Option<NonZeroUsize>,
    ) -> Result<Vec<u8>, Ktx2Error> {
        let bands = spans(size / 4, threads);
        while self.contexts.len() < bands.len() {
            self.contexts
                .push(Context::new(&self.config).map_err(refused)?);
        }
        let row_bytes = size as usize * 4;
        let block_row_bytes = (size / 4) as usize * BLOCK_BYTES;
        let mut out = vec![0_u8; block_row_bytes * (size / 4) as usize];
        let mut blocks = out.as_mut_slice();
        let mut source = texels;
        let mut jobs = Vec::with_capacity(bands.len());
        for ((_, count), context) in bands.into_iter().zip(&mut self.contexts) {
            let rows = count * 4;
            jobs.push((
                take(&mut source, rows as usize * row_bytes),
                take(&mut blocks, count as usize * block_row_bytes),
                rows,
                context,
            ));
        }
        let swizzle = self.swizzle;
        run_jobs(jobs, |(band, blocks, rows, context)| {
            let mut plane = band.as_mut_ptr().cast::<std::ffi::c_void>();
            let mut image = astcenc_image {
                dim_x: size,
                dim_y: rows,
                dim_z: 1,
                data_type: astcenc_type_ASTCENC_TYPE_U8,
                data: std::ptr::from_mut(&mut plane),
            };
            let encoded = context.compress(&mut image, swizzle, blocks);
            context.compress_reset().map_err(refused)?;
            encoded.map_err(refused)
        })?;
        Ok(out)
    }
}

/// An astcenc refusal as this crate's error.
fn refused(error: ctt_astcenc::Error) -> Ktx2Error {
    Ktx2Error::Encoder(error.to_string())
}
