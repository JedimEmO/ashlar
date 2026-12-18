//! Separate the fit of a base from the catalogue of cuts an artist can
//! reuse on every head. Expand the latter into ordinary wearable parts.
use super::{GltfPackManifest, GltfPartSpec, Groom, GroomStyle};
use anyhow::{Context, Result, ensure};
use ashlar_people::{Looseness, PackSway};
use serde::{Deserialize, Serialize};

/// How the hair of this base fits the skull. All distances are in metres.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scalp {
    /// The bone carrying the roots.
    pub bone: String,
    /// The centre of the head in the neutral, upright bind.
    pub centre: [f32; 3],
    /// Half the breadth, height and depth of the underlying skull.
    pub radii: [f32; 3],
    /// Transfer long locks to the back. The named joint carries the
    /// ends where there is too little skin to measure.
    #[serde(default)]
    pub back: Option<String>,
}

/// The independently versioned catalogue supplied with `pack-gltf --grooms`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomLibrary {
    version: u32,
    cuts: Vec<Cut>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    name: String,
    style: GroomStyle,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    sway: Option<Swing>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Swing {
    top: f32,
    drop: f32,
    rate: f32,
    damping: f32,
    reach: f32,
}

impl GroomLibrary {
    /// Add the cuts to the hair slot and the hair dye. The compact cuts
    /// share their maps. Each spring gets a material of its own.
    ///
    /// # Errors
    ///
    /// Reject an incompatible catalogue, missing measurements or a reused
    /// part name before changing the manifest.
    pub fn apply(&self, manifest: &mut GltfPackManifest) -> Result<()> {
        ensure!(self.version == 1, "expected hair catalogue version 1");
        ensure!(!self.cuts.is_empty(), "hair catalogue has no cuts");
        let scalp = manifest
            .scalp
            .as_ref()
            .context("a hair catalogue needs a measured scalp in the base manifest")?;
        let mut names = std::collections::BTreeSet::new();
        for cut in &self.cuts {
            ensure!(
                !cut.name.is_empty()
                    && cut
                        .name
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
                "invalid hair part name {:?}",
                cut.name
            );
            ensure!(
                !manifest.parts.iter().any(|p| p.name == cut.name) && names.insert(&cut.name),
                "duplicate hair part {}",
                cut.name
            );
            ensure!(
                !manifest.sways.iter().any(|s| s.name == cut.name),
                "duplicate hair sway {}",
                cut.name
            );
        }
        let dye = manifest.dyes.entry("hair".into()).or_default();
        let head_size = scalp.radii[1] / 0.089;
        for cut in &self.cuts {
            let material = if let Some(motion) = &cut.sway {
                let name = format!("hair-{}", cut.name);
                manifest.sways.push(PackSway {
                    name: cut.name.clone(),
                    materials: vec![name.clone()],
                    bone: scalp.bone.clone(),
                    loose: Looseness::Hanging {
                        top: motion.top * head_size,
                        drop: motion.drop * head_size,
                    },
                    rate: motion.rate,
                    damping: motion.damping,
                    reach: motion.reach * head_size,
                });
                name
            } else {
                "hair-roots".to_owned()
            };
            if !dye.contains(&material) {
                dye.push(material.clone());
            }
            let drape = match cut.style {
                GroomStyle::Waves | GroomStyle::Plait => scalp.back.clone(),
                _ => None,
            };
            manifest.parts.push(GltfPartSpec {
                name: cut.name.clone(),
                slot: "hair".to_owned(),
                groom: Some(Groom {
                    bone: scalp.bone.clone(),
                    centre: scalp.centre,
                    radii: scalp.radii,
                    material,
                    style: cut.style,
                    seed: cut.seed,
                    drape,
                }),
                ..GltfPartSpec::default()
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_cut_list_fits_two_different_bases() {
        let library:GroomLibrary=ron::from_str(r#"(version:1,cuts:[
            (name:"coil",style:Coils),
            (name:"knot",style:Knot),
            (name:"long",style:Waves,seed:91,sway:Some((top:-0.04,drop:0.20,rate:1.9,damping:0.72,reach:0.018))),
        ])"#).expect("the cuts");
        assert!(library.apply(&mut GltfPackManifest::default()).is_err());
        for (bone, size) in [("head", 1.), ("skull", 0.9)] {
            let mut manifest = GltfPackManifest {
                scalp: Some(Scalp {
                    bone: bone.into(),
                    centre: [0., 1.58, 0.],
                    radii: [0.077, 0.089 * size, 0.10],
                    back: Some("spine".into()),
                }),
                ..Default::default()
            };
            library.apply(&mut manifest).expect("hang the cuts");
            assert_eq!(manifest.parts.len(), 3);
            assert_eq!(manifest.dyes["hair"].len(), 2);
            assert_eq!(manifest.sways.len(), 1);
            assert!((manifest.sways[0].reach - 0.018 * size).abs() < 1e-6);
            for part in &manifest.parts {
                let groom = part.groom.as_ref().expect("groom");
                assert_eq!(groom.bone, bone);
                assert_eq!(groom.drape.is_some(), part.name == "long");
            }
            assert!(library.apply(&mut manifest).is_err());
            assert_eq!(manifest.parts.len(), 3);
        }
    }
}
