//! Stable ids and the random streams they seed.
//!
//! A thing's id is a path, not a counter: `s1-bed-1-chest-0/lid-top/chest-top#0` is the first
//! thing the rule `chest-top` put on the `lid-top` socket of the first chest in `s1-bed-1`.
//! Every random number a rule draws at one socket comes from a stream seeded by the dressing's
//! seed and that path, so adding a thing anywhere else renumbers nothing and moves nothing.

use ashlar::ValidationError;
use serde::{Deserialize, Serialize};

/// A thing's id within its building: a path, `room-or-host/socket/rule#k` for a ruled or
/// surface placement, any name for a hand placement.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ThingId(pub String);

impl ThingId {
    /// An id from any text; [`check`](Self::check) says whether it is a valid one.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Check the id at `path`: only `[a-z0-9_.:#/-]`, not empty, and no empty segment
    /// between slashes. The colon is there because instance ids carry namespaces
    /// (`furniture:s1-bed-1-chest-0`), and a surface placement's id starts with its host's.
    ///
    /// # Errors
    ///
    /// The first rule the id breaks, at `path`.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        let allowed = |c: char| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || matches!(c, '_' | '.' | ':' | '#' | '/' | '-')
        };
        if self.0.is_empty() || !self.0.chars().all(allowed) {
            return Err(ValidationError {
                path: path.to_owned(),
                reason: format!(
                    "a thing id is lower-case letters, digits and `_.:#/-`, not {:?}",
                    self.0
                ),
            });
        }
        if self.0.split('/').any(str::is_empty) {
            return Err(ValidationError {
                path: path.to_owned(),
                reason: format!("a thing id has no empty segment, not {:?}", self.0),
            });
        }
        Ok(())
    }

    /// FNV-1a 64 of the path, the same on every build: what a save can store.
    #[must_use]
    pub fn hash64(&self) -> u64 {
        fnv1a(&self.0)
    }

    /// Everything before the last `#`: the rule at its socket, without the count. A thing on
    /// a thing carries its host's id in its own (`…/kitchen-shelf#0/top-0/shelf-ware#2`), and
    /// its prefix is its own rule's, not its host's.
    #[must_use]
    pub fn prefix(&self) -> &str {
        self.0
            .rsplit_once('#')
            .map_or(self.0.as_str(), |(head, _)| head)
    }

    /// The random stream for a rule at a host socket: seeded by `seed` and this path's
    /// prefix (everything before the last `#`), so nothing elsewhere changes it.
    #[must_use]
    pub fn stream(&self, seed: u64) -> SplitMix64 {
        SplitMix64::new(seed ^ fnv1a(self.prefix()))
    }
}

impl std::fmt::Display for ThingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// FNV-1a 64 over the bytes of `text`.
#[must_use]
pub fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `SplitMix64`: small, fast, and the same on every machine. The layout's furnisher draws
/// from the same generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    /// A stream from `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    #[allow(
        clippy::cast_precision_loss,
        reason = "53 bits of a u64 are exactly an f64 mantissa"
    )]
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Uniform in `[lo, hi]`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    /// Uniform in `lo..=hi`; `lo` when `hi < lo`.
    pub fn between(&mut self, lo: u32, hi: u32) -> u32 {
        if hi <= lo {
            return lo;
        }
        let span = u64::from(hi - lo) + 1;
        lo + u32::try_from(self.next_u64() % span).unwrap_or(0)
    }

    /// Whether a draw falls under `chance`.
    pub fn chance(&mut self, chance: f64) -> bool {
        self.unit() < chance
    }
}
