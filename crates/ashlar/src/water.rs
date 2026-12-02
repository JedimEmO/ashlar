//! What a renderer needs to draw running water, as data.
//!
//! Two things are here, and neither knows a renderer.
//!
//! A [`WaterField`] is a grid over a piece of ground that says, at each
//! point, which way the water runs and how fast, how much white water it
//! makes, and how far the nearest bank or rock is. A content step cooks one
//! for each chunk a river or a lake crosses and writes it beside the chunk's
//! terrain as a `.ashwater` file. A renderer reads it as a texture; a game
//! reads it with [`WaterField::sample`] to drift a thing in the current.
//!
//! [`detail_texels`] is the tiling detail a water surface is drawn with:
//! ripples as a normal, a foam pattern and a web of caustics, in one square
//! of four channels. It is worked out from nothing, so no file holds it.
//!
//! # The file
//!
//! All values are little-endian.
//!
//! | Bytes | Value |
//! | --- | --- |
//! | 0..12 | [`IDENTIFIER`] |
//! | 12..16 | [`VERSION`], `u32` |
//! | 16..20 | compression scheme, `u32`: `0` stored, `1` Zstandard |
//! | 20..36 | `origin`, two `f64` |
//! | 36..44 | `cell`, `f64` |
//! | 44..48 | `cols`, `u32` |
//! | 48..52 | `rows`, `u32` |
//! | 52..60 | payload bytes on disk, `u64` |
//! | 60.. | the texels, four bytes each, row by row |

use std::io::Read;

use thiserror::Error;

/// The twelve bytes every water field file starts with.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'W', b'A', b'T', b'R', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The format version [`WaterField::encode`] writes and
/// [`WaterField::decode`] reads.
pub const VERSION: u32 = 1;

/// The file extension, without the dot.
pub const EXTENSION: &str = "ashwater";

/// Length in bytes of the header before the texels.
pub const HEADER_BYTES: usize = 60;

/// The fastest flow a texel holds, metres a second. A faster one is held to it.
pub const FLOW_RANGE: f32 = 6.0;

/// The farthest edge a texel holds, in metres. Water farther from a bank or
/// a rock than this reads as open.
pub const EDGE_RANGE: f32 = 2.0;

/// Most texels along one side of a field.
pub const MAX_SIDE: u32 = 4096;

/// What [`WaterField::decode`] and [`WaterField::encode`] refuse.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum WaterFieldError {
    /// The bytes do not begin with [`IDENTIFIER`].
    #[error("not a water field: it does not begin with the ashlar water identifier")]
    Identifier,
    /// The file ends before its header, or before the payload its header
    /// names, is whole.
    #[error("truncated water field: {needed} bytes are named and the file is {found}")]
    Truncated {
        /// The length the header, or the header and its payload, needs.
        needed: usize,
        /// Length of the file in bytes.
        found: usize,
    },
    /// A version this build does not read.
    #[error("water field version {found}, and this build reads version {VERSION}")]
    Version {
        /// Version number found in the header.
        found: u32,
    },
    /// A compression scheme this build does not read.
    #[error("water field compression scheme {0}, and this build reads 0 (stored) and 1 (zstd)")]
    Compression(u32),
    /// The payload did not inflate to the grid the header names.
    #[error("water field zstd payload: {0}")]
    Decompress(String),
    /// The header names a grid the bytes do not hold, or one that is not a grid.
    #[error("water field grid: {0}")]
    Grid(String),
}

/// The water at one point of a [`WaterField`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterFlow {
    /// Which way the surface runs and how fast, world `[x, z]` in metres a
    /// second.
    pub velocity: [f32; 2],
    /// How much white water the place makes, `0.0..=1.0`: the wake of a rock,
    /// a riffle, the foot of a fall.
    pub foam: f32,
    /// Metres to the nearest bank or rock, up to [`EDGE_RANGE`]. Zero at the
    /// water's edge and on dry ground.
    pub edge: f32,
}

