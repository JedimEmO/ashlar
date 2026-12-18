//! Makes ashlar's people, without Bevy: a recipe to the cooked files a game loads.
//!
//! [`PeopleWorkshop`] turns parametric recipes ([`ashlar_people::CharacterSpec`],
//! [`ashlar_people_skin::HairStyle`], [`ashlar_people_wardrobe::WardrobeSpec`] and
//! [`ashlar_people_anim::Motion`] takes) into a `.body`, a `.head` and a `.garment` a
//! slot. What each part is drawn with is written once, in [`PeopleWorkshop::drawn_whole`]'s
//! module, and a live preview spawns the same.
//!
//! The maps' mip chains are [`maps`]'; the garments are baked from `ashlar-material`
//! graphs. With the `bc` feature, `block_compressed` makes the BC7 and BC5 copy.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]

mod complexion;
mod cook;
mod distant;
mod hem;
mod iris;
pub mod maps;
mod mass;
mod recipe;
mod shade;
mod sway;
mod workshop;

/// Re-export of `ashlar-people-anim` for content-step callers cooking motion takes.
pub use ashlar_people_anim as anim;
/// The hair a head is cooked with, as [`PeopleWorkshop::cook_head`] and
/// [`PeopleWorkshop::drawn_whole`] take it.
pub use ashlar_people_skin::HairStyle;
pub use cook::{
    COOK_REVISION, CookError, ImportedClip, casts_thin_shadow, cooked_clip, near_only,
    slot_layer_order,
};
pub use distant::{DISTANT_LEVELS, DistantLevel, drawn_far};
#[cfg(feature = "bc")]
pub use maps::block_compressed;
pub use maps::{CUTOUT_ALPHA, TextureRole, TextureWrap};
pub use recipe::{fallback_standard, mouth_shade, standard_default};
pub use workshop::{PeopleDetail, PeopleWorkshop};
