use std::{fs, path::PathBuf, time::Instant};

use anyhow::{Context, Result};
use ashlar_people::{AdultBase, CharacterSpec, LodLevel, decode_body_pack};
use ashlar_people_packer::lookdev::{
    LookdevFraming, LookdevPose, ReviewShading, ReviewView, render_review_sheet,
};
use ashlar_people_skin::{CanonicalSkinCache, MaterialSynthCatalog};
use ashlar_people_wardrobe::{EquipmentLoadout, OutfitPreset, PauldronPattern, assemble_wardrobe};
use clap::{Args, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum Outfit {
    Paladin,
    Ranger,
    Scholar,
    Robe,
    Commoner,
    Traveler,
    Gambeson,
    Sundress,
    SlipDress,
    KeyholeDress,
}

#[derive(Clone, Copy, ValueEnum)]
enum Body {
    Standard,
    Short,
    Broad,
    WideHips,
    Male,
    Female,
}

#[derive(Clone, Copy, ValueEnum)]
enum Guard {
    Compact,
    Heavy,
}

#[derive(Clone, Copy, ValueEnum)]
enum Groom {
    ShortCrop,
    SweptMedium,
    LongWaves,
    CenterPart,
    SidePartBob,
    HighPonytail,
    LowBun,
    Bald,
}

#[derive(Args)]
pub struct ReviewArgs {
    #[arg(long, default_value = "assets/people/canonical.bodypack")]
    pack: PathBuf,
    #[arg(long, value_enum, default_value = "paladin")]
    outfit: Outfit,
    /// Read a serialized `WardrobeSpec` in place of a preset.
    #[arg(long, conflicts_with = "outfit")]
    wardrobe: Option<PathBuf>,
    /// Save this wardrobe as editable JSON, including the resolved torso cut.
    #[arg(long)]
    save_wardrobe: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "standard")]
    body: Body,
    /// Fit to an editable `CharacterSpec` JSON file.
    #[arg(long, conflicts_with = "body")]
    character: Option<PathBuf>,
    /// Turn the fitting sheet by this many degrees from the front.
    #[arg(long, default_value_t = 0.)]
    yaw_degrees: f32,
    /// Hair groom for the review and its GLB.
    #[arg(long, value_enum, default_value = "short-crop")]
    hair: Groom,
    /// Override the shoulder cut of an armoured outfit.
    #[arg(long, value_enum)]
    pauldrons: Option<Guard>,
    #[arg(long, value_enum, default_value = "idle")]
    pose: LookdevPose,
    #[arg(long, value_enum, default_value = "full-body")]
    framing: LookdevFraming,
    #[arg(long, value_enum, default_value = "material")]
    shading: ReviewShading,
    /// Show only these mesh names (repeatable or comma separated).
    #[arg(long = "piece", value_delimiter = ',')]
    pieces: Vec<String>,
    #[arg(long, default_value = "out/wardrobe-review.png")]
    out: PathBuf,
    /// Also write the assembled rig and textured equipment as a binary glTF.
    #[arg(long)]
    glb: Option<PathBuf>,
}

