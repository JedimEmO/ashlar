//! Pure Bevy-free offline cooker for ashlar's people.
//!
//! Turns parametric recipes ([`ashlar_people::CharacterSpec`], [`ashlar_people_skin::HairStyle`],
//! [`ashlar_people_wardrobe::WardrobeSpec`], and [`ashlar_people_anim::Motion`] takes) directly
//! into cooked `.body`, `.head`, `.garment`, `.motion`, `.person`, and shared external `.ktx2`
//! files with **zero Bevy dependencies**.
//!
//! All mipmap generation (Toksvig roughness widening, renormalised normals, and exact cutout
//! coverage preservation) and KTX2 / BC7+BC5 / ASTC 4×4 texture encoding flow directly through
//! `ashlar-material`.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]

pub mod cache;
mod cook;
mod distant;
pub mod maps;
mod workshop;

/// Re-export of `ashlar-people-anim` for content-step callers cooking motion takes.
pub use ashlar_people_anim as anim;
pub use cache::{
    COOK_STACK_BYTES, CookCache, CookCacheKey, run_on_cook_thread, write_atomic_if_changed,
};
pub use cook::{
    COOK_REVISION, CookError, casts_thin_shadow, cooked_clip, near_only, slot_layer_order,
};
pub use distant::{DISTANT_LEVELS, DistantLevel, drawn_far};
#[cfg(feature = "bc")]
pub use maps::block_compressed;
pub use maps::{CUTOUT_ALPHA, Supercompression, TextureEncoding, TextureWrap, externalize_maps};
pub use workshop::{PeopleDetail, PeopleWorkshop};
