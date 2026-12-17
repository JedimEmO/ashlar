//! A map in a file of its own, `.map`: what [`super::CookedDrawn::share_maps`] takes out
//! of a body, a head or a garment so that files drawing with the same map hold it once.

use super::{
    CookedError, CookedImage,
    container::{BinaryTable, ImageManifest, open_container, write_container},
};

/// The twelve bytes every map file starts with (Ashlar container convention).
pub const MAP_MAGIC: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'M', b'A', b'P', 0x0D, 0x0A, 0x1A, 0x0A,
];
/// The version of the layout. A file of another version is refused.
pub const MAP_VERSION: u32 = 1;
/// The extension a map file is written under.
pub const MAP_EXTENSION: &str = "map";

impl CookedImage {
    /// The name the map is shared under: sixteen hex digits of its content, its size,
    /// its encoding and how it is sampled, and the extension. Two maps of one name are
    /// the same map.
    #[must_use]
    pub fn map_name(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.width.to_le_bytes());
        hasher.update(&self.height.to_le_bytes());
        hasher.update(&self.mip_levels.to_le_bytes());
        hasher.update(&self.anisotropy.to_le_bytes());
        hasher.update(&[
            u8::from(self.srgb),
            self.encoding as u8,
            u8::from(self.repeat_u),
            u8::from(self.repeat_v),
            u8::from(self.filtered),
        ]);
        hasher.update(&self.data);
        let hash = hasher.finalize();
        let hex = &hash.to_hex()[..16];
        format!("{hex}.{MAP_EXTENSION}")
    }

    /// Writes the map as the bytes of a file of its own.
    ///
    /// # Errors
    ///
    /// [`CookedError::Map`] when its bytes are not what its levels come to, a
    /// [`CookedError::Decode`] when it only names a file, or [`CookedError::Encode`].
    pub fn to_map_bytes(&self) -> Result<Vec<u8>, CookedError> {
        self.check_held()?;
        let mut table = BinaryTable::default();
        let manifest = table.push_image_whole(self)?;
        write_container(&MAP_MAGIC, MAP_VERSION, &manifest, &table)
    }

    /// Reads a map from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a map file of this version, or the map
    /// in it does not check.
    pub fn from_map_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (manifest, table): (ImageManifest, _) =
            open_container(bytes, &MAP_MAGIC, MAP_VERSION, "map")?;
        let image = table.image_whole(manifest, "map")?;
        image.check_held()?;
        Ok(image)
    }

    /// Checks a map that must hold its own texels.
    fn check_held(&self) -> Result<(), CookedError> {
        if let Some(name) = &self.shared {
            return Err(CookedError::Decode {
                what: "map",
                why: format!("a map file holds its texels, and this one names `{name}`"),
            });
        }
        self.check(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cooked::{CookedDrawn, MapEncoding};

    fn map(texel: u8) -> CookedImage {
        CookedImage::inline(
            4,
            4,
            true,
            1,
            MapEncoding::Rgba8,
            vec![texel; 64],
            true,
            false,
            true,
            4,
        )
    }

    #[test]
    fn a_shared_map_is_a_file_named_by_what_it_holds() {
        let (red, blue) = (map(200), map(30));
        let mut one = CookedDrawn {
            images: vec![red.clone(), blue.clone()],
            ..CookedDrawn::default()
        };
        let mut other = CookedDrawn {
            images: vec![blue.clone()],
            ..CookedDrawn::default()
        };
        // A map under the size asked stays where it is.
        assert_eq!(one.clone().share_maps(65), Vec::new());

        let taken = one.share_maps(64);
        let again = other.share_maps(64);
        assert_eq!(taken.len(), 2);
        assert_eq!(taken[1], again[0], "the same map is the same file");
        assert_ne!(taken[0].0, taken[1].0);
        assert_eq!((&taken[0].1, &taken[1].1), (&red, &blue));
        // What is left names the file and holds no texels, and checks.
        assert_eq!(one.images[0].shared.as_deref(), Some(taken[0].0.as_str()));
        assert!(one.images.iter().all(|image| image.data.is_empty()));
        one.check(0)
            .expect("a drawn set that names its maps checks");
        // Sharing again takes nothing.
        assert_eq!(one.share_maps(0), Vec::new());

        // The file reads back as the map, and a map that only names a file is no file.
        let bytes = red.to_map_bytes().expect("it writes");
        assert_eq!(CookedImage::from_map_bytes(&bytes).expect("it reads"), red);
        assert!(one.images[0].to_map_bytes().is_err());
        // A name that leaves the directory is refused.
        let mut astray = one.images[0].clone();
        astray.shared = Some("../other.map".into());
        assert!(astray.check(0).is_err());
    }
}