impl WaterFlow {
    /// The four bytes a texel holds for this water.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "each value is held to 0..=255 before it narrows"
    )]
    pub fn texel(&self) -> [u8; 4] {
        let signed = |v: f32| ((v / FLOW_RANGE).clamp(-1.0, 1.0) * 127.0 + 128.0).round() as u8;
        let unit = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [
            signed(self.velocity[0]),
            signed(self.velocity[1]),
            unit(self.foam),
            unit(self.edge / EDGE_RANGE),
        ]
    }

    /// The water a texel's four bytes hold.
    #[must_use]
    pub fn from_texel(texel: [u8; 4]) -> Self {
        let signed = |b: u8| (f32::from(b) - 128.0) / 127.0 * FLOW_RANGE;
        Self {
            velocity: [signed(texel[0]), signed(texel[1])],
            foam: f32::from(texel[2]) / 255.0,
            edge: f32::from(texel[3]) / 255.0 * EDGE_RANGE,
        }
    }

    /// The water a share `t` of the way from `self` to `other`.
    fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            velocity: [
                mix(self.velocity[0], other.velocity[0]),
                mix(self.velocity[1], other.velocity[1]),
            ],
            foam: mix(self.foam, other.foam),
            edge: mix(self.edge, other.edge),
        }
    }
}

/// A grid of [`WaterFlow`] over a rectangle of ground.
///
/// Texel `(0, 0)` sits at [`Self::origin`] and its neighbours a
/// [`Self::cell`] apart, so the grid's first and last samples lie on the
/// rectangle's edges. Two chunks cooked on one lattice hold the same sample
/// along the border they share, and the water does not jump there.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterField {
    /// World `[x, z]` of texel `(0, 0)`, in metres.
    pub origin: [f64; 2],
    /// Metres between neighbouring texels (`> 0`).
    pub cell: f64,
    /// Texels along `x`.
    pub cols: u32,
    /// Texels along `z`.
    pub rows: u32,
    /// The texels, `rows` rows of `cols`, each a [`WaterFlow::texel`].
    pub texels: Vec<[u8; 4]>,
}

impl WaterField {
    /// A field of `cols` by `rows` texels from `origin`, each the water
    /// `flow_at` answers for its world `[x, z]`.
    #[must_use]
    pub fn from_fn(
        origin: [f64; 2],
        cell: f64,
        cols: u32,
        rows: u32,
        mut flow_at: impl FnMut([f64; 2]) -> WaterFlow,
    ) -> Self {
        let mut texels = Vec::with_capacity(cols as usize * rows as usize);
        for iz in 0..rows {
            for ix in 0..cols {
                let at = [
                    origin[0] + f64::from(ix) * cell,
                    origin[1] + f64::from(iz) * cell,
                ];
                texels.push(flow_at(at).texel());
            }
        }
        Self {
            origin,
            cell,
            cols,
            rows,
            texels,
        }
    }

    /// Whether no texel holds water: every edge distance is zero.
    #[must_use]
    pub fn is_dry(&self) -> bool {
        self.texels.iter().all(|texel| texel[3] == 0)
    }

