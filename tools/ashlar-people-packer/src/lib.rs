//! Lookdev rendering, fitting review sheets, and glTF-to-`.bodypack` v3 compilation.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
pub mod gltf_pack;
pub mod lookdev;