pub fn run(args: ReviewArgs) -> Result<()> {
    let bytes = fs::read(&args.pack).with_context(|| format!("reading {}", args.pack.display()))?;
    let pack = decode_body_pack(&bytes)?;
    let mut spec = CharacterSpec {
        lod: LodLevel::Lod0Hero,
        ..Default::default()
    };
    match args.body {
        Body::Standard => (),
        Body::Male => AdultBase::Male.apply(&mut spec),
        Body::Female => AdultBase::Female.apply(&mut spec),
        Body::Short => spec.phenotype.height_m = 1.52,
        Body::Broad => {
            spec.phenotype.shoulder_width = 0.85;
            spec.phenotype.muscle = 0.72;
        }
        Body::WideHips => {
            spec.phenotype.hip_width = 0.85;
            spec.phenotype.weight = 0.45;
        }
    }
    if let Some(path) = &args.character {
        spec = serde_json::from_slice(
            &fs::read(path).with_context(|| format!("reading {}", path.display()))?,
        )
        .with_context(|| format!("decoding character {}", path.display()))?;
        spec.lod = LodLevel::Lod0Hero;
    }
    let mut wardrobe = args.resolve_wardrobe()?;
    let start = Instant::now();
    let equipped = assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())?;
    if let Some(path) = args.save_wardrobe {
        wardrobe.jacket = wardrobe.jacket_pattern();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, serde_json::to_vec_pretty(&wardrobe)?)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    let meshes = &equipped.skinned_equipment;
    let triangles = meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
    let mut bindings = Vec::new();
    for mesh in meshes {
        if !bindings.contains(&&mesh.material) {
            bindings.push(&mesh.material);
        }
    }
    println!(
        "Built {} equipment meshes, {triangles} triangles, {} material bindings in {:.2?}",
        meshes.len(),
        bindings.len(),
        start.elapsed()
    );
    let start = Instant::now();
    let cache = CanonicalSkinCache::build(&pack.mesh, 2048);
    let view = ReviewView {
        hair_style: match args.hair {
            Groom::ShortCrop => ashlar_people_skin::HairStyle::ShortCrop,
            Groom::SweptMedium => ashlar_people_skin::HairStyle::SweptMedium,
            Groom::CenterPart => ashlar_people_skin::HairStyle::CenterPart,
            Groom::LongWaves => ashlar_people_skin::HairStyle::LongWaves,
            Groom::SidePartBob => ashlar_people_skin::HairStyle::SidePartBob,
            Groom::HighPonytail => ashlar_people_skin::HairStyle::HighPonytail,
            Groom::LowBun => ashlar_people_skin::HairStyle::LowBun,
            Groom::Bald => ashlar_people_skin::HairStyle::Bald,
        },
        yaw_rad: args.yaw_degrees.to_radians(),
        framing: args.framing,
        pose: args.pose,
        shading: args.shading,
        pieces: args.pieces,
        ..ReviewView::default()
    };
    let catalog = MaterialSynthCatalog::default();
    let hair_style = view.hair_style;
    let sheet = render_review_sheet(&pack, &cache, &equipped, &catalog, view)?;
    if let Some(parent) = args.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    sheet.save(&args.out)?;
    println!(
        "Rendered fitting sheet to {} in {:.2?}",
        args.out.display(),
        start.elapsed()
    );
    if let Some(path) = &args.glb {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::write(
            path,
            ashlar_people_packer::lookdev::export_review_glb(
                &pack, &cache, &equipped, &catalog, hair_style,
            )?,
        )?;
    }
    Ok(())
}

impl ReviewArgs {
    fn resolve_wardrobe(&self) -> Result<ashlar_people_wardrobe::WardrobeSpec> {
        let mut wardrobe = match self.outfit {
            Outfit::Paladin => OutfitPreset::Paladin,
            Outfit::Traveler => OutfitPreset::Traveler,
            Outfit::Gambeson => OutfitPreset::Gambeson,
            Outfit::Ranger => OutfitPreset::Ranger,
            Outfit::Scholar => OutfitPreset::Scholar,
            Outfit::Robe => OutfitPreset::Robe,
            Outfit::Commoner => OutfitPreset::Commoner,
            Outfit::Sundress => OutfitPreset::Sundress,
            Outfit::SlipDress => OutfitPreset::SlipDress,
            Outfit::KeyholeDress => OutfitPreset::KeyholeDress,
        }
        .build();
        if let Some(path) = &self.wardrobe {
            wardrobe = serde_json::from_slice(
                &fs::read(path).with_context(|| format!("reading {}", path.display()))?,
            )
            .with_context(|| format!("decoding wardrobe {}", path.display()))?;
        }
        if let Some(guard) = self.pauldrons {
            anyhow::ensure!(
                wardrobe.pauldron_pattern().is_some(),
                "the selected outfit has no shoulder armour"
            );
            wardrobe.pauldrons = Some(match guard {
                Guard::Compact => PauldronPattern::compact(),
                Guard::Heavy => PauldronPattern::heavy(),
            });
        }
        Ok(wardrobe)
    }
}