    /// The water at world `[x, z]`, between the four texels round it. A point
    /// outside the grid takes the nearest texel on its edge.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a grid coordinate is held inside the grid before it narrows"
    )]
    pub fn sample(&self, at: [f64; 2]) -> WaterFlow {
        if self.cols == 0 || self.rows == 0 || self.texels.is_empty() {
            return WaterFlow::default();
        }
        let gx = ((at[0] - self.origin[0]) / self.cell).clamp(0.0, f64::from(self.cols - 1));
        let gz = ((at[1] - self.origin[1]) / self.cell).clamp(0.0, f64::from(self.rows - 1));
        let (x0, z0) = (gx.floor() as u32, gz.floor() as u32);
        let (x1, z1) = ((x0 + 1).min(self.cols - 1), (z0 + 1).min(self.rows - 1));
        let (tx, tz) = ((gx - f64::from(x0)) as f32, (gz - f64::from(z0)) as f32);
        let read = |x: u32, z: u32| {
            WaterFlow::from_texel(self.texels[z as usize * self.cols as usize + x as usize])
        };
        read(x0, z0)
            .lerp(read(x1, z0), tx)
            .lerp(read(x0, z1).lerp(read(x1, z1), tx), tz)
    }

    fn check(&self) -> Result<(), WaterFieldError> {
        let sides = (1..=MAX_SIDE).contains(&self.cols) && (1..=MAX_SIDE).contains(&self.rows);
        if !sides {
            return Err(WaterFieldError::Grid(format!(
                "{} by {} texels, and a side is 1 to {MAX_SIDE}",
                self.cols, self.rows
            )));
        }
        if self.texels.len() != self.cols as usize * self.rows as usize {
            return Err(WaterFieldError::Grid(format!(
                "{} texels for a grid of {} by {}",
                self.texels.len(),
                self.cols,
                self.rows
            )));
        }
        let finite = self.origin.iter().all(|v| v.is_finite());
        if !(finite && self.cell.is_finite() && self.cell > 0.0) {
            return Err(WaterFieldError::Grid(
                "the origin is finite and the cell is finite and > 0".into(),
            ));
        }
        Ok(())
    }

    fn header(&self, scheme: u32, payload: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES + payload);
        out.extend_from_slice(&IDENTIFIER);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&scheme.to_le_bytes());
        out.extend_from_slice(&self.origin[0].to_le_bytes());
        out.extend_from_slice(&self.origin[1].to_le_bytes());
        out.extend_from_slice(&self.cell.to_le_bytes());
        out.extend_from_slice(&self.cols.to_le_bytes());
        out.extend_from_slice(&self.rows.to_le_bytes());
        out.extend_from_slice(&(payload as u64).to_le_bytes());
        out
    }

    /// The field as a stored `.ashwater` file.
    ///
    /// # Errors
    ///
    /// [`WaterFieldError::Grid`] when the texels are not the grid the field
    /// names.
    pub fn encode(&self) -> Result<Vec<u8>, WaterFieldError> {
        self.check()?;
        let mut out = self.header(0, self.texels.len() * 4);
        out.extend(self.texels.iter().flatten());
        Ok(out)
    }

    /// The field as a Zstandard-compressed `.ashwater` file. Most of a
    /// chunk's field is dry ground, which compresses to nearly nothing.
    ///
    /// # Errors
    ///
    /// As [`Self::encode`], and [`WaterFieldError::Decompress`] if the
    /// encoder fails.
    #[cfg(feature = "zstd")]
    pub fn encode_zstd(&self, level: i32) -> Result<Vec<u8>, WaterFieldError> {
        self.check()?;
        let stored: Vec<u8> = self.texels.iter().flatten().copied().collect();
        let packed = zstd::bulk::compress(&stored, level)
            .map_err(|err| WaterFieldError::Decompress(err.to_string()))?;
        let mut out = self.header(1, packed.len());
        out.extend_from_slice(&packed);
        Ok(out)
    }

    /// Read a `.ashwater` file, stored or compressed.
    ///
    /// # Errors
    ///
    /// [`WaterFieldError::Identifier`] for bytes that are not a water field,
    /// [`WaterFieldError::Truncated`] for one that ends before its header or
    /// its payload, [`WaterFieldError::Version`] and
    /// [`WaterFieldError::Compression`] for a file this build does not read,
    /// and [`WaterFieldError::Grid`] or [`WaterFieldError::Decompress`] for
    /// one whose bytes are not its grid.
    pub fn decode(bytes: &[u8]) -> Result<Self, WaterFieldError> {
        let found = bytes.len();
        let shared = found.min(IDENTIFIER.len());
        if bytes[..shared] != IDENTIFIER[..shared] {
            return Err(WaterFieldError::Identifier);
        }
        if found < HEADER_BYTES {
            return Err(WaterFieldError::Truncated {
                needed: HEADER_BYTES,
                found,
            });
        }
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or([0; 4]));
        let f64_at = |at: usize| f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
        let version = u32_at(12);
        if version != VERSION {
            return Err(WaterFieldError::Version { found: version });
        }
        let scheme = u32_at(16);
        if scheme > 1 {
            return Err(WaterFieldError::Compression(scheme));
        }
        let (cols, rows) = (u32_at(44), u32_at(48));
        if !((1..=MAX_SIDE).contains(&cols) && (1..=MAX_SIDE).contains(&rows)) {
            return Err(WaterFieldError::Grid(format!(
                "{cols} by {rows} texels, and a side is 1 to {MAX_SIDE}"
            )));
        }
        let wanted = cols as usize * rows as usize * 4;
        let length = u64::from_le_bytes(bytes[52..60].try_into().unwrap_or([0; 8]));
        let Some(on_disk) = usize::try_from(length)
            .ok()
            .and_then(|length| bytes.get(HEADER_BYTES..HEADER_BYTES.checked_add(length)?))
        else {
            return Err(WaterFieldError::Truncated {
                needed: usize::try_from(length)
                    .unwrap_or(usize::MAX)
                    .saturating_add(HEADER_BYTES),
                found,
            });
        };
        if found > HEADER_BYTES + on_disk.len() {
            return Err(WaterFieldError::Grid(format!(
                "{} bytes follow the payload",
                found - HEADER_BYTES - on_disk.len()
            )));
        }
        let stored = match scheme {
            0 => on_disk.to_vec(),
            1 => {
                let mut decoder = ruzstd::decoding::StreamingDecoder::new(on_disk)
                    .map_err(|err| WaterFieldError::Decompress(err.to_string()))?;
                let mut out = Vec::with_capacity(wanted);
                decoder
                    .by_ref()
                    .take(wanted as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|err| WaterFieldError::Decompress(err.to_string()))?;
                out
            }
            // Refused above, before the payload was measured.
            other => return Err(WaterFieldError::Compression(other)),
        };
        if stored.len() != wanted {
            return Err(WaterFieldError::Grid(format!(
                "{} payload bytes for a grid of {cols} by {rows}",
                stored.len()
            )));
        }
        let field = Self {
            origin: [f64_at(20), f64_at(28)],
            cell: f64_at(36),
            cols,
            rows,
            texels: stored.as_chunks::<4>().0.to_vec(),
        };
        field.check()?;
        Ok(field)
    }
}

/// A hash of a lattice point to `0.0..1.0`.
fn lattice(ix: u32, iy: u32, seed: u32) -> f32 {
    let mut h = ix.wrapping_mul(0x9E37_79B1) ^ iy.wrapping_mul(0x85EB_CA77) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    #[expect(
        clippy::cast_precision_loss,
        reason = "24 bits of a hash to a unit float"
    )]
    let unit = (h >> 8) as f32 / 16_777_216.0;
    unit
}

/// Gradient noise that repeats every `period` cells, `-1.0..=1.0`, at `p` in
/// cells.
#[expect(
    clippy::cast_possible_truncation,
    reason = "cell coordinates are wrapped into the period before they narrow"
)]
fn periodic_noise(p: [f32; 2], period: u32, seed: u32) -> f32 {
    let wrap = |v: f32| (v.floor() as i64).rem_euclid(i64::from(period)) as u32;
    let (x0, y0) = (wrap(p[0]), wrap(p[1]));
    let (x1, y1) = ((x0 + 1) % period, (y0 + 1) % period);
    let (fx, fy) = (p[0] - p[0].floor(), p[1] - p[1].floor());
    let corner = |ix: u32, iy: u32, dx: f32, dy: f32| {
        let turn = lattice(ix, iy, seed) * std::f32::consts::TAU;
        turn.cos() * dx + turn.sin() * dy
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(fx), fade(fy));
    let top = corner(x0, y0, fx, fy) * (1.0 - u) + corner(x1, y0, fx - 1.0, fy) * u;
    let bottom = corner(x0, y1, fx, fy - 1.0) * (1.0 - u) + corner(x1, y1, fx - 1.0, fy - 1.0) * u;
    (top * (1.0 - v) + bottom * v) * 1.6
}

/// The distances to the nearest and second nearest of one feature point a
/// cell, on a grid that repeats every `period` cells, at `p` in cells.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "cell coordinates are wrapped into the period before they narrow"
)]
fn periodic_cells(p: [f32; 2], period: u32, seed: u32) -> [f32; 2] {
    let (cx, cy) = (p[0].floor() as i64, p[1].floor() as i64);
    let mut nearest = [f32::INFINITY; 2];
    for dy in -1..=1_i64 {
        for dx in -1..=1_i64 {
            let (ix, iy) = (cx + dx, cy + dy);
            let wx = ix.rem_euclid(i64::from(period)) as u32;
            let wy = iy.rem_euclid(i64::from(period)) as u32;
            let fx = ix as f32 + 0.15 + 0.7 * lattice(wx, wy, seed);
            let fy = iy as f32 + 0.15 + 0.7 * lattice(wx, wy, seed ^ 0x51ED);
            let d = ((fx - p[0]).powi(2) + (fy - p[1]).powi(2)).sqrt();
            if d < nearest[0] {
                nearest = [d, nearest[0]];
            } else if d < nearest[1] {
                nearest[1] = d;
            }
        }
    }
    nearest
}

/// The tiling detail a water surface is drawn with, `side` by `side` texels
/// row by row. `side` is a power of two, 16 or more.
///
/// - Red and green are the slope of a field of ripples, `d/dx` and `d/dy` of
///   its height, each `0.5 + 0.5 * slope`. A renderer reads it at two or
///   three sizes and lets the flow carry it.
/// - Blue is foam: clumps of bubbles with holes in them. A renderer shows
///   the texels above a threshold, so more foam is a lower threshold.
/// - Alpha is a web of bright lines, the light a rippled surface gathers on
///   the bed under it.
///
/// The square repeats without a seam, and so does every mip a renderer
/// builds from it. The same `side` gives the same texels on every machine.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "texel coordinates and unit values, each held to its range"
)]
pub fn detail_texels(side: u32) -> Vec<[u8; 4]> {
    let side = side.max(16).next_power_of_two();
    let cells = side as usize;
    let at = |ix: usize, iy: usize, period: u32| {
        [
            ix as f32 / cells as f32 * period as f32,
            iy as f32 / cells as f32 * period as f32,
        ]
    };
    // The ripples' height: octaves of noise, each folded a little toward a
    // crest so the surface is wavelets and not hills.
    let mut height = vec![0.0_f32; cells * cells];
    for iy in 0..cells {
        for ix in 0..cells {
            let mut lift = 0.0;
            let mut gain = 1.0;
            for (octave, period) in [4_u32, 8, 16, 32].into_iter().enumerate() {
                let wave = periodic_noise(at(ix, iy, period), period, 0xA11C_E000 + octave as u32);
                lift += gain * (0.55 * wave + 0.45 * (1.0 - 2.0 * wave.abs()));
                gain *= 0.52;
            }
            height[iy * cells + ix] = lift;
        }
    }
    let unit = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut out = Vec::with_capacity(cells * cells);
    for iy in 0..cells {
        for ix in 0..cells {
            let up = |dx: usize, dy: usize| height[((iy + dy) % cells) * cells + (ix + dx) % cells];
            // A texel is 1 / cells of the square, and the slope is over the
            // square, scaled so the steepest ripples fill the range.
            let scale = cells as f32 / 30.0;
            let slope_x = (up(1, 0) - up(cells - 1, 0)) * 0.5 * scale;
            let slope_y = (up(0, 1) - up(0, cells - 1)) * 0.5 * scale;

            let clumps = periodic_noise(at(ix, iy, 6), 6, 0xF0A3) * 0.5 + 0.5;
            let [near, _] = periodic_cells(at(ix, iy, 24), 24, 0xB0B1);
            let [fine, _] = periodic_cells(at(ix, iy, 48), 48, 0xB0B2);
            // A bubble is bright at its rim and open in its middle.
            let bubbles = (1.0 - (near * 1.5).min(1.0)) * 0.6 + (1.0 - (fine * 1.6).min(1.0)) * 0.4;
            let foam = (clumps * 0.6 + bubbles * 0.55).clamp(0.0, 1.0);

            // Caustics: the seams between cells, warped, at two sizes.
            let warp = [
                periodic_noise(at(ix, iy, 8), 8, 0xCA05) * 0.35,
                periodic_noise(at(ix, iy, 8), 8, 0xCA06) * 0.35,
            ];
            let web = |period: u32, seed: u32| {
                let spot = at(ix, iy, period);
                let [first, second] =
                    periodic_cells([spot[0] + warp[0], spot[1] + warp[1]], period, seed);
                (1.0 - ((second - first) * 3.2).min(1.0)).powi(3)
            };
            let caustic = (web(7, 0xC0DE) * 0.7 + web(13, 0xC0DF) * 0.45).min(1.0);

            out.push([
                unit(0.5 + 0.5 * slope_x),
                unit(0.5 + 0.5 * slope_y),
                unit(foam),
                unit(caustic),
            ]);
        }
    }
    out
}

/// The mip under `texels`, a square `side` across: each texel the mean of
/// four. `side` is even. A texel the slice is too short to hold counts as
/// zero, so a short slice makes a dark corner and not a panic.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the mean of four bytes is a byte"
)]
pub fn halve_texels(texels: &[[u8; 4]], side: u32) -> Vec<[u8; 4]> {
    let n = side as usize;
    let half = n / 2;
    let mut out = Vec::with_capacity(half * half);
    for iy in 0..half {
        for ix in 0..half {
            let mut sum = [0_u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let texel = texels
                    .get((iy * 2 + dy) * n + ix * 2 + dx)
                    .copied()
                    .unwrap_or_default();
                for (total, value) in sum.iter_mut().zip(texel) {
                    *total += u32::from(value);
                }
            }
            out.push(sum.map(|total| ((total + 2) / 4) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a test's metres narrow to a texel's f32"
    )]
    fn field() -> WaterField {
        WaterField::from_fn([10.0, -4.0], 0.5, 9, 5, |[x, z]| WaterFlow {
            velocity: [(x - 10.0) as f32 * 0.5, -1.0],
            foam: if z > -3.0 { 0.5 } else { 0.0 },
            edge: (x - 10.0) as f32 * 0.25,
        })
    }

    #[test]
    fn a_field_reads_back_what_was_written_stored_and_compressed() {
        let field = field();
        assert_eq!(
            WaterField::decode(&field.encode().expect("the field encodes")).expect("it reads back"),
            field
        );
        #[cfg(feature = "zstd")]
        assert_eq!(
            WaterField::decode(&field.encode_zstd(3).expect("the field compresses"))
                .expect("it reads back"),
            field
        );
    }

    #[test]
    fn a_sample_lies_between_its_texels_and_holds_at_the_edge() {
        let field = field();
        let mid = field.sample([11.25, -4.0]);
        assert!((mid.velocity[0] - 0.625).abs() < 0.05, "{mid:?}");
        assert!((mid.velocity[1] + 1.0).abs() < 0.05);
        assert!((mid.edge - 0.3125).abs() < 0.02);
        assert_eq!(field.sample([-50.0, -4.0]), field.sample([10.0, -4.0]));
        assert!(!field.is_dry());
    }

    #[test]
    fn bytes_that_are_not_a_field_are_refused() {
        assert_eq!(
            WaterField::decode(b"nope"),
            Err(WaterFieldError::Identifier)
        );
        let whole = field().encode().expect("the field encodes");
        let mut bytes = whole.clone();
        bytes.truncate(bytes.len() - 3);
        assert_eq!(
            WaterField::decode(&bytes),
            Err(WaterFieldError::Truncated {
                needed: whole.len(),
                found: whole.len() - 3,
            })
        );
        // A file that begins as a water field and ends inside its header is
        // short, not something else.
        assert_eq!(
            WaterField::decode(&whole[..20]),
            Err(WaterFieldError::Truncated {
                needed: HEADER_BYTES,
                found: 20,
            })
        );
        assert_eq!(
            WaterField::decode(&whole[..5]),
            Err(WaterFieldError::Truncated {
                needed: HEADER_BYTES,
                found: 5,
            })
        );
        // An unknown scheme is named as one, whatever its payload's length.
        let mut bytes = whole[..HEADER_BYTES].to_vec();
        bytes[16] = 7;
        assert_eq!(
            WaterField::decode(&bytes),
            Err(WaterFieldError::Compression(7))
        );
        let mut bytes = field().encode().expect("the field encodes");
        bytes.push(0);
        assert!(matches!(
            WaterField::decode(&bytes),
            Err(WaterFieldError::Grid(_))
        ));
        let mut bytes = field().encode().expect("the field encodes");
        bytes[12] = 9;
        assert_eq!(
            WaterField::decode(&bytes),
            Err(WaterFieldError::Version { found: 9 })
        );
    }

    #[test]
    fn the_detail_tiles_and_uses_its_range() {
        let side = 64;
        let texels = detail_texels(side);
        assert_eq!(texels.len(), 64 * 64);
        assert_eq!(texels, detail_texels(side));
        for channel in 0..4 {
            let low = texels.iter().map(|t| t[channel]).min().unwrap_or(0);
            let high = texels.iter().map(|t| t[channel]).max().unwrap_or(0);
            assert!(high - low > 120, "channel {channel} spans {low}..{high}");
        }
        // Across the seam a texel differs from its neighbour no more than
        // texels do inside the square.
        let n = side as usize;
        let step = |a: [u8; 4], b: [u8; 4]| i32::from(a[0]).abs_diff(i32::from(b[0]));
        let inside = (0..n)
            .map(|y| step(texels[y * n + 20], texels[y * n + 21]))
            .max()
            .unwrap_or(0);
        let seam = (0..n)
            .map(|y| step(texels[y * n + n - 1], texels[y * n]))
            .max()
            .unwrap_or(0);
        assert!(seam <= inside * 2 + 8, "seam {seam}, inside {inside}");
        assert_eq!(halve_texels(&texels, side).len(), 32 * 32);
    }

    #[test]
    fn a_short_slice_halves_to_a_dark_corner_and_does_not_panic() {
        // Four texels of a square four across: its top row and no more.
        let halved = halve_texels(&[[200, 100, 40, 8]; 4], 4);
        assert_eq!(halved.len(), 4);
        // The first texel's four are 0, 1, 4 and 5: two of them held.
        assert_eq!(halved[0], [100, 50, 20, 4]);
        assert_eq!(halved[3], [0; 4]);
    }
}
